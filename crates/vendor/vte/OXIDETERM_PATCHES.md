# OxideTerm VTE Vendor Patches

This directory is a parser-only fork of the crates.io `vte` 0.15.0
package. Keep upstream formatting intact so future upgrades can distinguish
OxideTerm's behavioral changes from the imported source.

## Exact Upstream Baseline

- Repository: `https://github.com/alacritty/vte`
- Version: `0.15.0`
- Commit: `3b3da71c34cc1256c7e20981cf03f8eb95e08ffc`
- Crates.io archive SHA-256: `a5924018406ce0063cd67f8e008104968b74b563ee1b85dde3ed1f7cb87d3dbd`
- License: `Apache-2.0 OR MIT`
- Imported: `2026-08-23`

The original licenses, Cargo.toml.orig and upstream metadata remain here.

## Local Patch Inventory

- E6–E10 moved the interpreter, Handler contract, modes, REP state, sync
  buffering and all 25 ANSI tests from `src/ansi.rs` to the engine core's
  [ANSI modules](../../terminal/oxideterm-terminal-engine/core/src/ansi/).
  Each derived file retains the original Apache-2.0 header; see the core
  [NOTICE](../../terminal/oxideterm-terminal-engine/core/NOTICE). The core
  uses [terminal attributes](../../terminal/oxideterm-terminal-engine/attributes/)
  directly. Do not restore a second interpreter when refreshing this fork.
- The active manifest no longer offers the ANSI and serde features or pulls in
  display types, mode flags, logging, cursor icons or clocks. Only arrayvec and
  memchr remain as normal dependencies.
- `Parser::at_boundary` checks Ground and the partial UTF-8 length without
  advancing the input. The engine uses it for Mosh screen diff boundaries.

- `rustfmt.toml` prevents workspace formatting from rewriting the imported
  source.
- `src/lib.rs` adds `Perform::print_text` with a scalar default and dispatches
  printable ground-state spans through it while preserving control ordering and
  the existing partial UTF-8 state machine. A single ASCII byte keeps a direct
  scalar path so control-heavy streams do not pay the batch classification cost.
- `src/lib.rs` reuses printable ASCII prefixes and validates the remaining
  UTF-8 before dispatch. `print_indexed_lines` borrows up to 256 CRLF end
  offsets, with the original line callbacks as defaults. Interrupted groups
  resume after the exceptional record. Invalid input reuses the known escape
  boundary.
- `Parser::advance_utf8_until_terminated` accepts a single validated slice.
  The parser finds ESC during printable classification and returns the exact
  consumed byte count. It resumes byte parsing if a control ends off a scalar
  boundary. A consumer that can stop in Ground retains scalar stop points.
  The engine's ANSI performer only stops at CSI boundaries, so it keeps the
  batched path. Replayed sync buffers never inherit another slice's validation.
- The engine forwards indexed lines to the screen without rescanning for CRLF.
  REP uses the same offsets to skip empty records. Only unindexed callers
  need to discover boundaries. Unhandled controls do not log payloads.
- Complete SGR sequences with zero to three digits can bypass parameter
  assembly, but still use the existing CSI dispatcher. Split and compound
  sequences retain the normal state machine.
- Focused tests cover batch dispatch boundaries and scalar compatibility.

Keep terminal semantics outside this fork. Optimized dispatch must preserve
the parser's event order, parameter shapes and input consumption boundaries.
