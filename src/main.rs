use mcpfs_win::live::{capture_public_docs, refresh_public_docs};
use mcpfs_win::{
    Kind, Result, build_demo, build_view, load_view, read_entry, search, snapshot, stdio,
};
use serde_json::json;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::Path;

const USAGE: &str = "mcpfs-win demo <new-folder>\n\
mcpfs-win refresh openai-docs <new-generation-folder>\n\
mcpfs-win capture openai-docs <new-capture.json>\n\
mcpfs-win build <policy.json> <capture.json> <new-folder>\n\
mcpfs-win search <folder> <literal-query>\n\
mcpfs-win read <folder> <tool|resource> <exact-id>\n\
mcpfs-win verify <folder> [index-sha256]\n\
mcpfs-win diff <previous-folder> <new-folder>\n\
mcpfs-win serve <folder> <index-sha256>";

fn text(arg: &OsString) -> Result<&str> {
    arg.to_str()
        .ok_or_else(|| "expected a UTF-8 query or identity".into())
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut stdout = io::stdout().lock();
    match args.first().and_then(|arg| arg.to_str()) {
        Some("demo") if args.len() == 2 => {
            let folder = Path::new(&args[1]);
            build_demo(folder)?;
            serde_json::to_writer(&mut stdout, &snapshot::verify(folder, None)?)?;
            writeln!(stdout)?;
        }
        Some("refresh") if args.len() == 3 && args[1] == "openai-docs" => {
            let folder = Path::new(&args[2]);
            let capture = refresh_public_docs(folder)?;
            let view = snapshot::verify(&folder.join("view"), None)?;
            serde_json::to_writer(&mut stdout, &json!({"capture":capture,"view":view}))?;
            writeln!(stdout)?;
        }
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
        Some("verify") if (2..=3).contains(&args.len()) => {
            let pin = args.get(2).map(text).transpose()?;
            serde_json::to_writer(&mut stdout, &snapshot::verify(Path::new(&args[1]), pin)?)?;
            writeln!(stdout)?;
        }
        Some("diff") if args.len() == 3 => {
            serde_json::to_writer(
                &mut stdout,
                &snapshot::compare(Path::new(&args[1]), Path::new(&args[2]))?,
            )?;
            writeln!(stdout)?;
        }
        Some("serve") if args.len() == 3 => {
            return stdio::serve(
                Path::new(&args[1]),
                text(&args[2])?,
                io::stdin().lock(),
                stdout,
            );
        }
        Some("--version") if args.len() == 1 => {
            writeln!(stdout, "mcpfs-win {}", env!("CARGO_PKG_VERSION"))?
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
