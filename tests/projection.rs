use mcpfs_win::{Kind, build_demo, build_view, load_view, read_entry, search, snapshot, stdio};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const CAPTURE: &str = include_str!("../fixtures/catalog.json");

struct Lab {
    parent: PathBuf,
    root: PathBuf,
}

impl Lab {
    fn new() -> Self {
        let parent = fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = parent.join(format!("mcpfs-win-{}-{serial}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self { parent, root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn prepare(&self, capture: &str) {
        fs::write(self.path("input.json"), capture).unwrap();
        let policy = json!({
            "version": 1,
            "source": "demo-docs",
            "catalog_sha256": format!("{:x}", Sha256::digest(capture.as_bytes())),
            "tools": ["search_public_docs"],
            "resources": ["docs://demo/mcp/overview"],
        });
        fs::write(
            self.path("policy.json"),
            serde_json::to_vec(&policy).unwrap(),
        )
        .unwrap();
    }

    fn build(&self) -> mcpfs_win::Result<mcpfs_win::View> {
        build_view(
            &self.path("policy.json"),
            &self.path("input.json"),
            &self.path("view"),
        )
    }

    fn denied(&self, cause: &str) {
        assert!(self.build().unwrap_err().to_string().contains(cause));
        assert!(!self.path("view").exists());
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let actual = fs::canonicalize(&self.root).unwrap();
        assert_eq!(actual, self.root);
        assert_eq!(actual.parent(), Some(self.parent.as_path()));
        fs::remove_dir_all(actual).unwrap();
    }
}

fn as_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn projects_only_approved_metadata_and_preserves_input_schema() {
    let lab = Lab::new();
    lab.prepare(CAPTURE);
    let view = lab.build().unwrap();
    assert_eq!(view.entries.len(), 2);
    assert_eq!(
        load_view(&lab.path("view")).unwrap().catalog_sha256,
        view.catalog_sha256
    );
    let tool: Value = serde_json::from_slice(
        &read_entry(&lab.path("view"), Kind::Tool, "search_public_docs").unwrap(),
    )
    .unwrap();
    assert_eq!(
        tool["inputSchema"],
        as_json(CAPTURE)["tools"]["tools"][0]["inputSchema"]
    );
    assert!(tool.get("outputSchema").is_none());
    let resource = &view.entries[1];
    assert_eq!(resource.kind, Kind::Resource);
    assert_eq!(resource.relative_path().extension(), Some("json".as_ref()));
    assert_eq!(resource.relative_path().components().count(), 2);
    assert!(read_entry(&lab.path("view"), Kind::Tool, "unapproved_write_example").is_err());
}

#[test]
fn searches_literal_case_insensitive_terms_without_exposing_schemas() {
    let lab = Lab::new();
    lab.prepare(CAPTURE);
    let view = lab.build().unwrap();
    assert_eq!(
        search(&view, "KEYword").unwrap()[0].id,
        "search_public_docs"
    );
    assert!(search(&view, "query").unwrap().is_empty());
    assert!(search(&view, " ").is_err());
}

#[test]
fn refuses_changed_bytes_before_creating_output() {
    let lab = Lab::new();
    lab.prepare(CAPTURE);
    fs::write(lab.path("input.json"), format!("{CAPTURE}\n")).unwrap();
    lab.denied("exact catalog pin");
}

#[test]
fn refuses_unresolved_pagination() {
    let lab = Lab::new();
    let mut capture = as_json(CAPTURE);
    capture["tools"]["nextCursor"] = json!("not-complete");
    lab.prepare(&capture.to_string());
    lab.denied("pagination cursor");
}

#[test]
fn refuses_source_label_mismatch_even_with_matching_bytes() {
    let lab = Lab::new();
    let mut capture = as_json(CAPTURE);
    capture["source"] = json!("another-source");
    lab.prepare(&capture.to_string());
    lab.denied("source label");
}

#[test]
fn refuses_duplicate_or_path_like_tool_ids() {
    let lab = Lab::new();
    let mut capture = as_json(CAPTURE);
    capture["tools"]["tools"][1]["name"] = json!("search_public_docs");
    lab.prepare(&capture.to_string());
    lab.denied("duplicate catalog identity");
    capture["tools"]["tools"][1]["name"] = json!("../not-a-tool");
    lab.prepare(&capture.to_string());
    lab.denied("invalid or duplicate catalog identity");
}

#[test]
fn refuses_invalid_approved_schema_and_missing_approved_item() {
    let lab = Lab::new();
    let mut capture = as_json(CAPTURE);
    capture["tools"]["tools"][0]["inputSchema"] = json!([]);
    lab.prepare(&capture.to_string());
    lab.denied("non-object schema");
    capture["tools"]["tools"][0]["name"] = json!("renamed");
    lab.prepare(&capture.to_string());
    lab.denied("approved tool missing");
}

#[test]
fn never_overwrites_existing_output_or_accepts_partial_view() {
    let lab = Lab::new();
    lab.prepare(CAPTURE);
    fs::create_dir(lab.path("view")).unwrap();
    fs::write(lab.path("view/keep.txt"), "unchanged").unwrap();
    assert!(lab.build().is_err());
    assert_eq!(
        fs::read_to_string(lab.path("view/keep.txt")).unwrap(),
        "unchanged"
    );
    assert!(load_view(&lab.path("view")).is_err());
}

#[test]
fn refuses_tampered_entry_bytes() {
    let lab = Lab::new();
    lab.prepare(CAPTURE);
    let view = lab.build().unwrap();
    fs::write(lab.path("view").join(view.entries[0].relative_path()), "{}").unwrap();
    assert!(
        read_entry(&lab.path("view"), Kind::Tool, "search_public_docs")
            .unwrap_err()
            .to_string()
            .contains("hash mismatch")
    );
}

#[test]
fn native_cli_search_and_read_have_no_execution_subcommand() {
    let lab = Lab::new();
    lab.prepare(CAPTURE);
    lab.build().unwrap();
    let cli = Path::new(env!("CARGO_BIN_EXE_mcpfs-win"));
    let root = lab.path("view");
    let found = Command::new(cli)
        .arg("search")
        .arg(&root)
        .arg("keyword")
        .output()
        .unwrap();
    assert!(found.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&found.stdout).unwrap()["id"],
        "search_public_docs"
    );
    let read = Command::new(cli)
        .arg("read")
        .arg(&root)
        .args(["tool", "search_public_docs"])
        .output()
        .unwrap();
    assert!(read.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&read.stdout).unwrap()["inputSchema"]["type"],
        "object"
    );
    let blocked = Command::new(cli)
        .arg("call")
        .arg(&root)
        .arg("search_public_docs")
        .output()
        .unwrap();
    assert!(!blocked.status.success());
    assert!(blocked.stdout.is_empty());
}

#[test]
fn verifies_closed_view_and_operator_pin() {
    let lab = Lab::new();
    let root = lab.path("view");
    let demo = build_demo(&root).unwrap();
    let verify = snapshot::verify(&root, None).unwrap();
    assert_eq!(verify.tools, 1);
    assert_eq!(verify.resources, 1);
    assert_eq!(verify.capture_sha256, demo.catalog_sha256);
    assert!(snapshot::verify(&root, Some(&verify.index_sha256)).is_ok());
    assert!(snapshot::verify(&root, Some(&"0".repeat(64))).is_err());
    fs::write(root.join("tools/unapproved.json"), "{}").unwrap();
    assert!(
        snapshot::verify(&root, Some(&verify.index_sha256))
            .unwrap_err()
            .to_string()
            .contains("undeclared")
    );
}

#[test]
fn diff_reports_changed_added_and_removed_entries() {
    let lab = Lab::new();
    let previous = lab.path("previous");
    build_demo(&previous).unwrap();
    let old_digest = snapshot::verify(&previous, None).unwrap().index_sha256;
    let mut capture = as_json(CAPTURE);
    capture["tools"]["tools"][0]["inputSchema"]["properties"]["limit"] = json!({"type":"integer"});
    capture["tools"]["tools"][1]["name"] = json!("list_public_topics");
    let bytes = capture.to_string();
    let policy = json!({
        "version":1, "source":"demo-docs",
        "catalog_sha256":format!("{:x}", Sha256::digest(bytes.as_bytes())),
        "tools":["search_public_docs","list_public_topics"], "resources":[],
    });
    fs::write(lab.path("input.json"), bytes).unwrap();
    fs::write(lab.path("policy.json"), policy.to_string()).unwrap();
    lab.build().unwrap();
    let changes =
        serde_json::to_value(snapshot::compare(&previous, &lab.path("view")).unwrap()).unwrap();
    assert_eq!(changes["old_index_sha256"], old_digest);
    assert_eq!(
        changes["changes"],
        json!([
            {"kind":"tool","id":"list_public_topics","change":"added"},
            {"kind":"tool","id":"search_public_docs","change":"changed"},
            {"kind":"resource","id":"docs://demo/mcp/overview","change":"removed"},
        ])
    );
    assert_eq!(
        snapshot::verify(&previous, None).unwrap().index_sha256,
        old_digest
    );
}

fn request(pipe: &mut impl Write, id: u64, method: &str, params: Value) {
    writeln!(
        pipe,
        "{}",
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
    )
    .unwrap();
    pipe.flush().unwrap();
}

fn response(pipe: &mut impl BufRead) -> Value {
    let mut line = String::new();
    assert!(pipe.read_line(&mut line).unwrap() > 0);
    as_json(&line)
}

#[test]
fn native_stdio_client_reads_frozen_approved_metadata_and_closes_on_eof() {
    let lab = Lab::new();
    let root = lab.path("view");
    let view = build_demo(&root).unwrap();
    let pin = snapshot::verify(&root, None).unwrap().index_sha256;
    let cli = Path::new(env!("CARGO_BIN_EXE_mcpfs-win"));
    let mut child = Command::new(cli)
        .arg("serve")
        .arg(&root)
        .arg(pin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    request(
        &mut input,
        1,
        "initialize",
        json!({"protocolVersion":"2025-11-25"}),
    );
    let hello = response(&mut output);
    assert_eq!(hello["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(hello["result"]["capabilities"], json!({"resources":{}}));
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    request(&mut input, 2, "resources/list", json!({}));
    let list = response(&mut output);
    let resources = list["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 3);
    let uri = resources
        .iter()
        .find(|item| item["name"] == "search_public_docs")
        .unwrap()["uri"]
        .as_str()
        .unwrap();
    fs::write(root.join(view.entries[0].relative_path()), "{}").unwrap();
    request(&mut input, 3, "resources/read", json!({"uri":uri}));
    let read = response(&mut output);
    let schema = as_json(read["result"]["contents"][0]["text"].as_str().unwrap());
    assert_eq!(
        schema["inputSchema"],
        as_json(CAPTURE)["tools"]["tools"][0]["inputSchema"]
    );
    request(
        &mut input,
        4,
        "resources/read",
        json!({"uri":"file:///not-in-the-catalog.json"}),
    );
    assert_eq!(response(&mut output)["error"]["code"], -32002);
    request(
        &mut input,
        5,
        "tools/call",
        json!({"name":"search_public_docs","arguments":{}}),
    );
    assert_eq!(response(&mut output)["error"]["code"], -32601);
    drop(input);
    let mut trailer = String::new();
    assert_eq!(output.read_line(&mut trailer).unwrap(), 0);
    assert!(child.wait().unwrap().success());
}

#[test]
fn refuses_oversized_frames_and_wrong_startup_pin() {
    let lab = Lab::new();
    let root = lab.path("view");
    build_demo(&root).unwrap();
    let pin = snapshot::verify(&root, None).unwrap().index_sha256;
    let mut out = Vec::new();
    assert!(stdio::serve(&root, &"0".repeat(64), Cursor::new(b""), &mut out).is_err());
    assert!(out.is_empty());
    assert!(
        stdio::serve(&root, &pin, Cursor::new(vec![b' '; 65_537]), &mut out)
            .unwrap_err()
            .to_string()
            .contains("byte limit")
    );
    assert!(out.is_empty());
}

#[test]
fn bundled_demo_needs_no_input_files_and_never_overwrites() {
    let lab = Lab::new();
    let cli = Path::new(env!("CARGO_BIN_EXE_mcpfs-win"));
    let result = Command::new(cli)
        .current_dir(&lab.root)
        .args(["demo", "catalog"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let stdout: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(stdout["source"], "demo-docs");
    assert_eq!(stdout["tools"], 1);
    let attempt = Command::new(cli)
        .current_dir(&lab.root)
        .args(["demo", "catalog"])
        .output()
        .unwrap();
    assert!(!attempt.status.success());
    assert!(
        snapshot::verify(
            &lab.path("catalog"),
            Some(stdout["index_sha256"].as_str().unwrap())
        )
        .is_ok()
    );
}
