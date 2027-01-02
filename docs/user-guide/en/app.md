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
- Database Workbench (SQLite): open local SQLite files (or read-only SFTP/IDE snapshots) in a dedicated data grid, SQL editor, DDL designer, ER diagram, and DBA workbench.
- Remote desktop: open an RDP, VNC, or SPICE connection in its own viewer tab.
- Themes and Appearance: switch between Modern and Classic shells, browse 74 built-in themes, configure frosted glass, and customize UI and terminal fonts.
- Plugins: install, enable, disable, and configure plugins.
- Cloud sync: sync app state and inspect sync status.
- Notifications: review app events and warnings.
- Settings: configure app behavior.

Tabs are the main work surface. A tab can hold a local terminal, SSH terminal, SFTP view, IDE workspace, SQLite database workbench, remote desktop view, settings page, file manager, plugin manager, monitor, or other app surface.

## Interface, Themes, and Fonts

- **Modern and Classic shells:** Fresh installations start in the **Modern** (OxideSens) interface style with rounded workspace sheets, seamless active tab openings, and floating command-bar chrome. Existing profiles keep their saved layout and receive a one-time opt-in prompt; switch between **Modern** and **Classic** anytime under **Settings → Appearance → Interface Style** or via the Command Palette.
- **Cross-platform frosted glass and window blur:** On macOS, native window vibrancy uses real window blur radius scaled by the **Frosted Glass Blur Strength** slider, paired with a unified cross-page **Frosted Glass Opacity** budget across terminals, Dashboard, Database Workbench, IDE, and Welcome views without extra blur bleed on docked sidebars. On Windows and Linux, translucent workspaces honor platform glass capabilities, render-profile gating, and wallpaper priority.
- **Themes Gallery:** Open **Settings → Themes** to browse 74 built-in themes with **All**, **Dark**, **Light**, and **Custom** tabs plus **Classic**, **Mineral**, and **Poetic** style filters. A live miniature workspace window previews Classic or Modern chrome as you hover or arrow through themes. You can choose **Application theme** and **Terminal theme** independently, configure separate light and dark theme slots when following system appearance, and create, import, or export custom themes using the interactive HSV color picker (also available in highlight rules, quick-command group icons, and local file bookmarks).
- **Grouped font pickers:** Both the terminal font picker (**Settings → Terminal → Display**) and **Settings → Appearance → UI Font** group **Built-in** and **System fonts** with instant search and custom font stack entry. Bundled JetBrains Mono has been upgraded to `JetBrainsMono NF`; Meslo is no longer bundled (install it on your system and re-select it if needed).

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

Use the advanced command sender when the same input must be delivered to one or more terminal panes on a schedule. It supports text or hexadecimal input, line or character pacing, repeat counts, and current, all, or explicitly selected terminal targets. When expanded (down to a compact `180px` minimum height), the editor includes gutter line numbers with active-line highlighting and a per-sender syntax highlighting language selector (defaulting to `Bash`).

The sender freezes its target panes when a job starts. Changing tabs or opening panes does not widen a running job, and a closed target is skipped rather than replaced or reconnected. Hiding the sender panel does not cancel an active job; stop it explicitly when needed. Progress counts local terminal-input acceptance, not remote command completion.

## Saved Connections

Use saved connections for hosts you connect to repeatedly. A saved connection can include:

- Name, host, port, and username.
- Group, color, and tags for navigation.
- Authentication mode, such as SSH agent, key, password, or default SSH behavior.
- Optional connection behavior such as post-connect commands.
- Optional proxy or jump-host configuration when supported by the configured connection.

Use groups and tags for navigation, and use batch editing in **Connection Manager** when updating shared fields across multiple saved connections. Do not store passwords or token values in names, groups, tags, or notes.

## Connecting to Hosts

Open a saved connection in **Connection Manager**. The app creates runtime state for the SSH node and opens a terminal when the connection succeeds.

If a host disconnects, use the connection pool or monitor to understand whether the runtime is reconnecting, stale, or unavailable. Reconnect from the app state instead of recreating the saved profile. In **Active Sessions**, use **Reconnect All** in the header to restore disconnected sessions together, or **Disconnect & Remove** to cleanly close and remove any live session type.

If your hosts come from a plugin-managed inventory, set up [Dynamic discovery](connections-and-forwards.md#dynamic-discovery). Open the host from its source group in the connection tree or search for it in the Command Palette.

## SFTP and Remote Files

Open SFTP for the remote host to:

- Browse remote directories.
- Preview files before downloading or editing.
- Upload and download files.
- Start large transfers and track their progress.
- Retry transfers after reconnecting an unstable host.

File Transfer settings default to **Auto**: SFTP remains the browsing and preferred transfer protocol, while legacy SCP is used only when the connected POSIX host cannot open its SFTP subsystem. You can force SFTP or SCP for compatibility testing. SCP can pause and resume while its current channel is alive, but a retry after disconnect starts from the beginning because legacy SCP has no offset-resume protocol.

Configure **SFTP preview size limit** and **Local preview size limit** (`1–512 MB`, default `10 MB`) under **Settings → SFTP Transfer → Transfer Performance**.

Previewing `.sqlite`, `.sqlite3`, or header-verified `.db` / `.db3` files in Local File Manager or SFTP opens directly in the built-in read-only SQLite workbench (reusing secure SFTP snapshots and pre/post-transfer WAL/journal consistency checks); the legacy **SQLite Preview** plugin is no longer needed and can be uninstalled. For PDF or certificate previews, install and enable **PDF Preview** or **Certificate Viewer** in **Plugin Manager → Plugin Marketplace**. Preview plugins run locally for both File Manager and SFTP previews; they are not installed on the SSH host, and certificate previews never display private keys. File browsing and transfers remain available without preview plugins.

Built-in and plugin file previews include:

- **Plain text:** Regular text files in Local File Manager open in the selectable read-only editor.
- **PDF:** Bidirectional pan/scroll, pinned toolbar, continuous page slider, trackpad pinch and `Cmd/Ctrl + Scroll` zoom, and an editable `25%–400%` zoom input with `25%` step buttons.
- **Fonts, archives, binaries, and certificates:** Dedicated preview views for font specimens (`TTF`/`OTF`/`WOFF`), archive directories (`ZIP`/`TAR`/`TAR.GZ`/`TAR.ZST`), binary inspection, and X.509 certificates.

In **Local File Manager**, the sidebar shows drive capacity bars, a **Recent** folders section, and customizable favorite bookmarks (40 icons, 8 preset color swatches, and an HSV color picker). In both Local File Manager and SFTP, path breadcrumbs expand the active directory segment across available path-bar width instead of truncating it at `120px`.

Terminal-native modem transfers are separate from SFTP. Run the remote transfer program (such as `rz` for upload or `sz <file>` for download), then choose the local file or directory when OxideTerm detects the transfer. For serial devices that require manual negotiation, use **Binary transfer** in the serial control bar after starting the device's transfer program.

## IDE Workspace

Open an IDE workspace for a connected node and choose a remote folder. See [IDE workflows](workspace.md#work-with-project-files-in-the-ide) for converting a terminal, transferring an individual file, opening files by name, and editing with multiple cursors.

Choose **SFTP** or **SSH** file access. SSH offers **Pure Shell commands** or an agent installed, updated, or reused on demand (Remote Agent 1.0.1, protocol 7, with themed update prompts). Pure Shell access uses the selected environment's Linux utilities without installing an agent; agent access provides symbol services and directory watching when supported. Watching is unavailable for terminal-converted IDEs. From an idle terminal, **Convert to IDE** keeps the current user, container, and working directory. Terminal input pauses during conversion, and you can return to the original terminal.

All Remote IDE access modes (Remote Agent, SSH Shell commands, Shell-IDE, and SFTP) support full file previews: installed preview plugins, built-in images, font specimens (`TTF`/`OTF`/`WOFF`), archive directory listings (`ZIP`/`TAR`/`TAR.GZ`/`TAR.ZST`), chunked streaming read-only previews for oversized text and log files, and built-in read-only SQLite workbench handoff (with WAL-checked snapshots and certificate-only PEM extraction that strips private keys).

IDE and SFTP editing share the same search and replacement controls: case sensitivity, regular expressions (including bounded advanced regex with lookaround and backreferences), multiline paste, explicit newline insertion, capture-group replacement, and replace all. Each input has its own undo history. Dragging a text selection beyond the editor's top or bottom edge scrolls the document.

In Markdown editing and previews, the source editor highlights LaTeX math (`$...$` / `$$...$$` / `math` / `katex` fences) and embedded fenced-code/HTML blocks using installed language plugins; rendered Markdown previews across Knowledge Base, Remote IDE, and SFTP use a centered `1120px` maximum reading width.

IDE workspace state is separate from an ordinary terminal tab. The active editor tab, project root, dirty buffers, and open files belong to the IDE surface. If the connection is interrupted, reconnect before relying on saves or project search.

Shell and configuration languages such as Bash, Zsh, Python, JSON, YAML, TOML, and Markdown are built in. Install and enable language plugins from the marketplace for Rust, Go, C/C++, JavaScript, TypeScript, and other separately distributed grammars. Text editing remains available without a matching grammar; highlighting and grammar-based features require language support on the local device, independently of the remote agent.

## Built-In SQLite Database Workbench

SQLite is a first-class connection and active session type alongside SSH, Serial, and Remote Desktop. Open a local SQLite database from **New Connection → SQLite**, the Command Palette (**Open SQLite Database…** / **New SQLite Database**), or by previewing a `.sqlite`, `.sqlite3`, `.db`, or `.db3` file in Local File Manager, SFTP, or Remote IDE. Local connections can switch between **Read-Only** and **Read-Write** in the workbench toolbar; remote SFTP/IDE previews stay read-only.

Key capabilities:

- **Object tree and SQL workspace:** Resizable sidebar listing tables, views, indexes, and triggers; multi-tab workspace with SQL syntax highlighting, contextual completion, formatting, parameter placeholders, bookmarks, snippets, query history, and confirmation before potentially destructive SQL (`DROP`, `TRUNCATE`, or `DELETE`/`UPDATE` without `WHERE`).
- **Virtualized DataGrid:** Smooth virtual scrolling for large result sets, inline transactional editing with multi-step Undo/Redo, SQL preview, and atomic commits/rollbacks, visual `WHERE` filter builder, column visibility picker, PK/FK badges with foreign-key jump, multi-cell copy (value, JSON, or `INSERT` SQL), row insert/delete, and custom page sizes (`1–5000`) with direct page jump.
- **Value Inspector:** Inspect selected cells as formatted JSON, hex/ASCII dump, inline image preview, or automatic Unix timestamp (seconds/milliseconds) to UTC conversion, with binary import and export.
- **Visual DDL, ER diagram, BI charts, and DBA tools:** Visual table, index, view, and trigger designer; interactive Sugiyama auto-layout ER diagram with minimap, trackpad pan/pinch-zoom, and SVG export; one-click bar, line, and pie charts (exportable to SVG or PNG); Overview and PRAGMA maintenance (Integrity Check, `VACUUM`, `ANALYZE`, and WAL Checkpoint with read-only guards), Global Search, Schema/Data Diff, cross-database table transfer, mock data generator, data dictionary and multi-language code generation, CSV/JSON/XLSX/SQL import, and export to CSV, JSON, SQL `INSERT`, Markdown, or Excel (`.xlsx`).

Database engine plugins can also plug into this native workbench over the open `db.*` protocol with host-managed SSH tunneling.

## Port Forwarding

Use the forwarding UI for local, remote, and dynamic forwards:

- Local forward: expose a local port that connects to a remote target.
- Remote forward: expose a remote port that connects back to a local target.
- Dynamic forward: create a SOCKS-style tunnel.

Use auto-start only for forwards that should start whenever the owning connection opens. Keep the connection monitor visible when testing a new forward.

For forwarding without a terminal, use [Standalone SSH Tunnels](connections-and-forwards.md#standalone-ssh-tunnels). These profiles have their own application-startup policy and can be managed in Connection Manager.

## Host Tools and Remote Desktop

Open a tool from the right activity bar and select the local machine or a connected host in its panel. Use [Containers](workspace.md#manage-containers) to manage containers and images, or [Redis](workspace.md#browse-and-edit-redis-keys) to browse and edit keys. Other tools cover processes, services, terminal multiplexers, packages, logs, ports, filesystems, scheduled tasks, and host metrics.

Under **Terminal multiplexers**, select the host and switch between tmux, Zellij, and Herdr. On remote hosts, you can switch users with `sudo` elevation to view and manage another user's multiplexer sessions (using saved-credential revalidation or an isolated password prompt). Expanding a running session loads its tree: Zellij shows tabs and panes, Herdr shows workspaces, tabs and panes. A pane row shows the label you or the program set, otherwise its terminal title, and only then the agent running inside it; a separate chip names the agent state when the server reports a known one. Use the controls beside an object to focus, create, split, rename, run a command in a pane, read a pane's recent output, or close it where supported. Closing an object, stopping a session and deleting a stopped session each ask for confirmation. Attach opens a terminal on the selected host, and **Attach to session** reopens an exited or stopped one. Herdr also offers **Attach to agent**, on a pane the server reports as an unlinked agent.

For a [remote desktop](desktop.md#remote-desktop), install and enable **RDP**, **VNC**, or **SPICE** in **Plugin Manager → Plugin Marketplace**, then select the protocol in **New Connection** or reopen a saved profile in **Connection Manager**. Windows WSL Graphics has its own built-in viewer.

## Privacy Protection

OxideTerm provides three layers of screen and workspace privacy, configured under **Settings → General → Privacy** and toggled from the Command Palette or the titlebar **Privacy** pill dropdown (which lets you toggle Privacy Mode, Privacy Curtain, Screen Capture Protection, or **Turn off all protections** in one click):

1. **OS screen-capture protection:** Enable **Prevent screen capture** to hide OxideTerm windows from OS screenshots and screen-recording/screen-sharing tools on macOS and Windows.
2. **Privacy Curtain:** Activate a hover-to-peek frosted curtain over the workspace when working in shared spaces, or enable **Blur inactive panes in Privacy Mode** to obscure unfocused panes automatically.
3. **Live terminal redaction and workspace-wide masking:** Redact secrets/tokens and IP addresses/emails in live terminal output, and use **Copy Redacted** from the terminal menu when sharing snippets. Privacy Mode also extends masking across dynamic OSC titles, notifications and audit details, Host Tools, Remote Desktop, Known Hosts, OxideSens runbooks and approval cards, SQLite grids/paths/inspector, SFTP, and Local File Manager paths.

## AI Sidebar

Open **OxideSens** from the right activity bar to explain selected terminal output, inspect files, or work with the active workspace. Toggling OxideSens Safe Mode takes effect immediately on active and queued turns. Follow [OxideSens and MCP](ai-and-mcp.md) to configure a model and attach the context you need. Edit notes in **Knowledge** on the activity bar. Grant external editors and command-line assistants access separately through [Public MCP](ai-and-mcp.md#public-mcp).

## Settings

Use Settings for interactive configuration:

- **General:** startup behavior including **Restore previous workspace** (`Off`, `Restore tabs (connect on demand)`, or `Restore tabs and reconnect`), App Lock, **Privacy** protections, display language (16 languages), offline mode, external connection URIs, data directory, and CLI companion.
- **Appearance** and **Themes:** **Interface Style** (`Modern` or `Classic`), density, animations, backgrounds, cross-platform frosted glass and blur controls, grouped **UI Font** picker, and the 74-theme gallery.
- **Terminal:** renderer, shell, grouped font picker, encoding, background images, command marks/boundary inference/outline, transfer helpers, session logging, and local terminal behavior.
- **Credentials:** privilege credentials, SSH login credentials, and TOTP settings.
- **Connections, Discovery, SFTP Transfer, IDE, and Network:** SSH defaults, reconnect policy, **Host Tool Defaults** (including hiding tools and creating custom right-toolbar groups), dynamic discovery, SFTP/Local preview size limits (`1–512 MB`), and IDE agent settings. You can also right-click the left activity bar, right host tools rail, or terminal bottom bar directly to customize visible controls or reset to defaults.
- **OxideSens:** AI providers, model selection, **Chat Font Size**, **Show conversation outline**, memory, tool use, MCP servers, and Knowledge Base embedding or retrieval settings (Knowledge Base settings are consolidated directly inside **Settings → OxideSens**).
- **Keybindings** and **Help & About:** keyboard shortcuts, diagnostics, legal/third-party licenses, and update information. (The legacy 1.x → 2.0 migration dialog has been removed.)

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
