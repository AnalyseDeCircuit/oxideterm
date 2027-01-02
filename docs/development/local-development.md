# Local Development

[简体中文](zh-Hans/local-development.md)

Choose the entry point that owns the change: the native desktop binary, the CLI companion, the Wasm browser host, or the standalone Linux remote agent. Start with the [crate map](crate-map.md) if the owner is unclear; select evidence from the [verification matrix](verification.md) before building.

## Desktop And CLI

Run commands from the repository root. [`rust-toolchain.toml`](../../rust-toolchain.toml) pins Rust 1.100.1 with `rustfmt` and `clippy`; install it through Rustup. The workspace [manifest](../../Cargo.toml) defaults to `oxideterm-gpui-app`. Use the explicit package and binary when launching so the command remains unambiguous:

```sh
cargo run -p oxideterm-gpui-app --bin oxideterm-native
```

Use that launch for a manual desktop check, not as a compile check. Rerun the existing `target/debug/oxideterm-native` (or `.exe` on Windows) for repeated observations under the same build. Use `cargo check -p <owning-crate>` when compilation alone answers the question; for instance, editing a component in `oxideterm-gpui-ui`, the database workbench (`oxideterm-db-core`, `oxideterm-gpui-database`, `oxideterm-gpui-datagrid`), remote-desktop shared surfaces (`oxideterm-remote-surface`), bounded regex matching (`oxideterm-user-regex`), or terminal lens parsing (`oxideterm-terminal-lens`) does not require linking the desktop app. The shared dev profile in the workspace manifest already uses incremental builds, line-table debug info and higher optimization for selected rendering and parsing dependencies, and internal `oxideterm-*` crates stay pinned at `0.1.0` (verified by [`audit_crate_versions.py`](../../scripts/quality/audit_crate_versions.py)) so release version bumps do not invalidate the local compile cache. Keep the same target/profile across related work; `cargo clean` discards reusable artifacts.

The CLI binary is named `oxideterm` and is owned by [`oxideterm-cli`](../../crates/app/oxideterm-cli/Cargo.toml). To check an isolated fixture with the companion:

```sh
cargo run -p oxideterm-cli --bin oxideterm -- --config-dir ./fixture-config doctor --strict
```

[CLI path resolution](../../crates/app/oxideterm-cli/src/paths.rs) supports `--config-dir` and a `--profile` below the chosen base. Commands that route into the running GUI (`connections open`, `terminal`) reject that CLI-only context and use the desktop's active data directory. For installed mode, use Settings to identify the effective data directory; portable mode uses its own `data` directory. See [settings and migrations](settings-data-and-migrations.md) before copying or changing either.

Run [`scripts/build/build-cli.sh`](../../scripts/build/build-cli.sh) only when bundling the release CLI into the desktop resources. The [remote agent](../../agent/Cargo.toml) is a separate Cargo project, not a root workspace member. [`scripts/build/build-agent.sh`](../../scripts/build/build-agent.sh) stages the x86_64 and AArch64 Linux musl `oxideterm-agent` binaries under the app's `resources/agents` directory; use the standalone agent manifest for agent-only source checks.

## Browser (Wasm)

A native check does not type-check the browser entry point. Check the browser crate against its actual target:

```sh
rustup target add wasm32-unknown-unknown
cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown
```

To run the browser demo, use [`crates/app/oxideterm-gpui-web/dev.sh`](../../crates/app/oxideterm-gpui-web/dev.sh). It builds offline, so first make the Cargo dependencies available and install the script's matching `wasm-bindgen-cli` (currently 0.2.130, the locked dependency version) and Python 3. The server binds to `127.0.0.1:8000`; set `PORT` to change the port. Without a `gateway` query parameter the browser exercises the in-memory demo. With one, use a compatible WSS gateway: the development script only serves static assets. See the [browser boundary](wasm-desktop-parity.md) for what a native or browser run can establish.

## Native Platform Setup

| Host | Setup and the boundary to check |
| --- | --- |
| macOS | Install Xcode Command Line Tools. [Release packaging](../../.github/workflows/native-package.yml) selects Xcode 26.3 and records its macOS SDK at build time. The [packager](../../scripts/release/package_native.py) sets the 13.0 deployment target independently of SDK version; changing only bundle metadata does not change the executable's minimum OS. Check AppKit window, IME, and cursor behavior in a real window. |
| Windows | Use a matching MSVC Rust target and Visual Studio C++ tooling with a Windows SDK. Use a Developer PowerShell when investigating compiler/linker discovery. Stage the pinned ConPTY runtime for local shells (below). Check Win32 input, DirectWrite, and Direct3D separately from type-checking. |
| Linux | Review [`scripts/ci/install-linux-deps.sh`](../../scripts/ci/install-linux-deps.sh) for the Ubuntu dependency set; use equivalent local packages on other distributions. Linux CI and release packaging use Ubuntu 22.04. Record whether a failure is on Wayland or X11: they take different windowing paths. |

If startup or rendering fails under the normal profile, compare the same binary with `OXIDETERM_RENDER_PROFILE=compatibility`. Record which symptom changes; the workaround helps locate the rendering boundary. Follow [debugging and reproduction](debugging.md) to capture the exact environment and sequence.

The desktop app embeds the subsetted `JetBrainsMono NF` font family via [`bundled_fonts.rs`](../../crates/app/oxideterm-gpui-app/src/bundled_fonts.rs) (`crates/app/oxideterm-gpui-app/resources/fonts/JetBrainsMono/`). Meslo is no longer bundled; install it on the host OS if you need to test against it.

### Stage ConPTY On Windows

The [PTY loader](../../crates/terminal/oxideterm-pty/src/tty/windows/conpty.rs) looks for `resources/conpty` beside the executable; it does not pick up an arbitrary DLL from `PATH`. Installers and portable packages stage this resource automatically. For a standard x64 development build:

```sh
python scripts/release/conpty_runtime.py --target x86_64-pc-windows-msvc --destination target/debug
```

Use `aarch64-pc-windows-msvc` for ARM64. Match the destination to the actual executable directory when passing Cargo `--target` or using release mode. The [staging script](../../scripts/release/conpty_runtime.py) pins and verifies the Microsoft runtime downloaded from NuGet. The Windows console-input integration test lives under Cargo's `deps` directory; see the [fixture setup](testing-and-fixtures.md#windows-console-integration).

### Nix And Git Dependencies

For Git sources in [`Cargo.lock`](../../Cargo.lock), Nix's sandbox needs fixed-output entries in [`nix/package.nix`](../../nix/package.nix), for example the pinned `russh` source. Registry crates already have lockfile checksums. After intentionally updating a Git dependency, confirm the locked revision before updating its Nix hash and follow the [package verification procedure](../../nix/README.md#package-verification). RDP, VNC and SPICE engines are released out of tree; adding their engine dependencies to this workspace is not part of native app setup. See [remote desktop](remote-desktop.md).

## Keep Development Data Isolated

Use temporary fixture directories and synthetic credentials. Do not copy live connection catalogs, secret stores, or terminal transcripts into the repository. For a local change without code or dependency changes—or for zero-compile static checks like [`audit_ui.py`](../../scripts/quality/audit_ui.py), [`audit_i18n.py`](../../scripts/quality/audit_i18n.py), and [`audit_tests.py`](../../scripts/quality/audit_tests.py)—validate the changed documentation, locale, UI rules, or script directly instead of rebuilding Rust.
