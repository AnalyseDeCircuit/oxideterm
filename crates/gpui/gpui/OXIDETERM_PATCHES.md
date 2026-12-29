# OxideTerm GPUI Vendor Ledger

OxideTerm uses [Zed's standalone GPUI v0.3.0](https://github.com/zed-industries/gpui/tree/v0.3.0)
at `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`, the default runtime selected
by GPUI Kit 1.0.0. OxideTerm consumes GPUI directly, without adding the Kit.
The [file inventory](./UPSTREAM_DIFF.md) compares the local packages in
`crates/gpui/` with those releases. Use it to distinguish source changes
from upstream behavior and historical notes below.

The local `gpui` manifest inherits `oxideterm-image-decoder` from
`[workspace.dependencies]`. Keep that dependency when refreshing upstream;
the decoder lives in `crates/media/oxideterm-image-decoder`.

Keep the core and native backends on the workspace AccessKit versions from
[GPUI #336](https://github.com/zed-industries/gpui/pull/336). The original
0.3.0 manifests select `accesskit_macos` 0.26, which lacks the
[macOS KVO fix](https://github.com/AccessKit/accesskit/pull/835)
required when releasing a window observed by AppKit's Touch Bar. Preserve the
explicit adapter drop in `MacWindow` to break the content-view retain cycle.

[UPSTREAM_BASELINE.toml](./UPSTREAM_BASELINE.toml) records the eight registry
checksums and each archive's original directory and revision from
`.cargo_vcs_info.json`. The previous Longbridge snapshot was based on
`344bcda06a42124147911e689684d48a8853ef6b` in zed-industries/zed.

The previous hybrid inputs remain historical provenance:
Zed `0969b0dba3f3411592fce801d00f8d81b8dcf902`, GPUI-CE
`9949f8b2d27bb1d6dbc1efe90be039634cf1fb6b`, and OxideTerm import parent
`f462f86a7bcbc5d2803b55b118f6763a3b7c89b6`. The retained
[GPUI-CE root license](./GPUI_CE_ROOT_LICENSE.md) documents that earlier input.
The packaged [GPUI-LICENSE-APACHE](../../../licenses/third-party/GPUI-LICENSE-APACHE)
matches `LICENSE-APACHE` in each of the eight Zed releases.

Registry checksums describe pristine publication archives; they are not hashes
of OxideTerm's modified directories. Cargo.lock records the complete resolved
dependency graph; this ledger does not equate a set of downloaded research
samples with that graph.

## Local Patch Boundary

Eight published GPUI packages are patched to local workspace members:

| Published package | Local directory |
| --- | --- |
| `gpui` | `crates/gpui/gpui` |
| `gpui_platform_apple` | `crates/gpui/gpui_apple` |
| `gpui_platform_macos` | `crates/gpui/gpui_macos` |
| `gpui_renderer_d3d11` | `crates/gpui/gpui_d3d11` |
| `gpui_platform_windows` | `crates/gpui/gpui_windows` |
| `gpui_platform_linux` | `crates/gpui/gpui_linux` |
| `gpui_renderer_wgpu` | `crates/gpui/gpui_wgpu` |
| `gpui_platform_web` | `crates/gpui/gpui_web` |

The root `[patch.crates-io]` mapping makes the product and registry platform
packages use the same eight patched packages. Other GPUI dependencies are
resolved from crates.io, including utility, macro, scheduling,
platform, and metrics packages. Their registry checksums are enforced by Cargo.
The old 18-directory CE closure is not the new dependency boundary.

### Selected standalone GPUI fixes on the 0.3.0 baseline

These are backports, not a change to the registry baseline. Keep the local
two-frame renderer and terminal paint segments when reconciling these patches.

- **Input and shaping** ([#959](https://github.com/zed-industries/gpui/pull/959), [#511](https://github.com/zed-industries/gpui/pull/511), [#1002](https://github.com/zed-industries/gpui/pull/1002), [#988](https://github.com/zed-industries/gpui/pull/988), [#944](https://github.com/zed-industries/gpui/pull/944)).
  Autorelease attributed substrings, check Option bindings before starting
  composition, and convert CoreText's upward offsets to GPUI coordinates.
  Composition still wins over shortcuts; keep Insert and F1–F35 routing.
  Check both Windows IMM byte counts and the caret position. An empty XIM
  preedit may clear marked text, never an unrelated selection.
- **Text caches** ([#766](https://github.com/zed-industries/gpui/pull/766), [#767](https://github.com/zed-industries/gpui/pull/767)).
  Bound raster entries and pooled width maps; use `hashlink` for one idle
  wrapper per size and face. Invalidate idle and checked-out widths across font
  generations. Keep letter spacing on the wrapper, outside the pooled data.
- **Rendering** ([#310](https://github.com/zed-industries/gpui/pull/310), [#778](https://github.com/zed-industries/gpui/pull/778), [#798](https://github.com/zed-industries/gpui/pull/798), [#803](https://github.com/zed-industries/gpui/pull/803), [#810](https://github.com/zed-industries/gpui/pull/810)).
  Replay complete flat layers using their recorded bounds. Nested, partial,
  scaled, animated and native-view operations retain the ordered path. Preserve
  local path IDs, visibility, filters, braille and prepared glyph batches.
  Frame-local element data uses the arena; mouse callbacks that can survive
  replay own their hitbox on the heap. Preserve anonymous hover transitions
  and the shared state slot used by both element-state APIs.
- **Window lifecycle** ([#358](https://github.com/zed-industries/gpui/pull/358), [#711](https://github.com/zed-industries/gpui/pull/711), [#757](https://github.com/zed-industries/gpui/pull/757), [#707](https://github.com/zed-industries/gpui/pull/707), [#714](https://github.com/zed-industries/gpui/pull/714), [#636](https://github.com/zed-industries/gpui/pull/636)).
  On Windows retain posted input-driven frames, pace draw continuations by
  demand, and poll idle device health and cloaking every 500 ms. Rebind the
  D3D11 rasterizer per draw and flush on renderer teardown. Include the X11
  window manager's hidden state in refresh eligibility. Suspend the threaded
  web mailbox on page hide and restart it on page show without retaining the
  dispatcher.

#### Backport regression checks

| Test | Regression it catches |
| --- | --- |
| `reverse_lookup_keeps_the_first_direct_match_until_font_installation` | An alias replaces the first direct font, or an obsolete reverse mapping survives installation. |
| `wrapper_pool_evicts_the_least_recently_returned_size` | Returning a hot size fails to refresh its place in the eviction order. |
| `raster_bounds_never_exceeds_its_cap` | Zoom and glyph churn grow raster bounds beyond the cap, or old bounds survive a font change. |
| `layout_buffers_shrink_to_recent_demand_after_a_spike` | A short burst leaves both frame caches sized for peak demand. |
| `font_installation_evicts_idle_widths_and_rejects_late_returns` | Returning an outstanding wrapper restores stale widths after a font change. |
| `oversized_width_cache_is_discarded_only_on_return` | A large multilingual line loses widths mid-wrap or pins them in the idle pool. |
| `cold_fields_allocate_lazily_in_the_current_scope` | Plain rows allocate keyboard, drag or accessibility storage, or persistent labels depend on frame memory. |
| `conditional_styles_use_the_element_arena` | Conditional styles use the wrong allocator or borrow the arena while running user builders. |
| `interaction_state_is_allocated_only_for_installed_handlers` | An inert label allocates click state or a button eagerly allocates keyboard press state. |
| `clickable_cursor_needs_no_mouse_move_listeners` | A pointer-only button adds motion handlers or stops updating the cursor and dispatching clicks. |
| `mouse_listeners_survive_arena_clear_in_dispatch_order` | Clearing the arena drops active callbacks or changes capture and bubble order. |
| `borrowed_and_owned_element_state_share_a_slot` | Switching between borrowed and owned access loses state between prepaint and paint. |
| `borrowed_element_state_cannot_be_left_empty` | An uninitialized borrowed slot survives to the next phase. |
| `ime_rejects_errors_and_decodes_only_returned_bytes` | An IMM error becomes an allocation size or unwritten bytes become input. |
| `test_ime_shortcut_candidates` | IME candidate routing consumes a bound shortcut or overrides the active key context. |

### Migration disposition

| Category | Disposition |
| --- | --- |
| Eight package sources and manifests | Adopt the published 0.3.0 source and package metadata; reconcile local integration changes against that source |
| GPUI-CE contributions | Preserve attribution for filters, alpha blending, transitions, key bindings, haptics, kinetic scrolling and keyring labels; see the file inventory for scope |
| Zed APIs | Use upstream `Rgba`, `Hsla`, `WindowControls` and `window_controls()`; do not attribute these shared types and methods to a local patch |
| Framework and native fixes described below | Preserve the product contract in the corresponding patched core/backend; use upstream equivalents only when the complete contract is present |
| Utility/platform dependencies outside the eight packages | Use registry implementations instead of carrying the old local CE package layout |
| Product API differences | Adapt product call sites to 0.3.0; do not introduce unused framework compatibility code |
| Platform qualification | Native compilation, framework tests, and manual renderer/input checks remain separate verification gates |

The inventory below describes the required semantics, not a claim that a source
merge has already passed platform validation. Review the final diff for each
category and record any upstream-equivalent replacement explicitly.

### Reloadable still backgrounds and late font registration

- `gpui/src/assets.rs` and `gpui/src/window.rs`: `RenderImage::from_upload`
  accepts one validated BGRA canvas with its storage owner. Keep that owner
  through the atlas insertion, including failed insertions, and release it
  after success. Size and image ID remain usable; `as_bytes` is unavailable
  for this opt-in variant. A later atlas miss sets `needs_reload` and requests
  one refresh. The window-local background cache schedules a replacement
  through its normal bounded decoder, never on the paint thread. Ordinary
  images, animation frames, protocol images and dynamic textures keep their
  previous storage and replay contracts.
- `gpui_apple/src/text_system.rs`: owned single-face SFNT buffers use an
  Arc-backed Core Graphics provider rather than a second CFData allocation.
  Keep collection and legacy unpacking on the font-kit path. Both Apple and
  `gpui_windows/src/direct_write.rs` invalidate cached fallback selections
  after installing new faces; existing font IDs remain valid for old layouts.
  Linux already clears its family lookup cache on font registration.

### Window prompt ownership

`Window::has_pending_prompt` includes platform-native prompts until the platform
answers, even if the original caller stops waiting. A rendered prompt restores
focus and closes only if its own view still occupies the window's prompt slot.
This lets a cancelled discovery request dismiss its account picker without
interrupting another interaction in the same window.

### Standalone GPUI 0.3.0 — 2026-12-19

- Rebased all eight local packages against their crates.io sources, using
  Longbridge gpui-pre 0.3.16 as the merge base. The platform facade, macros,
  scheduler, shared strings and other support packages resolve from the same
  official 0.3.0 family. Keep the existing font-kit, X11 and Wayland features.
- Core: the ordinary paint path and OxideTerm's cached monochrome and emoji
  batches use the same bounded window glyph cache. All three GPU atlases
  implement the upstream invalidation flag alongside local texture updates,
  generation tracking and submission receipts. The window font cache observes
  the same font generation as the editor and terminal after late registration.
  Invalidate prepared line tiles (including recolor hits) on glyph eviction,
  even after returning to the original DPI. Retain shaped layouts and do not
  invalidate video textures or unrelated images on scale changes.
  The upstream thread-scoped frame collector replaces the local duplicate filter.
- WGPU 31.0.1: the renderer and Linux DMA-BUF importer must use identical
  Device, Queue and TextureView types. On native and WebGL, a missing submission
  index means the queue rejected the frame; retire pending receipts and fail.
  Browser WebGPU never returns an index. Both ordinary and retained frames
  must still present and keep receipts until the completion promise resolves.
  Rejection, abandoned uploads and failed native completion checks terminate
  pending receipts without a timing sample. The background player retains
  its visible slot and retries the decoded frame with bounded backoff.
  Preserve retained path replay, device recovery, product-scoped rendering
  variables, blur, video and procedural braille pipelines.
- Image loading: apply the upstream bounded file reader to rotated paths too;
  remote fetches use the upstream body limit and timeout. Preserve local
  animation budgets, sized decode and reloadable still backgrounds.
  The desktop asset bridge streams reqwest bodies on demand under its Tokio
  runtime; the original deadline covers the body. Browser fetch keeps a scoped
  timer and the cancellation controller through body consumption without
  requiring AbortSignal.any or AbortSignal.timeout.
- Linux XIM: the separate MIT patches resolve as `zed-xim`,
  `zed-xim-ctext` and `zed-xim-parser` 0.3.0 (xim-rs revision
  `79288e8e39c58620da46eb2be632b304e81b05bb`). Keep the checked segment parser, 7/8-bit Chinese
  and Korean, mixed Japanese/Chinese, ASCII suffixes, UTF-8 and ISO-8859
  designations. Malformed input must not panic, strand a synchronous commit,
  or disable subsequent input. Keep password-field XIM suppression independent.
  The local parser carries the published runtime sources, not the bootstrap
  generator. When updating generated `parser.rs`, preserve bit 0 of
  [XIM_COMMIT](https://www.x.org/releases/current/doc/libX11/XIM/xim.html)
  independently of Chars, Keysym or Both. Deliver text once for Chars and
  Both; send exactly one XIM_SYNC_REPLY for each synchronous commit, even if
  text decoding fails. Exercise the raw packets in the client regression,
  not only constructed Request values.
- The package directory names within `crates/gpui/` preserve fixture paths and the Apple
  shader generator's sibling lookup. Use the new package names in Cargo/CI
  and the new platform and renderer module names in log filters.

#### Regression coverage carried with this release

| Area | Failures covered by the upstream cases |
| --- | --- |
| Local image reads | Rejecting valid files, accepting oversized files, reading beyond the one-byte overflow probe, or opening non-regular files. |
| HTTP images | Overreading streamed bodies, rejecting an exact-limit body, reading despite an excessive Content-Length, reporting an unbounded error body instead of its first line, or omitting the timeout. |
| Glyphs and fonts | Treating non-glyph removal as glyph eviction, missing a clear, reporting a WGPU clear twice, reusing stale tiles or rerasterizing valid ones, and losing cached metrics or font refresh after registration. |
| Thread identity | Counting other threads' draws in a benchmark, or granting an Apple main-thread marker to a worker on first or cached lookup. |
| Wayland preedit | Shifting ASCII offsets, expanding a cursor, miscounting BMP, mixed-width or surrogate-pair text, or accepting mid-character, negative, inverted or out-of-bounds offsets. |
| DirectWrite | A change to the recorded Arabic combining-mark offset. This is a characterization of upstream placement, not a correction. |
| XIM | Incorrect short or long ISO-2022-JP decoding, GB2312 corruption, losing a Japanese-to-Chinese switch, misreading KS C 5601, or confusing Latin-1 and Latin-2 designations. |

### Previous integration: Longbridge 0.3.16

- Follow the GPUI Kit v0.13.0 release as a unit, including the registry platform
  facade and the extracted Direct3D renderer. The preceding baseline was
  0.3.12 (`d2a4fb6ded7c470be25d1541281da3882495b65b`). Use Rust 1.100.1
  for the upstream macros, Linux code and entity lease guards.
- Opening a window now returns a cancellable task. The shell waits for native
  construction before confirming an update or closing the bootstrap window.
  Tab detachment revalidates both the window registration and mount before
  publishing its handle. GPUI test-context construction remains synchronous.
- The blanket element conversion replaces product identity implementations.
  Glyph position edits retain upstream index ordering; reserved glyph capacity
  remains visible to the editor's bounded layout cache.
- Upstream curve binning, native view ordering and image reclamation replace
  the old triangle and image-frame paths. Preserve filter barriers, mutable
  texture ownership, queued partial writes, GPU completion, and the compact
  braille and prepared text operations across replay. The tiny upstream
  `GpuiTestColor.ttf` fixture is only referenced by font tests.
- macOS uses the view display link rather than retaining a drawable between
  ticks. Closing a window still cancels pending frames and pointer capture.

### Previous integration (November 2026)

- Apple text shaping moved from `gpui_macos/src/text_system.rs` to
  `gpui_apple/src/text_system.rs`; the letter-spacing and duplicate-font logging
  patches follow that implementation. Metal and CoreVideo use objc2 retained
  objects, including native video buffers supplied by the background player.
- The upstream executor-based animation clock replaces the equivalent local
  clock patch. Content-hash layout caching remains a local extension after its
  removal upstream and uses the new single-threaded cache ownership.
- Explicitly declared WebP images retain their single-frame contract; resource
  images still animate. The existing resource/declared-image regression covers
  pixels, delays and resized output, replacing upstream's conflicting new
  clipboard-animation expectation. Animation decoding keeps the local memory budget.
- macOS supports the new Metal display-link frame source while retaining the
  closed-window callback guards, accessibility-cycle cleanup, and lazy filter
  and path texture allocation.
- Linux GPU device requirements persist on the platform across the new
  headless/windowed connection lifecycle. WGPU 30 surface configuration follows
  upstream; device-loss recovery retains bounded, non-blocking retries and
  software adapters rather than introducing a render-thread sleep.
- `xim-ctext` and `zed-xim` are separately patched MIT dependencies. Compound
  text accepts both 7-bit and 8-bit Chinese/Korean segments without overflow.
  Malformed text returns `InvalidCompoundText`; synchronous commits are still
  acknowledged, and X11 retains the connection for subsequent valid input.
  Decoder tests and real client commit/preedit dispatch tests cover these paths.

## Renderer Baseline: No Blade

This vendor baseline does not contain the old Blade renderer, Blade shaders, or
the old Blade-specific Naga buffer-contract test. Do not replay any of the
previous `src/platform/blade/*`, `macos-blade`, or Blade WGSL patches. The
semantic Rust-to-shader layout contract is still mandatory and is migrated to
the WGPU backend below.

The renderer layout is now:

- Linux and FreeBSD: `gpui_wgpu`, using WGPU with Vulkan and GL backends;
- macOS: `gpui_macos` with the extracted `gpui_apple` Metal renderer;
- Windows: `gpui_windows` with `gpui_d3d11` owning graphics sessions, shaders and presentation;

The native WGPU path accepts `OXIDETERM_GPU_BACKEND=auto|vulkan|opengl|software`.
Software mode selects CPU adapters. On Linux, `OXIDETERM_DISPLAY_PROTOCOL=auto|wayland|x11`
selects the display protocol. If the requested protocol was not built in or its
display environment variable is unset or empty, GPUI uses automatic selection.

The CE-derived filter path includes `Style::filter`, `Style::backdrop_filter`,
`Filter` and `Window::paint_backdrop_filter`. This attribution does not cover
all window APIs or OxideTerm's terminal-specific post-processing.
Retain the style-to-scene and shader/backend behavior together, with the
community source attribution and license.

Public `Rgba` and `Hsla` use GPUI's native types and conversions so the
published macro crate and GPUI Kit share the same color API. Palette remains
an implementation detail of the retained CE `ColorExt` alpha-compositing
equations (`OneMinusSourceAlpha`, `SourceAlpha`);
it is no longer exported as the public color representation. `SceneHsla`
continues to encode the renderer's four-scalar shader layout.

### WGPU shader-transfer contract

`crates/gpui/gpui_wgpu/src/wgpu_renderer.rs` must not upload scene structures as raw
memory. Scene structures can contain Rust enums, booleans, private fields, or
padding that do not share WGSL's representation. Preserve these rules:

- every uniform and storage upload uses a `bytemuck::Pod` transfer structure;
- scene enums and booleans are converted to explicit `u32` values;
- reusable scratch vectors hold fully initialized storage-buffer instances;
- the generic storage-buffer writer accepts only `T: Pod` and performs the
  only typed-slice-to-byte conversion;
- Naga reflection recursively enumerates every structure reachable from a
  uniform or storage binding and checks every field offset, total size, and
  storage-array stride;
- the separate dual-source-blending shader is audited in addition to the base
  shader module.

`Background::shader_components` is a hidden, backend-facing decomposition that
lets renderer crates encode private background tags without inspecting enum
storage. New background variants must update that exhaustive conversion and
the shader encoding together.

The historical Blade blur struct is not copied because WGPU owns a different
`BlurParams` contract. Its replacement is the Naga size/offset audit against
the actual WGPU uniform.

## Local Patch Inventory

### Physical keyboard identity for terminal protocols

The terminal needs the key before GPUI normalizes it for shortcut matching.
`platform/native_key.rs` lends physical identity, layout levels, keypad and
lock state to synchronous keyboard callbacks. Nested dispatch restores the
outer value on return. No committed text or native event handle is retained.
Keep `Keystroke` equality, shortcut lookup and platform text composition separate.

`interactive.rs`, `window.rs` and `elements/div.rs` route physical modifier
transitions to opt-in listeners on the focused path. These events do not
participate in key bindings or replace aggregate modifier notifications.
macOS reuses the layout translation from `events.rs`; X11 and Wayland retain
XKB identity before keypad normalization; Web uses DOM code and lock state.
Windows carries the original virtual key, scan, enhanced bit, sided control
state and repeat count. Text composition stays on the normal IME path.
When refreshing GPUI, keep physical key-up paired with the corresponding
down even after Shift or Ctrl changes, and do not synthesize events on focus.

### Password input and paste ownership (#962)

- `gpui/src/platform.rs` and `gpui/src/window.rs`: keep
  `TextInputConfiguration::secure` independent of `accepts_text_input`. Refresh
  it on every rendered handler, even when several fields share one focus ID.
  Do not expose surrounding text or forward marked text in secure mode.
  Route native Ctrl+V (Cmd+V on macOS) and Shift+Insert to the focused
  secure handler's `paste` once, before application bindings. Keep normal
  keyboard input and menu paste available. `ClipboardItem::into_text`
  transfers a single string to the application for zeroizing disposal.
- `gpui_windows/src/events.rs`: cancel old composition and detach IMM for
  password entry without disabling WM_CHAR. Restore the default association
  for ordinary text fields.
- `gpui_macos/src/window.rs`: bypass the input context for secure keystrokes
  and balance Secure Event Input on key-window changes, field changes and close.
  Keep the native character (including Caps Lock) on key-down. Password owners
  can consume ordinary text during dispatch after shortcut matching; a consumed
  event must not also call `replace_text_in_range`. Keep the secure handler
  fallback for unconsumed characters and the existing modifier/editing routes.
- `gpui_macos/src/events.rs`: retain one keyboard layout per translated key
  event and reuse its unmodified or shifted text before command-layout mapping.
  Do not reuse the layout across events or translate special keys as text.
- `gpui_linux/src/linux/{x11,wayland}/{client,window}.rs`: bypass XIM before
  filtering, disable Wayland text-input-v3, skip local compose and ignore late
  transactions while the focused field is secure.
- `gpui_web/src/{ime_mirror,events,window}.rs` and the web-sys feature list:
  use a separate password input instead of mirroring the password in the
  textarea. Keep DOM clipboard events synchronous and ignore composition.
- Rebase check: with an IME active, switch between ordinary and masked fields
  sharing a focus handle. Verify direct typing, a single Unicode paste over
  a selection, no preedit or stale commit, and restored ordinary composition.
  Include the standalone unlock window without workspace key bindings.
  Check repeated characters, Caps Lock, Shift punctuation, Option and Cmd
  shortcuts, and changing layouts between keys. A masked SSH challenge must
  keep its echo-enabled prompts composable; lock-screen edits must repaint
  without waiting for the next caret blink.

### macOS Insert and function-key routing (#1028)

- `gpui_macos/src/events.rs`: normalize both AppKit Help and Insert to
  `insert`. Keep the existing menu equivalent and modifier normalization.
- `gpui_macos/src/window.rs`: outside composition, offer Insert and F1–F35
  to GPUI first. Some input methods consume these keys without invoking
  `doCommandBySelector:`. Unhandled events retain the normal AppKit fallback;
  never synthesize terminal bytes or replay an event consumed by the IME.
  Marked text still takes priority. Navigation, paging, deletion and Escape
  retain their candidate-window behavior even without marked text.
- Rebase check: keep the native event test (the test-only `NSGraphicsContext`
  feature exposes AppKit's key-event constructor). With Pinyin and ABC, verify
  a single Insert enters insert mode in remote Vim, Shift+Insert pastes once,
  Ctrl+Insert copies, and candidate navigation and cancellation still work.

### Native fullscreen exit failure delivery

The macOS window delegate posts the window-scoped
`MACOS_WINDOW_DID_FAIL_TO_EXIT_FULLSCREEN_NOTIFICATION` from GPUI's platform API
after releasing its native-state lock. Desktop presence uses it to cancel a deferred
hide and permit a later close attempt. AppKit's successful-exit notification remains
the only path that hides a window after leaving its fullscreen Space. The failure
event does not hide, close, or retry the window itself.

Every source file changed by OxideTerm should retain an English modification
notice near the top. The sections below define the behavior to preserve; line
numbers are intentionally omitted because upstream refreshes move code.

### Benchmark frame-cost reporting

`crates/gpui/gpui/src/app/bench_context.rs` extends renderer benchmark reports with the
platform presentation duration and final-frame scene primitive, GPU batch, and replay-operation
counts. Scene accounting runs after Criterion's timed iteration loop because walking the batch
iterator again is diagnostic work rather than product rendering. Preserve that separation so
terminal render benchmarks expose CPU draw, GPU submission, presentation, and scene-complexity
changes without measuring the reporter itself. `BenchAppContext::assert_no_rendered_frames`
supports idle benchmarks whose contract is the absence of draw and presentation events after
setup has settled. Named stage samples are merged only after a timed iterator returns, keeping
histogram aggregation outside the measurement while allowing product benchmarks to split their
own synchronous pipelines.

The benchmark platform uses a thread-local `ThreadedDispatcher`.
Terminal fixtures let the next-frame viewport update and resize debounce finish before
calibration; the warm-cache benchmark checks that its grid remains unchanged across measurement.
Compare performance only after both versions have settled at the same viewport and grid size.

### Pointer capture and Windows cursor recovery

`crates/gpui/gpui/src/window.rs` cancels logical pointer capture and application drag state when
a platform window loses focus or hover ownership. Native platforms may revoke capture without a
final mouse-up event, and retaining the old hitbox makes a text input remain globally hovered and
consume later clicks. `crates/gpui/gpui_windows/src/events.rs` immediately applies a changed
cursor handle to the currently hovered window while respecting cursor hiding, clears an unreleased
non-client caption press when the pointer leaves the window, and converts `WM_CAPTURECHANGED` or
`WM_CANCELMODE` into exactly one deferred mouse-up event. The deferred delivery is required because
Win32 can revoke capture re-entrantly while GPUI's input callback is borrowed. Every client mouse
move also reconciles the captured button against the authoritative Win32 message flags and emits a
missing mouse-up before the move when they disagree. Preserve all three parts: capture recovery
restores hit testing on every desktop backend, while the Windows updates prevent an I-beam, drag,
or pressed caption control from surviving native pointer ownership loss or a dropped release.

`Window::request_close` routes programmatic close controls through the same stored
`on_window_should_close` handler as an operating-system close event before marking the window for
removal. Client-decorated close buttons must use this request path so future unsaved-work or
close-to-background policies cannot be bypassed.

### DirectWrite shaped-face identity

`gpui_windows::TextRenderer::DrawGlyphRun` retains the font face supplied by
DirectWrite when registering a previously unseen fallback run. Glyph indices
must be rasterized against that same face, and each COM-identity cache key must
remain backed by an owned face reference. Family-name lookup is reserved for
requested fonts; it must not reconstruct a face for already-shaped glyphs.
The `windows_text_` regression checks retained face identity using
DirectWrite alone, without requiring a GPU or optional language font packs.

### Windows DirectX blur state restoration

`crates/gpui/gpui_d3d11/src/directx_renderer.rs` restores the scene batch constant buffer
after each completed blur composite. The blur shaders and ordinary scene vertex shaders both use
constant-buffer slot `b1`; leaving `BlurParams` bound makes primitives after a backdrop read an
invalid batch offset, so a modal backdrop can appear while its foreground panel is blank. Preserve
the restoration when changing blur passes or batch submission.

`gpui_d3d11/build.rs` compiles both stages of all twelve modules for debug and release
on Windows, including native video and the three filter passes. Non-Windows release
builders need matching precompiled shader objects via `GPUI_SHADERS_DIR`.

`D3D11Renderer::render_to_image` is available under either `cfg(test)` or
`test-support`. The renderer's own pixel tests compile in ordinary library test
builds, even when a test-name filter skips their execution.

### Native window movement, resizing, and ownership

Windows client-decorated windows perform eight-direction outer-frame hit testing instead of
leaving the left, right, and bottom resize targets at the system's minimal fallback width.
`gpui_windows::WindowsWindow` also implements the platform resize entry point and packs screen
coordinates into `WM_NCLBUTTONDOWN` according to the Win32 message contract. Floating windows are
owned by the active application window. Modal parents are disabled only after renderer and window
setup succeeds, and are restored if the final placement operation fails.

X11 and Wayland retain their native compositor move and resize protocols. Dialog and anchored-popup
ownership is added to the parent registry only after renderer and platform setup succeeds. Keep
registration at that commit boundary: registering earlier can leave a destroyed child recorded as
blocking, causing the parent window to reject all later input.

### Optional continuous Bézier corners

`crates/gpui/gpui/src/scene.rs` defines `CornerShape`, and
`crates/gpui/gpui/src/window.rs` exposes `Window::set_corner_shape`.
Circular corners remain the default. The application maps its persisted
`appearance.cornerStyle` setting to this window-local option for both main and
detached windows; the existing radius setting continues to control corner size.
Changing the shape invalidates cached element scenes. Equal-radius circles and
capsules retain their circular arcs in either mode.

Preserve the following parts together during framework refreshes:

- The continuous contour uses two mirrored cubic Bézier segments per corner,
  with zero curvature where they meet the straight edges. Metal, HLSL, and WGSL
  evaluate the same contour; ordinary circular distance calculations remain
  available through the default branch.
- Quads, shadows, polychrome sprites, backdrop filters, and filter boundaries
  carry an explicit `corner_shape` value (`0` circular, `1` continuous). Fills,
  equal- and unequal-width borders, image clipping, rounded subtree clipping,
  and blur compositing use that choice. Blurred shadows use a horizontal
  intersection of the same curve rather than the circular shadow formula.
- `gpui_apple/src/metal_renderer.rs`, `gpui_d3d11/src/directx_renderer.rs`, and
  `gpui_wgpu/src/wgpu_renderer.rs` pass the shape through their scene and blur
  uploads. Keep their corresponding shader declarations synchronized with the
  core structures and WGPU transfer structures.
- The quad transfer record is 176 bytes, including initialized padding; the
  fixed WebGL decoder in `gpui_wgpu/src/shaders_webgl.wgsl` consumes 11 texels per
  quad. Shadow and polychrome-sprite records reuse their former padding word.
  Blur uniforms are 96 bytes. Preserve the Naga offset/stride audits and WebGL
  decoder checks when changing these layouts.

`continuous_corners_preserve_circles_and_capsules` protects shape selection.
The Metal headless regression `corner_contours_match_across_paint_paths` checks
actual pixels for fills, rounded clips, images, sharp and blurred shadows, and
equal- and unequal-width borders. Settings persistence, the selector, and its
11 localized labels remain product-owned rather than framework APIs.

### Non-quad batch depth with equal-depth comparison

`crates/gpui/gpui_wgpu/src/wgpu_renderer.rs` uses `CompareFunction::GreaterEqual`
so isolated filter groups rendered with `depth_scale == 0` still draw at the cleared
depth. Under that comparison, non-`Quads` batches must use
`quad_depth(quad_cursor - 1, depth_scale)` (or `0.0` when no earlier quad exists)
instead of `quad_depth(quad_cursor, depth_scale)`: using the next quad's depth makes
earlier shadows, paths, and text sprites equal in depth to later opaque quads and
composite over them, and also makes a shadow equal in depth to the first quad at
its own order and composite over its own opaque background. The previous quad's
equal depth still passes over same-order quads under `GreaterEqual`. Keep this
depth rule paired with `GreaterEqual`; restoring strict `Greater` requires restoring
the original non-quad depth. Inset shadows are inserted after their element's background
(`Style::paint`), so they receive a later draw order than that background and
still pass over it with the previous-quad depth. The headless WGPU tests
`shadows_stay_behind_opaque_quads_at_the_same_draw_order`,
`non_quad_batches_respect_later_and_same_order_opaque_quads`, and
`inset_shadows_stay_visible_over_their_opaque_background` cover shadow
occlusion, non-quad bleed-through, and inset shadow visibility respectively.

### Transparent border-only quad overdraw

`crates/gpui/gpui/src/window.rs` limits transparent, border-only quads to four clipped
border regions before inserting them into the scene:

- the quad retains its original bounds, corner radii, border widths, and border style so the
  shader still evaluates rounded and dashed borders against the correct geometry;
- only each primitive's rectangular content mask is narrowed to one edge;
- the masks include one device pixel of antialiasing margin;
- opaque quads remain one primitive, and controls too small to contain a removable interior
  retain the original primitive;
- an existing ancestor content mask is intersected with every edge mask, and empty
  intersections are omitted.

OxideTerm has many large bordered panels. Rendering one transparent quad for each panel would
run the quad fragment shader across its entire transparent interior. Preserving the geometry
while excluding that interior reduces GPU overdraw without changing layout or border appearance.
The behavior is covered by tests for transparent and opaque quads and is an independent
implementation informed by `zed-industries/zed#61274`.

### Windows nested message-pump exit

`gpui_windows::WindowsPlatformInner::run_foreground_task` yields to paint and input after its
execution budget. If its message dispatcher receives `WM_QUIT`, it reposts that message with
its exit code and returns immediately so the main `GetMessageW` loop can terminate.
Queue-category filters such as `PM_QS_INPUT` are distinct from message-number ranges and need
not retrieve a pending quit; the forwarding regression test uses an unfiltered read. Native Windows regression tests cover frame-message coalescing, suppression
of in-draw animation wakeups, and propagation of the quit code to the main loop.

### Native Windows thread-pool dispatch — upstream, ownership gap

`crates/gpui/gpui_windows/src/dispatcher.rs` matches Zed 0.3.0. It uses
`TrySubmitThreadpoolCallback` with Win32 priorities and one-shot
`CreateThreadpoolTimer` timers. Only callbacks reconstruct the raw runnable.
Submission failure is logged; timer creation failure skips scheduling. Neither
failure path reconstructs the runnable. The earlier claim of local cleanup
does not apply. Review cancellation and awaiting tasks before changing this:
dropping a scheduled runnable can cancel a task whose result is still awaited.

### Re-entrant draw and element-arena lifetime

Windows can synchronously re-enter its window procedure while GPUI is drawing, including through
cross-thread messages and nested COM/OLE loops used by clipboard and drag-and-drop operations.
Zed 0.3.0 already supplies nested arena scopes, the App-validated clear
token and the Windows draw coordinator. OxideTerm adds reclamation of
underused arena chunks, coalesced redraw requests and deferred renderer
recovery. Keep these changes compatible with the upstream lifetime rules:

- `crates/gpui/gpui/src/arena.rs` counts active draw scopes. `clear` defers while any
  enclosing scope remains active, and `Drop` force-clears only when the arena itself is destroyed.
  Allocation bounds are checked in address space before a pointer is constructed, avoiding an
  out-of-bounds pointer on chunk spill.
- `crates/gpui/gpui/src/window.rs` enters and exits the App-owned arena scope for every draw.
  Scope teardown is a guard operation so normal return and panic unwinding both balance the
  nesting count. The resulting clear token validates the owning App before clearing.
- The generic `on_request_frame` callback rejects a request received while a GPUI draw is already
  on the current thread's stack. A deferred forced render remains pending across both re-entry
  and frame throttling.
- `crates/gpui/gpui_windows/src/events.rs`,
  `crates/gpui/gpui_windows/src/platform.rs`, and
  `crates/gpui/gpui_windows/src/window.rs` share one platform-owned draw coordinator across all
  windows. A nested Windows paint validates the update region to prevent a `WM_PAINT` busy loop;
  the existing vsync thread invalidates all windows again on the next tick. External redraw wakeups
  use one coalesced posted message per window so input-triggered redraws do not depend on
  low-priority `WM_PAINT`. Requests made during a coordinated draw do not post another message:
  the existing vsync provider invalidates windows for the next frame. Reposting from an animation
  callback would keep the posted-message queue nonempty and starve Win32 hardware input.
  Forced device-recovery renders remain pending until a draw acquires the coordinator.
- Synchronous draw helpers in `crates/gpui/gpui/src/app.rs`,
  `crates/gpui/gpui/src/app/test_app.rs`,
  `crates/gpui/gpui/src/app/test_context.rs`, and
  `crates/gpui/gpui/src/elements/div.rs` clear through the same App-validated token. Product
  benchmark and test helpers in `oxideterm-gpui-ui`, `oxideterm-gpui-editor`,
  `oxideterm-gpui-ide`, and `oxideterm-gpui-app` pass their App context through the same API.

Arena unit tests cover nested clear deferral and unbalanced scopes. A GPUI window test opens
a second window during the outer window's paint and proves that elements allocated before the
nested draw remain valid afterward. The Windows frame-request test checks that
requests yield during a draw. See `zed-industries/zed#60295` for context. Do not
reduce it to a window-local boolean because the safety invariant spans arena allocation, generic
frame dispatch, presentation, IME updates, and multiple windows.

### Bounded path animation and WGPU scene reuse

The terminal owns cursor appearance, motion settings and state. Starting and continuing
a trail require a focused pane, a visible active window and no reduced-motion request.
GPUI's `Window::paint_animated_path` reserves the whole nonempty mask even when the
geometry is clipped. It splits enclosing `paint_layer` groups: later primitives resume
bounds-based ordering rather than sharing the earlier layer order. Cached replay keeps
the reservation and reapplies parent transforms. Only callbacks surviving a redraw
step that frame; repainted owners supply fresh geometry instead. Returning `None` or
omitting the path releases the callback and prevents replay from restoring it.

WGPU retains commands for one solid animated triangle or two triangles sharing a full
edge with opposite interiors. The storage and WebGL transports use the same 144-byte
record. Filters, external surfaces and other meshes use the regular encoder. A single-
sample backdrop precedes the path and live foreground batches. Atlas allocation
generations protect both bundles; flushed texture content versions also invalidate
cached backdrop pixels. Resizing, a new paint, path removal or resource replacement
invalidates retention. Other native renderers use their existing path implementations.

### Window-local paint visibility

`PaintVisibility` (window/paint_visibility.rs) retains a small, static paint
group in its original draw order. A phase change requests one presentation
only if the visible window still owns that group. The caller owns the clock;
the handle does not subscribe to VSync or invalidate the view. Use it for
quads, static paths, glyphs, shadows and underlines, not hitboxes, filters,
native views, surfaces or animated primitives.

Keep the draw-order floors around the group, including on cached replay.
After sorting, the scene clips hidden primitives with empty masks and restores
their original masks when shown. Do not just skip batches: opaque quad passes
read the complete instance array, and path tile offsets span batches. Changing
masks invalidates retained WGPU path commands. The scene test
`retained_visibility_clips_only_the_overlay_after_replay` covers neighboring
quads and restoring the original clip on both fresh and replayed scenes.

### Paint segment replay

`window/paint_segments.rs` stores boundaries into the last painted scene,
not a second display list or a render target. Advance the window's paint epoch
when swapping frames, not on a present-only tick. A skipped draw, a changed
window, atlas, resource or glyph generation, scale, clip, opacity or segment
count invalidates the offsets. Replay re-inserts the original operations in
order, including prepared glyph and Braille batches, under the current layer.
Only use this for balanced, static paint. The caller validates geometry,
colors, text and interaction damage and keeps its own input handling live.
Images, callbacks, cursor visibility and animated paths stay outside segments.

Fully visible, unscaled monochrome or subpixel runs on one atlas texture
can share a conservative bounds-tree entry. The scene retains the first
instance index, remapped through the stable sort. Replay copies the contiguous
instances from the preceding scene and recomputes draw order. Mixed textures,
clipped runs, transforms and visibility groups use normal glyph insertion.
No second instance store, render target or platform shader changes are needed.

The terminal view's split-pane scene regression checks the actual clipped
underline and row paint/replay counts across hover, leave and text edits.

### Metal intermediate texture lifetime

`crates/gpui/gpui_apple/src/metal_renderer.rs` allocates its full-window intermediate
textures lazily. Preserve these lifecycle rules:

- updating the drawable size records the valid size and invalidates intermediates created for a
  previous size, but does not immediately allocate replacements;
- an ordinary scene renders directly to the drawable without path, scene-color, blur, or filter
  group intermediates;
- winding tiles need no path or multisample intermediates; the depth attachment follows the render target;
- the full-resolution scene-color target, half-resolution blur ping/pong targets, and bounded
  full-resolution filter-group targets are allocated together only when a scene contains a
  backdrop filter or content-filter boundary;
- headless rendering follows the same allocation and size-invalidation rules;
- `intermediate_textures_follow_scene_demand_and_resize` must continue to cover an ordinary
  scene, independent depth and filter allocation, resize invalidation, and recreation at the new
  size.

The reason for this patch is memory proportional to the drawable area. The previous lifecycle
created the path target, scene-color target, every filter-group target, and both blur targets
whenever the window size changed, including at initial window creation. Most terminal frames do
not use paths or filters, so those private Metal textures reserved substantial unified memory
while idle and amplified the per-window and per-session memory difference observed on macOS.
Allocation must therefore remain demand-driven; a vendor refresh must not restore eager creation
merely to simplify resize handling.

### macOS text-system feature

`crates/ui/oxideterm-gpui-platform/Cargo.toml` enables `font-kit` on the
registry facade `gpui_platform`, which forwards it to the local macOS backend.
Without it the backend constructs
`NoopTextSystem` on macOS: layout surfaces and SVG assets remain visible, but
all glyph-backed text and icons disappear.

### Compact terminal line paint cache

Terminal row caches retain `Arc<LineLayout>` rather than `ShapedLine`, whose
32-entry inline decoration storage is too large for hundreds of cached rows.
`crates/gpui/gpui/src/text_system/line.rs`, `scene.rs`, and `window.rs`
provide a separate `LinePaintCache` that retains prepared atlas tiles and
relative glyph bounds without putting decorations back into the layout cache.

The prepared batch key includes the atlas allocation identity, resource
generation, scale factor, line height, device-pixel phase, foreground
decorations, and subpixel mode. Preserve every component: omitting atlas
identity can reuse tiles after moving a pane between windows, while omitting
generation can replay tiles invalidated by device recovery. Prepared batches
must also remain one replay operation so GPUI view caching does not expand them
into persistent per-glyph paint operations. `LineLayout::paint_cached_in_current_layer` lets the
terminal group adjacent style runs under one row-scoped layer; callers must establish a bounded
layer before using it so draw ordering does not collapse across unrelated rows.

### Procedural braille strips

`scene.rs` and `window.rs` replay a run of braille strips as one operation
with live translation, clipping, opacity and tint. Scene inspection is available
to test-support as well as benchmarks. The three trailing words of the existing
quad record store eight Unicode masks (low byte first), then the base width,
extra-pixel bitset, height and square dot side as four bytes. A zero final word
selects ordinary quads. Preserve these words in `wgpu_renderer.rs` and the
WebGL decoder. Metal, HLSL and WGSL evaluate the same pixel-aligned pattern
in the quad fragment stage without glyph textures or an extra render pass.

### Scheduler-owned animation clock

Upstream `gpui` 0.3.0 already advances ordinary and spring
animations with the platform background executor's clock. Production platforms
still use monotonic wall time, while `TestAppContext` can advance the same clock
deterministically. Do not restore direct `Instant::now` or `Instant::elapsed`
calls in these element paths: doing so disconnects animation state from GPUI's
timer scheduler and makes retargeting, pause, and resume tests timing-dependent.

### Anonymous hover updates

Anonymous elements with hover styles in `src/elements/div.rs` retain the painted hover state
in their mouse listener and notify the owning view on transitions. Session Manager rows use
these elements without IDs. The regression checks their painted backgrounds when entering,
moving between, and leaving rows, including repeated movement without extra redraws inside a row.

`InteractiveElement::update_hover_style` lets menu action decorators refine or clear an
existing hover style. Keep the duplicate registration assertion on `hover` for callers that
do not explicitly compose styles.

### Windows page wheels and nested scroll ownership (#1013, #1014)

`gpui_windows/src/events.rs` (sibling package) keeps the Windows
`WHEEL_PAGESCROLL` sentinel separate from numeric line/character counts.
`src/interactive.rs` carries signed fractional detents in `ScrollDelta::Pages`.
Only a viewport can convert a page into pixels. Keep horizontal routing,
coalescing and the fallback for consumers without a viewport (one logical
step, e.g. zoom or a remote mouse report) when rebasing.

`src/elements/{div,uniform_list,list}.rs` resolve page steps against the
visible extent, leaving one complete row of overlap where possible.
Uniform lists supply the measured row height. A page is clamped at the
inner boundary; only a subsequent outward tick passes to the parent.
Use `prevent_default` on movement, not `stop_propagation`: menu dismissal
and anchor invalidation still observe the wheel. Pixel and line events
retain upstream behavior, including explicit application-level chaining.

On upgrade, check one-screen, numeric and disabled scrolling on Windows,
including fractional detents, nested lists and horizontal strips. Keyboard
navigation is scoped to product views, not a GPUI or terminal key binding.

### SVG font sources and character fallback

`crates/gpui/gpui/src/svg_renderer.rs` loads only the font asset paths returned
by `AssetSource::list("fonts")`. The application supplies JetBrainsMono and
MapleMono regular faces through `NativeAssets`; MapleMono uses the existing
decompression path. Do not restore hard-coded IBM Plex Sans or Lilex asset
requirements. Missing generic families resolve to available faces, while valid
system mappings remain intact. The enriched database is initialized once per
renderer and shared by its clones.

Emoji retain their platform-specific selection. Other missing characters search
available system and application faces with matching text metrics preferred,
preserving database order within each matching group. Previously tried
fonts and fonts without the requested glyph are excluded. Successful fallback
uses debug logging; asset listing/loading failures and usvg's unresolved-glyph
warnings remain visible.

`crates/gpui/gpui_apple/src/text_system.rs` logs successful PostScript-name
deduplication at debug level. Invalid-font and missing-required-glyph diagnostics
remain warnings.

### Apple CoreText fallback face identity

`gpui_apple/src/text_system.rs` indexes raster fonts by their retained Core
Graphics face, not their PostScript name or CoreText point size. A system font
and a bundled subset can share a name while assigning different IDs to the
same glyphs. The cache keeps the face CoreText selected so bounds and
rasterization interpret those IDs against the correct glyph table. Family
selection, fallback ordering, and OpenType shaping options are unchanged.
The macOS regression shapes through a data-backed fallback with two synthetic
same-name faces that swap glyph IDs. It also checks reuse at different sizes.

### Zero-area SVG paint semantics

`crates/gpui/gpui/src/window.rs` treats SVG bounds that become empty after device-pixel
snapping as a successful no-op before consulting the sprite atlas or SVG rasterizer. Product
layout transitions can intentionally collapse a clipping viewport to zero while its content
remains mounted, so an empty paint has no visible work and is not a renderer failure. Keep the
lower-level SVG rasterizer's strict positive-size invariant for direct callers; the no-op belongs
at the window paint boundary, where logical layout bounds have been snapped to device pixels.

### Bounded text and input lock lifetimes

Preserve the explicit temporary bindings that release internal locks before processing owned
results or entering later dispatch work:

- `crates/gpui/gpui_apple/src/text_system.rs` releases the font database read lock before
  extending the family-name result;
- `crates/gpui/gpui_macos/src/window.rs` releases the window-state lock before returning from
  the input method command branches;
- `crates/gpui/gpui/src/text_system/line_layout.rs` releases the previous-frame cache lock
  before promoting a cached line or shaping a replacement.

These are semantic lock-scope safeguards migrated from the previous GPUI vendor tree. Do not
collapse the bindings back into `if let` scrutinee temporaries during cleanup.

### macOS frame callbacks during window teardown

`crates/gpui/gpui_macos/src/window.rs` marks the window closed and disposes of its
frame source before renderer destruction or asynchronous AppKit close. The native close
entry point also stops the frame source immediately. Display-link startup must reject
closed windows.

Display-link ticks, layer redraws, and synchronous activation redraws share a callback
runner that checks closure before and after invoking application code. A callback may
remove its own window: in that case, discard it and do not access the renderer or restart
the frame source. Deferred activation work follows the same closed-window boundary.
Regression tests cover closure during a frame, release of callback captures, late frame
delivery, and continued callback reuse for an open window.

Preserve these teardown boundaries across vendor refreshes (see #599).

### Windows DirectWrite callback and glyph readback safety

In `crates/gpui/gpui_windows/src/direct_write.rs`, Zed 0.3.0 already passes
a mutable renderer context to `IDWriteTextLayout::Draw` using `&raw mut`
and reads glyph arrays through `slice_from_nullable`. The current color
glyph path builds a `ColorGlyphBitmap`; the old staging-texture unmap note
does not describe that code.

OxideTerm's change is the retained shaping face. The cache maps a COM
identity address to a font ID. On a miss, `FontInfo::from_shaping_face`
stores the callback face in the text system's font collection instead of
looking it up again by name. This keeps the face alive and ensures that
fallback glyph IDs refer to the face that produced them.

### DynamicTexture and renderer resource generations

OxideTerm remote desktop requires one stable mutable BGRA framebuffer instead
of rebuilding many immutable `RenderImage` tiles.

Core changes:

- `crates/gpui/gpui/src/assets.rs`
  - defines `DynamicTextureId`, hidden `DynamicTextureParams`, and
    `DynamicTexture` with a stable identity and fixed device-pixel size;
- `crates/gpui/gpui/src/platform.rs`
  - adds `AtlasKey::DynamicTexture` as a polychrome atlas entry;
  - adds `PlatformAtlas::update` for relative dirty-region uploads;
  - adds `TextureDraw` and `PlatformAtlas::draw_texture` for ordered copies
    and opaque fills of dedicated dynamic textures. Validate source and destination,
    use a separate scratch texture for overlaps, and keep later pixel uploads
    ordered after GPU writes. An unsupported edit must return an error so the
    caller can restore its current backing rather than replaying a partial scroll;
  - adds `PlatformAtlas::resource_generation` for GPU-resource invalidation;
- `crates/gpui/gpui/src/window.rs`
  - validates positive dimensions, bounds, overflow, and exact four-byte BGRA
    upload length;
  - exposes `update_dynamic_texture`, `paint_dynamic_texture`,
    `drop_dynamic_texture`, and `renderer_resource_generation`;
  - records the atlas generation used by every rendered scene, forces a full
    repaint after a generation change, and refuses to present a stale scene;
  - creates a blank stable atlas entry when an update precedes first paint;
- `crates/gpui/gpui/src/platform/test/window.rs`
  - records dynamic texture allocations and uploads in the test atlas;
  - exposes a controllable test resource generation.

The public upload contract is strict:

- the texture size and update size are expressed in device pixels;
- bytes are tightly packed BGRA, four bytes per pixel;
- update bounds are relative to the dynamic texture origin;
- the region must fit entirely inside the texture;
- the byte length must equal `width * height * 4`;
- a dynamic texture has a dedicated backend allocation and is painted as one
  polychrome sprite.

Backend changes:

- `crates/gpui/gpui_wgpu/src/wgpu_atlas.rs`
  - uses exact-size dedicated WGPU allocations for dynamic textures;
  - queues and validates sub-region uploads;
  - advances `resource_generation` whenever atlas resources are invalidated,
    including device recovery;
- `crates/gpui/gpui_apple/src/metal_atlas.rs`
  - uses exact-size dedicated Metal textures and relative region uploads;
  - currently returns generation `0` because the Metal atlas is not recreated
    by the current backend;
- `crates/gpui/gpui_d3d11/src/directx_atlas.rs`
  - uses exact-size dedicated Direct3D textures and `UpdateSubresource`-style
    relative region uploads;
  - clears ordinary and dynamic atlas resources through one reset path on
    device loss and advances `resource_generation` exactly once per reset;
- `crates/gpui/gpui/src/platform/test/window.rs`
  - provides the deterministic headless implementation used by GPUI tests.

Any future backend that replaces or clears resources behind a stable
`DynamicTexture` identity must advance `resource_generation`. Returning `0` is
valid only when the backend does not expose such replacement through this
contract. A refresh must not silently turn a real reset into a permanent
generation of zero.

### WGPU backend selection and recovery

The locally patched WGPU path carries OxideTerm-specific VM and recovery behavior:

- `crates/gpui/gpui_wgpu/src/wgpu_context.rs`
  - recognizes the case-insensitive
    `OXIDETERM_GPU_BACKEND=auto|vulkan|opengl` contract and safely falls back
    to auto after warning about an invalid value;
  - recognizes `OXIDETERM_GPU_DEVICE_ID` as an optional four-digit hexadecimal
    PCI device override and ignores an invalid value after reporting it;
  - keeps auto mode ordered across Vulkan and GL and permits CPU adapters as
    the final fallback;
  - ranks explicit device, compositor match, device type, and backend in a
    deterministic order;
  - tests real surface configuration before accepting an adapter;
- `crates/gpui/gpui_wgpu/src/wgpu_renderer.rs`
  - coordinates device recovery across windows;
  - uses exponential retry backoff from 100 milliseconds to 5 seconds without
    sleeping on the render thread;
  - stops after 12 consecutive failures and emits one actionable terminal
    diagnostic instead of retrying forever;
  - clears recoverable frame resources without terminating the application;
  - recreates resources transactionally and notifies the atlas only after a
    replacement context succeeds;
- `crates/gpui/gpui_wgpu/src/gpui_renderer_wgpu.rs`
  - exports the recovery status contract consumed by platform render loops;
- `crates/gpui/gpui_linux/src/linux/wayland/client.rs`,
  `crates/gpui/gpui_linux/src/linux/x11/client.rs`, and
  `crates/gpui/gpui_windows/src/window.rs`
  - initialize the shared WGPU context and recovery state through the
    OxideTerm recovery-aware context wrapper;
- `crates/gpui/gpui_linux/src/linux/wayland/window.rs` and
  `crates/gpui/gpui_linux/src/linux/x11/window.rs`
  - request another frame after recovered or deferred attempts and stop the
    automatic frame loop after terminal recovery exhaustion;
- `crates/gpui/gpui_wgpu/src/wgpu_atlas.rs`
  - drops stale uploads and advances the renderer resource generation when the
    WGPU resources are cleared or replaced.

Do not restore the old hard-coded `ZED_DEVICE_ID` environment-variable
contract. The product-facing names are intentionally scoped to OxideTerm.

Inherited diagnostic controls were not all product-renamed in the previous
source. Both that source and the migration target retain `ZED_HEADLESS`,
`ZED_MEASUREMENTS`, and `ZED_ALLOW_ROOT`. Keep the implemented names;
do not add OxideTerm aliases or remove inherited behavior merely to match the
previous ledger's inaccurate description. Renderer-specific OxideTerm GPU
selection and font support overrides remain separate local contracts.

### Linux display-backend startup selection

The previous ledger incorrectly claimed a Wayland-initialization fallback to
X11. The original code and the target select one backend in
`gpui_linux/src/linux.rs`; choosing Wayland calls `WaylandClient::new()`
without an initialization-error fallback to X11. This migration preserves the
implemented selection behavior. It does not implement the previously described
fallback or claim that a missing Wayland global is recovered through X11.
Any future startup fallback is a separate behavioral change requiring native
evidence and an explicit patch.

### Linux file picker without a desktop portal

`gpui_linux/src/linux/platform.rs` keeps the XDG FileChooser portal first. A
missing portal, missing FileChooser interface/backend (common on minimal window
managers such as i3 under `xdg-desktop-portal` 1.18+), or a D-Bus
transport/activation failure falls back to Zenity, KDialog, then YAD, in the
active graphical session, continuing to the next tool if an installed fallback
fails to launch or exits with an error. Zenity receives the prompt via `--title`
rather than `--ok-label` because `--file-selection` rejects `--ok-label`, and
both portals and fallbacks omit hardcoded English titles when no prompt is
supplied so dialogs follow the active system locale. A cancelled or dismissed dialog ends the request. KDialog is skipped for
multiple-folder selection because its directory picker returns only one path.

### Linux fonts on minimal desktops

`gpui/src/text_system.rs` tries Liberation Sans and locally available CJK
families after the upstream Latin defaults. This lets GPUI resolve fonts on
desktops that ship Noto Sans CJK SC, Source Han Sans, WenQuanYi, or Droid Sans
Fallback but lack the upstream families.

### Linux client-side window frames (#1007)

Thanks to [hotime](https://github.com/AnalyseDeCircuit/oxideterm/issues/1007)
for the reference patch, screenshots and visual checks on deepin 25, UOS 25
and Ubuntu 24.04, and for the [title bar switch reproducer and size fix](https://github.com/AnalyseDeCircuit/oxideterm/issues/1007#issuecomment-7993535783).

Linux workspaces opt into visible startup bounds with
`WindowOptions::initial_client_inset`. Other callers keep GPUI's outer-bounds
contract. The workspace saves the floating inner rectangle, not a tiled size
or the transparent shadow. Main and detached windows share the same frame:
theme radius and border, two shadows, and resize bands straddling visible
edges. A maximized or fullscreen window bypasses the frame and rounded clip.
The effective decoration mode controls alpha, including asynchronous overrides.

- X11 expands only supported client frames, using the same device-pixel
  rounding as `_GTK_FRAME_EXTENTS`. Publish extents before mapping and clear
  them when switching to system decorations. Intersect each monitor with
  the current virtual desktop's `_NET_WORKAREA`, falling back to monitor bounds.
  On a live switch, recover the visible size from the old extents before
  publishing the new ones. Resize only floating windows, even when the old
  server-side frame hides tiling flags from the application.
- Wayland converts the visible size once at initial xdg configure, after
  decoration negotiation. Suppress tiled margins in both the reported inner
  size and xdg geometry. Never persist a surface-local shadow offset as a
  global position. For live switches, wait for the compositor's decoration
  decision and apply it with the corresponding xdg surface configure. Convert
  the floating restore size once; do not resize constrained windows to it.

When updating GPUI, check repeated floating-window restores at fractional
scale, partial tiling, maximize/restore, and switching title bars on both
backends. Check all eight resize targets on a detached tab as well.

### Wayland window-state restoration

`gpui_linux/src/linux/wayland/window.rs` preserves the application's saved outer
size on the first floating-window configure, using `FrameLoop::Unconfigured`
to identify startup. Later interactive resizes use the compositor's dimensions
and decoration insets; maximized, fullscreen, and tiled windows retain the
compositor's sizing authority. Popup and layer-shell surfaces must not receive
the startup-size override.

Maximized/fullscreen transitions notify GPUI's bounds observer even when the
pixel size is unchanged or an interactive resize is throttled. Release window
state and callback borrows before invoking application callbacks.

Keep these behaviors when refreshing the vendor code: losing the initial-size
override regressed the earlier #456 fix in #597. The configure-size tests cover
startup suggestions, unspecified sizes, unmaximize, ordinary resize, and
compositor-constrained windows.

### Hidden system cursor

Remote desktop must be able to hide the local system pointer while painting a
remote cursor. Preserve `CursorStyle::None` across the full platform split:

- `crates/gpui/gpui/src/platform.rs` defines the public variant;
- `crates/gpui/gpui/src/window.rs` exposes the resolved cursor under the
  test-support feature so product interaction tests observe the painted result;
- `crates/gpui/gpui_linux/src/linux/wayland.rs` and
  `crates/gpui/gpui_linux/src/linux/wayland/client.rs` preserve explicit hiding
  across Wayland pointer events: apply a null cursor surface with the latest
  pointer-enter serial on style changes, entry, and restoration after a temporary hide;
- `crates/gpui/gpui_linux/src/linux/x11/client.rs` uses the cached transparent X11
  cursor with an explicitly cleared one-bit mask for both explicit and temporary hiding;
- `crates/gpui/gpui_linux/src/linux/platform.rs` rejects accidental generic mapping
  after the Linux clients have handled the variant;
- `crates/gpui/gpui_macos/src/window.rs` registers a cached transparent
  `NSCursor` in the view's cursor rect so mouse motion does not reveal an arrow;
- `crates/gpui/gpui_windows/src/util.rs` maps the variant to a null Win32 cursor
  handle; `gpui_windows/src/events.rs` applies that handle and returns TRUE
  for a handled `WM_SETCURSOR`, leaving native resize borders to Windows.

### Relative mouse capture for remote desktop

Remote desktop pointers that are driven by the server need unaccelerated motion
while the local cursor stays anchored. Preserve the whole chain, because the
platform layers can only see platform-local motion once the core type carries
it:

- `crates/gpui/gpui/src/platform.rs` adds `PlatformMouseCapture` and the
  `PlatformWindow::capture_relative_mouse` default that fails on backends
  without support;
- `crates/gpui/gpui/src/window.rs` forwards `Window::capture_relative_mouse`
  to the platform window;
- `crates/gpui/gpui/src/interactive.rs` adds
  `MouseMoveEvent::relative_delta`, an `Option<Point<Pixels>>` that is only
  populated by a captured backend; macOS reports `NSEvent` deltas for dragged
  and moved events regardless of capture, so consumers must gate on their own
  capture state instead of the option;
- `crates/gpui/gpui_macos/src/window.rs` associates the cursor with the
  AppKit window during capture, returns an owned guard that restores it, and
  releases on key-window loss, close, and teardown;
- `crates/gpui/gpui_windows/src/events.rs` switches to anchor-warped motion
  and `relative_delta` dispatch, and releases on window deactivation, while
  `crates/gpui/gpui_windows/src/window.rs` owns the cursor/position rollback;
- `crates/gpui/gpui_linux/src/linux/wayland/client.rs` binds
  `zwp_relative_pointer_manager_v1` and `zwp_pointer_constraints_v1`, reports
  `RelativeMotion` deltas as `MouseMoveEvent`, and releases on pointer leave and
  capture drop;
- `crates/gpui/gpui_linux/src/linux/x11/client.rs` grabs the pointer into a
  one-pixel input-only confinement window and converts XI2 `RawMotion` deltas,
  releasing on focus loss, window teardown, and capture drop.

Capture is a consumer-owned lease: dropping the returned guard must release the
grab, and the app layer must never enter server-relative pointer mode before the
platform reports an active capture.

### Virtual GPU metadata

OxideTerm render policy must distinguish virtual adapters from CPU software
rasterizers and physical GPUs.

- `crates/gpui/gpui/src/gpui.rs` adds the serde-defaulted
  `GpuSpecs::is_virtual_gpu` field;
- `crates/gpui/gpui_wgpu/src/wgpu_renderer.rs` maps WGPU
  `DeviceType::VirtualGpu` directly;
- `crates/gpui/gpui_d3d11/src/directx_renderer.rs` recognizes the maintained PCI
  vendor ID set for common hypervisor adapters;
- `crates/ui/oxideterm-gpui-platform/src/rendering.rs` converts the metadata into
  product render-policy input;
- `crates/ui/oxideterm-render-policy/src/lib.rs` maps `VirtualGpu` to the low-power
  automatic policy rather than treating it as software emulation.

Do not infer virtual status from a device-name substring in product code. Add a
well-scoped backend detector and a focused test when a new backend needs virtual
adapter classification.

### UniformList overscan

`crates/gpui/gpui/src/elements/uniform_list.rs` adds `with_overscan` and expands the
visible range by a bounded number of rows on both sides. The default is zero,
which preserves upstream behavior. Keep the clamping and edge-range unit test;
this patch prevents empty edges during fast scrolling without changing the
list's ownership of scrolling.

### Timer, Instant, and Corner compatibility exports

`crates/gpui/gpui/src/gpui.rs` temporarily re-exports:

- `smol::Timer` as `gpui::Timer` on non-`wasm` targets (`#[cfg(not(target_family = "wasm"))]`) for existing asynchronous delays; the `smol` dependency is gated to `not(target_family = "wasm")` so `gpui` does not pull `async-io` / `errno` into `wasm32-unknown-unknown` builds;
- `geometry::Anchor` as `gpui::Corner` for existing anchored overlays.

`crates/gpui/gpui/src/executor.rs` also re-exports `gpui_scheduler::Instant` as `gpui::Instant` so cross-platform UI crates can name the return type of `BackgroundExecutor::now()` on both native (`std::time::Instant`) and `wasm` (`web_time::Instant`). `crates/gpui/gpui/src/gpu_submission.rs` uses `gpui_scheduler::Instant` for the same reason, and `crates/gpui/gpui_wgpu/src/wgpu_renderer.rs` gates its native `std::thread::spawn` submission-polling loop to `not(target_family = "wasm")`.

The `Timer` and `Corner` aliases are migration compatibility layers, not new GPUI abstractions.
Remove either alias only after all OxideTerm call sites have moved to the
GPUI API and the full workspace builds without it.

### Web platform (`gpui_web`) compatibility

`crates/gpui/gpui_web` adapts the upstream `gpui_platform_web` 0.3.0 backend to OxideTerm's local `gpui` extensions and stable single-threaded WASM builds:

- `src/text_system.rs` forwards `FontRun.letter_spacing` when mapping canvas fallback runs to the underlying `CosmicTextSystem`;
- `src/platform.rs` maps `CursorStyle::None` to CSS `"none"`;
- `Cargo.toml` activates `parking_lot/nightly` under the `multithreaded` feature rather than unconditionally on `wasm`, so single-threaded `--no-default-features` WASM builds compile on stable Rust while `multithreaded` preserves upstream's behavior.

## Product-Owned Remote Desktop Integration

Remote desktop behavior belongs to OxideTerm product crates and must not be
moved into the vendored GPUI crates:

- `crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs`
  - owns the CPU BGRA framebuffer, stable `DynamicTexture`, dirty rectangles,
    upload sequencing, and retired-texture collection;
  - keeps the remote protocol's texture generation separate from the renderer
    resource generation;
  - schedules one full-frame re-upload when the renderer resource generation
    changes, confirms it only after a successful upload, and retries failures;
- `crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs`
  - reads `Window::renderer_resource_generation`, drains uploads during paint,
    updates dirty regions, and paints one dynamic texture;
  - registers `CursorStyle::None` on the framebuffer hitbox when the remote
    cursor replaces the local pointer, leaving letterbox margins unchanged;
- `crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs`
  - drops retired or session-owned dynamic textures during reconnect,
    replacement, failure, disconnect, and close paths.

Cursor images remain ordinary immutable images. Only the changing desktop
framebuffer uses `DynamicTexture`.

## Refresh Procedure

Refresh only in an isolated migration branch or worktree.

1. Select the standalone GPUI release and obtain the eight pristine registry
   archives. Verify their registry checksums and archive VCS metadata before importing.
2. Update only the eight recorded local patch directories. Keep other package
   dependencies registry-resolved; do not import unrelated application crates,
   examples, product font assets, Blade code, or an assumed fixed dependency closure.
3. Reconcile each local patch above with the candidate source and preserve
   GPUI-CE attribution for carried community features. Record a verified
   upstream equivalent instead of silently losing a product contract.
4. Review WGPU, Metal, Direct3D, headless atlas, and cursor behavior independently.
   A core trait change does not prove all native backends implement it.
5. Adapt product API calls in product crates. Keep remote desktop framebuffer
   ownership outside the framework and verify stable dynamic texture identity.
6. Resolve Cargo.lock, refresh legal notices and package checks, and run the
   relevant framework, product, and target-native validations.
7. Inspect the final diff against both the previous vendor snapshot and the
   pristine registry source. Record actual validation results separately from
   the intended patch inventory.

## Verification

Verify package metadata, root patch mappings, locked local resolutions, and
license copies:

```sh
python3 scripts/quality/verify_gpui_vendor.py
python3 scripts/quality/verify_gpui_vendor.py --registry-archives /path/to/pristine-archives
```

The archive directory contains `<package-name>.crate` files for the eight listed
packages. This mode also checks the path and change type of every file in
the [inventory](./UPSTREAM_DIFF.md) against the archives. Review attribution
and behavioral changes manually even if the file list stays the same.
The optional `--gpui-ce-checkout` argument verifies the retained
historical root and Apache licenses against the recorded CE commit.

```sh
cargo fmt --check
cargo check --locked -p gpui_renderer_wgpu --tests
cargo test --locked -p zed-xim-ctext --lib
cargo test --locked -p zed-xim --features x11rb-client --lib
cargo test --locked -p gpui --lib
cargo test --locked -p gpui_renderer_wgpu --lib
cargo check --locked -p oxideterm-gpui-app
cargo test --locked -p oxideterm-gpui-remote-desktop --lib
cargo test --locked -p oxideterm-render-policy --lib
git diff --check
```

Run platform backends on their matching host: `gpui_platform_macos` on macOS,
`gpui_platform_windows` on Windows, and `gpui_platform_linux` with its configured
display dependencies on Linux or FreeBSD. For #1028, run
`cargo test --locked -p gpui_platform_macos --features test-support --lib -- ime_priority`
so GPUI and the Apple renderer expose their test APIs. Verify notices with
`python3 scripts/release/generate_third_party_notices.py --check` and the native
packaging helper suites.

The remote desktop regression suite must prove full-frame creation, dirty-region
application, texture identity reuse, renderer-generation full refresh, retry
after upload failure, and texture retirement. VM qualification remains a
separate runtime gate: exercise Vulkan and OpenGL fallback on representative
VMware, VirtualBox, Hyper-V, and QEMU/virtio configurations. Compilation alone
does not verify driver compatibility.

### Continuous-corner validation — 2026-11-03

Passed on macOS: application compilation with `cargo check`, settings
serialization/default checks, circle/capsule preservation, Metal shader
compilation and headless pixel regression, the WGPU test suite including
Naga/WebGL transfer checks, and the 11-locale audit. The Metal output was also
visually inspected without launching another application instance.

Windows Rust/HLSL compilation, native Windows/Linux rendering, and interactive
application acceptance remain pending. Run those checks on the matching hosts
before marking the patch platform-qualified.
