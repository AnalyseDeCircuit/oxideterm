# Verification Matrix

[简体中文](zh-Hans/verification.md)

Verify the contract that changed on the target that owns it. A clean crate check establishes compilation, a regression test establishes the assertions it executes, and a native run establishes what the window, renderer or external service actually does. Pick the relevant evidence rather than running all three by default.

## Select The Smallest Check

1. Finish the implementation, callers and any test edits before starting their validation. Check the diff for scope and whitespace. For Rust edits, format-check the affected package with `cargo fmt -p <crate> --check`.
2. For pure style, spacing, color or wording with no logic change, inspect the affected UI and run [`python3 scripts/quality/audit_ui.py`](../../scripts/quality/audit_ui.py) (zero-compile static GPUI UI check); run at most one owning-crate `cargo check -p <crate>` if type validation is needed. Do not add tests or link the app for a style-only change.
3. For behavior, protocol or persistence changes, use a focused test filter in the owning crate (`cargo test -p <crate> -- <filter>`). Lower-layer checks do not need a desktop build. Where an application-owned behavior needs a desktop test, finish the work first, run `cargo check -p oxideterm-gpui-app`, then run one precisely filtered test against `--bin oxideterm-native`. See [testing and fixtures](testing-and-fixtures.md#run-the-intended-test) for target syntax.
4. Reuse valid results while source, dependencies, configuration and environment stay the same. Local Rust verification always targets a single crate with `-p <crate>`; workspace-wide checks (`--workspace`), `--all-targets`, `--all-features`, and full Clippy runs belong to CI or an explicitly requested broad verification.

| Change area | Focused evidence |
| --- | --- |
| Documentation | Validate relative paths and section anchors, then run `git diff --check` on the edited docs. No Rust compilation. |
| Locale keys or new translation calls | Update all [16 locale catalogs](../../crates/foundation/oxideterm-i18n/locales/) (including required CLDR cardinal plural categories), then run [`python3 scripts/quality/audit_i18n.py`](../../scripts/quality/audit_i18n.py) once. Inspect the rendered strings if wording, placeholders or fit changed. A locale-only audit does not need a crate build. |
| GPUI UI views, dialogs, popovers or motion | Run [`python3 scripts/quality/audit_ui.py`](../../scripts/quality/audit_ui.py) once (zero-compile static check for OS-native dialog bans, `.overflow_hidden()` + `.clip_rounded()` pairing on rounded containers, dialog max-width guards, and divider/backdrop rules) after reading the [GPUI UI review skill](../../.agents/skills/oxideterm-gpui-ui-review/SKILL.md). |
| New or modified Rust test | Run [`python3 scripts/quality/audit_tests.py`](../../scripts/quality/audit_tests.py) once (use `--max-new-tests 0` for pure refactors), then the relevant test or test group; confirm a nonzero match. |
| Workspace manifests or version changes | Run [`python3 scripts/quality/audit_crate_versions.py`](../../scripts/quality/audit_crate_versions.py) to confirm internal `oxideterm-*` crates stay on `0.1.0`, only release entrypoints (`oxideterm-cli`, `oxideterm-gpui-app`, `oxideterm-gpui-web`) inherit the workspace version, and internal crates use `oxideterm_environment::app_version()` instead of `CARGO_PKG_VERSION`. |
| Feature UI, settings, IDE, database or host tools | Start in the owning `oxideterm-gpui-*` crate (including `oxideterm-db-core`, `oxideterm-gpui-database`, and `oxideterm-gpui-datagrid` for database work). Check the real action, selection and result. For IDE changes, exercise the affected local/SFTP/agent file backend. For host tools, confirm the operation is bound to the selected host/runtime. Test the desktop shell only when its integration changed. |
| Terminal behavior or graphics | Choose `oxideterm-gpui-terminal-view` for view layout, selection or paint, `oxideterm-gpui-terminal` for session and transport integration, and the owning parser/model crate for byte semantics. Exercise the affected shell, TUI or graphics fixture. |
| SSH, forwarding and reconnect | Test the changed registry, routing, or protocol crate. In a shared-node scenario, close just one consumer and prove that another still works. Test explicit disconnect and reconnect separately. |
| Remote desktop and audio | Use `oxideterm-remote-desktop` for protocol and frame queue, `oxideterm-gpui-remote-desktop` for session, viewer or input, and `oxideterm-pcm-audio` for PCM routing. For negotiated features, test the affected helper plugin and server with the native viewer. |
| Public MCP or plugins | Verify the actual dispatch boundary: approved request and intended target for Public MCP, compatible package discovery or real host capability for plugins. Use the owning runtime/adapter test rather than retesting a helper alone. |
| Browser / Wasm | `cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown`; run the affected browser route using the [local browser setup](local-development.md#browser-wasm). A native build does not check this target. |
| Framework or native integration | Check the affected backend on its target host; see [GPUI maintenance](gpui.md). When editing vendored GPUI patches, XIM resolution, or third-party licenses under `crates/gpui/`, also run [`python3 scripts/quality/verify_gpui_vendor.py`](../../scripts/quality/verify_gpui_vendor.py). Exercise the native window, input, compositor or renderer path that changed. |
| Repository scripts and packages | Run the matching test in [`scripts/tests/`](../../scripts/tests/) or [`scripts/quality/tests/`](../../scripts/quality/tests/); use the [Nix packaging procedure](../../nix/README.md#package-verification) for flake, Nix or Git-dependency changes. |

For runtime performance changes, compare the before and after runs on the same machine, environment and workload. See [performance and benchmarking](performance-and-benchmarking.md).

## Manual Scenarios That Compilation Cannot Prove

- **Focus and modals:** Test typing, paste, selection, Escape, Enter, Tab, Shift+Tab and click-away when relevant. Confirm the previous focus owner recovers and the terminal behind a modal receives none of its keystrokes. For IME, exercise composition, commit, cancellation and focus changes.
- **Tabs, search and motion:** Verify visible-only navigation, close and reorder, mixed-pane membership, empty scopes and window moves while hidden work continues. Exercise the changed text action with multiline paste, explicit newline, replacement captures or independent undo as applicable. For motion interruption/reversal and Off/Reduced behavior, pair controllable-clock coverage with one actual render.
- **Terminal:** Exercise UTF-8, long scrollback, selection, alternate screen and resize as appropriate to the change. Use the bytes emitted by the affected shell or TUI so parser errors can be separated from layout and paint errors.
- **Remote desktop:** Distinguish local stretch, the remote single-monitor resize and the remote multi-monitor topology. On guest resize, verify a fresh base frame and input mapped to the new geometry; check Escape, blur and local takeover for pointer capture. For display changes, record external monitors, scaling and lid state, and compare local and remote screenshots. Verify negotiated channels such as audio or clipboard only for protocols and servers that advertise the feature.
- **Windowing:** Move the pointer outside the window while pressed, change focus, return and verify the expected cursor, capture and drag state. Record Wayland versus X11 on Linux and the actual platform/backend on other hosts.

## CI Mapping

| Workflow | What it establishes |
| --- | --- |
| [CI](../../.github/workflows/ci.yml) | Ubuntu 22.04 Rust workspace check, format and tests (including the Linux GPUI backend and a focused XIM regression job step). The lightweight `i18n completeness` job runs `audit_i18n.py` (16 locales + CLDR plurals), `audit_crate_versions.py`, and native packaging/withdrawal helper tests (`test_package_native`, `test_verify_native_package`, `test_compose_release_notes`, `test_withdraw_release`); repository automation policies run in a separate Node test job. |
| [Native Platform Checks](../../.github/workflows/platform-checks.yml) | Windows and macOS GPUI backend and app checks on matching hosts. Windows also covers release shaders, frame/quit messages, DirectWrite, ACP/stdin-stdout, terminal pipes, keyboard encoding and actual ConPTY. |
| [Remote Agent CI](../../.github/workflows/agent-ci.yml) | Check, format and test the standalone `agent/Cargo.toml`; build the bundled Linux musl targets. |
| [Background Media](../../.github/workflows/background-media.yml) | Native decode and background UI, plus platform-specific media packaging and GPU upload/shader paths. |
| [Nix Package](../../.github/workflows/nix-package.yml) | Nix package build and flake evaluation on relevant ready PRs, or manual dispatch. |

For a ready docs-only PR, **Rust workspace (check + fmt + test)** runs its scope step but skips Rust setup, cache, dependencies and compilation. **i18n completeness** and the lightweight repository-policy checks still run. [`rust-scope.cjs`](../../scripts/ci/rust-scope.cjs) compares a PR's checked-out merge commit to its first parent and includes deleted paths and both sides of renames. It recognizes `docs/`, root Markdown, GitHub Markdown and conventional README/CHANGELOG/CONTRIBUTING/AGENTS Markdown. Other subdirectory fixtures conservatively retain Rust checks.

Draft PRs skip the heavy jobs; `ready_for_review` starts them, and newer events supersede the same ref's running workflow. The primary workflow has push-path filters for `main` and `experiment/rust-native-v2`; a docs-only push does not start it. On qualifying pushes the scope step compares against the push event's previous commit, fetching it if needed. New branches and manual requests get full Rust scope. The other workflows in the table use their own PR filters and manual dispatch, so dispatch the affected workflow on a direct push only when that coverage is needed.
