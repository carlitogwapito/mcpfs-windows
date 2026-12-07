use crate::Result;
use crate::snapshot::Snapshot;
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};
use std::path::Path;

const FRAME_LIMIT: u64 = 64 * 1024;
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const INDEX_URI: &str = "mcpfs://view/catalog.json";

struct Member<'a> {
    uri: String,
    name: &'a str,
    content: &'a str,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Initialize,
    AwaitReady,
    Ready,
}

struct Server<'a> {
    phase: Phase,
    members: Vec<Member<'a>>,
}

impl<'a> Server<'a> {
    fn new(snapshot: &'a Snapshot) -> Self {
        let mut members = vec![Member {
            uri: INDEX_URI.to_owned(),
            name: "MCPFS catalog index",
            content: &snapshot.index,
        }];
        members.extend(
            snapshot
                .view
                .entries
                .iter()
                .zip(&snapshot.items)
                .map(|(entry, text)| {
                    let path = entry.relative_path();
                    Member {
                        uri: format!("mcpfs://view/{}", path.to_string_lossy().replace('\\', "/")),
                        name: if entry.name.is_empty() {
                            &entry.id
                        } else {
                            &entry.name
                        },
                        content: text,
                    }
                }),
        );
        Self {
            phase: Phase::Initialize,
            members,
        }
    }

    fn handle(&mut self, message: Value) -> Option<Value> {
        let id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str);
        if message["jsonrpc"] != "2.0"
            || method.is_none()
            || id
                .as_ref()
                .is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64())
        {
            return Some(error(Value::Null, -32600, "Invalid request"));
        }
        let method = method.expect("method checked above");
        let params = message.get("params");
        if params.is_some_and(|params| !params.is_object()) {
            return id.map(|id| error(id, -32602, "Invalid parameters"));
        }
        let Some(id) = id else {
            if self.phase == Phase::AwaitReady && method == "notifications/initialized" {
                self.phase = Phase::Ready;
            }
            return None;
        };
        let result = match (method, &self.phase) {
            ("ping", _) => json!({}),
            ("initialize", Phase::Initialize) => {
                let Some(requested) = params.and_then(|p| p["protocolVersion"].as_str()) else {
                    return Some(error(id, -32602, "Missing protocol version"));
                };
                let version = VERSIONS
                    .iter()
                    .find(|version| **version == requested)
                    .copied()
                    .unwrap_or(VERSIONS[0]);
                self.phase = Phase::AwaitReady;
                json!({
                    "protocolVersion":version,
                    "capabilities":{"resources":{}},
                    "serverInfo":{"name":"mcpfs-win","version":env!("CARGO_PKG_VERSION")},
                })
            }
            (_, Phase::Initialize | Phase::AwaitReady) => {
                return Some(error(id, -32002, "Initialize the catalog session first"));
            }
            ("resources/list", Phase::Ready) => {
                if params.is_some_and(|p| p.get("cursor").is_some()) {
                    return Some(error(id, -32602, "This fixed catalog has no page cursor"));
                }
                let resources: Vec<_> = self.members.iter().map(|member| {
                    json!({"uri":member.uri,"name":member.name,"mimeType":"application/json"})
                }).collect();
                json!({"resources":resources})
            }
            ("resources/templates/list", Phase::Ready) => json!({"resourceTemplates":[]}),
            ("resources/read", Phase::Ready) => {
                let Some(uri) = params.and_then(|p| p["uri"].as_str()) else {
                    return Some(error(id, -32602, "Missing resource URI"));
                };
                let Some(member) = self.members.iter().find(|member| member.uri == uri) else {
                    return Some(error(id, -32002, "Resource is not in the pinned catalog"));
                };
                json!({"contents":[{"uri":member.uri,"mimeType":"application/json","text":member.content}]})
            }
            _ => return Some(error(id, -32601, "Method not supported")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

pub fn serve(
    folder: &Path,
    expected_index_sha: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> Result<()> {
    let snapshot = Snapshot::open(folder, Some(expected_index_sha))?;
    let mut server = Server::new(&snapshot);
    let mut frame = Vec::new();
    loop {
        frame.clear();
        let size = (&mut input)
            .take(FRAME_LIMIT + 1)
            .read_until(b'\n', &mut frame)?;
        if size == 0 {
            return Ok(());
        }
        if size as u64 > FRAME_LIMIT {
            return Err("MCP stdio frame exceeded the byte limit".into());
        }
        let response = match serde_json::from_slice(&frame) {
            Ok(message) => server.handle(message),
            Err(_) => Some(error(Value::Null, -32700, "Parse error")),
        };
        if let Some(message) = response {
            serde_json::to_writer(&mut output, &message)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}
