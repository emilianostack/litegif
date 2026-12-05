# ADR-011: Built-in MCP server (`litegif mcp`)

Date: 2026-12-05 · Status: accepted · Story: H-016

## Context
The user wants AI assistants (Claude Desktop, Claude Code and other MCP clients) to use LiteGif to
see the screen, record and produce GIFs. The product is 100% offline, ultra-light, account-free and
distributed as a single binary on the 4 platforms.

## Decision
1. The MCP server is a **subcommand of the same binary** (`litegif mcp`), not a separate
   executable: the H-015 installers and portable builds already ship it without changes.
2. **stdio** transport only (JSON-RPC 2.0, one message per line). No HTTP/network port: no remote
   access, and the offline requirement still holds.
3. A custom, synchronous implementation in `crates/litegif-app/src/mcp.rs` using `serde_json`
   (already used by the core) instead of an SDK (`rmcp`), to avoid pulling in `tokio` and growing
   the binary. Scope: `initialize` (negotiating 2025-06-18/2025-03-26/2024-11-05), `ping`,
   `tools/list`, `tools/call`; notifications ignored; no batching (removed in MCP 2025-06-18).
4. The tools reuse the GUI's `RecordingController`, `TimelineState`, `AnnotationStore`,
   `ExportService` and `ClipboardAdapter`, guaranteeing the same results.
5. Domain failures become `isError: true` results carrying the `error.*` code; invalid protocol
   arguments or an unknown tool become JSON-RPC errors (-32602).
6. Safety: recording without a countdown only when the AI asks for it; `output_path` must be
   absolute; at most 16 sessions; sessions deleted when stdin closes or via `discard_session`.

## Consequences
- No new dependencies in the binary (`image` and `serde_json` were already in the workspace).
- The protocol is covered by tests with fake adapters and by an end-to-end test of the binary.
- On Windows the release binary uses the GUI subsystem; MCP clients pass stdin/stdout through
  pipes, so it works, but `litegif mcp` typed in a terminal shows no output (expected behavior).
- MCP resources/prompts are left for the future, if there is demand.
