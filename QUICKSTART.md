# Windows Quick Start

Download the Windows x64 ZIP and its SHA-256 checksum from
[Latest Release](https://github.com/carlitogwapito/mcpfs-windows/releases/latest).
Before extracting, compare the published checksum with the output below.
Use the filename of the ZIP you downloaded:

```powershell
Get-FileHash -Algorithm SHA256 .\mcpfs-win-0.3.1-windows-x64.zip
```

Open the extracted folder in PowerShell. The example is built into the
executable, so it does not need Rust, an account, or an internet connection.

```powershell
$out = 'demo-' + [guid]::NewGuid().ToString('N')
.\mcpfs-win.exe demo $out
.\mcpfs-win.exe verify $out
.\mcpfs-win.exe search $out keyword
.\mcpfs-win.exe read $out tool search_public_docs
```

If Windows reports that `VCRUNTIME140.dll` is missing, install the
[Microsoft Visual C++ Redistributable (x64)](https://aka.ms/vc14/vc_redist.x64.exe),
then try the command again.

To create a fresh view of the public OpenAI Docs catalog, run:

```powershell
$gen = 'openai-docs-' + [guid]::NewGuid().ToString('N')
.\mcpfs-win.exe refresh openai-docs $gen
.\mcpfs-win.exe verify "$gen\view"
```

That command connects only to the public documentation server. It copies
metadata, not resource contents, and does not call the listed tools. To check
changes later, compare two complete views with
`mcpfs-win diff <previous-view> <new-view>`. Prior views stay usable offline.

## Point A Client At A View

If an MCP client supports resources from a stdio server, use the absolute
path to `mcpfs-win.exe` as its command. Supply these three arguments:
`serve`, the absolute view directory, and the `index_sha256` from `verify`.
Only accept that hash from a view you reviewed or received from an approved
publisher. A hash alone is not an identity or approval.

Clients without MCP resource support can read the same `catalog.json` and
the indexed files in `tools/` and `resources/` directly. Neither route
registers an upstream tool or makes it executable.
