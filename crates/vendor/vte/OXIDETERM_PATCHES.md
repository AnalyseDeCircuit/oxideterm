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

- P2–P4: Engine Core uses this fork as a development-only reference.
  The [engine scanner](../../terminal/oxideterm-terminal-engine/core/src/parser/backend.rs)
  retains the Ground and vector optimizations from OxideTerm revision
  `fe40ce349` and owns its parameter storage, control transitions and string
  recovery. Keep the fork independent for differential testing and vt100.
  The [contract](../../terminal/oxideterm-terminal-engine/PARSER_CONTRACT.md)
  records a reference over-consumption bug after split two-byte scalars.
  The entries below describe the fork, not the current engine dependency graph.

- E6–E10 moved the interpreter, Handler contract, modes, REP state, sync
  buffering and all 25 ANSI tests from `src/ansi.rs` to the engine core's
  [ANSI modules](../../terminal/oxideterm-terminal-engine/core/src/ansi/).
  Each derived file retains the original Apache-2.0 header; see the core
  [NOTICE](../../terminal/oxideterm-terminal-engine/core/NOTICE). The core
  uses [terminal attributes](../../terminal/oxideterm-terminal-engine/attributes/)
  directly. Do not restore a second interpreter when refreshing this fork.
- The active manifest no longer offers the ANSI and serde features or pulls in
  display types, mode flags, logging, cursor icons or clocks. The remaining
  normal dependencies are arrayvec, memchr and simdutf8.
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
- E13: `Parser::try_dispatch_osc` borrows the fields of an already framed
  OSC in Ground (std only). The 16-field cap, empty fields and BEL/ST flag
  match streaming dispatch. C0, pending UTF-8, non-Ground state or an active
  ANSI sync frame require normal byte processing. The engine owns routing,
  recording, clipboard policy and private metadata, not this parser.
- E14: the Ground CSI scanner now accepts short decimal fields separated
  by semicolons and colons. Ordinary SGR uses `action_csi_dispatch`.
  Long fields, splits, full tables,
  intermediates and other final bytes resume at the first unconsumed byte.
  Preserve saturating arithmetic, empty subparameters and stop boundaries.
- E41–E42: `Perform::print_sgr_lines` offers an optional borrowed cursor
  over printable ASCII, short SGRs and CRLF. Both routes use `short_fields`.
  Only the consumer commits complete records; the first rejected record
  stays with normal parsing. The default consumes nothing. Style, wrap,
  display state and REP remain owned by Engine Core.
- E16: the std streaming OSC buffer keeps at most 64 KiB of capacity after
  dispatch. This is not an input limit. The fixed-size no_std path is unchanged.
- P1: `Params::as_parts` lends the initialized values and group widths to
  [Engine Core](../../terminal/oxideterm-terminal-engine/PARSER_CONTRACT.md).
  Only group starts carry meaningful widths. Export `MAX_PARAMS` to check the
  shared wire limit. `SgrParams` lets the same short-field scanner fill either
  the parser table or caller-owned speculative scratch without copying groups.
  Keep `Params` usable by existing `SgrLines::take_sgr` callers.
- E11, E12 and E15 belong to [graphics ingress](../../terminal/oxideterm-terminal-graphics/src/graphics/ingress.rs),
  not the VTE fork. See the [engine contract](../../terminal/oxideterm-terminal-engine/README.md)
  for sync, borrowed dispatch and packet-boundary behavior.
- E20/E23: Ground discovers ESC while classifying printable ASCII and CRLF
  records. Search only the unknown suffix; keep the same ESC boundary across
  invalid UTF-8. The portable word scanner handles tails and other targets.
  [scan.rs](src/scan.rs) adds little-endian AArch64 NEON and x86-64 SSE2,
  with runtime AVX2 selection for std. No vector load crosses the input slice.
- E22: borrowed and streaming OSC share a C0/semicolon scan. Opaque high bytes
  and DEL are payload. Only performers that explicitly opt out of per-byte
  OSC termination checks can skip them; terminators still dispatch in order.
- E24: simdutf8's compatible validator retains error offsets and incomplete
  UTF-8 tails. The no_std path uses the same API without runtime detection.
  Cargo.toml.orig is the untouched upstream manifest.
- Focused tests cover batch dispatch boundaries and scalar compatibility.

Keep terminal semantics outside this fork. Optimized dispatch must preserve
the parser's event order, parameter shapes and input consumption boundaries.
