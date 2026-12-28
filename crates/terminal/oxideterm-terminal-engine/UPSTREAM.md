# OxideTerm terminal engine: upstream sources and modifications

OxideTerm maintains the screen, grid, history and native PTY code derived
from Alacritty. The workspace no longer includes or links a separate
`alacritty_terminal` package. The reference recordings remain independent
of the implementation under test.

## Exact Upstream Baseline

- Repository: `https://github.com/alacritty/alacritty`
- Upstream path: `alacritty_terminal`
- Version: `0.26.0`
- Authors: Christian Duerr, Joe Wilm and the Alacritty contributors
- Commit: `94e7c8874e526b1e67b349d9ba30ddf81669119e`
- Crates.io archive SHA-256: `bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59`
- License: `Apache-2.0`
- Imported: `2026-08-23`

The original Apache-2.0 license text accompanies both [Engine Core](core/LICENSE-APACHE)
and the [native PTY](../oxideterm-pty/LICENSE-APACHE). Their modification notices
are [here](core/NOTICE) and [here](../oxideterm-pty/NOTICE). Native distributions
include [ALACRITTY-LICENSE-APACHE](../../../licenses/third-party/ALACRITTY-LICENSE-APACHE)
and credit Alacritty as adapted source, independently of Cargo dependency discovery.

## Maintained boundaries

- [Engine Core](core/src/lib.rs) owns the screen, grid, history, selection,
  event types and shared FairMutex. The DA2 compatibility response uses
  0.26.0 rather than the workspace version.
- [oxideterm-pty](../oxideterm-pty/) owns native TTY and thread code. Unix
  poll tokens are public. Account lookup checks both the return status and
  result pointer before reading passwd data, with a lifetime regression test.
  ConPTY uses a local conversion between external WindowSize and COORD types.
- [LocalGraphicsEventLoop](../oxideterm-terminal/src/local_graphics_event_loop.rs)
  adapts the PTY loop for ordered graphics interception. E19 removed the
  unused reference event loop, its type re-exports and upstream package metadata.
- The [ANSI interpreter](core/src/ansi/mod.rs) was adapted separately from
  `alacritty/vte` 0.15.0, revision `3b3da71c34cc1256c7e20981cf03f8eb95e08ffc`.
  Its source file carries an Apache-2.0 notice. The [display attributes](attributes/)
  and scanner also retain their per-file notices. Copyright 2016 Joe Wilm.
  The original [Apache-2.0](../../../licenses/third-party/VTE-LICENSE-APACHE)
  and [MIT](../../../licenses/third-party/VTE-LICENSE-MIT) texts are shipped
  with native packages. The historical fork and its full patch inventory
  remain in Git at `90491f00a:crates/vendor/vte`.

## Reference data and measurements (E19)

[alacritty_ref](core/tests/alacritty_ref.rs) replays all 45 [reference cases](core/tests/fixtures/alacritty/)
through the production ANSI processor and screen. Each case keeps the original
`alacritty.recording`, `config.json`, `size.json` and `grid.json`. Never derive
expected grids from the implementation being checked. The integration test
requires the default `serde` feature.

The upstream `selective_erasure` grid preserves ABC because the original
emulator ignored DECSED/DECSEL. The test first checks the original A/B/C
cells in both rows, then expects blanks on either side of a protected B.
The recordings and reference grids remain unchanged; the full-grid
comparison still covers every other cell.

[history](core/benches/history.rs) is OxideTerm's benchmark driver. Its inputs,
sample loops, allocation counters and output are unchanged. In the workspace
bench profile, moving the **driver** from the old package to Engine Core
changes its optimization level from `s` to `3`; Engine Core already used `3`.
Use a common driver and profile on both revisions or establish a new
baseline before attributing a throughput difference to implementation changes.

## Local Patch Inventory

Paths below are relative to [Engine Core](core/).

- P0–P1: [the parser contract](PARSER_CONTRACT.md) separates the streaming
  backend from engine-owned parameter groups, event callbacks and shell
  continuation. In P1 the adapter borrowed VTE parameter tables.
- P2–P4: `src/parser/backend/ground.rs` and `scan.rs` adapt the printable
  probes, indexed batches and SIMD kernels from the OxideTerm VTE fork
  at `fe40ce349` (src/lib.rs and src/scan.rs). The engine now owns UTF-8
  continuation, ESC and shared CSI/DCS headers, the colon mask, borrowed
  SGR cursor, OSC slices and opaque string recovery. At this point VTE
  became a test-only reference for Engine Core.
  P4 streams unclaimed APC payloads as borrowed runs, preserves split ST
  through shell replay and drops oversized OSC without dispatching a prefix.
  Only the graphics ingress interprets Kitty images.
- P5–P6: ANSI and sync replay lend committed runs, indexed lines and control
  events to session observers. Styled batches publish accepted ranges only.
  Wire recording remains outside this dispatch. Standalone filters share
  the same scanner without carrying a screen or allocating an OSC payload.
- P7 compared packet events and splice boundaries against the VTE reference
  on all 45 recordings. Whole and fragmented replays use the same upstream grids.
- P8 replaced the live reference with its [frozen packet events](core/tests/fixtures/vte-0.15-events.gz).
  See the [contract](PARSER_CONTRACT.md) for provenance, order and format.
  [Fernomade](../../fernomade/state/UPSTREAM.md) consumes the same byte scanner
  with its own SSP screen encoder. Neither VTE nor vt100 is a Cargo dependency.

- M1–M4: output-trigger matching runs after the session releases the grid.
  The screen tracks Kitty placeholder rows separately on each screen and
  retains a history watermark. Narrow overwrites and measured mixed writes
  repair only pairs crossing a cut and the preceding wrap marker. Mixed
  spans reuse measured runs, alternate CJK and ASCII directly, and return
  to homogeneous stores without changing the history representation.
  After the span index fills, a 64-bit cursor records only ambiguous widths
  for both screen and history. Further input resumes before the first
  unrecordable scalar. Erase and shift operations split crossing wide pairs
  before mutation. Forced ANSI commits publish grid changes even at EOF.
- M5–M8: erase operations skip matching reset tails without treating colored
  blanks as default cells. Recycled rows still get distinct identities.
  REP fills row spans with the mapped glyph and delegates complex clusters
  and margin splits to scalar input. The scanner borrows single parameters
  and recognizes private CSI headers, including synchronized updates, while
  the interpreter owns defaults and grouped parameter semantics. Styled
  records write one row at a time. Damage tracks the touched row interval;
  snapshot reuse across scroll checks the original row and its revision.
- T5–T9: the screen exposes a display stamp distinct from transport activity.
  Partial damage preserves inclusive column bounds through snapshot planning.
  Grid history tracks direct edits and reflow separately from append-only
  growth, allowing the emulator to reuse a wrapped prefix without walking
  the archived cells. Cursor-only updates retain the row revision table.
  The session and GPUI layers own scheduling and replay, not the grid.
- `src/screen/handler.rs` reports saved-history clears at semantic dispatch,
  not via an independent raw CSI search. Indexed CRLF batches feed one scroll
  writer for ASCII and Unicode. E17 shares the measured prefix with fresh
  cursor rows, including rows interrupted by wrapping or a combining mark.
  `src/unicode/mod.rs` fits six wide ranges for short lines on 64-bit targets
  (four on 32-bit), or half as many with 16-bit byte offsets, into the same
  descriptor. Direct history and screen writes
  retain indexed runs even when the suffix needs scalar classification.
- `src/history/mod.rs` shares ASCII prefix work and color transition counts
  across encoding candidates. E17 carries validated ASCII bytes into text
  history, reuses evicted text buffers and counts the encoded suffix while
  validating wide pairs. `Row::display_cells` removes implicit default
  padding without materializing it or dropping colored blanks.
- E40–E44: uniform colored backgrounds reuse text runs, with an independent
  default trailing cell and no extra inline header. Wide-pair validation produces
  the text run layout. The ANSI performer borrows SGR records from the byte scanner,
  applies the same attributes as scalar CSI dispatch, and shares the existing
  scroll and damage path. Hyperlinks, independent underline colors, wrapping
  and non-record controls retain normal dispatch.

- `rustfmt.toml` prevents workspace formatting from rewriting the imported
  source.
- `src/screen/handler.rs` implements `Handler::input_text` and `Handler::input_ascii`.
- The ASCII callback reuses the byte scanner's classification and a single
  template across wraps. DEC line drawing maps each byte before storage.
  Insertion, disabled wrapping and pending cluster prefixes retain scalar input.
- Batched cells clone the current cursor template, preserve hyperlink and style
  state, and keep cursor wrapping, scrolling, and damage behavior equivalent to
  scalar input.
- `src/screen/handler.rs` isolates wrapping records and complex Unicode lines.
  The screen borrows up to 256 CRLF end offsets per callback. A bounded array
  of measurements replaces the separate UTF-8 line queue. Screen and direct
  history writes retain scroll bookkeeping for selections, scrollback offsets,
  graphics and damage.
- `src/unicode/wide.rs` measures independent CJK prefixes and transcodes eight
  UTF-8 triples at a time on AArch64 NEON and x86-64 SSE2. Generic x86-64
  binaries select SSSE3 shuffles at runtime when available. Mixed rows use
  measured columns and wide counts to identify ASCII plus wide triples, then
  stream borrowed spans without allocating a run list. Other mixed rows and
  short tails retain scalar handling. Fresh dense rows receive typed writes;
  history retains UTF-8 with NUL spacers. No SIMD stores target Rust cells.
  Other architectures keep the scalar implementation.
- `src/screen/damage.rs` reports accumulated full-viewport upward scrolling separately
  from incompatible full damage. This adds no work to printable-cell writes and
  lets OxideTerm reuse retained snapshot rows after ordinary output scrolling.
- Differential tests compare the batch and scalar paths across wrapping,
  scrolling, history, styles, Unicode, DEC charset, insert mode, and wide-cell
  overlap.

- `src/grid/row.rs` stores retained history as a cell prefix and an exact repeated
  tail, while keeping writable screen rows dense. Logical reads and reference
  serialization do not expand history. Mutations preserve row identity.
- `src/grid/mod.rs` transfers dense allocations from newly compacted history to
  exposed screen rows. `storage.rs` prepares compact spare slots; `resize.rs`
  restores writable rows and compacts completed history rows during reflow.
- Terminal snapshot, text extraction, search, and line-length readers use logical
  row iteration instead of assuming that history is a contiguous cell slice.
- Plain ASCII and UTF-8 history can supply display characters and wide-cell
  markers directly. Styled, clipped, and repeated nonblank rows retain general
  cell decoding. The line measurement retains the final glyph width for
  grapheme anchoring. Two-byte spacing letters share a mask lookup across
  the byte and scalar paths; marks and prepend characters stay on the
  grapheme-aware path. The append writer consumes even short uniform ASCII
  and wide runs once, and accepts adjacent two-byte spacing letters without
  a separate width pass. Grapheme and right-margin fallbacks remain in place.
- Default ASCII and UTF-8 rows append directly into shared history segments
  published once per scroll. Edits detach only their row; eviction recycles
  only unshared storage. Width and placeholder summaries accumulate as rows
  enter history. Sealing checks row identities, revisions and width before
  reuse; reflow or edits can require a fresh measurement. UTF-8 summaries
  locate wide spacers and possible Kitty markers by byte, counting columns
  only between hits. Styled cells retain the general packing path. The ring
  moves only retiring rows. On 64-bit targets parser threads reserve blocks of
  globally unique row identities instead of updating a shared counter per row.
- Local PTY and SSH consumers reuse the transport's UTF-8 and escape
  classification for the original slice only. Private or partial CSI, pending
  graphics state, and transformed input still go through normal ingress.
  Plain ASCII records need only the ASCII prompt delimiter check.
- A complete SGR record reaches observers as borrowed spans. Empty graphics
  event queues skip locking while preserving the order of committed changes.
- Cursor addressing and reports share origin-relative coordinates. LF, VT
  and FF respect LNM, SUB emits a replacement, and DECST8C resets stops.
  DEC 47/1047/1048/1049 distinguish buffer selection, erasure and cursor
  state. Graphics consumers receive the clear decision with the screen change.
- DA, DSR, DECRQM and XTVERSION use the peer reply channel. DCS status and
  capability requests commit only on ST; raw unhook timing is unchanged.
  Only recognized queries allocate a bounded payload, outside the text path.
- OxideTerm implements DECSTR, DECLRMM and DECSLRM in the screen handler.
  A partial-width scroll moves cells and graphics inside the margins without
  pushing unrelated columns into history. Full-width output keeps the batch path.
- OSC 22 keeps a bounded pointer stack per screen. DECNKM shares the
  application keypad flag with DECKPAM. The terminal view maps host keys.
- SGR 5/6/25, 51/54 and 53/55 use shared cell extras. The view owns
  blink clocks, not the parser. OSC 9/99/777 requests carry no remote text
  to the desktop; permission is checked by the owning workspace.
  See [CONTROL_SEQUENCES.md](CONTROL_SEQUENCES.md) for the supported subsets.
- OxideTerm owns the program/context state, in-band resize reports, pixel
  mouse mode, sized text and MIME clipboard framing. Host permissions, local
  resume verification, and native clipboard operations stay outside the grid.
  New sensitive OSC frames bypass recording; the text-size payload remains
  display content. The byte parser waits for a complete terminator before
  applying these controls.
- OSC 66 reports only committed text to observers and REP. Partial edits repair
  multiline spans across the erase boundary. Clipboard uploads decode complete
  Base64 quartets incrementally and share the engine's deadline scheduling, not
  its synchronized frame buffer. SSH replies use ordered write receipts and
  the originating session lifetime, without becoming user input.
- VT52 addressing, DEC protection, row geometry, rectangular editing and
  selected xterm private modes are implemented in OxideTerm. The optional
  [terminfo entry](terminfo/oxideterm.terminfo) is independently authored.
  [vttest](https://invisible-island.net/vttest/) was used as an external
  interoperability probe; its source and binary are not redistributed.
- The byte parser distinguishes standalone C1 controls from UTF-8 continuations.
  The screen owns volatile [soft glyphs](https://vt100.net/docs/vt510-rm/DECDLD.html),
  [function keys](https://vt100.net/docs/vt510-rm/DECUDK.html), [status display](https://vt100.net/docs/vt510-rm/DECSSDT.html)
  and [page addressing](https://vt100.net/docs/vt510-rm/PPA.html). The desktop
  host alone can authorize a key definition for one input. The renderer
  uses the existing text and clipping APIs, with no system font installation.
  National sets and locking shifts follow the [xterm control sequence reference](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html).
  See [the support matrix](CONTROL_SEQUENCES.md) for limits and observed behavior.
- OSC framing, shell markers, palette overrides and inline image assembly
  are OxideTerm implementations based on the [xterm sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html),
  [OSC 8](https://gist.github.com/egmontkob/eb114294efbcd5adb1944c9f3cb5feda),
  [Kitty colors](https://sw.kovidgoyal.net/kitty/color-stack/) and
  [shell integration](https://sw.kovidgoyal.net/kitty/shell-integration/),
  [VS Code shell integration](https://code.visualstudio.com/docs/terminal/shell-integration),
  [Windows Terminal directory reporting](https://learn.microsoft.com/en-us/windows/terminal/tutorials/new-tab-same-directory),
  and iTerm2's [escape codes](https://iterm2.com/documentation-escape-codes.html)
  and [inline images](https://iterm2.com/documentation-images.html).
  These references describe wire formats; no third-party source or color database was added.
- Damage reset establishes the cursor baseline even after a full capture
  without a preceding damage query, so the next edit includes its first cell.
- Kitty keyboard mode pushes evict the oldest keyboard mode at the depth limit,
  independently of the title stack. Both stacks keep their original limits.
- `src/history/mod.rs` adds eight-byte history cells (character, all flags,
  and a row-local attribute index). Exact colors and `CellExtra` values are shared
  without quantization. Repeated-tail compression remains available in both
  representations. Conversion requires at least 25% estimated storage savings;
  attribute discovery is bounded at 16 distinct entries to avoid expensive
  conversion attempts on high-entropy streams. Rejected rows retain full cells.
- `src/history/storage.rs` defines borrowed cell reads and cell-specific history
  storage. Grid and row cell access is explicit (`cell` / `cell_mut`); immutable
  reads, search, selection, and serialization never materialize history. Writable
  screen rows use 16-byte cores with row-local extras or owned cells. Scrolling reuses both evicted
  packed storage and departing dense screen buffers. Narrowing releases obsolete
  packed capacity; growing default tails does not allocate every implicit column.
- Default UTF-8 rows store the encoded string and column count inline in
  the existing history variant budget. Direct writes and screen eviction
  share the same NUL spacer convention. `TextView` supplies a shared default
  run for reads; truncation between a glyph and spacer materializes the
  explicit wide flag. Literal NULs, styled text and extras keep the normal
  encoders. Simple Latin, Greek and Cyrillic pairs use the same narrow
  ranges for scalar width, batch measurement and grapheme admission.
- `src/history/text.rs` stores suitable history as UTF-8 primary
  characters and exact attribute/flag runs. Admission compares retained capacities
  and limits run discovery to 16 runs; more fragmented rows use eight-byte indexed
  cells or full cells. Wide placeholders and combining metadata retain Alacritty's
  cell semantics rather than being reconstructed from grapheme widths.
- Row readers have native double-ended iterators and run-wise folds. Grid readers
  retain a seek cursor and cache the current cell view. ASCII skipping is constant
  time; Unicode traversal preserves byte offsets instead of rescanning from the
  row start. Mutation expands the affected row; shrinking can decode only the
  removed stored span. Text decoding operates by attribute run.
- The runtime background-search adapter can copy exact ASCII history prefixes
  directly, preserving repeated tails and column limits. Matching still runs
  outside the emulator lock, after bounded chunk copying.
- ASCII input checks the edges of the destination before writing. Reference
  fixtures and batch/scalar differential tests cover the write semantics.
- `TermDamageIterator` reports damage on live rows below a scrolled viewport
  instead of truncating them at the display offset; entries stay shifted by the
  display offset and consumers filter rows outside their visible window.
  `damage_public_usage` covers the extended reporting.
- Zero-width input marks the mutated cell as damaged; the mark lands behind the
  cursor without moving it, so repaint and OxideTerm's selection pruning both
  observe combining-character changes.
- `src/unicode/grapheme.rs` implements DEC Mode 2027 (`CSI ? 2027 h/l` + `DECRQM`)
  with a default `Codepoint` policy (reports `PermanentlyReset (4)`), plus
  optional `Auto` (starts in Codepoint mode, enables grapheme width on `?2027h`,
  resets on `?2027l`) and `Grapheme` (`PermanentlySet (3)`) policies. Width
  transitions (`1 -> 2` and `2 -> 1`) update the live grid forward in place
  without rollback transactions, preserving a single coordinate space across
  Sixel/Kitty graphics, shell integration, and history compaction.

The reference fixtures protect the recorded upstream behaviors. OxideTerm
extensions and storage-specific invariants have separate tests in Engine Core.
