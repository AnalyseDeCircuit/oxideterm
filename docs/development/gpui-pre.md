# GPUI Maintenance Boundary

[简体中文](zh-Hans/gpui-pre.md)

A product behavior belongs in its owning feature crate. Shared OxideTerm components belong in [`oxideterm-gpui-ui`](../../crates/ui/oxideterm-gpui-ui/), while desktop and platform wiring belongs in the application shell or [`oxideterm-gpui-platform`](../../crates/ui/oxideterm-gpui-platform/). Patch GPUI only when a minimal reproduction reaches a framework or backend contract that those layers cannot own. The [product UI guide](gpui-product-ui.md) describes where to place feature state and rendering.

## Platform Ownership Map

| Failure boundary | Start here | Evidence to collect |
| --- | --- | --- |
| Layout, input dispatch, window contract | [`gpui` core](../../crates/gpui-pre/gpui/src/) | The shared abstraction that fails and its callers or backends. |
| Windows window, input/cursor, DirectWrite, Direct3D 11 | [`gpui_platform_windows`](../../crates/gpui-pre/gpui_windows/src/), [`gpui_renderer_d3d11`](../../crates/gpui-pre/gpui_d3d11/src/) | Windows message order, focus/capture state, or D3D rendering evidence. |
| macOS application/window integration and text/Metal | [`gpui_platform_macos`](../../crates/gpui-pre/gpui_macos/src/) and [`gpui_platform_apple`](../../crates/gpui-pre/gpui_apple/src/) | AppKit or Metal symptom on the affected macOS version, window mode and scale. |
| Linux windowing, keyboard or input method | [`gpui_platform_linux`](../../crates/gpui-pre/gpui_linux/src/linux/); separately patched [`zed-xim`](../../crates/gpui-pre/zed-xim/), [`zed-xim-parser`](../../crates/gpui-pre/xim-parser/) and [`zed-xim-ctext`](../../crates/gpui-pre/xim-ctext/) for XIM | Name Wayland or X11; reproduce IME through the affected input method, not under a substitute backend. |
| WGPU shader, GPU upload or resource recovery | [`gpui_renderer_wgpu`](../../crates/gpui-pre/gpui_wgpu/src/) | Separate a compositor/window symptom from renderer input, upload and presentation. |
| Browser backend or Web API behavior | [`gpui_platform_web`](../../crates/gpui-pre/gpui_web/src/) | Browser reproduction and `wasm32-unknown-unknown` compilation through the actual browser host. |

For relative-pointer bugs, trace from [the GPUI platform contract](../../crates/gpui-pre/gpui/src/platform.rs) into the matching OS backend and back to the consumer. The platform acquires and releases the capture guard; the remote-desktop session owns its lifetime. `MouseMoveEvent::relative_delta` alone is not proof of capture because macOS reports deltas outside capture as well. Check guard drop and focus loss on the affected host. For framebuffer or texture bugs, start with the product [frame state](../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs), [viewer uploads](../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs) and [session lifecycle](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs). The app's [remote-desktop glue](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs) binds sessions to windows and supplies product services; it does not own framebuffer policy.

## Maintain The Recorded Vendor Delta

[The baseline record](../../crates/gpui-pre/gpui/UPSTREAM_BASELINE.toml) pins standalone Zed GPUI 0.3.0 (GPUI Kit 1.0.0 baseline) and WGPU 31.0.1. The eight local packages match the [root patches](../../Cargo.toml); other GPUI packages resolve from the registry. The three local XIM packages are separate MIT patches. The directory name does not imply a dependency on the old Longbridge snapshots.

Read [the patch ledger](../../crates/gpui-pre/gpui/OXIDETERM_PATCHES.md) before replacing a framework change. Keep verified OxideTerm and community GPUI-CE behavior and its provenance: filters, extended colors, window capabilities and backend-specific contracts belong to the current implementation, not to the old Blade renderer. For an intentional local change, add the English modification notice near the affected source and a semantic entry in the ledger.

For a vendor refresh, start from the eight pristine registry archives and verify the recorded checksums, package metadata and licenses. Reconcile each recorded patch against upstream equivalents; review Direct3D, Metal, WGPU and the native window routes independently. Do not re-import the old whole-tree GPUI-CE layout or transplant unrelated Zed application source.

## Verify The Actual Backend

Use the narrow check for the affected backend on its host, for example `cargo check --locked -p gpui_platform_windows` on Windows or `cargo check --locked -p gpui_platform_macos` on macOS. For the browser use `cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown`. Check `oxideterm-gpui-app` when product integration changed, not automatically for every lower-layer edit. The [verification matrix](verification.md#ci-mapping) lists CI coverage; real native focus, IME, capture and presentation still require the matching host.

For baseline, patch-ledger or licensing changes, run [`python3 scripts/quality/verify_gpui_vendor.py`](../../scripts/quality/verify_gpui_vendor.py). `--registry-archives /path/to/pristine-archives` also verifies the pristine `<package-name>.crate` files. Use `--gpui-ce-checkout` with the historical checkout to verify the carried license provenance.
