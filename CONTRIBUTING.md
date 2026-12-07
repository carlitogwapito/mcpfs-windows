# Contributing

Pull requests and focused issues are welcome. Good first areas are Windows
filesystem compatibility, MCP transport fixtures, and improvements to the
offline catalog search or error messages.

Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`,
and `cargo test --locked --jobs 1` before submitting. Use synthetic catalogs for
tests. If behavior changes, add a focused acceptance or negative test.

Start with the [architecture map](docs/ARCHITECTURE.md) to find the component
that owns the behavior. Keep CLI parsing separate from transport, validation,
and protocol lifecycle. For Windows distribution changes, validate the actual
ZIP from a fresh extraction, not just the build directory.

Keep the local view separate from execution: no automatic server
registration, unreviewed endpoint grants, credentials, or calls to tools.
Do not attach private MCP payloads, credentials, local workspace details, or
production captures to public issues or pull requests.
