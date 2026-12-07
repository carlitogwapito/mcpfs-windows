use mcpfs_win::live::capture_public_docs;
use mcpfs_win::{Kind, Result, build_view, load_view, read_entry, search};
use serde_json::json;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;

const USAGE: &str = "mcpfs-win capture openai-docs <new-capture.json>\n\
mcpfs-win build <policy.json> <capture.json> <new-folder>\n\
mcpfs-win search <folder> <literal-query>\n\
mcpfs-win read <folder> <tool|resource> <exact-id>";

fn text(arg: &OsString) -> Result<&str> {
    arg.to_str()
        .ok_or_else(|| "expected a UTF-8 query or identity".into())
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut stdout = io::stdout().lock();
    match args.first().and_then(|arg| arg.to_str()) {
        Some("capture") if args.len() == 3 && args[1] == "openai-docs" => {
            serde_json::to_writer(&mut stdout, &capture_public_docs(Path::new(&args[2]))?)?;
            writeln!(stdout)?;
        }
        Some("build") if args.len() == 4 => {
            let view = build_view(
                Path::new(&args[1]),
                Path::new(&args[2]),
                Path::new(&args[3]),
            )?;
            writeln!(
                stdout,
                "Created a data-only view of {} with {} entries.",
                view.source,
                view.entries.len()
            )?;
        }
        Some("search") if args.len() == 3 => {
            let view = load_view(Path::new(&args[1]))?;
            for entry in search(&view, text(&args[2])?)? {
                serde_json::to_writer(
                    &mut stdout,
                    &json!({
                        "kind": entry.kind, "id": entry.id, "name": entry.name,
                        "description": entry.description, "file": entry.relative_path(),
                    }),
                )?;
                writeln!(stdout)?;
            }
        }
        Some("read") if args.len() == 4 => {
            let kind = match text(&args[2])? {
                "tool" => Kind::Tool,
                "resource" => Kind::Resource,
                _ => return Err("expected tool or resource".into()),
            };
            stdout.write_all(&read_entry(Path::new(&args[1]), kind, text(&args[3])?)?)?;
        }
        Some("-h" | "--help") if args.len() == 1 => writeln!(stdout, "{USAGE}")?,
        _ => return Err(USAGE.into()),
    }
    stdout.flush()?;
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("mcpfs-win: {error}");
        std::process::exit(1);
    }
}
