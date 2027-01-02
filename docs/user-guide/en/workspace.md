# Workspace Navigation

Use the top bar to choose which tabs to see, the left sidebar to manage connections, and the right sidebar for tools alongside your work.

This guide describes the native desktop app, the main OxideTerm product. The separate [Web/WASM build target](architecture.md#native-desktop-and-webwasm-target) (`oxideterm-gpui-web`) reuses the tab layout and context menu. It runs on the web without native detached windows, and its WSS gateway does not provide remote SFTP or remote desktop sessions.

A tab scope filters what you see. It does not choose the server that receives your keystrokes. In a mixed tab, click the intended terminal pane before typing; for Host Tools, check the target in the tool itself.

The **Active Sessions** sidebar supports multi-selection, bulk node removal, and a **Reconnect All** action in its header (especially helpful after startup layout restore). Read the confirmation against the selected nodes. Cleaning up inactive nodes preserves live subtrees; removing a saved profile in Connection Manager is a different operation.

## Choose a Tab Scope

The searchable Tab Scope selector in the top bar (an anchored bubble in Modern UI, centered in Classic UI) offers:

| Scope | Tabs shown |
| --- | --- |
| All tabs | Every tab in this window; the default view. |
| Global pages | Settings, Connection Manager, plugins, cloud sync, SQLite workbenches without a remote host, and other pages without a host connection. |
| Local terminals | Local shell tabs. |
| A connection | That connection's terminal, SFTP, IDE, forwarding, and connection-bound plugin pages. |
| A standalone file-transfer endpoint | Tabs that use that endpoint. A dual-endpoint tab appears in both scopes. |

Connections with the same address remain distinct when their account, saved identity, or route differs. A scope does not connect to a host or change the target of a command.

Switching scopes remembers the last selected tab for each scope during this window's lifetime. If it has closed, another remaining tab in that scope is selected. An empty scope offers **All tabs** rather than opening a different host. These selections are not synchronized or restored after restarting.

Filtering affects presentation only. Hidden terminals, transfers, forwarding, and background tasks continue running. A mixed split tab appears in every scope represented by its panes; switching scopes keeps the entire layout intact.

## Open and Organize Pages

Opening a page explicitly reveals its scope. For example, opening Settings switches a connection-filtered window to global pages; opening a connection's IDE reveals that connection. When already viewing all tabs, the window stays on all tabs. Background updates do not switch the scope.

Tab navigation, numeric shortcuts, and bulk-close actions use the visible tabs. Dragging changes the visible tabs' relative order without rearranging hidden tabs. Titles retain their full text; when they do not fit, scroll the tab strip horizontally. Closing or moving a page to another window updates the corresponding window's selection.

- **Tab environment colors:** Right-click a tab to assign an environment color (`Default`, `Red · Production`, `Amber · Staging`, `Green · Testing`, `Blue · Development`, `Purple`, or `Cyan`) so production and staging sessions stand out immediately.
- **Split layouts and pane zoom:** Dragging a split divider displays a live split-ratio HUD. Use **Enlarge pane** to temporarily zoom the focused pane to fill the tab, then restore the split without losing pane state. Inactive split panes dim softly across dark, OLED, and light themes so the focused pane stays obvious.
- **Startup layout restore:** When **Restore previous workspace** is enabled under **Settings → General → Startup**, OxideTerm restores your last tab order, split trees, ratios, and tab colors from `workspaces/last_layout.json`. Local tabs and pure-local splits reopen immediately; remote tabs appear as wireframe placeholders showing their proportional split layout and auth cues until you reconnect them individually or click **Reconnect All** in **Active Sessions**.

## Top Bar and Sidebars

- **Command palette:** use the search icon to find an action without remembering its shortcut.
- **Zen mode:** hide the surrounding navigation to concentrate on the current page (aligned cleanly with Modern UI top-bar chrome). Use the configured shortcut to leave it.
- **Privacy pill:** when any privacy protection is active, click the titlebar **Privacy** pill to toggle Privacy Mode, Privacy Curtain, Screen Capture Protection, or **Turn off all protections** from one dropdown.
- **Background tasks:** inspect the summary when background work is present.
- **Appearance:** the sun or moon shows the current light or dark mode. Configure both schemes in Settings before switching between them.
- **Right sidebar:** OxideSens and 12 individual Host Tools open beside the current workspace, organized by default into **Monitor**, **Operations**, and **Tools** groups with hover-pinning. You can hide any tool or create and reorder custom groups in **Settings → Connections → Host Tool Defaults** (or right-click toolbars to customize visible controls). **More** appears only when the available height cannot fit every visible tool.
- **Host Monitor and Quick Monitor:** the redesigned **System Monitor** panel presents arch/RTT badges, CPU/RAM sparklines, a per-core grid, dual-series network graphs, storage/GPU cards, and proportional process bars. Enable **Quick monitor** in **Settings → Connections → Host Tool Defaults** to show live resource metrics for the active SSH host in the terminal bottom bar; right-click its pulse icon to adjust the shared polling interval.
- **Per-user `sudo` multiplexers:** inside **Terminal multiplexers** (tmux, Zellij, and Herdr), switch target users with `sudo` elevation (revalidating saved credentials or prompting securely) to inspect and manage another user's sessions.
- **[App lock](desktop.md#app-lock):** use the lock at the bottom of the right sidebar to set up or lock the workspace while connections keep running.

The top bar remains available in full screen and hides in Zen mode. The placement of title-bar actions depends on the platform and window-button layout. Shortcut hints follow your configured bindings.

Host Tools operate on the connection selected in their panel, and terminal actions use the active pane. In a mixed split, check the actual target rather than treating the tab scope as a command destination.

## Manage Containers

### Choose a Host, Engine, and View

1. Open **Container** in the right sidebar (under **More** if needed). At the top of the panel, choose **This machine** or a connected SSH host.
2. Check the engine above the tabs. OxideTerm detects Docker, Podman, nerdctl (containerd), and WSL containers (`wslc`). If multiple engines respond, select the one running your workload. When there is one engine, the title also shows how the panel reached it: **Socket**, **TCP**, or **CLI**.
3. Choose the view for the resource you want to inspect. Click **Refresh** by the engine selector after installing or starting an engine, or when a terminal operation has changed the list.

| View | When to use it |
| --- | --- |
| **Containers** | Find a container by name or image, check its state, and inspect its configuration or logs. Sort by **CPU** or **Memory** when looking for a busy container. |
| **Images** | Search by repository, tag, or image ID; sort by **Size** or **Time**; pull, build, run, tag, or archive images. |
| **Volumes** | Find persistent data. Open **Inspect** for volume details and **Used by** to check which containers use the volume before removing it. |
| **Networks** | Open **Inspect** to check a network's configuration and endpoints. Use **Create** with a name and optionally a driver, for example `dev-net bridge` on Docker. |
| **Pods** | On Podman, see how many containers are in each pod. Open a pod row to inspect it or to start, stop, or restart it as a unit. |

Docker, Podman, and nerdctl also show **Registries**, a list of authenticated registries read from configuration on the selected host. A listed registry can still reject an expired login or a push to a repository your account cannot write.

If the engine is missing or the inventory differs from your terminal, confirm the host and account first. Run the matching check in a terminal on that host: `docker info`, `podman info`, `nerdctl ps -a`, or `wslc version --format json`. Missing executables, missing socket permissions, and a stopped daemon are different problems. On Windows, discovery needs Git Bash; a plain WSL distro does not count as the `wslc` container engine. If your shell explicitly chooses a different daemon or containerd namespace, compare a listing made with the host's default CLI settings, then refresh the panel.

### Control a Container, Read Logs, or Export It

If a service stopped unexpectedly, start with the logs rather than restarting it immediately:

1. In **Containers**, search for the service and click its row. Check its name, ID, and state. Open **Logs** for a recent snapshot and **Inspect** for configuration such as mounts or ports. For a running container, **Follow logs** opens a terminal that streams new lines. Stop the stream with **Ctrl+C** in that terminal; this stops the log command, not the container.
2. Once you are ready to change its state, choose **Start**, **Stop**, or **Restart** and confirm. **Pause** and **Resume** are unavailable on `wslc`. Use **Shell** to start a separate interactive shell in a running container. **Attach** connects to its main process; input or signals there can affect the service itself.
3. To take a filesystem snapshot, choose **Export** on an engine that offers it. Enter a writable path such as `/tmp/web-rootfs.tar` on a Linux host, click **Export**, and check the resulting terminal output. If the host is remote, download the archive from that path using SFTP. Container export does not back up mounted volumes or preserve image tags. Use **Images → Save** and **Images → Load** for an image archive instead, and back up mounted data separately.

### Find, Pull, Build, or Run an Image

Use this workflow to test an image on a development host:

1. In **Images**, choose **Pull** and enter `nginx:alpine`. The default registry for an unqualified name is `docker.io`. For a private registry, use **Log in** in **Images**, enter the registry's host, and authenticate in the terminal that opens. Then use the fully qualified repository and tag when pulling or pushing.
2. To build instead of pull, choose **Build** and enter the build arguments, for example `-t my-app:dev /home/me/my-app`. Use the build context path on the selected host. For a Dockerfile elsewhere, include `-f /path/to/Dockerfile`. Read the build output in the terminal, then refresh **Images** and search for the tag.
3. Expand the image row and click **Run**, or choose **Containers → Run** and supply the image. In **Run container**, name it `web-test` and choose **-d detached** for a background service. For this example, enter `127.0.0.1:8080:80` to publish the test port only on the engine host's loopback interface. Enter mounts one per line; for example, `/srv/data:/data:ro` mounts an existing host directory read-only. With a separate engine daemon, the source of a bind mount must exist on the daemon host.
4. Use **-it interactive** for a foreground test shell, and fill in the **Command** field if you need to override the image's default command. Use **--rm remove on exit** for disposable tests. After clicking **Run**, check the terminal for the container ID or runtime error, then refresh **Containers**. If the port is already in use, choose a different host port. If the container exits immediately, check **Logs**; leave **--rm remove on exit** off when you need the stopped container for diagnosis.
5. To publish an image you built, expand its row and click **Tag**. Use the destination reference, such as `registry.example.com/team/my-app:dev`, then click **Push** in **Images** and enter that exact reference. If push reports a missing tag or denies access, check the local image tag and the destination repository's write access separately.

### Check Disk Usage Before Cleaning Up

1. Under **Images**, click **Disk usage**. Docker and Podman offer it; nerdctl shows it if the installed CLI supports `system df`. The report covers the selected engine, so check its categories before deciding whether images, stopped containers, or volumes are the issue.
2. Start with an individual image or container you recognize. In **Images**, **Prune** targets dangling images, while **Prune unused** also removes other images not used by containers. **Remove stopped containers** in **Containers** applies to the selected engine, not just the rows matching your search.
3. Check **Volumes → Used by** and back up data before removing a volume. An unused volume can still contain a database or application data you need. Confirm the intended operation, then refresh and reopen **Disk usage** to see the result.

### Open a Direct Container Terminal

Use **New Connection → Container** to use Docker, Podman, or a Kubernetes context available to the app without opening an SSH session. For an engine on an SSH host, use **Shell** in that host's Container panel instead.

1. Click **New Connection** (+) in the left sidebar and choose **Container**. Select an **Engine**, then pick a running container or pod. For a Kubernetes pod with multiple containers, select **Pod container** as well. Check **Container details** to verify the mounts, ports, or networks where reported.
2. Choose a **Launch mode**: **Shell** for a fresh interactive shell (e.g. enter `/bin/sh` if the image lacks Bash), **Command** for a program such as `top -d 1`, or **Attach** for the main process's TTY.
3. Use **Save and Open** for a reusable profile, the split-button menu's **Open** for a one-off terminal, or **Save** to keep the profile for later. If the target was stopped or recreated, use **Refresh containers** and select the current target. If the engine socket is denied, check access for the account running OxideTerm or use an accessible rootless engine.

## Browse and Edit Redis Keys

### Discover Endpoints and Search the Key Tree

To look up a cache entry without opening a separate Redis connection:

1. Open **Redis** in the right sidebar (under **More** if needed), then select **This machine** or a connected SSH host. With `redis-cli` on that host, the default endpoint is `127.0.0.1:6379` relative to the selected host. The probe also recognizes running Docker or Podman containers by Redis, Valkey, or KeyDB in their image names. It runs `redis-cli` inside a discovered container, so that container does not need a published port. Windows probes need Git Bash.
2. Choose a server under **Endpoints**. If it requires authentication, enter the password in the panel and press **Enter**. Switching endpoints clears the password. Click **Probe Redis** after changing the server or container state. If the endpoint is listed but won't browse, check which endpoint you selected and whether it has a working `redis-cli` and accepts the credentials.
3. Expand a database such as `db0`, then expand colon-delimited key groups such as `cache:users`. The tree icon switches between **Show all databases** and **Show only databases with keys**. Use the all-databases view to find an empty database in which to create a key.
4. In **Search keys**, type a literal fragment such as `cache:users:` to filter the loaded tree. Press **Enter** to search the server for matches outside the initial results. The panel displays up to 200 keys per database, so narrow the search if the result is still too broad. Clear the query and press **Enter** again to return to the unfiltered server results.

### Find Expiring Keys and Change Their TTL

The key tree filters by database and key name; expiration is shown on the selected key. For a handful of candidates, narrow the search and open each key. **TTL** shows the remaining seconds or **Never expires**; if a key has expired, refresh the list. To change an expiration, click **TTL**, enter a positive whole number of seconds, and click **OK**. **Never** removes the expiration.

For a batch check, run this in a POSIX terminal on the host where the test Redis listens at `127.0.0.1:6379`. Both the [key scan](https://redis.io/docs/latest/develop/tools/cli/) and each [TTL lookup](https://redis.io/docs/latest/commands/ttl/) use database 0 on that endpoint. The output lists ordinary text keys under one prefix that expire within 60 seconds, without reading or changing their values. For an authenticated endpoint, use your existing authenticated setup rather than putting a password in the command.

```sh
redis_test() { redis-cli -h 127.0.0.1 -p 6379 -n 0 "$@"; }
redis_test --scan --pattern 'cache:users:*' |
while IFS= read -r key; do
  ttl=$(redis_test --raw TTL "$key")
  if [ "$ttl" -ge 0 ] 2>/dev/null && [ "$ttl" -le 60 ]; then
    printf '%s\t%s s\n' "$key" "$ttl"
  fi
done
```

### Preview, Create, Rename, and Edit Values

1. Click a key and confirm the database, type, size, and **TTL** in the detail view. Use **Text** for the literal value or **JSON** for structured inspection where available. A string that contains JSON is still a Redis string; the preview switch does not change its type.
2. To try an edit without touching a live key, click **Create key** (+) on the test database row. Enter a name such as `cache:users:demo`, choose `string`, enter a value such as `{"name":"demo"}`, and set a TTL of 300 seconds if you want it to expire. Choose the `json` type only on endpoints that provide RedisJSON commands. A key with the same name is not overwritten.
3. To move a key within the same database, click **Rename key** beside its name, enter a different name, and click **OK**. If the new name already exists, use a different name; the operation will not replace the existing key.
4. To change a supported string or JSON value, edit it inline in the detail view. For a hash, list, set, or sorted set, use **Set value** (the pencil) to add or remove entries. Click the **Set** checkmark, then reopen the key to verify the new value. In JSON editing mode, fix any invalid JSON before saving.

An edit replaces the stored value and keeps its current expiration. A partial preview cannot be used to replace a large collection. If the server reports a conflict, refresh the value and reapply your change to the new version rather than saving the stale draft.

## Quick Commands

Save a check you run often, such as tailing a development log, so you can review the command and its target before each run:

1. In **Settings → Terminal → Command Bar**, enable **Command Bar** and **Quick Commands**. Turn on **QuickBar** if you want a horizontal strip of saved commands above the command bar.
2. Open **Quick Commands** with the lightning icon, click **Manage**, and add a command. Give it a clear name, such as `Read development log`. In the command field, use `tail -n 20 {{param.file|sh}}` for a POSIX shell. Add a **Text** parameter named `file`, mark it **Required**, and save. The `|sh` modifier quotes a path that contains spaces for a POSIX shell.
3. If a command belongs on certain hosts, use **Match by** with **Host address** or **Connection name**, and optionally restrict **Available protocols**. You can require confirmation for the command with **Always confirm before running**. The global setting is **Confirm Quick Command Run** under **Settings → Terminal → Command Bar**.
4. Focus the target pane, open **Quick Commands**, and click **Run** for the command. Enter the file path and review **Target preview**. Quick Commands can include active broadcast targets, so pause sync first if you want to run on one pane. If the command is absent or a pane is unavailable in the preview, check the host pattern, protocol restriction, and active pane.

In **Manage**, organize commands and their order, and set group icons and colors. Searching in **Quick Commands** searches across all categories while prioritizing the active category. Use the searchable group selector in **QuickBar** to keep frequently used commands together. The selection is remembered across restarts and is separate from filtering in **Manage**; deleting the selected group returns the bar to all commands. Hover over a command for its full name and a short preview. Group styles travel with supported exports and cloud sync.

Available Quick Commands also surface in both suggestion popups—the inline terminal autosuggest popup at the cursor and the bottom command bar auto-suggestions—matching by name and body. Selecting a single-line command fills the input without executing it immediately; selecting a parameterized or multi-line item opens the parameter modal or expands the command sender.

## Working in a Terminal

See [Desktop Workflows](desktop.md#terminal-panes) for split layouts, [shell integration and command folding](desktop.md#shell-integration-and-semantic-prompts), and [terminal triggers](desktop.md#terminal-triggers).

### Open a Link from Terminal Output

Right-click a link in the terminal and choose **Open link**. If right-click is set to paste or the program is handling mouse input, use **Shift + right-click** to open the OxideTerm menu. Web links open in your system browser. You can also use **Command + click** on macOS or **Ctrl + click** on Windows and Linux. For one-click opening, turn off **Require Modifier to Open Links** under **Settings → Terminal → Input → Mouse & Links**.

### Paste a Clipboard Image to an SSH Host

1. Copy an image or screenshot to the clipboard. Copy the image itself rather than its filename or URL; if the clipboard contains text, the terminal pastes the text.
2. In the target SSH terminal, with SFTP available, choose **Paste** from the context menu or press **Command+V** on macOS or **Ctrl+Shift+V** on Windows and Linux. Images can be up to 20 MiB.
3. OxideTerm uploads the image via SFTP to `~/.cache/oxideterm/clipboard-images/` on the remote account without opening an SFTP tab. Keep the original pane active so the path appears at the input position when the upload finishes. To use it as a command argument, type the command and a space first, paste the image, and press **Enter** once the path appears.

The inserted path goes to the original pane only; it is not broadcast and does not execute a command. If you switch panes or the connection changes mid-upload, a successful upload shows the path in a notification instead of inserting it. Copy it into the intended terminal. If the upload fails, open SFTP for that host to check availability and write access; an SCP-only connection cannot use clipboard image paste.

### Edit Multiline Commands in the Command Bar

1. In **Settings → Terminal → Command Bar**, turn on **Command Bar**. Then click **Show command sender** at the bottom of the terminal to open the single-line input.
2. Focus the input and paste multiple lines, or press **Shift+Enter** to add a newline. The sender automatically expands (down to a compact `180px` minimum height) and keeps the draft's line breaks, displaying gutter line numbers, active-line highlighting, and a per-sender syntax highlighting language selector (defaulting to `Bash`).
3. Edit the draft and select **Targets**. To send one line at a time, choose **By line** and set the **Interval**. Click **Start** when ready. To open the multiline editor manually, click **Expand command sender**.

Try two harmless lines such as `pwd` and `printf 'ready\n'` with **Current** as the target. A **By line** interval controls when input is sent, not when the shell finishes each command. If the second command must wait for the first to succeed, combine them with `&&` in the shell instead.

For a specific set of panes, choose **Selected**; **All** is useful only when every included terminal should receive the same input. **Group** targets all terminals matching a saved group, even if you have temporarily isolated a pane from interactive sync. At **Start**, the sender freezes the targets. **Accepted** counts input writes, not successful remote commands. To halt pending writes, reopen the sender and click **Stop**; hiding it or switching tabs does not stop the job.

### Broadcast Input to Selected Terminals

Use interactive broadcast to type the same short check on two development hosts and compare their output. Use the command sender above for a prepared batch with explicit targets and pacing.

1. Open **Broadcast targets** on the command bar. Use **Temporary sync group**, or click **New group** to name a group. Select the actual terminal panes and verify their labels. Newly opened terminals do not join automatically. If a pane already belongs to a different group, remove it there before moving it.
2. Click **Enable sync**, focus a member, and type a harmless command such as `hostname`. Check the output in each selected pane. To arrange them together, see [Tile existing terminals](desktop.md#tile-existing-terminals).
3. Choose **Isolate** for a pane that needs different input, then **Resume sync** when it should rejoin. Use **Pause sync** to stop broadcasting for the group. If a pane did not receive the command, check the group's sync state, the source and target membership, and whether either pane is isolated.

### Command Boundaries, Outline, Gutters, and Bottom Bar

- **Shell integration and boundary inference:** When shell integration (OSC 133/633) is active, OxideTerm tracks command ranges, exit status, and collapsible output blocks automatically. On hosts without shell integration, turn on **Infer command boundaries** in **Settings → Terminal → Display** to infer command ranges, folding guides, and verified command echoes from terminal input and output.
- **Command outline rail:** Toggle **Command outline** from the terminal toolbar's **View & rules** menu (or **Settings → Terminal → Display → Show command outline**) to display a compact top-right outline rail and popover powered by `oxideterm-terminal-lens`. Jump directly to past commands and filter by **All**, **Failed**, or **Running**.
- **Viewport-fit line numbers and write-time timestamps:** Toggle **Line numbers** and **Line timestamps** from **View & rules**. Line numbers highlight the active and selected lines and keep physical line numbers consistent across command folding and long-line views; timestamps are recorded when lines are written to the grid with selectable precision. Gutters fit within the terminal viewport width so horizontal scrolling stays reserved for **Long-line view**.
- **Hideable terminal bottom bar:** Use **Hide Terminal Bottom Bar** (from the bar's context menu or Command Palette) to reclaim vertical space when you do not need the bottom bar, and restore it anytime.

### Terminal OSC Surfaces and Advanced Search

- **OSC status, links, context, and recovery:** OxideTerm renders OSC 8 hyperlink hover previews, OSC 133/633 command markers, OSC 7501 and OSC 9;4 semantic status pills with 2px progress bars (including opt-in OSC 7501 adapters for Gemini CLI, OpenCode 1, and Copilot CLI), OSC 3008 context pills, OSC 9/99/777 background tab attention highlights, and opt-in OSC 7577 recovery prompts for manually opened local terminals.
- **Bounded advanced regex search:** Terminal search (in logical-line mode) and shared editor Find & Replace support advanced regular expressions—including lookaround and backreferences—through a linear-first engine (`oxideterm-user-regex`) with strict backtrack, input, and deadline limits so complex patterns cannot stall the interface. Live triggers, prompts, TOTP, highlights, and semantic coloring remain strictly linear.

## Work with Project Files in the IDE

For a project you can reach directly with your SSH account, find the connected node in the left session tree and click its **IDE** icon. On first opening it, choose the file access mode, then select the remote project directory:

| Access | Choose it when |
| --- | --- |
| **SFTP** | The server exposes SFTP and your SSH account can read and write the project directly. |
| **SSH → Shell commands** | SFTP is unavailable, or you want to use the host's Linux utilities without installing an agent. |
| **SSH → Use agent (install or update if needed)** | You want agent-backed features such as symbol services or directory watching when supported. The agent is installed or reused under `~/.oxideterm/` in the selected environment. |

If the project is visible only after switching user or entering a container, start from the terminal that already has that access. If saves or searches fail after a disconnect, reconnect and confirm the project root before retrying.

### Convert a Terminal to the IDE

1. In the terminal, enter the Linux environment you need, for example a shell inside your development container. Change to the project directory, check it with `pwd`, and wait for a blank shell prompt. Exit any full-screen program or finish any pending input before converting.
2. Right-click and choose **Convert to IDE**, then select **Shell commands** or **Use agent (install or update if needed)** and confirm. Shell command access requires GNU `find`, `stat`, `grep`, and Coreutils. If file access fails, check those utilities and shell readiness inside that environment. If the original terminal cannot be restored, reconnect.
3. The IDE opens in the same pane with the shell's current user, container, and working directory. Terminal input pauses while file access starts. Directory watching is unavailable in a converted IDE, so refresh the tree after changes made elsewhere.
4. Click **Return to terminal** at the top of the IDE when finished. If a file is unsaved, save or discard it, or cancel the return and keep working in the IDE.

### Upload or Download One File from the IDE Tree

Use the same controls in SFTP, shell command, and agent workspaces:

- **Upload:** Right-click the destination folder in the IDE file tree, choose **Upload**, and select one local file.
- **Download:** Right-click the remote file, choose **Download**, and pick a local destination and filename.

If the destination already exists, review the path before choosing **Overwrite**. The status bar at the bottom of the IDE shows the percentage; click **Cancel** there to stop the transfer. After uploading, check the destination in the tree or reopen the file. If an agent workspace asks for an update, update the agent and retry. If the destination is denied, check permissions for the account in the current IDE environment; uploading via a different SSH account or to the host outside a container reaches a different destination.

### Open a File by Name or Path

Click **Find file by name** in the file tree toolbar, or press **Command+P** on macOS or **Ctrl+P** on Windows and Linux while in the IDE. An empty query lists open files. Type a name to search the current project, or include `/` (for example, `src/config`) to match paths relative to the project folder. Press **↑** or **↓** to select a result and **Enter** to open it, or click the result. Press **Esc** to close the picker.

When several folders have a `config.yaml`, include the folder in the query before opening a result. If the file is not found, check that it is under the selected project root and that the backend is connected.

### Edit with Multiple Cursors

- **Add cursors at chosen spots:** Hold **Option** on macOS or **Alt** on Windows and Linux and click each spot you want to edit.
- **Edit repeated text:** Select the text, then press **Command+D** on macOS or **Ctrl+D** on Windows and Linux repeatedly to select the next occurrence. If nothing is selected, the first press selects the word at the cursor. Type the replacement to change the selections together.

For a small rename within one file, select the full identifier and step through matches until the selections cover the intended lines. Type the replacement once and check the changed lines before saving. Press **Esc** to clear the extra cursors when finished. If highlighting is missing for a language, check its local [language plugin](plugins-and-secrets.md); remote file access by itself does not install a grammar.

All Remote IDE access modes (Remote Agent 1.0.1, SSH Shell commands, Shell-IDE, and SFTP) also support full file previews—installed preview plugins, built-in images, font specimens (`TTF`/`OTF`/`WOFF`), archive directories (`ZIP`/`TAR`/`TAR.GZ`/`TAR.ZST`), streaming read-only previews for oversized text and log files, and built-in read-only SQLite handoff. Markdown source files highlight LaTeX math and plugin-backed embedded fenced-code/HTML blocks, and rendered previews open in a centered `1120px` reading layout.

## Work with SQLite Databases

Open a SQLite database in its own workspace tab from **New Connection → SQLite**, the Command Palette (**Open SQLite Database…** / **New SQLite Database**), or by previewing a `.sqlite`, `.sqlite3`, `.db`, or `.db3` file in Local File Manager, SFTP, or Remote IDE:

1. **Choose access mode:** Local database tabs can switch between **Read-Only** and **Read-Write** from the toolbar; remote SFTP/IDE snapshots open strictly read-only.
2. **Browse objects and tables:** Filter tables, views, indexes, and triggers in the resizable left object tree, then open multiple table, query, ER diagram, or Overview tabs side by side.
3. **Inspect and edit safely:** Edit cells inline in the virtualized DataGrid with multi-step Undo/Redo, SQL preview, and atomic commits/rollbacks; filter with the visual `WHERE` builder or jump across foreign keys; inspect JSON, hex/ASCII, images, or Unix timestamps in the **Value Inspector** pane on the right.
4. **Query, visualize, and maintain:** Run SQL with syntax highlighting, parameter placeholders, bookmarks, snippets, and destructive-SQL prompts; open the interactive ER diagram (Auto layout, minimap, SVG export), generate bar/line/pie BI charts, or run PRAGMA maintenance, Schema/Data Diff, imports, and exports. See [Built-In SQLite Database Workbench](app.md#built-in-sqlite-database-workbench) for the full feature summary.
