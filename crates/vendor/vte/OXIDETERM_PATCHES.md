# OxideTerm VTE Vendor Patches

This directory is a minimally modified copy of the crates.io `vte` 0.15.0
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

- `src/ansi.rs` imports the color, charset and cursor definitions moved to
  [terminal attributes](../../terminal/oxideterm-terminal-engine/attributes/).
  The manifest forwards std and serde independently; parser-only consumers
  do not require the ANSI data package. Both upstream licenses accompany it.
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
- `Processor::advance_utf8` shares a validated slice with the ground parser.
  It finds ESC during printable classification, but resumes byte parsing when
  control processing ends off a scalar boundary. Sync buffers own their bytes
  and never borrow validation across dispatches.
- `src/ansi.rs` forwards spans and both line types, retaining the last printable
  character for REP. `print_ascii` and `input_ascii` default to the text callbacks.
  Stopping consumers retain scalar stop points unless they explicitly rule out
  termination in Ground, as the ANSI synchronized-update handler does.
- Complete SGR sequences with zero to three digits can bypass parameter
  assembly, but still use the existing CSI dispatcher. Split and compound
  sequences retain the normal state machine.
- Focused tests cover batch dispatch boundaries and scalar compatibility.

Keep terminal semantics outside this fork. Optimized dispatch must preserve
the parser's event order, parameter shapes and input consumption boundaries.
