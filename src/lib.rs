use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub mod live;
pub mod snapshot;
pub mod stdio;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

const VERSION: u32 = 1;
const MAX_INPUT: u64 = 2 * 1024 * 1024;
const MAX_ITEM: u64 = 96 * 1024;
const MAX_SELECTED: usize = 128;
const MAX_HITS: usize = 10;
pub const UPSTREAM_COMMIT: &str = "48b359f59fb58b7d679594d42dadaa205fd2e62c";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    version: u32,
    source: String,
    catalog_sha256: String,
    tools: Vec<String>,
    resources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Capture {
    version: u32,
    source: String,
    tools: Option<ToolList>,
    resources: Option<ResourceList>,
}

#[derive(Deserialize)]
struct ToolList {
    tools: Vec<Tool>,
    #[serde(rename = "nextCursor")]
    next: Option<String>,
}

#[derive(Deserialize)]
struct ResourceList {
    resources: Vec<Resource>,
    #[serde(rename = "nextCursor")]
    next: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    input_schema: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_schema: Option<Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resource {
    uri: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mime_type: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Tool,
    Resource,
}

impl Kind {
    fn directory(self) -> &'static str {
        match self {
            Self::Tool => "tools",
            Self::Resource => "resources",
        }
    }

    fn valid_id(self, id: &str) -> bool {
        match self {
            Self::Tool => valid_key(id),
            Self::Resource => {
                !id.is_empty()
                    && id.len() <= 2048
                    && id.contains(':')
                    && !id.chars().any(|c| c.is_control() || c.is_whitespace())
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub description: String,
    pub sha256: String,
}

impl Entry {
    pub fn relative_path(&self) -> PathBuf {
        Path::new(self.kind.directory()).join(format!("{}.json", hash(self.id.as_bytes())))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub version: u32,
    pub source: String,
    pub upstream_commit: String,
    pub catalog_sha256: String,
    pub policy_sha256: String,
    pub entries: Vec<Entry>,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

fn plain(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

fn reparse(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn require_directory(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || reparse(&metadata) {
        return Err("expected an ordinary directory, not a link or reparse point".into());
    }
    Ok(())
}

fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || reparse(&metadata) || metadata.len() > limit {
        return Err("input must be an ordinary file within the byte limit".into());
    }
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("file grew past the byte limit".into());
    }
    Ok(bytes)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn insert<'a, T>(
    items: &mut BTreeMap<&'a str, &'a T>,
    id: &'a str,
    kind: Kind,
    item: &'a T,
) -> Result<()> {
    if !kind.valid_id(id) || items.insert(id, item).is_some() {
        return Err("invalid or duplicate catalog identity".into());
    }
    Ok(())
}

fn project<T: Serialize>(
    pending: &mut Vec<(Entry, Vec<u8>)>,
    kind: Kind,
    id: &str,
    name: &str,
    description: Option<&str>,
    value: &T,
) -> Result<()> {
    let bytes = encode(value)?;
    if bytes.len() as u64 > MAX_ITEM {
        return Err("selected entry exceeds the item byte limit".into());
    }
    let entry = Entry {
        kind,
        id: id.to_owned(),
        name: plain(name, 160),
        description: plain(description.unwrap_or(""), 240),
        sha256: hash(&bytes),
    };
    pending.push((entry, bytes));
    Ok(())
}

pub fn build_view(policy_path: &Path, catalog_path: &Path, output: &Path) -> Result<View> {
    let policy_bytes = read_limited(policy_path, MAX_INPUT)?;
    let capture_bytes = read_limited(catalog_path, MAX_INPUT)?;
    build_from_bytes(&policy_bytes, &capture_bytes, output)
}

pub fn build_demo(output: &Path) -> Result<View> {
    build_from_bytes(
        include_bytes!("../fixtures/policy.json"),
        include_bytes!("../fixtures/catalog.json"),
        output,
    )
}

fn build_from_bytes(policy_bytes: &[u8], capture_bytes: &[u8], output: &Path) -> Result<View> {
    let policy: Policy = serde_json::from_slice(policy_bytes)?;
    let catalog_hash = hash(capture_bytes);
    if policy.version != VERSION
        || !valid_key(&policy.source)
        || catalog_hash != policy.catalog_sha256
    {
        return Err("policy version, source label or exact catalog pin does not match".into());
    }
    let capture: Capture = serde_json::from_slice(capture_bytes)?;
    if capture.version != VERSION || capture.source != policy.source {
        return Err("capture version or source label does not match the policy".into());
    }
    let requested: BTreeSet<_> = policy
        .tools
        .iter()
        .map(|s| (Kind::Tool, s.as_str()))
        .chain(
            policy
                .resources
                .iter()
                .map(|s| (Kind::Resource, s.as_str())),
        )
        .collect();
    if requested.is_empty()
        || requested.len() > MAX_SELECTED
        || requested.len() != policy.tools.len() + policy.resources.len()
    {
        return Err("allowlist must contain 1 to 128 distinct entries".into());
    }

    let mut tools = BTreeMap::new();
    if let Some(list) = &capture.tools {
        if list.next.is_some() {
            return Err("tool capture has an unresolved pagination cursor".into());
        }
        for tool in &list.tools {
            insert(&mut tools, &tool.name, Kind::Tool, tool)?;
        }
    }
    let mut resources = BTreeMap::new();
    if let Some(list) = &capture.resources {
        if list.next.is_some() {
            return Err("resource capture has an unresolved pagination cursor".into());
        }
        for resource in &list.resources {
            insert(&mut resources, &resource.uri, Kind::Resource, resource)?;
        }
    }

    let mut pending = Vec::with_capacity(requested.len());
    for (kind, id) in requested {
        match kind {
            Kind::Tool => {
                let item = tools
                    .get(id)
                    .ok_or("approved tool missing from the exact capture")?;
                if !item.input_schema.is_object()
                    || item
                        .output_schema
                        .as_ref()
                        .is_some_and(|schema| !schema.is_object())
                {
                    return Err("approved tool has a non-object schema".into());
                }
                project(
                    &mut pending,
                    kind,
                    id,
                    &item.name,
                    item.description.as_deref(),
                    *item,
                )?;
            }
            Kind::Resource => {
                let item = resources
                    .get(id)
                    .ok_or("approved resource missing from the exact capture")?;
                project(
                    &mut pending,
                    kind,
                    id,
                    &item.name,
                    item.description.as_deref(),
                    *item,
                )?;
            }
        }
    }

    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    require_directory(parent)?;
    fs::create_dir(output)?;
    fs::create_dir(output.join("tools"))?;
    fs::create_dir(output.join("resources"))?;
    let mut view = View {
        version: VERSION,
        source: policy.source,
        upstream_commit: UPSTREAM_COMMIT.to_owned(),
        catalog_sha256: catalog_hash,
        policy_sha256: hash(policy_bytes),
        entries: Vec::with_capacity(pending.len()),
    };
    for (entry, bytes) in pending {
        write_new(&output.join(entry.relative_path()), &bytes)?;
        view.entries.push(entry);
    }
    // Publish the index last; a partial generation cannot be used as a view.
    write_new(&output.join("catalog.json"), &encode(&view)?)?;
    Ok(view)
}

pub fn load_view(root: &Path) -> Result<View> {
    require_directory(root)?;
    decode_view(&read_limited(&root.join("catalog.json"), MAX_INPUT)?)
}

fn decode_view(bytes: &[u8]) -> Result<View> {
    let view: View = serde_json::from_slice(bytes)?;
    let identities: BTreeSet<_> = view
        .entries
        .iter()
        .map(|entry| (entry.kind, &entry.id))
        .collect();
    if view.version != VERSION
        || !valid_key(&view.source)
        || view.upstream_commit != UPSTREAM_COMMIT
        || !valid_hash(&view.catalog_sha256)
        || !valid_hash(&view.policy_sha256)
        || view.entries.is_empty()
        || view.entries.len() > MAX_SELECTED
        || identities.len() != view.entries.len()
        || view
            .entries
            .iter()
            .any(|entry| !entry.kind.valid_id(&entry.id) || !valid_hash(&entry.sha256))
    {
        return Err("invalid completed catalog index".into());
    }
    Ok(view)
}

pub fn search<'a>(view: &'a View, query: &str) -> Result<Vec<&'a Entry>> {
    let query = query.trim();
    if query.is_empty() || query.len() > 240 || query.chars().any(char::is_control) {
        return Err("search requires a short nonempty literal query".into());
    }
    let query = query.to_lowercase();
    Ok(view
        .entries
        .iter()
        .filter(|entry| {
            [&entry.id, &entry.name, &entry.description]
                .iter()
                .any(|text| text.to_lowercase().contains(&query))
        })
        .take(MAX_HITS)
        .collect())
}

pub fn read_entry(root: &Path, kind: Kind, id: &str) -> Result<Vec<u8>> {
    let view = load_view(root)?;
    let entry = view
        .entries
        .iter()
        .find(|entry| entry.kind == kind && entry.id == id)
        .ok_or("that identity is not in this view")?;
    require_directory(&root.join(kind.directory()))?;
    read_member(root, entry)
}

fn read_member(root: &Path, entry: &Entry) -> Result<Vec<u8>> {
    let bytes = read_limited(&root.join(entry.relative_path()), MAX_ITEM)?;
    if hash(&bytes) != entry.sha256 {
        return Err("projected entry hash mismatch; rebuild from the approved capture".into());
    }
    Ok(bytes)
}
