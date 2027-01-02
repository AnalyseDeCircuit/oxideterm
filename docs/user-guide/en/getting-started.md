# Getting Started

## Install Shape

Native packages bundle the desktop app, icons, Linux musl remote file/code-agent
binaries, and the standalone `oxideterm` CLI companion. The remote agent uses
stdio JSON-RPC for structured file, search, Git, and symbol operations; it is
not an SSH authentication agent and does not own terminal, SFTP, or forwarding
connections. The desktop app is the main entry point.

On macOS, packaged artifacts include a `.dmg`, an `.app.zip`, and a portable archive. Linux and Windows portable packages use platform-appropriate archive formats.

To change launch at login on macOS, manage OxideTerm under Login Items in System Settings.

## First Launch

Use the left activity bar for connections and global pages, the top bar to filter tabs, and the right side for OxideSens and Host Tools. See [Workspace Navigation](workspace.md).

1. Download the package for your OS and processor from the [official releases](https://github.com/AnalyseDeCircuit/oxideterm/releases). On macOS, open the DMG and drag OxideTerm to Applications; on Windows, run the installer. Linux packages include AppImage and distribution-specific packages. For an installation that carries its own data, see [portable folders](portable-oxide.md).
2. Start OxideTerm, pick your **Display Language** if prompted (16 UI languages with CLDR plural rules are included), and choose **Local Terminal** on the welcome screen. Run `echo ok` to check shell startup and keyboard input. Fresh installations default to the **Modern** interface style (OxideSens), while upgrades keep your existing shell choice with a one-time opt-in prompt; you can switch between **Modern** and **Classic** anytime in **Settings → Appearance → Interface Style** or from the Command Palette. In **Settings**, review the terminal font (OxideTerm bundles `JetBrainsMono NF`; Meslo is no longer bundled—install it on your system and select it if needed), 74 built-in themes, shell, and keyboard shortcuts before opening a remote session.
3. Choose **New Connection** and select **SSH** (or choose **Serial**, **Remote Desktop**, **Container**, or **SQLite** for other first-class connection types). Give the profile a recognizable name. Enter the server address, port and remote account supplied by your administrator. Choose the authentication method that server accepts; for a private key, select the private key file rather than its public counterpart.
4. Choose **Save & Connect**. On the first connection, compare the host-key fingerprint with a trusted copy from the administrator before accepting it. A key passphrase unlocks your private key; a server password signs in to the remote account. Saving a connection does not by itself authorize storing either secret.
5. At the remote prompt, run `hostname` and check the result. Close the terminal tab, open **Connection Manager**, and reopen the saved profile. A new terminal can use a node that is already connected.

To browse files on that server, open SFTP from its session rather than creating another saved host. To stop the connection used by all its tools, disconnect the node. [Connections and forwards](connections-and-forwards.md) explains the difference.

### Local Terminal Profiles and Startup Restore

- **Custom executable and launch arguments:** When creating a saved local terminal session, you can override the default shell with a custom **Executable** and space-separated **Arguments**—for example, `tmux` with `new -A -s work` on macOS and Linux, or `gsudo.exe` with `pwsh -NoLogo` on Windows. When arguments override the startup command or shell rc files, OxideTerm skips automatic shell-integration hooks so your custom launch flags run unmodified.
- **Startup workspace layout restore:** Under **Settings → General → Startup → Restore previous workspace**, choose **Off**, **Restore tabs (connect on demand)** (default), or **Restore tabs and reconnect**. OxideTerm saves lightweight, non-sensitive layout metadata (tab order, split trees and ratios, active tab, tab colors, local working directories, and connection references—never credentials) to `workspaces/last_layout.json`. Local tabs and pure-local splits reopen automatically; remote tabs reopen as wireframe placeholders that you can reconnect individually or together using **Reconnect All** in the **Active Sessions** sidebar header.

## Check The App

After the first local terminal and first SSH connection work, check the app surfaces you expect to use:

- **Connection Manager**: open and edit saved connections.
- **Active Sessions**: switch between connected SSH nodes, terminals, and other live sessions, or trigger **Reconnect All** after startup restore.
- Connection monitor and Host Tools: connection health, stale nodes, reconnect state, host resources, and action results.
- File Manager: browse local folders. Open SFTP on a connected node to browse remote files and transfer them.
- [Database Workbench (SQLite)](app.md#built-in-sqlite-database-workbench): save and open local SQLite files as a first-class connection type alongside SSH, Serial, and Remote Desktop, or inspect local and SFTP `.sqlite`, `.sqlite3`, `.db`, and `.db3` files directly in read-only mode.
- [Terminal tools](workspace.md#working-in-a-terminal): open links, compose multiline commands, and upload clipboard images.
- [Remote desktop](desktop.md#remote-desktop): install and enable the RDP, VNC, or SPICE plugin, then use **New Connection** or **Connection Manager**. Windows WSL Graphics has its own built-in viewer.
- [IDE workspace](workspace.md#work-with-project-files-in-the-ide): open a remote folder or convert a terminal that's already in the right environment.
- [OxideSens and MCP](ai-and-mcp.md): configure a model, then open OxideSens on the right and attach terminal output or a file. Set up [Public MCP](ai-and-mcp.md#public-mcp) separately if an external editor needs access to OxideTerm tools.
- Plugins: installed plugins and plugin settings.
- Cloud sync: sync status and backup state.

## CLI Companion Diagnostics

To check paths and application health without changing settings, run:

```sh
oxideterm paths
oxideterm doctor --strict
oxideterm report --json
```

During development, run the same commands through Cargo:

```sh
cargo run -p oxideterm-cli -- paths
cargo run -p oxideterm-cli -- doctor --strict
```

## Configuration Directory

The desktop app and CLI read the same configuration files. Use the desktop Settings UI for normal interactive changes. Use `paths` when you need to see the active files for diagnostics or scripting:

```sh
oxideterm paths --json
```

For scripts, CI, or migrations, the CLI can point at another config root:

```sh
oxideterm --config-dir ./fixtures/profile-a paths
OXIDETERM_CONFIG_DIR=./fixtures/profile-a oxideterm doctor --strict
```

Use named profiles when one config root must hold several isolated profiles:

```sh
oxideterm --config-dir ./fixtures --profile staging paths
```

Profile data is stored under `profiles/<name>` inside the selected config directory.

## Safe Write Pattern

For everyday app use, make ordinary configuration changes from Settings, Connection Manager, the privilege credentials page, the plugin manager, or the cloud sync surface. For scripted CLI writes, inspect the plan first, then repeat with `--yes` only when the change is expected:

```sh
oxideterm settings set terminal.fontSize 14 --dry-run --json
oxideterm settings set terminal.fontSize 14 --yes
```

Backups and restore flows should be used before high-risk changes such as bulk imports, cloud-sync apply, privilege credential changes, or `.oxide` imports.
