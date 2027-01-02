# OxideTerm User Guide

OxideTerm Native is a Rust/GPUI SSH workspace with terminal, SFTP, forwarding, Host Tools, a built-in SQLite database workbench, remote desktop sessions, privacy protections, settings, cloud sync, plugins, AI assistance, and a standalone CLI companion. The desktop app is the product surface; the CLI is an automation and diagnostics companion.

Open your [first SSH session](getting-started.md), or go straight to [connection recovery](troubleshooting.md#connection-and-transfer-checks).

## Guides

- [Workspace Navigation](./workspace.md): tabs, splits, and sidebars, Host Tools customization, container and Redis tools, terminal helpers and OSC surfaces, remote IDE workflows, and the SQLite database workbench.
- [Getting Started](./getting-started.md): first launch, interface style and localization, local terminal profiles, startup workspace restore, saved connection setup, and configuration locations.
- [Application Guide](./app.md): Modern and Classic interface styles, 74 built-in themes and frosted glass, tabs, sessions, SFTP and Local File Manager, IDE, the built-in SQLite database workbench, forwarding, Host Tools, remote desktop, three-layer privacy protection, the advanced command sender, and Settings.
- [OxideSens and MCP](./ai-and-mcp.md): configure models, attach context, approve tools, use subagents and ACP, manage knowledge and skills, and connect external MCP clients.
- [Architecture](./architecture.md): how the desktop app is organized, including nodes, terminals, Host Tools, modem transfers, remote desktop, SFTP, IDE, AI, plugins, sync, security, and CLI boundaries.
- [Desktop Workflows](./desktop.md) covers [RDP, VNC, and SPICE](./desktop.md#remote-desktop), split layouts, [shell integration](./desktop.md#shell-integration-and-semantic-prompts), [terminal triggers](./desktop.md#terminal-triggers), [app lock](./desktop.md#app-lock), terminal file transfers, [session logs](./desktop.md#session-logs), audit, and session recordings.
- [CLI Companion](./cli.md): common headless workflows for diagnostics, settings, connections, backups, cloud sync, and automation.
- [Connections and Forwards](./connections-and-forwards.md): saved SSH profiles, [dynamic host discovery](./connections-and-forwards.md#dynamic-discovery), [FIDO2 security keys](./connections-and-forwards.md#fido2-security-keys), other authentication methods, imports, serial terminals, and forwarding.
- [Cloud Sync and Backups](./cloud-sync-and-backups.md): first-device setup, a second device, conflicts, interrupted sync, backups, and restore plans.
- [Portable `.oxide` Bundles](./portable-oxide.md): encrypted import/export, portable-folder setup, credential migration, and data-directory backups.
- [Plugins and Secrets](./plugins-and-secrets.md): install and update plugins, review permissions, and manage credentials and managed SSH keys in system or portable storage.
- [Native Plugin Development](./plugin-development.md): manifest-only, process, and WASM plugin development for the native app.
- [Troubleshooting](./troubleshooting.md): SSH and transfers, remote desktop, containers and Redis, dynamic discovery, Cloud Sync, plugins, AI and MCP, and CLI diagnostics.
