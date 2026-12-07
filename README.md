# MCPFS for Windows

![MCPFS for Windows: inspect MCP catalogs as ordinary files.](docs/assets/cover.svg)

[Latest Release](https://github.com/carlitogwapito/mcpfs-windows/releases/latest) | [Download Windows x64](https://github.com/carlitogwapito/mcpfs-windows/releases/download/v0.3.1/mcpfs-win-0.3.1-windows-x64.zip) | [SHA-256](https://github.com/carlitogwapito/mcpfs-windows/releases/download/v0.3.1/mcpfs-win-0.3.1-windows-x64.zip.sha256) | [Quick start](QUICKSTART.md) | [Architecture](docs/ARCHITECTURE.md) | [Contribute](CONTRIBUTING.md)

Turn a Model Context Protocol (MCP) catalog into a folder of JSON files.
Search tool descriptions, inspect resource links, or compare two snapshots.
You can also share a verified snapshot with an MCP client without giving it
permission to run the listed tools.

This is an independent Rust implementation of the catalog features in
[OpenAI MCPFS](https://github.com/openai/mcpfs), not an official OpenAI port.
It does not mount a drive or require a driver. The
[upstream pin](UPSTREAM.json) records the source used as a reference.

![A catalog goes from a public capture or offline import to a verified snapshot, then to local files or MCP stdio.](docs/assets/data-flow.svg)

## Start With The Windows ZIP

Download and verify the archive, then extract it. In PowerShell, open the
extracted folder and run:

```powershell
.\mcpfs-win.exe demo demo-view
.\mcpfs-win.exe search demo-view keyword
```

Use a new folder name if `demo-view` already exists. The demo uses built-in
fixtures; no Rust toolchain, credentials, or connection is needed. The
[quick start](QUICKSTART.md) also covers live capture and client setup.

| Command | Operation |
| --- | --- |
| demo | Build the embedded, offline example into a new folder. |
| refresh | Capture the public OpenAI Docs catalog and create a new snapshot with the selected tools. |
| verify | Check every declared file, reject extra files, and report the index SHA-256. |
| diff | Show added, removed, and changed metadata between verified views of the same source. |
| serve | Give one verified, hash-pinned view to an MCP client as read-only resources. |

## Build From Source

For contributors, install Rust 1.90 or newer and the
[Windows MSVC prerequisites](https://rust-lang.github.io/rustup/installation/windows-msvc.html).
From the repository root:

```powershell
cargo build --locked --jobs 1
$out = 'scratch-demo-' + [guid]::NewGuid().ToString('N')
.\target\debug\mcpfs-win.exe demo $out
.\target\debug\mcpfs-win.exe search $out 'keyword'
.\target\debug\mcpfs-win.exe read $out tool search_public_docs
```

Use a new output folder for every build. The bundled synthetic capture includes
an unapproved tool that never appears in the view. Search returns at most ten
compact JSON lines. Read checks the hash of one exact projected item before
printing it. Resources are references, not prefetched bodies. All results are
untrusted data, not instructions or permission to call a tool.

## Capture A Live Public Catalog

The opt-in `capture` command only contacts the public OpenAI Docs MCP endpoint.
It negotiates MCP and lists tool and resource metadata, with an overall work
deadline, pagination and size limits, no redirects, and no credentials.
If the server assigns a session, the adapter settles it before publishing the
capture. It does not call tools or fetch resource contents.

Use `mcpfs-win refresh openai-docs <new-generation-folder>` to produce a receipt,
the captured list, the two-tool public policy and a verified view in one step.
The existing generation is never overwritten. Use the separate capture/build
commands below if you want to select a different subset.

```powershell
$out = 'scratch-live-' + [guid]::NewGuid().ToString('N')
New-Item -ItemType Directory -Path $out | Out-Null
$exe = '.\target\debug\mcpfs-win.exe'
$result = & $exe capture openai-docs "$out\capture.json"
if ($LASTEXITCODE -ne 0) { throw 'No verified public capture' }
$receipt = $result | ConvertFrom-Json
$policy = [ordered]@{
    version = 1
    source = $receipt.source
    catalog_sha256 = $receipt.catalog_sha256
    tools = @('search_openai_docs', 'fetch_openai_doc')
    resources = @()
}
[IO.File]::WriteAllText([IO.Path]::GetFullPath("$out\policy.json"), ($policy | ConvertTo-Json))
& $exe build "$out\policy.json" "$out\capture.json" "$out\view"
if ($LASTEXITCODE -ne 0) { throw 'No verified public view' }
& $exe search "$out\view" 'search_openai_docs'
& $exe read "$out\view" tool search_openai_docs
```

The two names in this example are an explicit allowlist, not selections made
by the adapter. Capture does not modify an existing view or allowlist. Use a
fresh output directory for a new generation.

## Input And Boundary

The version-1 capture holds a source label and a complete MCP
`tools/list` or `resources/list` result under its `tools` or `resources`
field, respectively. Omit a listing class not collected. A remaining
`nextCursor` is rejected. The version-1 policy names that same source,
the capture's exact SHA-256, and explicit tool names and resource URIs. It is
an operator-reviewed file, not something generated or changed by MCPFS itself.
Provenance binds local bytes, not the remote identity or authority of the caller.

The demo, build, search, read, verify, diff, and serve commands operate offline.
There is no credential intake, upstream tool execution, mount, or automatic
IDE registration. Paths
are derived from identities as hex digests rather than copied from server
names or URIs. Use only an owned local scratch parent, without concurrent
external writers. The folder contains ordinary files, not kernel-enforced
read-only media. Publication writes the catalog index last; a partial folder
with no valid index must not be consumed. Rollback is to stop using the
generated folder; no active settings or provider sessions need restoration.

## Consume A Verified View In An MCP Client

The `serve` command starts a foreground [MCP stdio server](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
for one snapshot. It exposes [MCP resources](https://modelcontextprotocol.io/specification/2025-11-25/server/resources),
not callable imports. The client can list the index and approved metadata
files, then read individual resources by URI. Startup verifies the full
directory and requires the expected index hash. The session uses only those
verified bytes; a later file change does not alter it. Close the client's input
stream to end the server process. There is no listening port.

Clients that do not surface MCP resources can read the same JSON files
directly. Only register the server through an approved project or client
configuration; this project does not change settings in Codex or Antigravity.
The [Quick Start](QUICKSTART.md) gives the executable arguments.

## Windows Route

- Let different editors read the same catalog without a background service,
  WSL, driver, or mount. Run tools through your existing MCP client instead.
- Consider a true virtual folder only if a real caller needs lazy file-open
  hydration. [Microsoft ProjFS](https://learn.microsoft.com/en-us/windows/win32/projfs/projected-file-system)
  is a candidate for a fast local backing store. [WinFsp](https://winfsp.dev/doc/WinFsp-Tutorial/)
  is a candidate for a distinct Windows mount. Neither is configured here.
  Keep filesystem projection separate from transport and tool execution.

## Verification And Contributions

Run `cargo test --locked --jobs 1`. The tests do not contact a live MCP server.
Run the explicit public capture above for a live smoke test. See
[CONTRIBUTING.md](CONTRIBUTING.md) for scoped changes and useful first issues,
or [troubleshooting](docs/TROUBLESHOOTING.md) if a command cannot proceed.

Licensed under [Apache-2.0](LICENSE).
