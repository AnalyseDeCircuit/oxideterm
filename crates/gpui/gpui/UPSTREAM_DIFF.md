# GPUI 0.3.0 source inventory

Compare the eight Zed packages in [UPSTREAM_BASELINE.toml](UPSTREAM_BASELINE.toml)
against their pristine crates.io archives, not against the last OxideTerm
commit or the old Longbridge tree. Paths below are relative to `crates/gpui/`.
See the [patch ledger](OXIDETERM_PATCHES.md) for behavior and refresh instructions.

The core, macOS, Windows and Linux manifests inherit AccessKit dependencies
from the workspace so each native adapter uses the same tree types as GPUI.

## How to read the comparison

- **Changed**, **Added** and **Omitted** refer to byte differences, local-only
  files and archive-only files. Across `src/`, 100 published files differ,
  20 files are local additions (including two font fixtures), and none are
  missing. Manifests, build scripts and other non-example files are listed
  separately from that count in the same tables.
- **Local** identifies a contract maintained in OxideTerm, not authorship
  of the entire file. **Integration** covers package wiring, fixtures and
  consumers of modified APIs. **Compatibility** marks an API or build constraint.
  **Mixed** files need a per-hunk review. **Review** means the difference is
  real but its origin or continued necessity has not been established.
- **CE** marks specific code also present in the
  [GPUI-CE snapshot](https://github.com/gpui-ce/gpui-ce/tree/9949f8b2d27bb1d6dbc1efe90be039634cf1fb6b/crates).
  The old OxideTerm import combined several sources. Its presence alone
  does not establish CE origin. Preserve the historical license and notices.
- **Upstream** behavior can occur in a modified file. Zed already supplies
  window controls, nested arena scopes, the Windows draw coordinator and
  the scheduler animation clock. Keep the local redraw pacing and arena
  reclamation distinct from those upstream features.
- **Not carried as described in older notes:** the Windows dispatcher and
  virtual list match Zed byte for byte. See the ledger for outstanding
  [raw task ownership](OXIDETERM_PATCHES.md#native-windows-thread-pool-dispatch--upstream-ownership-gap)
  and [nested scrolling](OXIDETERM_PATCHES.md#nested-scroll-ownership--behavior-to-recheck)
  questions. Neither is a reason to reapply an entire old file.
- **Persistent names:** the CE-derived Linux keyring API defaults to the
  label `gpui-ce`. It participates in credential lookup, storage and deletion.
  A directory rename is not a credential migration. The `gpui-preview`
  release channel is likewise unrelated to the source directory.

The comparison excludes the reorganized `examples/` tree, Cargo publication
metadata (`.cargo_vcs_info.json`, `Cargo.lock`, `Cargo.toml.orig`), this inventory,
the baseline, the patch ledger and the retained CE root license. The three
MIT-licensed XIM packages have their own provenance in the ledger and are
not Zed GPUI archive entries.

Run `python3 scripts/quality/verify_gpui_vendor.py --registry-archives DIR`
with one `<package-name>.crate` per package. This checks paths and change
types, not the meaning of a diff. Update the notes when changes within an
already modified file affect its maintenance contract.

## gpui

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui/Cargo.toml` | Changed | Integration: private package, decoder, hashlink, test targets and native-only dependencies |
| `gpui/src/app.rs` | Changed | Mixed: activation policy, URL callbacks, entity ownership and platform services |
| `gpui/src/app/bench_context.rs` | Changed | Local: frame costs, presentation and benchmark stage reporting |
| `gpui/src/app/context.rs` | Changed | Review: event forwarding and mutable App borrowing |
| `gpui/src/app/headless_app_context.rs` | Changed | Integration: HTTP client path for headless contexts |
| `gpui/src/app/test_app.rs` | Changed | Integration: test HTTP and relative motion data |
| `gpui/src/app/test_context.rs` | Changed | Integration: test HTTP and relative motion data |
| `gpui/src/app/visual_test_context.rs` | Changed | Integration: test HTTP and relative motion data |
| `gpui/src/arena.rs` | Changed | Local: reclaim transient chunks after low demand; scope nesting is upstream |
| `gpui/src/asset_cache.rs` | Changed | Local: encoded and rotated image resources |
| `gpui/src/assets.rs` | Changed | Local: reloadable uploads, dynamic textures and video ownership |
| `gpui/src/bounds_tree.rs` | Changed | Local: batch ordering across filter groups |
| `gpui/src/color.rs` | Changed | CE: ColorExt compositing; public Rgba and Hsla are upstream |
| `gpui/src/debug_overlay.rs` | Changed | Integration: scene color and corner fields |
| `gpui/src/element.rs` | Changed | Mixed: typed child element builders and arena-backed element data |
| `gpui/src/elements/animation.rs` | Changed | Upstream: scheduler clock and borrowed element state; local explanatory comment |
| `gpui/src/elements/canvas.rs` | Changed | Upstream: arena-backed canvas callbacks (#778) |
| `gpui/src/elements/div.rs` | Changed | Mixed: arena storage, lazy listeners, anonymous hover and style transitions; see scroll gap |
| `gpui/src/elements/image_cache.rs` | Changed | Mixed: sized cache entries, retention policy and borrowed state |
| `gpui/src/elements/image_cache/bounded.rs` | Added | Local: bounded per-window image retention |
| `gpui/src/elements/img.rs` | Changed | Mixed: arena data, borrowed playback state, image sizing, rotation and remote reads |
| `gpui/src/elements/img/animation.rs` | Added | Local: animation input ownership |
| `gpui/src/elements/img/decoded_size.rs` | Added | Local: animation size accounting |
| `gpui/src/elements/img/sized.rs` | Added | Local: size-aware source probing and decoding |
| `gpui/src/elements/surface.rs` | Changed | Integration: video surface ownership and texture sources |
| `gpui/src/elements/svg.rs` | Changed | Mixed: arena-backed interactivity and animated sprite selection |
| `gpui/src/elements/text.rs` | Changed | Mixed: borrowed interaction state, text transformation and byte offsets |
| `gpui/src/elements/uniform_list.rs` | Changed | Mixed: arena-backed interactivity, configurable overscan and visible range expansion |
| `gpui/src/executor.rs` | Changed | Compatibility: scheduler Instant re-export and HTTP client path |
| `gpui/src/geometry.rs` | Changed | Review: pixel comparisons and arithmetic |
| `gpui/src/gpu_submission.rs` | Added | Local: upload completion, failure and timing |
| `gpui/src/gpui.rs` | Changed | Compatibility: Corner and native Timer; local virtual GPU metadata |
| `gpui/src/interactive.rs` | Changed | Mixed: browser drops and relative motion |
| `gpui/src/key_dispatch.rs` | Changed | Upstream: IME shortcut dispatch coverage (#511) |
| `gpui/src/keymap.rs` | Changed | Integration: expose binding collections |
| `gpui/src/keymap/binding.rs` | Changed | Review: explicit modifier parsing API |
| `gpui/src/keymap/collection.rs` | Added | CE: action binding collections |
| `gpui/src/lerp.rs` | Added | CE: interpolation support |
| `gpui/src/path_builder.rs` | Changed | Local: translated and pivoted paths |
| `gpui/src/platform.rs` | Changed | Mixed: secure input, display metrics, capture and platform services |
| `gpui/src/platform/keystroke.rs` | Changed | Review: keystroke parsing API |
| `gpui/src/platform/native_key.rs` | Added | Local: scoped physical key identity and Windows key fields |
| `gpui/src/platform/test/window.rs` | Changed | Local: atlas state and update tracking for tests |
| `gpui/src/profiler.rs` | Changed | Review: trace serialization in tests and cold path helper |
| `gpui/src/profiler/actions.rs` | Changed | Integration: profiler cold path calls |
| `gpui/src/randomized_element_tree.rs` | Changed | Integration: scene colors and randomized rendering checks |
| `gpui/src/scene.rs` | Changed | Mixed: flat layer replay, filter ordering, prepared glyphs, corner shapes and braille |
| `gpui/src/scene/benchmarks.rs` | Added | Local: prepared glyph batch fixtures |
| `gpui/src/spring.rs` | Changed | Review: hue interpolation across wraparound |
| `gpui/src/style.rs` | Changed | Mixed: CE filters and local terminal post-processing |
| `gpui/src/styled.rs` | Changed | Mixed: filter and style builders |
| `gpui/src/svg_renderer.rs` | Changed | Local: SVG font selection and fallback |
| `gpui/src/text_system.rs` | Changed | Mixed: bounded caches, font generation, late registration and glyph preparation |
| `gpui/src/text_system/line.rs` | Changed | Local: prepared line painting and generation checks |
| `gpui/src/text_system/line/cached_paint_tests.rs` | Added | Local: cached decorations and recoloring checks |
| `gpui/src/text_system/line_layout.rs` | Changed | Mixed: capacity accounting, shrinking and layout reuse |
| `gpui/src/text_system/line_wrapper.rs` | Changed | Mixed: letter spacing, bounded width pooling and wrapping metrics |
| `gpui/src/transition.rs` | Added | CE: transition state and scheduling |
| `gpui/src/window.rs` | Changed | Mixed: CE backdrop filter, local texture updates, borrowed element state, drawing, input and AccessKit tree initialization |
| `gpui/src/window/a11y.rs` | Changed | Compatibility: use AccessKit 0.25 TreeInfo for accessibility updates |
| `gpui/src/window/animated_path.rs` | Added | Local: bounded path animation |
| `gpui/src/window/animated_path/tests.rs` | Added | Local: path animation and reuse checks |
| `gpui/src/window/prompts.rs` | Changed | Local: prompt ownership across asynchronous responses |
| `gpui/test_fonts/make_test_color_font.py` | Omitted | Integration: generated color font retained without its generator |
| `gpui/tests/cached_line_paint.rs` | Added | Local: line paint integration checks |

## gpui_platform_apple

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_apple/Cargo.toml` | Changed | Integration: optional foreign-types support |
| `gpui_apple/build.rs` | Changed | Integration: patched scene definitions for Metal bindings |
| `gpui_apple/src/metal_atlas.rs` | Changed | Local: streaming uploads and completion tracking |
| `gpui_apple/src/metal_renderer.rs` | Changed | Mixed: filters, surfaces, intermediate resources and prepared draws |
| `gpui_apple/src/shaders.metal` | Changed | Mixed: filter passes, terminal effects and braille masks |
| `gpui_apple/src/text_system.rs` | Changed | Mixed: face identity, owned font data and combining mark offsets |
| `gpui_apple/src/text_system/fixtures/same-name-first.ttf` | Added | Local: first same-name font fixture |
| `gpui_apple/src/text_system/fixtures/same-name-second.ttf` | Added | Local: second same-name font fixture |

## gpui_platform_macos

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_macos/Cargo.toml` | Changed | Integration: disable publication and expose AppKit key-event construction for tests |
| `gpui_macos/src/display.rs` | Changed | Integration: physical bounds and scale |
| `gpui_macos/src/events.rs` | Changed | Mixed: relative pointer motion and Insert normalization |
| `gpui_macos/src/gpui_platform_macos.rs` | Changed | Integration: register haptics module |
| `gpui_macos/src/haptic_feedback.rs` | Added | CE: macOS haptic feedback |
| `gpui_macos/src/pasteboard.rs` | Changed | Local: native file paths on pasteboard |
| `gpui_macos/src/platform.rs` | Changed | Mixed: app activation policy and haptic feedback |
| `gpui_macos/src/window.rs` | Changed | Mixed: attributed string ownership, secure input, IME and function-key routing, frame lifecycle, capture and fullscreen callbacks |

## gpui_platform_windows

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_windows/Cargo.toml` | Changed | Integration: private package and patched core dependency |
| `gpui_windows/src/clipboard.rs` | Changed | Local: clipboard ownership and file drops |
| `gpui_windows/src/direct_write.rs` | Changed | Local: retain shaping faces and apply letter spacing |
| `gpui_windows/src/direct_manipulation.rs` | Changed | Upstream: wake on touchpad interaction and sustain inertia (#757) |
| `gpui_windows/src/display.rs` | Changed | Integration: physical bounds and scale |
| `gpui_windows/src/events.rs` | Changed | Mixed: IMM reads, redraw pacing, capture loss, hit tests and renderer recovery |
| `gpui_windows/src/graphics.rs` | Changed | Integration: graphics recovery entry point |
| `gpui_windows/src/platform.rs` | Changed | Mixed: demand-driven vsync, nested pump quit handling and clipboard sequence numbers |
| `gpui_windows/src/util.rs` | Changed | Integration: hidden cursor mapping |
| `gpui_windows/src/window.rs` | Changed | Mixed: move, resize, modal ownership and demand-driven redraw state |

## gpui_platform_linux

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_linux/Cargo.toml` | Changed | Integration: native AccessKit, standalone X11 display UUIDs and disabled publication |
| `gpui_linux/src/linux.rs` | Changed | Local: display protocol preference |
| `gpui_linux/src/linux/display_connection.rs` | Changed | Integration: forward GPU requirements |
| `gpui_linux/src/linux/platform.rs` | Changed | Mixed: CE keyring label and platform services |
| `gpui_linux/src/linux/wayland.rs` | Changed | Integration: kinetic scroll module and hidden cursor |
| `gpui_linux/src/linux/wayland/client.rs` | Changed | Mixed: relative capture, scroll and input dispatch |
| `gpui_linux/src/linux/wayland/display.rs` | Changed | Integration: physical bounds and scale |
| `gpui_linux/src/linux/wayland/scroll.rs` | Added | CE: kinetic scrolling |
| `gpui_linux/src/linux/wayland/window.rs` | Changed | Local: child window ownership, CSD geometry and state restoration |
| `gpui_linux/src/linux/x11/client.rs` | Changed | Mixed: minimized state, work-area atoms, relative capture, cursor and XIM handling |
| `gpui_linux/src/linux/x11/display.rs` | Changed | Local: RandR display identity, monitor selection and active desktop work area |
| `gpui_linux/src/linux/x11/window.rs` | Changed | Mixed: XIM selection protection, visual selection, CSD frame extents and modal ownership |

## gpui_renderer_wgpu

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_wgpu/Cargo.toml` | Changed | Integration: benchmark and test dependencies |
| `gpui_wgpu/benches/layout_line.rs` | Changed | Integration: workspace font paths and benchmark inputs |
| `gpui_wgpu/src/cosmic_text_system.rs` | Changed | Integration: font runs and letter spacing |
| `gpui_wgpu/src/gpui_renderer_wgpu.rs` | Changed | Integration: export WgpuRecoveryStatus |
| `gpui_wgpu/src/shaders.wgsl` | Changed | Mixed: filters, terminal rendering and path geometry |
| `gpui_wgpu/src/shaders_storage.wgsl` | Changed | Integration: storage-buffer simple paths |
| `gpui_wgpu/src/shaders_webgl.wgsl` | Changed | Integration: WebGL simple paths |
| `gpui_wgpu/src/wgpu_atlas.rs` | Changed | Local: upload receipts, invalidation and dynamic textures |
| `gpui_wgpu/src/wgpu_context.rs` | Changed | Local: backend selection, fallback and recovery |
| `gpui_wgpu/src/wgpu_renderer.rs` | Changed | Mixed: retained draws, filters, video, braille and submission handling |
| `gpui_wgpu/src/wgpu_renderer/retained_scene.rs` | Added | Local: scene replay and retained texture refresh |
| `gpui_wgpu/src/wgpu_renderer/retained_scene/simple_path.rs` | Added | Local: shared-edge masks for simple paths |

## gpui_platform_web

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_web/Cargo.toml` | Changed | Compatibility: scope nightly parking_lot to multithreaded builds |
| `gpui_web/src/canvas_fallback.rs` | Changed | Local: keycap fallback |
| `gpui_web/src/dispatcher.rs` | Changed | Upstream: page lifecycle and weak mailbox waker (#636) |
| `gpui_web/src/events.rs` | Changed | Mixed: browser drops and secure input dispatch |
| `gpui_web/src/http_client.rs` | Changed | Local: scoped fetch cancellation and deadline |
| `gpui_web/src/ime_mirror.rs` | Changed | Local: password input and composition state |
| `gpui_web/src/platform.rs` | Changed | Integration: CSS hidden cursor |
| `gpui_web/src/run_replacements.rs` | Changed | Integration: replacement run letter spacing |
| `gpui_web/src/text_system.rs` | Changed | Integration: canvas fallback font runs |
| `gpui_web/src/window.rs` | Changed | Local: reset composition on secure-mode transitions |

## gpui_renderer_d3d11

| Path | Delta | Review focus |
| --- | --- | --- |
| `gpui_d3d11/Cargo.toml` | Changed | Integration: Windows-specific test dependencies |
| `gpui_d3d11/build.rs` | Changed | Integration: video and filter shader programs |
| `gpui_d3d11/src/directx_atlas.rs` | Changed | Local: completion queries and dynamic textures |
| `gpui_d3d11/src/directx_devices.rs` | Changed | Local: adapter enumeration and hardware fallback |
| `gpui_d3d11/src/directx_renderer.rs` | Changed | Mixed: filter state, surfaces, submission, resource release and device recovery |
| `gpui_d3d11/src/directx_renderer/tests.rs` | Added | Local: swap-chain recovery and resource lifetime checks |
| `gpui_d3d11/src/gpui_renderer_d3d11.rs` | Changed | Local: invalidation and renderer recovery |
| `gpui_d3d11/src/shaders.hlsl` | Changed | Mixed: filter passes, video and braille masks |
