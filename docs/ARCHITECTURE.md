# Architecture

![Capture or import, verify the snapshot, then inspect or serve it.](assets/data-flow.svg)

MCPFS for Windows separates acquisition, projection, and consumption. A live
capture is optional and only supports the public OpenAI Docs endpoint. An
offline import can use an operator-reviewed capture from another source.
Neither lane authorizes the client to call a tool.

## Component Ownership

| Component | Owns | Does not own |
| --- | --- | --- |
| [CLI](../src/main.rs) | Command and argument dispatch, stdout and errors | HTTP, snapshot integrity, or session state |
| [Connection](../src/live.rs) | HTTPS discovery, protocol negotiation, deadline, pagination, and cleanup | Choosing what to publish or running any upstream tool |
| [Policy and projection](../src/lib.rs) | Input pin, allowed identities, deterministic filenames, and creation of a new view | Local IDE configuration or remote access decisions |
| [Snapshot](../src/snapshot.rs) | Exact file membership, content hashes, verified bytes, and change comparison | Changing or recapturing the source |
| [Server](../src/stdio.rs) | MCP session phases and resource reads from one verified in-memory snapshot | Sockets, tool execution, upstream calls, or filesystem writes |

The Rust structs hold the state they enforce. Free functions handle
deterministic transformations such as hashing and comparing views. The CLI
does not subclass or duplicate transport and validation behavior.

## Data And Lifecycle

1. Capture lists only metadata. A `refresh` settles any session before
   publishing a new generation.
2. Projection requires the capture hash and exact allowlisted identities.
   It writes into a new directory and publishes its index last.
3. Verification checks the complete file set, its sizes and hashes, and each
   projected identity. `diff` compares two verified views with the same
   source label without editing them.
4. Serving requires the expected index SHA-256. The process exposes only
   the bytes verified at startup, even if a file on disk later changes.
   EOF on stdin ends the session and releases the snapshot.

An index hash binds bytes; it does not approve a source. Descriptions and
schemas are untrusted data. An authorized operator still chooses the source,
allowlist, and client configuration.

## Extending The System

Keep changes inside one component when possible. A new transport should
produce the same bounded capture rather than modifying the view format. A
new reader should consume a verified snapshot rather than reading arbitrary
paths. Extend the offline fixtures for pagination, invalid metadata, and
rollback behavior before adding new live endpoints.
