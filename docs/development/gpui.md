# GPUI Maintenance Boundary

[简体中文](zh-Hans/gpui.md)

A product behavior belongs in its owning feature crate. Shared OxideTerm components belong in [`oxideterm-gpui-ui`](../../crates/ui/oxideterm-gpui-ui/), while desktop and platform wiring belongs in the application shell or [`oxideterm-gpui-platform`](../../crates/ui/oxideterm-gpui-platform/). Patch GPUI only when a minimal reproduction reaches a framework or backend contract that those layers cannot own. The [product UI guide](gpui-product-ui.md) describes where to place feature state and rendering.

## Platform Ownership Map

| Failure boundary | Start here | Evidence to collect |
| --- | --- | --- |
| Layout, input dispatch, window contract | [`gpui` core](../../crates/gpui/gpui/src/) | The shared abstraction that fails and its callers or backends. |
| Windows window, input/cursor, DirectWrite, Direct3D 11 | [`gpui_platform_windows`](../../crates/gpui/gpui_windows/src/), [`gpui_renderer_d3d11`](../../crates/gpui/gpui_d3d11/src/) | Windows message order, focus/capture state, or D3D rendering evidence. |
| macOS application/window integration and text/Metal | [`gpui_platform_macos`](../../crates/gpui/gpui_macos/src/) and [`gpui_platform_apple`](../../crates/gpui/gpui_apple/src/) | AppKit or Metal symptom on the affected macOS version, window mode and scale. |
| Linux windowing, keyboard or input method | [`gpui_platform_linux`](../../crates/gpui/gpui_linux/src/linux/); separately patched [`zed-xim`](../../crates/gpui/zed-xim/), [`zed-xim-parser`](../../crates/gpui/xim-parser/) and [`zed-xim-ctext`](../../crates/gpui/xim-ctext/) for XIM | Name Wayland or X11; reproduce IME through the affected input method, not under a substitute backend. |
| WGPU shader, GPU upload or resource recovery | [`gpui_renderer_wgpu`](../../crates/gpui/gpui_wgpu/src/) | Separate a compositor/window symptom from renderer input, upload and presentation. |
| Browser backend or Web API behavior | [`gpui_platform_web`](../../crates/gpui/gpui_web/src/) | Browser reproduction and `wasm32-unknown-unknown` compilation through the actual browser host. |

For relative-pointer bugs, trace from [the GPUI platform contract](../../crates/gpui/gpui/src/platform.rs) into the matching OS backend and back to the consumer. The platform acquires and releases the capture guard; the remote-desktop session owns its lifetime. `MouseMoveEvent::relative_delta` alone is not proof of capture because macOS reports deltas outside capture as well. Check guard drop and focus loss on the affected host. For framebuffer or texture bugs, start with the product [frame state](../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs), [viewer uploads](../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs) and [session lifecycle](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs). The app's [remote-desktop glue](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs) binds sessions to windows and supplies product services; it does not own framebuffer policy.

## Maintain The Recorded Vendor Delta

[The baseline](../../crates/gpui/gpui/UPSTREAM_BASELINE.toml) pins standalone Zed GPUI 0.3.0 and WGPU 31.0.1. GPUI Kit 1.0.0 informed the version choice; OxideTerm uses GPUI directly. The [root manifest](../../Cargo.toml) patches eight GPUI packages under `crates/gpui/`; the other GPUI packages resolve from the registry. The three local XIM packages are separate MIT patches.

Before replacing framework code, consult the [file inventory](../../crates/gpui/gpui/UPSTREAM_DIFF.md) and [patch ledger](../../crates/gpui/gpui/OXIDETERM_PATCHES.md). Distinguish upstream behavior, retained GPUI-CE code and OxideTerm changes. For example, Zed supplies window controls; filters and some blending logic come from the community implementation. Document local changes in English near the affected source and update the inventory and ledger. Ship `GPUI-LICENSE-APACHE` and preserve the historical CE license and attribution.

For a vendor refresh, start from the eight pristine registry archives and verify the recorded checksums, package metadata and licenses. Reconcile each recorded patch against upstream equivalents; review Direct3D, Metal, WGPU and the native window routes independently. Do not re-import the old whole-tree GPUI-CE layout or transplant unrelated Zed application source.

### Key Local Additions on the 0.3.0 Baseline

Check the [patch ledger](../../crates/gpui/gpui/OXIDETERM_PATCHES.md) for full details and regression tests before touching these contracts:

- **Layer replay, bounded text caches, and demand-driven frames.** Standalone GPUI backports bound raster entries and pooled width maps across font generations, replay complete flat layers (avoiding flushed-layer indexing during scene painting), and pace demand-driven Windows frames while preserving OxideTerm's two-frame renderer, retained shared dynamic texture uploads, and prepared glyph batches.
- **WGPU non-quad batch depth ordering.** [`gpui_renderer_wgpu`](../../crates/gpui/gpui_wgpu/src/wgpu_renderer.rs) keeps shadows, paths, and text sprites behind later and same-order opaque quads under `GreaterEqual` depth testing while preserving inset shadows over their own opaque backgrounds.
- **macOS AccessKit Touch Bar teardown.** All GPUI platform crates stay on the workspace AccessKit versions (`accesskit_macos` 0.27.3 with the KVO fix for AppKit Touch Bar observation), and [`MacWindow`](../../crates/gpui/gpui_macos/src/window.rs) explicitly drops `accesskit_adapter` on teardown to break the content-view retain cycle.
- **Cross-platform window transparency and vibrancy boundary.** GPUI backends own `WindowBackgroundAppearance` (`Opaque` / `Transparent` / `Blurred`) and native alpha surface setup—for example, [`MacWindow::set_background_appearance`](../../crates/gpui/gpui_macos/src/window.rs) switches the `NSWindow` to non-opaque with near-zero-alpha `NSColor` (preserving window shadows) and removes `NSVisualEffectView` when `Transparent`, Windows requires a DirectComposition swap chain (`WS_EX_NOREDIRECTIONBITMAP`), and Linux handles Wayland blur protocols and X11 ARGB frames. [`oxideterm-gpui-platform::vibrancy`](../../crates/ui/oxideterm-gpui-platform/src/vibrancy.rs) layers native blur policy on top: runtime-resolved `CGSSetWindowBackgroundBlurRadius` (falling back to `NSVisualEffectView` when unavailable) on macOS, `DwmSetWindowAttribute` (`DWMWA_SYSTEMBACKDROP_TYPE` for Mica/Acrylic) on Windows, and X11 `_KDE_NET_WM_BLUR_BEHIND_REGION` compositor probes on Linux.
- **Remote-desktop GPU surfaces and keyboard routing.** Native GPU surface presentation and ordered copy/fill batches across Metal, D3D11, and WGPU (releasing frame textures from the owning window on shutdown), uniform Kitty / CSI-u / Win32 native key identity routing, and immediate macOS secure-typing repaints for lock-screen password inputs.

## Verify The Actual Backend

Use the narrow check for the affected backend on its host, for example `cargo check --locked -p gpui_platform_windows` on Windows or `cargo check --locked -p gpui_platform_macos` on macOS. For the browser use `cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown`. Check `oxideterm-gpui-app` when product integration changed, not automatically for every lower-layer edit. The [verification matrix](verification.md#ci-mapping) lists CI coverage; real native focus, IME, capture and presentation still require the matching host.

For baseline, patch-ledger or licensing changes, run [`python3 scripts/quality/verify_gpui_vendor.py`](../../scripts/quality/verify_gpui_vendor.py). `--registry-archives /path/to/pristine-archives` also checks the paths and change types in the inventory against the eight pristine `<package-name>.crate` files. Use `--gpui-ce-checkout` with the historical checkout to verify the carried license provenance.
