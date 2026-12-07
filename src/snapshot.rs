use crate::{
    Kind, MAX_INPUT, Resource, Result, Tool, View, decode_view, hash, read_limited, read_member,
    require_directory, valid_hash,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::Path;

const SNAPSHOT_LIMIT: usize = 6 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct Verified {
    pub source: String,
    pub index_sha256: String,
    pub capture_sha256: String,
    pub tools: usize,
    pub resources: usize,
}

pub(crate) struct Snapshot {
    pub(crate) view: View,
    pub(crate) index: String,
    pub(crate) index_sha: String,
    pub(crate) items: Vec<String>,
}

fn exact_names(directory: &Path, mut expected: BTreeSet<OsString>) -> Result<()> {
    require_directory(directory)?;
    for entry in fs::read_dir(directory)? {
        if !expected.remove(&entry?.file_name()) {
            return Err("catalog folder contains an undeclared member".into());
        }
    }
    if !expected.is_empty() {
        return Err("catalog folder is missing a declared member".into());
    }
    Ok(())
}

impl Snapshot {
    pub(crate) fn open(root: &Path, expected_index_sha: Option<&str>) -> Result<Self> {
        exact_names(
            root,
            ["catalog.json", "tools", "resources"]
                .map(OsString::from)
                .into_iter()
                .collect(),
        )?;
        let index = read_limited(&root.join("catalog.json"), MAX_INPUT)?;
        let index_sha = hash(&index);
        if expected_index_sha.is_some_and(|pin| !valid_hash(pin) || pin != index_sha) {
            return Err("catalog index does not match the operator's SHA-256 pin".into());
        }
        let view = decode_view(&index)?;
        for kind in [Kind::Tool, Kind::Resource] {
            exact_names(
                &root.join(kind.directory()),
                view.entries
                    .iter()
                    .filter(|entry| entry.kind == kind)
                    .map(|entry| {
                        entry
                            .relative_path()
                            .file_name()
                            .expect("path derived from digest")
                            .to_owned()
                    })
                    .collect(),
            )?;
        }
        let mut remaining = SNAPSHOT_LIMIT - index.len();
        let mut items = Vec::with_capacity(view.entries.len());
        for entry in &view.entries {
            let bytes = read_member(root, entry)?;
            remaining = remaining
                .checked_sub(bytes.len())
                .ok_or("verified snapshot exceeds the memory budget")?;
            let identity_matches = match entry.kind {
                Kind::Tool => {
                    let tool: Tool = serde_json::from_slice(&bytes)?;
                    tool.name == entry.id
                        && tool.input_schema.is_object()
                        && tool
                            .output_schema
                            .as_ref()
                            .is_none_or(|schema| schema.is_object())
                }
                Kind::Resource => serde_json::from_slice::<Resource>(&bytes)?.uri == entry.id,
            };
            if !identity_matches {
                return Err(
                    "projected member does not match its indexed identity or schema".into(),
                );
            }
            items.push(String::from_utf8(bytes)?);
        }
        Ok(Self {
            view,
            index: String::from_utf8(index)?,
            index_sha,
            items,
        })
    }
}

pub fn verify(root: &Path, expected_index_sha: Option<&str>) -> Result<Verified> {
    let snapshot = Snapshot::open(root, expected_index_sha)?;
    let tools = snapshot
        .view
        .entries
        .iter()
        .filter(|entry| entry.kind == Kind::Tool)
        .count();
    Ok(Verified {
        source: snapshot.view.source,
        index_sha256: snapshot.index_sha,
        capture_sha256: snapshot.view.catalog_sha256,
        tools,
        resources: snapshot.view.entries.len() - tools,
    })
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeType {
    Added,
    Removed,
    Changed,
}

#[derive(Serialize)]
pub struct Change {
    kind: Kind,
    id: String,
    change: ChangeType,
}

#[derive(Serialize)]
pub struct Diff {
    source: String,
    old_index_sha256: String,
    new_index_sha256: String,
    changes: Vec<Change>,
}

pub fn compare(old_root: &Path, new_root: &Path) -> Result<Diff> {
    let old = Snapshot::open(old_root, None)?;
    let new = Snapshot::open(new_root, None)?;
    if old.view.source != new.view.source {
        return Err("cannot compare views from different source labels".into());
    }
    let mut pairs = BTreeMap::new();
    for entry in &old.view.entries {
        pairs
            .entry((entry.kind, &entry.id))
            .or_insert((None, None))
            .0 = Some(&entry.sha256);
    }
    for entry in &new.view.entries {
        pairs
            .entry((entry.kind, &entry.id))
            .or_insert((None, None))
            .1 = Some(&entry.sha256);
    }
    let changes = pairs
        .into_iter()
        .filter_map(|((kind, id), (before, after))| {
            let change = match (before, after) {
                (None, Some(_)) => ChangeType::Added,
                (Some(_), None) => ChangeType::Removed,
                (left, right) if left != right => ChangeType::Changed,
                _ => return None,
            };
            Some(Change {
                kind,
                id: id.clone(),
                change,
            })
        })
        .collect();
    Ok(Diff {
        source: old.view.source,
        old_index_sha256: old.index_sha,
        new_index_sha256: new.index_sha,
        changes,
    })
}
