# Sixel Graphics Compatibility

[简体中文](zh-Hans/sixel-graphics-compatibility.md)

Sixel parsing, VT cursor behavior and GPU painting have separate owners. To investigate a bad image, first check whether the ingress produced the right source pixels, then whether the grid retained the right visible fragments, then whether the renderer placed those fragments at native device size.

## Trace a Sixel command through the terminal

| Boundary | Implementation and contract |
| --- | --- |
| DCS framing and cancellation | [Graphics ingress](../../crates/terminal/oxideterm-terminal-graphics/src/graphics/ingress.rs) identifies Sixel while leaving other DCS queries to ANSI. CAN/SUB and raw C1 DCS/ST work across input splits; C1-like UTF-8 continuation bytes remain text. |
| Preflight, pixels and palette | [Sixel decoder path](../../crates/terminal/oxideterm-terminal-graphics/src/graphics/sixel.rs) validates the canvas, repeats and raster dimensions before allocating pixels. It preserves native dimensions and macro/raster aspect ratio, supports RGB/HLS and private/shared color registers, and distinguishes transparent pixels from a palette-resolved opaque background. The shared palette is created lazily and bounded to 256 entries. |
| Mode queries and cursor | [VT mode and grid operations](../../crates/terminal/oxideterm-terminal-engine/core/src/screen/handler.rs) and [graphics state](../../crates/terminal/oxideterm-terminal-engine/core/src/screen/graphics.rs) drive primary DA, DECRQM and XTSMGRAPHICS, report Sixel only when enabled, and move the cursor through grid operations without inserting synthetic text. |
| Scroll, edits and history | [Sixel grid placement](../../crates/terminal/oxideterm-terminal-graphics/src/graphics/sixel_grid.rs) follows full/local scrolling, clipping, alternate screens, reflow, trimming, clear and reset. Text overwrite and erasures cut visible rectangles; ICH/DCH and insert mode shift surviving fragments without changing source coordinates. |
| Composition and paint | [Tmux composition](../../crates/terminal/oxideterm-terminal/src/tmux.rs) clips each fragment to its pane, and [tmux cast recording](../../crates/terminal/oxideterm-terminal/src/tmux/recording.rs) captures composed layout and graphics changes incrementally as ordinary cast output rather than raw tmux control traffic. [GPUI terminal painting](../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint.rs) clips partial cells and split-pane viewports via `ContentMask` for both Sixel and Kitty images, and converts protocol device pixels to GPUI logical coordinates exactly once. |

The base format follows the [DEC VT330/VT340 graphics manual](https://vt100.net/docs/vt3xx-gp/chapter14.html). Capability queries and extensions follow [XTerm control sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html). Mode 80 deliberately uses XTerm's polarity: set means fixed display and reset means scrolling. Mode 1070 controls private color registers; mode 8452 moves the cursor to the right of the image.

Process queries, grid changes and uploads in stream order. If one packet resets the terminal and then uploads an image, the reset must clear old anchors before the new upload. Fixed Sixel images prohibit the scroll-before-write and direct-to-history line fast paths that would erase them at the wrong rows, even after mode 80 is reset. The UTF-8 line path also respects active graphics damage tracking.

Fragments share the original RGBA pixels; trimming, erasure and clipping must not allocate cropped pixel buffers or source textures. Only merge erase rectangles whose union is an exact rectangle. Wholly off-screen history images retain anchors without enabling visible text-damage tracking. The final placement retires its resource; a snapshot/render owner retaining the pixels also retains their memory allowance. Ordinary text cells and compact history rows have no Sixel fields.

## Verify pixels, cursor, replies and visible fragments independently

- [Graphics protocol fixtures](../../crates/terminal/oxideterm-terminal-graphics/src/graphics/tests.rs) cover preflight rejection, split input/cancellation, non-Sixel DCS, exact palette pixels and grid placement. Use a split-boundary transcript when changing ingress.
- [Local terminal fixtures](../../crates/terminal/oxideterm-terminal/src/local/tests.rs) check exact capability and mode replies; [real loopback SSH](../../crates/terminal/oxideterm-terminal/src/session/ssh_worker_tests.rs) checks packet-split screen, pixels, recording and replies. If color or size replies appear as shell input after a client exits raw mode, inspect reply delivery in the PTY reader or SSH parser before working on the UI event drain.
- [Paint geometry fixtures](../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint/tests.rs) cover partial-cell clipping. On a 2× display, a 40×40 device-pixel image should occupy 20×20 logical pixels, without stretching the source crop. Exercise opaque/transparent images, repeated scrolling and a pane boundary when validating a native rendering change.

For a batching change, cross the fast-path threshold while a fixed image remains visible after mode 80 is reset. For text edits, assert both final text and exact fragment rectangles: an oversized DCH must clamp at the cursor, and ED-above on row two must include row one.

The 2026-11-01 macOS Chafa acceptance found and verified fixes for device/logical pixel sizing, Kitty cursor movement near the bottom margin, and timely PTY responses. Windows and Linux native display were not exercised in that run. For Kitty-specific commands, see [Kitty graphics compatibility](kitty-graphics-compatibility.md).

## Historical performance baseline

These Apple Silicon measurements from 2026-11-01 (baseline `a1499807e`) describe the original Sixel implementation change. The 800×600 workload uses 100 bands of `!800~-`, one color and no raster size; it exposes repeated allocation during canvas growth. Criterion mean ingress/decode time fell from **2.331 ms to 0.103 ms** (about 95.6%). The calculated cumulative canvas plus shared-pixel allocation fell from 98,880,004 to 3,840,004 bytes; final RGBA was 1,920,000 bytes and the largest overlapping pair remained about 3.66 MiB. These are allocation quantities, not process RSS.

The full-model workload feeds 1 MiB as 32 KiB packets through graphics ingress, ANSI and a 120×40 grid with 1,000 history rows, without a renderer or transport:

| Workload | Before | After | Time change |
| --- | ---: | ---: | ---: |
| Plain text | 3.750 ms | 3.834 ms | +2.23% |
| ANSI colors | 4.401 ms | 4.398 ms | −0.06% |
| Unicode | 4.491 ms | 4.626 ms | +3.01% |
| Long CSI | 3.962 ms | 3.923 ms | −1.00% |

Plain text was repeated with 30 samples after a noisier comparison (95% change interval +1.19% to +3.18%); Unicode's interval was +2.20% to +3.79%. In the scanner-only workload, which omits grid parsing, plain text increased from about 10.5 to 18.3 µs and ANSI from 55.5 to 70.0 µs. Use the full-model numbers when discussing end-to-end parser effects rather than the scanner alone.

The follow-up text-erasure comparison, against the first integrated Sixel candidate, measured mean times of 4.001→3.532 ms (plain), 4.830→4.227 ms (ANSI), 5.146→4.779 ms (Unicode) and 4.414→4.027 ms (long CSI). Machine conditions were not fixed across the two runs, so the lower times do not establish an acceleration from text erasure. The focused fixture verifies that four fragments of a 16×6 image share the original 384-byte RGBA buffer.

For a new performance change, use [`graphics_ingress`](../../crates/terminal/oxideterm-terminal-graphics/benches/graphics_ingress.rs) with paired before/after runs in the same environment; choose the workload that exercises the changed path:

```sh
cargo bench -p oxideterm-terminal-graphics --bench graphics_ingress -- \
  --sample-size 20 --measurement-time 2 --warm-up-time 1
```

Criterion outputs are local to `target/criterion`; the historical saved names were `sixel-before`, `sixel-model-before` and `sixel-erasure-before`. See [performance and benchmarking](performance-and-benchmarking.md) for baseline conventions.
