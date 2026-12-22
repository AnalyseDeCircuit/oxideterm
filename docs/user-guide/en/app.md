# Application Guide

This guide introduces the OxideTerm desktop app. Use it for day-to-day terminal, SSH, file, forwarding, Host Tools, remote desktop, AI, plugin, sync, and settings work. The `oxideterm` CLI is a separate companion for automation, diagnostics, CI, migration, and recovery.

## First Run

Open OxideTerm from your operating system launcher. On first run, start with a local terminal tab before adding remote hosts. A local tab confirms that rendering, keyboard input, shell startup, font settings, and theme settings work on the current machine.

Recommended first pass:

1. Open a local terminal.
2. Type a simple command such as `pwd` or `echo ok`.
3. Open Settings and review terminal font, theme, shell, and AI settings.
4. Add one saved SSH connection.
5. Connect to the host and verify terminal input, file browsing, Host Tools, and connection status.

For the complete first login, including checking the host key and reopening the saved profile, see [Getting started](getting-started.md).

## App Layout

The top bar selects the visible tab scope. The left activity bar opens Connection Manager and global pages; the right activity bar opens OxideSens and individual Host Tools. See [Workspace Navigation](workspace.md) for filtering, shortcuts, background tasks, and quick-command groups.

Primary areas:

- **Connection Manager**: saved connections and discovered hosts.
- **Active Sessions**: active SSH nodes and terminal sessions.
- Connection pool: reusable connection/runtime state.
- Connection monitor and Host Tools: connection health, processes, containers, Redis, services, terminal multiplexers, packages, logs, ports, filesystems, and metrics.
- Connection matrix: a broader connection overview.
- File Manager: browse local files. Use SFTP to browse and preview remote files, upload or download them, or open them for editing.
- Remote desktop: open an RDP, VNC, or SPICE connection in its own viewer tab.
- Plugins: install, enable, disable, and configure plugins.
- Cloud sync: sync app state and inspect sync status.
- Notifications: review app events and warnings.
- Settings: configure app behavior.

Tabs are the main work surface. A tab can hold a local terminal, SSH terminal, SFTP view, IDE workspace, remote desktop view, settings page, file manager, plugin manager, monitor, or other app surface.

## Tabs and Panes

Use tabs to separate tasks. Use split panes inside a terminal tab when one task needs multiple shells side by side.

Terminal state belongs to the pane. Closing a pane closes the visible terminal, but it should not be treated as deleting a saved connection profile. For remote work, connection/runtime state is tracked separately from the visible terminal tab.

Typical terminal workflow:

1. Open or select a saved connection.
2. Start an SSH terminal.
3. Split the terminal if needed.
4. Use command marks and shell history to follow command output.
5. Keep the connection monitor visible for long-running or unstable sessions.

Terminal-adjacent helpers stay tied to the active terminal pane:

- See [Terminal tools](workspace.md#working-in-a-terminal) for opening links, composing multiline commands, and uploading clipboard images over SFTP.
- Configure terminal background images from Settings; the background is visual state, not terminal scrollback.
- When an X/Y/ZMODEM prompt appears after a real transfer command such as `rz`, `sz`, `rx`, or `rb`, choose the local file or directory and watch progress from the visible prompt/notification.
- Manage privilege credentials from Settings. Do not place sudo/su passwords in connection names, notes, quick commands, AI prompts, logs, or support bundles.

### Advanced command sender

Use the advanced command sender when the same input must be delivered to one or more terminal panes on a schedule. It supports text or hexadecimal input, line or character pacing, repeat counts, and current, all, or explicitly selected terminal targets.

The sender freezes its target panes when a job starts. Changing tabs or opening panes does not widen a running job, and a closed target is skipped rather than replaced or reconnected. Hiding the sender panel does not cancel an active job; stop it explicitly when needed. Progress counts local terminal-input acceptance, not remote command completion.

## Saved Connections

Use saved connections for hosts you connect to repeatedly. A saved connection can include:

- Name, host, port, and username.
- Group, color, and tags for navigation.
- Authentication mode, such as SSH agent, key, password, or default SSH behavior.
- Optional connection behavior such as post-connect commands.
- Optional proxy or jump-host configuration when supported by the configured connection.

Use groups and tags for navigation. Do not store passwords or token values in names, groups, tags, or notes.

## Connecting to Hosts

Open a saved connection in **Connection Manager**. The app creates runtime state for the SSH node and opens a terminal when the connection succeeds.

If a host disconnects, use the connection pool or monitor to understand whether the runtime is reconnecting, stale, or unavailable. Reconnect from the app state instead of recreating the saved profile.

If your hosts come from a plugin-managed inventory, set up [Dynamic discovery](connections-and-forwards.md#dynamic-discovery). Open the host from its source group in the connection tree or search for it in the Command Palette.

## SFTP and Remote Files

Open SFTP for the remote host to:

- Browse remote directories.
- Preview files before downloading or editing.
- Upload and download files.
- Start large transfers and track their progress.
- Retry transfers after reconnecting an unstable host.

File Transfer settings default to **Auto**: SFTP remains the browsing and preferred transfer protocol, while legacy SCP is used only when the connected POSIX host cannot open its SFTP subsystem. You can force SFTP or SCP for compatibility testing. SCP can pause and resume while its current channel is alive, but a retry after disconnect starts from the beginning because legacy SCP has no offset-resume protocol.

For PDF, SQLite, or certificate previews, install and enable **PDF Preview**, **SQLite Preview**, or **Certificate Viewer** in **Plugin Manager → Plugin Marketplace**. The plugins run locally for both File Manager and SFTP previews; they are not installed on the SSH host. SQLite browsing is read-only, and certificate previews do not display private keys. File browsing and transfers remain available without these preview plugins.

Terminal-native modem transfers are separate from SFTP. Run the remote transfer program (such as `rz` for upload or `sz <file>` for download), then choose the local file or directory when OxideTerm detects the transfer. For serial devices that require manual negotiation, use **Binary transfer** in the serial control bar after starting the device's transfer program.

## IDE Workspace

Open an IDE workspace for a connected node and choose a remote folder. See [IDE workflows](workspace.md#work-with-project-files-in-the-ide) for converting a terminal, transferring an individual file, opening files by name, and editing with multiple cursors.

Choose **SFTP** or **SSH** file access. SSH offers **Pure Shell commands** or an agent installed, updated, or reused on demand. Pure Shell access uses the selected environment's Linux utilities without installing an agent; agent access provides symbol services and directory watching when supported. Watching is unavailable for terminal-converted IDEs. From an idle terminal, **Convert to IDE** keeps the current user, container, and working directory. Terminal input pauses during conversion, and you can return to the original terminal.

IDE and SFTP editing share the same search and replacement controls: case sensitivity, regular expressions, multiline paste, explicit newline insertion, capture-group replacement, and replace all. Each input has its own undo history. Dragging a text selection beyond the editor's top or bottom edge scrolls the document.

IDE workspace state is separate from an ordinary terminal tab. The active editor tab, project root, dirty buffers, and open files belong to the IDE surface. If the connection is interrupted, reconnect before relying on saves or project search.

Shell and configuration languages such as Bash, Zsh, Python, JSON, YAML, TOML, and Markdown are built in. Install and enable language plugins from the marketplace for Rust, Go, C/C++, JavaScript, TypeScript, and other separately distributed grammars. Text editing remains available without a matching grammar; highlighting and grammar-based features require language support on the local device, independently of the remote agent.

## Port Forwarding

Use the forwarding UI for local, remote, and dynamic forwards:

- Local forward: expose a local port that connects to a remote target.
- Remote forward: expose a remote port that connects back to a local target.
- Dynamic forward: create a SOCKS-style tunnel.

Use auto-start only for forwards that should start whenever the owning connection opens. Keep the connection monitor visible when testing a new forward.

For forwarding without a terminal, use [Standalone SSH Tunnels](connections-and-forwards.md#standalone-ssh-tunnels). These profiles have their own application-startup policy and can be managed in Connection Manager.

## Host Tools and Remote Desktop

Open a tool from the right activity bar and select the local machine or a connected host in its panel. Use [Containers](workspace.md#manage-containers) to manage containers and images, or [Redis](workspace.md#browse-and-edit-redis-keys) to browse and edit keys. Other tools cover processes, services, terminal multiplexers, packages, logs, ports, filesystems, scheduled tasks, and host metrics.

Under **Terminal multiplexers**, select the host and switch between tmux, Zellij, and Herdr. Expanding a running session loads its tree: Zellij shows tabs and panes, Herdr shows workspaces, tabs and panes. A pane row shows the label you or the program set, otherwise its terminal title, and only then the agent running inside it; a separate chip names the agent state when the server reports a known one. Use the controls beside an object to focus, create, split, rename, run a command in a pane, read a pane's recent output, or close it where supported. Closing an object, stopping a session and deleting a stopped session each ask for confirmation. Attach opens a terminal on the selected host, and **Attach to session** reopens an exited or stopped one. Herdr also offers **Attach to agent**, on a pane the server reports as an unlinked agent.

For a [remote desktop](desktop.md#remote-desktop), install and enable **RDP**, **VNC**, or **SPICE** in **Plugin Manager → Plugin Marketplace**, then select the protocol in **New Connection** or reopen a saved profile in **Connection Manager**. Windows WSL Graphics has its own built-in viewer.

## AI Sidebar

Open **OxideSens** from the right activity bar to explain selected terminal output, inspect files, or work with the active workspace. Follow [OxideSens and MCP](ai-and-mcp.md) to configure a model and attach the context you need. Edit notes in **Knowledge** on the activity bar. Grant external editors and command-line assistants access separately through [Public MCP](ai-and-mcp.md#public-mcp).

## Settings

Use Settings for interactive configuration:

- General app behavior.
- Appearance, theme, and whole-window opacity.
- Terminal renderer, shell, font, encoding, background images, transfer helpers, and local terminal behavior.
- Privilege credentials and their prompt/scope settings.
- SSH, reconnect, SFTP, and IDE behavior.
- AI providers, model selection, memory, tool use, and Knowledge embedding or retrieval settings.
- Keybindings, help, and update information.

Use the desktop UI when you are making exploratory or visual changes. Use the CLI only when the change must be scripted or repeated across environments.

## Plugins

Use the plugin manager to install, enable, disable, update, and configure plugins. Review plugin permissions and settings before enabling plugins you did not write.

Plugin settings and plugin secrets should be managed through app surfaces designed for that purpose. Do not put secret values in plugin names, labels, or ordinary text fields unless the field is explicitly a secret field.

## Cloud Sync and Backups

Use Cloud Sync from the desktop app when you want to inspect sync status, run a manual sync, or resolve user-visible sync issues. Keep backups enabled before applying high-impact imports, restores, or sync changes.

For a support bundle or automated restore plan, use the CLI companion after confirming the issue in the desktop app.

## CLI Companion

Use the CLI companion when the work is headless, repeatable, or diagnostic:

- `doctor` and support reports.
- Scripted settings changes.
- Headless connection validation.
- Backup, restore, and cloud-sync automation.
- CI checks for exported configuration.

For normal daily work, start in the desktop app. The CLI should support the desktop workflow, not replace it.

### Open a local terminal from another tool

Install the CLI companion from Settings, then open a new tab in a project directory:

```sh
oxideterm terminal --cwd ~/project
oxideterm terminal --cwd ~/project -- claude --resume SESSION_ID
oxideterm terminal --cwd ~/project -- codex resume SESSION_ID
```

OxideTerm starts if necessary; otherwise the existing instance opens a new tab. This command targets the application's active data directory, so it does not accept the CLI's isolated `--config-dir` or `--profile` options.

Without a program, the tab uses your configured shell. With a program, OxideTerm resolves it using the caller's `PATH` and passes each argument literally. Quote paths with spaces. Relative working directories are resolved from the caller's directory; relative executable paths are resolved inside the selected working directory. On Windows, invoke batch files through an explicit `cmd.exe /c` command.

Shell expressions require an explicit shell:

```sh
oxideterm terminal --cwd ~/project -- /bin/zsh -lc 'echo hello; exec zsh'
```

Launch arguments travel through a one-shot pipe and authenticated local IPC, not a temporary file. The request limit is 60 KiB. Exit status zero means the launch was dispatched, not that the child program finished successfully. Split panes use the configured shell rather than replaying the launch command.
