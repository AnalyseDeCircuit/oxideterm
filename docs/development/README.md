# OxideTerm Development Guide

[简体中文](zh-Hans/README.md)

Start with the [crate map](crate-map.md) to find who owns the behavior, then use [local development](local-development.md) to run the affected host and [verification](verification.md) to select the smallest check that proves the change. The root [AGENTS.md](../../AGENTS.md) and [contribution guide](../CONTRIBUTING.md) govern repository changes.

## Architecture and product surfaces

| If you are changing… | Read |
| --- | --- |
| Crate dependencies, a host bridge, or where a feature should live | [Crate map](crate-map.md) |
| A page, dialog, shared control, Modern/Classic shell, or DataGrid | [GPUI product UI](gpui-product-ui.md) |
| Built-in SQLite workbench, virtualized DataGrid, or `db.*` plugin drivers | [Crate map](crate-map.md#follow-a-feature-from-the-view-to-its-service) · [Database workbench and DataGrid](gpui-product-ui.md#database-workbench-and-datagrid) |
| IDE file operations, unified previews, or plugin-provided capabilities | [IDE file workflows](gpui-product-ui.md#ide-file-workflows) · [Plugin discovery and installed lifecycle](gpui-product-ui.md#plugin-discovery-and-installed-lifecycle) |
| SSH node reuse, jump hosts, reconnect, SFTP/forwarding consumers, or tab and pane lifetime | [Runtime ownership](runtime-ownership.md) · [Page and pane mounts](runtime-ownership.md#pages-panes-and-window-mounts) |
| Remote command execution, login actions, channel fallback or shell reuse | [SSH command channels](ssh-command-channels.md) |
| RDP, VNC, SPICE, installed helpers, input, clipboard, or PCM audio | [Remote desktop](remote-desktop.md) |
| Container engines or Redis, including local and SSH execution targets | [Host tools](host-tools.md) |
| Parent/child AI runs, ACP, or the Public MCP service | [OxideSens agents and Public MCP](ai-agents.md) |
| Translation keys, placeholders, or product copy | [Internationalization and product copy](i18n-and-product-copy.md) |
| The patched framework, native windowing or renderer | [GPUI vendor maintenance](gpui.md) |

## Terminal and file internals

| Question | Read |
| --- | --- |
| When does SSH output become visible, and who processes it? | [SSH terminal parsing](ssh-terminal-parsing.md) |
| Where are image sequences decoded, placed and painted? | [Kitty graphics compatibility](kitty-graphics-compatibility.md) · [Sixel graphics compatibility](sixel-graphics-compatibility.md) |
| Which data does the native editor retain, and how do I measure it? | [Native editor memory](native-editor-memory.md) |

## Data and trust boundaries

| If you are changing… | Read |
| --- | --- |
| Persisted preferences, data directories, export, or migrations | [Settings, data, and migrations](settings-data-and-migrations.md) |
| Synchronization, remote publication, recovery, or a custom backend | [Cloud Sync v3](cloud-sync-v3.md) |
| Credentials, external command inputs, or support diagnostics | [Secrets and sensitive data](secrets-and-sensitive-data.md) |
| Structured operation events or terminal recording | [Audit integration](audit-integration.md) |

## Run, verify and release

| Need | Read |
| --- | --- |
| Run the desktop or browser host | [Local development](local-development.md) |
| Locate the failing layer and gather a useful reproduction | [Debugging](debugging.md) |
| Write a regression test or select a fixture | [Testing and fixtures](testing-and-fixtures.md) |
| Choose a package check, UI audit (`audit_ui.py`), locale audit, or test audit | [Verification](verification.md) |
| Measure a hot path or interpret a recorded experiment | [Performance and benchmarking](performance-and-benchmarking.md) |
| Prepare application releases, repair assets, or distinguish plugin publication | [Release process](release-process.md) · [Nix packaging](../../nix/README.md) |

## Dated audits and benchmark evidence

- Browser Demo and WSS versus desktop: [parity audit](wasm-desktop-parity.md) and [page, settings and shortcut inventory](wasm-desktop-parity-inventory.md). Use the stated baseline for observations and the linked code for current behavior.
- Loopback SSH parsing: [September 11, 2026 benchmark](benchmarks/ssh-background-2026-09-11.md) and [raw samples](benchmarks/ssh-background-2026-09-11.json). The optional checkout-local note `benchmarks/mixed-text-2026-09-11.md` records a rejected batching experiment; it is not shipped with the guide.

The [user guide](../user-guide/en/README.md) describes product workflows. The [system invariants](../SYSTEM_INVARIANTS.md) cover input routing, modal layering, rendering and session contracts. Dated experiments and local notes do not define current contributor requirements.
