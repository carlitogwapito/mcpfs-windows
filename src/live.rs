use crate::{MAX_INPUT, Result, build_from_bytes, encode, hash, require_directory, write_new};
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderValue};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::Path;
use std::time::{Duration, Instant};

const ENDPOINT: &str = "https://developers.openai.com/mcp";
const SOURCE: &str = "openai-docs-public";
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const WORK_LIMIT: Duration = Duration::from_secs(18);
const CLOSE_LIMIT: Duration = Duration::from_secs(5);
const PAGE_LIMIT: usize = 8;
const ROW_LIMIT: usize = 1024;
const SESSION_HEADER: &str = "mcp-session-id";
const PROTOCOL_HEADER: &str = "mcp-protocol-version";

#[derive(Serialize)]
pub struct CaptureReceipt {
    source: &'static str,
    catalog_sha256: String,
    tools: usize,
    resources: usize,
    tool_pages: usize,
    resource_pages: usize,
    session: &'static str,
}

enum Discovery {
    Tools,
    Resources,
}

impl Discovery {
    fn names(&self) -> (&'static str, &'static str) {
        match self {
            Self::Tools => ("tools/list", "tools"),
            Self::Resources => ("resources/list", "resources"),
        }
    }
}

struct Connection {
    client: Client,
    work_until: Instant,
    close_until: Instant,
    protocol: Option<&'static str>,
    session: Option<HeaderValue>,
}

impl Connection {
    fn new() -> Result<Self> {
        let start = Instant::now();
        Ok(Self {
            client: Client::builder()
                .https_only(true)
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .connect_timeout(Duration::from_secs(5))
                .build()?,
            work_until: start + WORK_LIMIT,
            close_until: start + WORK_LIMIT + CLOSE_LIMIT,
            protocol: None,
            session: None,
        })
    }

    fn headers(&self, mut request: RequestBuilder) -> RequestBuilder {
        if let Some(protocol) = self.protocol {
            request = request.header(PROTOCOL_HEADER, protocol);
        }
        if let Some(session) = &self.session {
            request = request.header(SESSION_HEADER, session.clone());
        }
        request
    }

    fn post(&self, body: Value) -> Result<Response> {
        let remaining = budget_until(self.work_until)?;
        let request = self
            .client
            .post(ENDPOINT)
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json")
            .body(serde_json::to_vec(&body)?)
            .timeout(remaining);
        Ok(self.headers(request).send().map_err(|e| e.without_url())?)
    }

    fn start(&mut self) -> Result<Value> {
        let response = self.post(json!({
            "jsonrpc":"2.0", "id":1, "method":"initialize",
            "params": {
                "protocolVersion":VERSIONS[0], "capabilities":{},
                "clientInfo":{"name":"mcpfs-win","version":env!("CARGO_PKG_VERSION")}
            },
        }))?;
        require_ok(&response, "initialize")?;
        let mut sessions = response.headers().get_all(SESSION_HEADER).iter();
        if let Some(value) = sessions.next() {
            if sessions.next().is_some()
                || value.is_empty()
                || value.len() > 2048
                || !value
                    .as_bytes()
                    .iter()
                    .all(|byte| (0x21..=0x7e).contains(byte))
            {
                return Err("ambiguous or invalid MCP session; no capture written".into());
            }
            let mut value = value.clone();
            value.set_sensitive(true);
            self.session = Some(value);
        }
        let hello = read_response(response, 1)?;
        self.protocol = VERSIONS
            .into_iter()
            .find(|v| hello["protocolVersion"].as_str() == Some(*v));
        if self.protocol.is_none() {
            return Err("unsupported MCP protocol version".into());
        }
        let notice = self.post(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        if notice.status().as_u16() != 202 {
            return Err(format!(
                "initialized notification returned HTTP {}",
                notice.status().as_u16()
            )
            .into());
        }
        Ok(hello)
    }

    fn page(&self, method: &'static str, id: u64, cursor: Option<&str>) -> Result<Value> {
        let params = cursor.map_or_else(|| json!({}), |cursor| json!({"cursor":cursor}));
        let response =
            self.post(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))?;
        require_ok(&response, method)?;
        read_response(response, id)
    }

    fn close(&self) -> Result<&'static str> {
        if self.session.is_none() {
            return Ok("none_issued");
        }
        let remaining = budget_until(self.close_until)?.min(CLOSE_LIMIT);
        let response = self
            .headers(self.client.delete(ENDPOINT).timeout(remaining))
            .send()
            .map_err(|_| "MCP session cleanup not verified; no capture written")?;
        classify_close(response.status().as_u16())
    }
}

fn classify_close(status: u16) -> Result<&'static str> {
    match status {
        200..=299 => Ok("closed_verified"),
        404 => Ok("already_closed"),
        code => Err(
            format!("MCP session cleanup not verified (HTTP {code}); no capture written").into(),
        ),
    }
}

fn budget_until(deadline: Instant) -> Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err("MCP deadline elapsed".into());
    }
    Ok(remaining)
}

fn require_ok(response: &Response, phase: &str) -> Result<()> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("{phase} returned HTTP {}", response.status().as_u16()).into())
    }
}

fn extract_result(message: Value, id: u64) -> Result<Value> {
    if message["jsonrpc"] != "2.0"
        || message["id"].as_u64() != Some(id)
        || message.get("error").is_some()
        || !message["result"].is_object()
    {
        return Err("MCP response identity, status or result is invalid".into());
    }
    Ok(message["result"].clone())
}

fn read_response(response: Response, id: u64) -> Result<Value> {
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .unwrap_or("")
        .trim();
    match content_type {
        "application/json" => {
            let mut bytes = Vec::new();
            response.take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_INPUT {
                return Err("MCP response exceeds the byte limit".into());
            }
            extract_result(serde_json::from_slice(&bytes)?, id)
        }
        "text/event-stream" => read_sse(response, id),
        _ => Err("unsupported MCP response media type".into()),
    }
}

fn read_sse(input: impl Read, id: u64) -> Result<Value> {
    let mut reader = BufReader::new(input.take(MAX_INPUT + 1));
    let mut consumed = 0;
    let mut line = String::new();
    let mut event = String::new();
    loop {
        line.clear();
        let len = reader.read_line(&mut line)?;
        if len == 0 {
            return Err("MCP event stream ended without the requested response".into());
        }
        consumed += len as u64;
        if consumed > MAX_INPUT {
            return Err("MCP event stream exceeds the byte limit".into());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() && !event.is_empty() {
            let message: Value = serde_json::from_str(&event)?;
            if message.get("id").is_some() {
                return extract_result(message, id);
            }
            if message["jsonrpc"] != "2.0"
                || !message["method"]
                    .as_str()
                    .is_some_and(|method| method.starts_with("notifications/"))
            {
                return Err("unexpected MCP event before the response".into());
            }
            event.clear();
        } else if let Some(data) = line.strip_prefix("data:") {
            event.push_str(data.strip_prefix(' ').unwrap_or(data));
            event.push('\n');
        }
    }
}

fn collect_pages(
    field: &str,
    mut request: impl FnMut(Option<&str>, usize) -> Result<Value>,
) -> Result<(Vec<Value>, usize)> {
    let mut results = Vec::new();
    let mut seen = BTreeSet::new();
    let mut cursor = None;
    let mut bytes = 0;
    for page in 0..PAGE_LIMIT {
        let result = request(cursor.as_deref(), page)?;
        let rows = result[field]
            .as_array()
            .ok_or("MCP catalog page omitted its listing")?;
        for row in rows {
            bytes += serde_json::to_vec(row)?.len() as u64;
            if bytes > MAX_INPUT || results.len() >= ROW_LIMIT {
                return Err("MCP catalog exceeds the aggregate limit".into());
            }
            results.push(row.clone());
        }
        match result.get("nextCursor") {
            None => return Ok((results, page + 1)),
            Some(Value::String(next))
                if !next.is_empty() && next.len() <= 2048 && seen.insert(next.clone()) =>
            {
                cursor = Some(next.clone());
            }
            _ => return Err("invalid or repeated MCP pagination cursor".into()),
        }
    }
    Err("MCP catalog exceeds the page limit".into())
}

fn discover(connection: &mut Connection) -> Result<(Value, CaptureReceipt)> {
    let hello = connection.start()?;
    let mut capture = json!({"version":1,"source":SOURCE});
    let mut receipt = CaptureReceipt {
        source: SOURCE,
        catalog_sha256: String::new(),
        tools: 0,
        resources: 0,
        tool_pages: 0,
        resource_pages: 0,
        session: "not_settled",
    };
    for (offset, class) in [(0, Discovery::Tools), (PAGE_LIMIT, Discovery::Resources)] {
        let (method, field) = class.names();
        if !hello["capabilities"][field].is_object() {
            continue;
        }
        let (rows, pages) = collect_pages(field, |cursor, page| {
            connection.page(method, 2 + (offset + page) as u64, cursor)
        })?;
        match class {
            Discovery::Tools => (receipt.tools, receipt.tool_pages) = (rows.len(), pages),
            Discovery::Resources => {
                (receipt.resources, receipt.resource_pages) = (rows.len(), pages)
            }
        }
        let mut list = serde_json::Map::new();
        list.insert(field.to_owned(), Value::Array(rows));
        capture[field] = Value::Object(list);
    }
    if receipt.tool_pages == 0 && receipt.resource_pages == 0 {
        return Err("server advertised no supported catalog capability".into());
    }
    Ok((capture, receipt))
}

fn check_destination(output: &Path) -> Result<()> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    require_directory(parent)?;
    match fs::symlink_metadata(output) {
        Ok(_) => Err("output path already exists; nothing was requested".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn capture_bytes() -> Result<(Vec<u8>, CaptureReceipt)> {
    let mut connection = Connection::new()?;
    let outcome = discover(&mut connection);
    let settled = connection.close()?;
    let (capture, mut receipt) = outcome?;
    let bytes = encode(&capture)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Err("final MCP capture exceeds the aggregate byte limit".into());
    }
    receipt.session = settled;
    receipt.catalog_sha256 = hash(&bytes);
    Ok((bytes, receipt))
}

pub fn capture_public_docs(output: &Path) -> Result<CaptureReceipt> {
    check_destination(output)?;
    let (bytes, receipt) = capture_bytes()?;
    write_new(output, &bytes)?;
    Ok(receipt)
}

pub fn refresh_public_docs(generation: &Path) -> Result<CaptureReceipt> {
    check_destination(generation)?;
    let (capture, receipt) = capture_bytes()?;
    let policy = encode(&json!({
        "version":1, "source":SOURCE, "catalog_sha256":receipt.catalog_sha256,
        "tools":["fetch_openai_doc","search_openai_docs"], "resources":[],
    }))?;
    fs::create_dir(generation)?;
    write_new(&generation.join("capture.json"), &capture)?;
    write_new(&generation.join("policy.json"), &policy)?;
    build_from_bytes(&policy, &capture, &generation.join("view"))?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_every_page_in_order() {
        let (rows, pages) = collect_pages("tools", |after, page| match page {
            0 => {
                assert_eq!(after, None);
                Ok(json!({"tools":[{"name":"first"}],"nextCursor":"next"}))
            }
            1 => {
                assert_eq!(after, Some("next"));
                Ok(json!({"tools":[{"name":"second"}]}))
            }
            _ => panic!("extra request"),
        })
        .unwrap();
        assert_eq!(pages, 2);
        assert_eq!(rows, [json!({"name":"first"}), json!({"name":"second"})]);
    }

    #[test]
    fn rejects_repeated_cursor_and_limits_pages() {
        assert!(
            collect_pages("tools", |_, _| Ok(json!({"tools":[],"nextCursor":"same"})))
                .unwrap_err()
                .to_string()
                .contains("repeated")
        );
        let mut count = 0;
        assert!(
            collect_pages("resources", |_, page| {
                count += 1;
                Ok(json!({"resources":[],"nextCursor":page.to_string()}))
            })
            .unwrap_err()
            .to_string()
            .contains("page limit")
        );
        assert_eq!(count, PAGE_LIMIT);
    }

    #[test]
    fn reads_only_the_matching_sse_message() {
        let wire = b": prime\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\r\n\r\n\
          data: {\"jsonrpc\":\"2.0\",\"id\":7,\r\ndata: \"result\":{\"tools\":[]}}\r\n\r\n";
        assert_eq!(read_sse(&wire[..], 7).unwrap(), json!({"tools":[]}));
        assert!(read_sse(&wire[..], 8).is_err());
    }

    #[test]
    fn rejects_errors_premature_sse_end_and_oversize() {
        assert!(extract_result(json!({"jsonrpc":"2.0","id":1,"error":{"code":-1}}), 1).is_err());
        assert!(read_sse(&b"data: {}\n"[..], 1).is_err());
        assert!(
            read_sse(std::io::repeat(b'x').take(MAX_INPUT + 1), 1)
                .unwrap_err()
                .to_string()
                .contains("byte limit")
        );
    }

    #[test]
    fn elapsed_deadline_is_terminal() {
        assert!(budget_until(Instant::now() - Duration::from_millis(1)).is_err());
    }

    #[test]
    fn does_not_treat_unsupported_termination_as_cleanup() {
        assert_eq!(classify_close(204).unwrap(), "closed_verified");
        assert_eq!(classify_close(404).unwrap(), "already_closed");
        assert!(classify_close(405).is_err());
        assert!(classify_close(500).is_err());
    }
}
