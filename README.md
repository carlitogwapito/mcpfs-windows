# MCPFS For Windows

An opt-in, driverless Rust port of the catalog, search, and on-demand metadata
parts of [OpenAI MCPFS](https://github.com/openai/mcpfs). This is an independent
implementation, not an official OpenAI port. The [upstream pin](UPSTREAM.json)
identifies the reference source archive. The crate does not link the upstream
runtime or port its Linux device ABI.

    approved capture + exact hash + local allowlist
                         |
                 mcpfs-win build
                         |
            catalog.json + tools/ + resources/
                         |
                search, then read one entry

## Use The Windows Slice

From this project directory with an installed Windows Rust toolchain:

```powershell
cargo build --locked --jobs 1
$out = 'scratch-demo-' + [guid]::NewGuid().ToString('N')
.\target\debug\mcpfs-win.exe build .\fixtures\policy.json .\fixtures\catalog.json $out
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

The build, search, and read commands operate offline. There is no credential
intake, tool execution, mount, or automatic IDE registration. Paths
are derived from identities as hex digests rather than copied from server
names or URIs. Use only an owned local scratch parent, without concurrent
external writers. The folder contains ordinary files, not kernel-enforced
read-only media. Publication writes the catalog index last; a partial folder
with no valid index must not be consumed. Rollback is to stop using the
generated folder; no active settings or provider sessions need restoration.

## Windows Route

- Let either IDE read the same approved metadata without a service,
  WSL, driver, or mount. Leave tool actions with the existing native client.
- Consider a true virtual folder only if a real caller needs lazy file-open
  hydration. [Microsoft ProjFS](https://learn.microsoft.com/en-us/windows/win32/projfs/projected-file-system)
  is a candidate for a fast local backing store. [WinFsp](https://winfsp.dev/doc/WinFsp-Tutorial/)
  is a candidate for a distinct Windows mount. Neither is configured here.
  Keep filesystem projection separate from transport and tool execution.

## Verification And Contributions

Run `cargo test --locked --jobs 1`. The tests do not contact a live MCP server.
Run the explicit public capture above for a live smoke test. See
[CONTRIBUTING.md](CONTRIBUTING.md) for scoped changes and useful first issues.

Licensed under [Apache-2.0](LICENSE).
