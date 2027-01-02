# Desktop Workflows

## First Launch

Open OxideTerm and use the left activity bar for connection management and global pages. OxideSens and Host Tools are on the right. The top bar filters tabs without interrupting hidden sessions; see [Workspace Navigation](workspace.md).

If the app starts with no sessions, create a local shell tab first. This verifies the terminal renderer, shell integration, input handling, and theme settings before you add remote hosts.

1. Open a saved SSH connection and leave the shell running. From the same node, open SFTP and navigate to the directory you need.
2. For a one-file inspection, use the file preview. For changes across several files, open the directory in the IDE and check the target path before saving. If the remote file has changed, resolve the conflict rather than overwriting it.
3. Return to the terminal to run your command. Open Host Tools beside it and select **that node**, not the local machine. Closing one terminal removes its consumer; disconnect the node only when you also intend to interrupt its other consumers.

For installation and the first login, see [Getting started](getting-started.md).

## Activity Bar

Use the activity bars and connection entries to reach app surfaces:

- **Connection Manager**: create, group, and open saved connections.
- **Active Sessions**: switch between running terminals and manage SSH nodes.
- File manager and SFTP: browse files and manage transfers.
- Connection pool, monitor, and Host Tools: inspect connection runtime state, resource snapshots, processes, containers, services, tmux, logs, ports, and metrics.
- [Remote desktop](#remote-desktop): open an RDP, VNC, or SPICE session. For WSL Graphics on Windows, use **New Connection → WSL Graphics**.
- Plugins: manage installed plugins and plugin settings.
- Cloud sync: inspect sync status and run sync actions.
- Notifications & Audit: review notifications, recorded operations, session history, and terminal-output recordings.
- Settings: change app behavior and provider configuration.

When a workflow becomes confusing, return to Connection Manager or Connection Monitor first. Those views show whether a host is saved, connecting, connected, stale, or unavailable.

## Terminal Panes

Use terminal tabs for local shells and SSH sessions. Split panes when a task needs multiple shells in the same workspace. Command marks, shell integration, and terminal history belong to the pane, so closing a pane should not be treated as disconnecting a saved SSH host.

### Combine pages in one tab

For example, keep a terminal beside SFTP while uploading files:

1. Open the terminal and SFTP as separate tabs.
2. Drag the SFTP tab into the terminal's content area. Move to the left, right, top, or bottom edge and release over the layout preview.
3. Drag the divider to adjust the space given to each page. Click inside a pane to make it active.
4. To separate a page again, use **Move to new tab** in its pane header, or the header's action for moving it to a new window.
5. To remove a page, use its pane close action. If it has unsaved work or a running process, handle the close prompt. When one page remains, the extra pane header disappears and the main tab takes that page's name.

A combined tab holds up to 16 panes. Terminals, SFTP, IDE, port forwards, notes, settings, cloud sync, audit, remote desktops, and plugin pages can share a layout. Opening a single-instance page, such as Settings, again focuses its existing pane. Moving the whole combined tab to another window preserves its live sessions and layout.

For long-running jobs, keep the owning connection visible in the connection pool or monitor. Reconnect behavior is tied to the connection/runtime state, not only to the visible terminal tab.

Common pane patterns:

- One tab per task when tasks are unrelated.
- Split panes for commands that should be compared side by side.
- Keep one monitoring pane open for logs while another pane performs edits or deploy steps.
- Close only the pane or tab you no longer need; keep the saved connection profile intact.

Use the [terminal tools](workspace.md#working-in-a-terminal) to work with the clipboard, links, and the command bar. If a full-screen program leaves stale images behind, clear or reopen the pane.

Scrollback keeps 10,000 lines by default. Change the limit in Terminal settings.

### Tile existing terminals

Open **Broadcast targets**, select 2–16 terminals in the main window, and click
**Tile selected terminals**. The selected terminals move into one tab in a balanced
grid. Their connections, running programs, and output remain in the existing
sessions; unselected panes stay where they are. Terminals in detached windows
must be returned to the main window first.

Tiling preserves the current broadcast settings. If synchronization is paused,
use **Enable sync** when you are ready to send input to the selected group.
To inspect one terminal, use **Enlarge pane** or double-click its pane header;
repeat to restore the split layout. **Move to new tab** separates that terminal
again without reconnecting it.

### Images in terminals

Kitty image transfers that read local files or shared memory require permission for each terminal session. You can grant it in the terminal context menu before starting a previewer, or use the prompt shown after a blocked request. After allowing access, retry the transfer; rejected requests are not replayed.

Grant permission only to sessions you trust: programs running in that terminal, including remote programs and programs inside tmux, can request local image resources. The permission is not saved and ends when the session closes or reconnects. Declining suppresses further automatic prompts; you can open the context-menu action to allow access later.

Direct image transfers do not need this permission. Image memory remains budgeted, and repeated placements share their pixels. Images represented by Unicode placeholders move with the underlying text, including in scrollback.

The default quality profile retains up to 256 MiB of protocol pixels per terminal,
allocated only as images arrive. Terminal pixels, decode workspaces, upload copies
and backgrounds share a 512 MiB CPU image allowance; GPU storage is separate.
Transfers and individual frame decoding have independent limits, and the existing
pixel-count limit still applies. Low-power and compatibility profiles keep their
smaller limits. Under pressure, old images can be evicted or a new transfer rejected;
animations keep their decoded frames rather than repeatedly decoding to save space.

Sixel images keep their native pixel size and specified pixel aspect ratio. In
scrolling mode, they follow the text through scrolling and resizing without
inserting spaces into the document. Full-screen applications can select fixed
display mode with `DECSET 80`; this starts images at the screen origin and leaves
the text cursor unchanged. `DECRST 80` restores scrolling mode. The terminal also
answers Sixel capability, color-register and geometry queries, and supports
private or shared color registers.

Typing over a Sixel image or erasing text clears only the corresponding image
area. Inserting or deleting characters moves the affected image strips with the
text. Images retain their native size inside tmux panes and stay clipped to the
pane boundary.

### Shell Integration and Semantic Prompts

Shell integration marks where a prompt begins, where you enter a command, and where its output begins and ends. Use those boundaries to jump between commands or collapse the output of a completed command.

#### Enable Shell Integration

In **Settings → Terminal → Highlight & Triggers → Terminal Awareness**, turn on **Working Directory Awareness**. OxideTerm prepares hooks for supported local shells when you open a new terminal. If your shell already emits supported markers, OxideTerm can read them without another set of hooks.

#### Install or Update SSH Shell Integration

1. Open the target SSH terminal.
2. Go to **Settings → Terminal → Highlight & Triggers → Remote Shell Integration**, then click **Check status**.
3. Install, update, or repair the integration as indicated. Under **Terminal Awareness** on the same page, set **Deployment policy** to **Ask when needed**, **Always enable**, or **Do not install**.
4. **Open a new SSH terminal afterward.** Existing shells keep their current hooks; updating files does not reload them.
5. Run a command that produces several lines and finishes, then try its folding control.

An outdated remote integration can trigger an update reminder when a new SSH terminal opens. Choosing **Later** leaves it unchanged; you can update manually from the same settings page.

The remote integration installs readable hooks for Bash, Zsh, Fish, Nushell, and PowerShell. If command boundaries are still missing after updating and opening a new terminal, check which shell is running and whether its startup files load the integration. Prompt themes and terminal multiplexers can affect which markers reach OxideTerm.

#### Supported Markers

| Marker | What OxideTerm reads |
| --- | --- |
| `OSC 133;A` | Start of the primary prompt. A continuation prompt marked with `k=s` does not start a new command block. |
| `OSC 133;B` | End of the prompt and start of command input. |
| `OSC 133;C` | The command starts running and its output begins. OxideTerm also reads command text when a shell such as Fish supplies it in `cmdline_url`. |
| `OSC 133;D` | The command ends. OxideTerm reads the exit code if the shell includes it, as in `OSC 133;D;1`. |

OxideTerm also accepts `OSC 633` markers `A`–`D` for the same boundaries. Its `E` marker supplies command text, not a start signal. A new prompt on its own does not tell OxideTerm whether the preceding command succeeded.

#### Check Command and Agent Status

Working Directory Awareness is on by default for local terminals. With shell integration, the tab shows when a command is running, finishes successfully or fails. A missing exit code does not imply success or failure.

Versions of Claude Code, Codex, Pi and OpenCode 2 that support OSC 7501 report status directly. No hooks are needed. The tab can distinguish permission requests, questions and sign-in prompts, and renders OSC 7501 / `OSC 9;4` semantic status pills with a 2 px progress bar. Return to the terminal to respond. For Gemini CLI, OpenCode 1 or older GitHub Copilot CLI versions, see the optional [status adapters](../../../scripts/agent-status/README.md). Remove the adapter when upgrading to native support.

OxideTerm also surfaces additional OSC protocol cues directly in the workspace UI:

- **`OSC 7577`:** Opens a recovery dialog when a remote tool or wrapper signals a recoverable session interruption.
- **`OSC 8`:** Shows a link hover preview before clicking explicit terminal hyperlinks.
- **`OSC 3008`:** Displays a compact context pill for shell-reported context metadata.
- **`OSC 9` / `OSC 99` / `OSC 777`:** Highlights background tabs when an application emits a terminal notification.

#### Navigate, Copy, and Fold Command Output

- In **Settings → Terminal → Display**, turn on **Command Marks** to highlight a command block on hover or selection. In the terminal context menu, use **Previous command** or **Next command** to scroll to a marked command's prompt or input in the current pane. From within a command's output, **Previous command** can take you back to that command's own input. Use **Select command** to highlight the current block, or **Copy command** when the command text is available. If right-click pastes, use **Shift+right-click** to open the menu.
- Turn on **Hover Actions** (**Show command toolbar**) to show **Copy** for the selected command's output and, where available, a fold control beside it.
- Turn on **Command folding** (**Show command guides**) separately. Click the button in the left gutter or choose **Collapse output** or **Expand output** in the context menu. A collapsed summary shows the number of hidden lines and, if the shell reported a nonzero exit code, the code in the error color. Zero or unknown codes have no exit-code label.
- **No-integration boundary inference and Command outline:** If a remote host cannot install shell integration, turn on **Infer command boundaries** under **Settings → Terminal → Display** to infer command boundaries from terminal input and echoed prompts (best-effort; results may be less exact than explicit OSC 133/633 markers). Turn on **Show command outline** to display a toggleable top-right **Command outline** rail/popover for jumping across commands; even without shell integration, verified command echoes are surfaced in the outline.

Folding needs reliable command-start, output-start, and completion boundaries (from shell integration or boundary inference) and output still retained in scrollback. It cannot fold a running command or recover missing boundaries from old output. It changes the view without removing output from the terminal or its recording. The gutter fits inside the viewport width (even with zero terminal padding) so horizontal scrolling stays reserved for Long-Line View, physical line numbers stay preserved across folded blocks, and commands stay folded when you resize the window.

### Terminal Triggers

Use a trigger to react to new terminal output or make matching text interactive. Open **Settings → Terminal → Highlight & Triggers → Terminal Triggers → Add rule**.

#### Create a Rule

1. Enter a **Name** and **Pattern**. Choose **Plain text** for an exact text fragment or **Regular expression** for a pattern. Use **Case sensitive** and **Whole word** as needed. Rules match within a logical line, even if it wraps on screen, and regular expressions cannot match an empty string.
2. When a trigger should only fire after a preceding context line, enable **Also match previous lines**, set **Look back (1–100 lines)**, and enter a **Previous pattern**. You can reuse `${match}`, numbered capture groups, or named captures from both the current match and the previous match in sent text, quick-command parameters, arguments, links, menus, and hints.
3. Choose an action from the table below. For automatic actions, select **Immediately** or **After the next line break**. You can add a **Delay (ms)** after that point and set a **Minimum interval (ms)** to limit repeated matches in the same session. If a prompt does not end with a newline, choose **Immediately** to react while it waits for input.
4. Set **Scope** to **All terminals**, **Local terminals**, or **Selected saved connections**. For the last option, choose the saved profiles in the picker and click **Done**. It supports saved SSH, Mosh, Telnet, serial, and Bluetooth LE profiles. Click **Save** and make sure the rule is **Enabled** in the global list.

| Action | What happens |
| --- | --- |
| **Send text** | Writes text to the terminal that matched. Turn on **Append Enter** if the text should be submitted as well. |
| **Run quick command** | Runs a saved quick command in the terminal that matched. Give any required parameters default values. OxideTerm asks for confirmation when the quick command or the confirmation setting requires it, including commands flagged as risky. |
| **Launch local process** | Runs an executable on this computer, even when a remote terminal matched. Use **Direct program** with an executable, one argument per line, and an optional working directory. **Explicit shell** requires enabling and confirming **Allow explicit shell actions** on the triggers page. |
| **Custom link** | Clicking the match sends text, runs a quick command, launches a local process, or opens an `http`, `https`, or `mailto` address. |
| **Custom menu** | Clicking the match opens a menu; name each item and assign one of the same actions offered by custom links. |
| **Hover hint** | Shows your hint when you point at matching text. |

Use `${match}` for the entire match or `${name}` for a named regular-expression capture in fields such as sent text, process arguments, addresses, menu labels, and hints (or use **Insert variable** to insert current and previous match captures). A process's executable and working directory are fixed. Keep credentials out of trigger rules. Prefer **Direct program**, which passes each argument separately; use an explicit shell only with trusted rules and output.

Live terminal triggers, highlights, prompts, semantic coloring, and TOTP matchers use strictly linear-time regular expressions so streaming output cannot stall the terminal. Interactive desktop terminal search (in logical-line mode without auto-refresh) and shared editor Find & Replace support lookaround and backreferences via OxideTerm's bounded advanced regex engine (`oxideterm-user-regex`), which enforces strict backtrack and deadline limits.

#### Try a Rule and Control It per Session

For a first rule, choose **Local terminals** and **Hover hint**, use the regular expression `BUILD FAILED: (?P<job>[A-Za-z0-9_-]+)`, and set the hint to `Check the build log for ${job}.` In a local shell, run `printf 'BUILD FAILED: demo\n'` and hover over the resulting output line. Custom links and menus use the same click setting as [ordinary terminal links](workspace.md#open-a-link-from-terminal-output).

To pause an applicable rule in just one pane, open **Manage triggers for this session…** from its context menu or command bar. Turn the rule off there and turn it back on when needed. This does not change the global rule, apply to other sessions, or override a globally disabled rule.

Trigger-generated input stays in the matching pane, even when broadcast sync is on. In [Dynamic discovery](connections-and-forwards.md#dynamic-discovery), terminals launched directly by plugins do not run triggers. Eligible discovered SSH sessions can use **All terminals** rules once connected; they are not saved profiles that you can select for a rule.

### Free Type Mode

Enable Settings → Terminal → Free Type Mode to edit the active ordinary shell command with the mouse:

- Click inside the active command to move the remote line-editor cursor.
- Select command text and press Backspace/Delete, type, paste, or use Copy/Cut to edit it.
- Double-click inside matching `()`, `[]`, or `{}` pairs to select their innermost contents.
- Drag selected command text to move it; hold Ctrl while dragging to copy it instead.
- Drag selected single-line history output to insert a copy at the target command position.
- Alt-drag selected text to replace the current command.

Toggle the mode with Command+Shift+F on macOS or Ctrl+Alt+F on Windows and Linux. The action is also available in the command palette and can be remapped under Settings → Keyboard Shortcuts.

While the mode owns an ordinary command input, Command+C/X/V on macOS and Ctrl+C/X/V on Windows and Linux perform editor-style copy, cut, and paste. The configurable terminal actions also default to Ctrl+Shift+C/X/V on Windows and Linux. Outside a verified command input or selection, these keys keep their existing terminal behavior.

OxideTerm sends ordinary terminal key and text sequences; the remote shell or editor remains the source of truth. Full-screen and mouse-tracking programs keep their own pointer input. Vim, Neovim, and Emacs can additionally expose their current mode and selection through OxideTerm's explicit adapter, allowing the same Copy/Cut/Paste shortcuts to operate on a verified editor selection without weakening the alternate-screen or mouse protections.

OxideTerm does not alter editor startup files. To opt in for Vim or Neovim, add this to `vimrc` or `init.vim`:

```vim
if exists('$OXIDETERM_VIM_INTEGRATION') && filereadable($OXIDETERM_VIM_INTEGRATION)
  execute 'source ' . fnameescape($OXIDETERM_VIM_INTEGRATION)
endif
```

For a Neovim `init.lua`, use:

```lua
local adapter = vim.env.OXIDETERM_VIM_INTEGRATION
if adapter and vim.fn.filereadable(adapter) == 1 then
  vim.cmd("source " .. vim.fn.fnameescape(adapter))
end
```

For Emacs, add this to the init file:

```elisp
(when-let ((adapter (getenv "OXIDETERM_EMACS_INTEGRATION")))
  (when (file-readable-p adapter)
    (load adapter nil t)
    (oxideterm-free-type-mode 1)))
```

Local terminal sessions provide these adapter paths automatically. For SSH sessions, first [install or repair Remote Shell Integration](#install-or-update-ssh-shell-integration); it installs the readable adapter files under `~/.oxideterm/shell-integration`. Their paths are exported only when the SSH server accepts OxideTerm's per-channel capability marker. Restrictive servers still retain standard OSC 7 directory awareness but disable the private editor enhancement. Loaded adapters suppress private messages inside tmux, GNU screen, and Zellij because a shared pane cannot isolate them by attached client. An active adapter reports only editor identity, mode, selection shape, capabilities, and a user-requested copied/cut selection. Clipboard responses are bounded and ignored unless they match a recent user shortcut.

### Backspace and Delete compatibility

Settings → Terminal also lets you choose the sequences sent by the physical Backspace and Delete keys. The defaults are `DEL (0x7F)` for Backspace and `CSI 3~` for Delete. Change them only when a legacy shell, serial device, or remote application expects `Ctrl+H (0x08)` or another offered sequence. Kitty keyboard protocol sessions keep their protocol-defined key encoding.

### Edit before pasting

In terminal settings, **Right-Click Action** can open the menu, paste in the shell, or always paste. With either of the first two options, an application that tracks the mouse receives the click. **Shift+right-click** opens the OxideTerm menu in all three modes.

1. With paste protection enabled, paste multiline text into the destination terminal to open the editor. For any copied text, use **Shift+right-click → Edit before pasting**.
2. Edit the text in the dialog. **Enter** inserts a newline. You can also use **Undo** and **Redo**.
3. If you copied a Markdown code block, choose **Remove code block markers** to remove its surrounding fence. This is an explicit action; ordinary paste keeps the text as copied.
4. Click **Paste** to send the text, or press **Esc** to discard the draft. If you made no changes, OxideTerm passes the original text to the terminal's normal paste handling.

In the paste editor, enable line-by-line sending to space lines about 100 ms apart. If the last line has no terminator, OxideTerm does not add Enter. Choose **Stop sending**, press **Esc**, or type in the terminal to stop the remaining lines.

### Tmux control mode and multiplexer user switching

When connecting to `tmux -CC` control mode, OxideTerm isolates pane context per pane, routes nested client sessions cleanly, restores outer focus after closing or detaching nested views, recovers copy-mode state, defers captures for hidden panes, and records incremental tmux layout and graphics updates in terminal recordings.

In **Host Tools → Terminal Multiplexers**, you can inspect and manage **Tmux**, **Zellij**, and **Herdr** sessions across users on an SSH host using per-user `sudo` elevation (**Access as …**). OxideTerm revalidates saved privilege credentials, isolates sudo password prompts when needed, and keeps AI queries scoped to the login account.

## Saved Connections

Use saved connections for hosts you expect to reuse. Set the host, user, port, group, color, tags, auth method, and optional post-connect command. Prefer SSH agent or key-based auth where possible.

Groups are for navigation and bulk organization. They should not encode secrets or environment-specific passwords.

After saving a connection, open it from **Connection Manager**. If it fails, edit the saved connection instead of creating duplicates with nearly identical hostnames or labels.

## Connection Runtime Views

The connection pool and monitor show live runtime state. Use them when a terminal looks stuck, SFTP cannot read a directory, a forward is not responding, or reconnect behavior needs to be checked.

Runtime state answers different questions than saved profiles:

- Saved profile: what host should OxideTerm connect to?
- Runtime node: is that host currently connected or reconnecting?
- Terminal session: which visible shell is attached to the runtime?
- SFTP session: is file browsing using a live transport?
- Host Tools snapshot: what did the last resource sampler observe?
- Remote desktop session: is the viewer connected? For a saved RDP, VNC, or SPICE profile, use the viewer's status bar and **Reconnect**.

Use Host Tools for read-oriented host inspection. Keep destructive host actions explicit and review app confirmation output before running them.

## Remote Desktop

1. In **Plugin Manager → Plugin Marketplace → Remote connections**, install and enable the plugin for **RDP**, **VNC**, or **SPICE**. Install it on each device where you use the connection, even if the profile is synced.
2. In **New Connection**, select the protocol and enter the server address and port. Enter the credentials required by the server. If it expects an empty password, select **Use an empty password**; when editing a saved profile, leaving the password field blank can keep the stored value.
3. Click **Save & Connect** to keep the profile in **Connection Manager**, or use the arrow beside it and pick **Connect** for a one-off session. Reopen a saved profile from **Connection Manager**. If the form reports a missing or disabled plugin, use **Manage plugin**.

For RDP, VNC, or SPICE behind a bastion, open **SSH gateway** and select a saved SSH connection that can reach the desktop server. The gateway uses its own proxy settings. Without a gateway, the same panel offers global and custom SOCKS5 options for RDP and VNC. For a SPICE console proxy, use **SPICE Proxy** under **Session features** instead.

On Windows, use **New Connection → WSL Graphics** for the separate built-in viewer.

### Viewer size, pointer, decoding, and audio

In the **Modern UI** shell, viewer controls dock cleanly at the top of the remote desktop canvas; in **Classic**, they sit in the viewer footer. Across RDP, VNC, and SPICE, OxideTerm negotiates zero-copy shared-memory frame transport (falling back transparently to framed stdio for older helpers), composites frames off the UI paint path, renders onto native Metal (macOS), Direct3D 11 (Windows), or WGPU (Linux) GPU surfaces, and suspends frame delivery while the tab is hidden to save CPU and GPU work.

- **Launch resolution and live sizing:** In the connection form, choose a per-connection **Default resolution** — either **Auto (fit window)** or one of five presets from `1280×720` up to `3840×2160` (ignored when **Use all local displays** is active). While connected, the monitor button **Fit current window** asks the remote system to change its resolution. Use the arrow beside it for **Follow window size**, **Common resolutions** presets, or **Stretch to fill window**. Stretch fills the viewer even when the server has a fixed resolution. It scales the image without changing the remote resolution and may change the image's proportions.
- **Video decoding policy:** Choose **Remote desktop decoding** as **Automatic**, **Prefer hardware**, or **Software only** — globally in **Settings**, per connection (**Use global setting** or an explicit override), or live from the session display menu (**Use connection setting** or an immediate override). The display menu also shows live decoding status, active backend, and hardware-fallback diagnostics (such as **Hardware unavailable**, **Decoder limit reached**, or **Fallbacks**).
- **Pointer:** In the same menu, turn on **Use local pointer** to show the system pointer instead of the guest cursor. When the session negotiates relative-pointer mode, click the remote image with **Use local pointer** off to capture the pointer. To release it, press **Esc**, click the bar's **Press Esc to release the pointer** control, or switch to another window, tab, or pane. Click the image again to capture it. Turning on **Use local pointer** releases capture.
- **Audio:** Under **Session features → Audio** in the connection form, keep **Play remote audio** on to hear the remote system through the local output device. When the protocol and plugin expose **Use microphone**, enable it before connecting and grant local microphone permission if prompted. Playback is on by default; microphone access is off by default. On macOS, active remote playback participates in system audio routing, including AirPods automatic switching. OxideTerm releases the route after playback stops in the last playing session or that session disconnects. If sound plays through the wrong device, check the output selected in macOS.

If the viewer disconnects, use **Reconnect** in the viewer control bar.

### RDP: displays, shared folders, and .rdp files

- **Displays:** Under **Session features → Displays**, turn on **Use all local displays** before connecting to send your physical display layout to the remote system. In this mode, changing window size scales the local image rather than replacing the remote monitor layout. For a single remote display, use the viewer's size menu to follow the window or choose a preset.
- **Shared folder:** Before connecting, open **Session features → Share a read-only folder for this connection** and pick a local folder. In the remote session, go to **This PC** in Windows File Explorer and open the redirected drive. If you need to edit files from Windows or save them back to the local folder, turn on **Allow write access (this session only)** after selecting the folder. Choose the folder again when starting a new session; the path is not saved in the profile.
- **Remote startup:** In **Session features**, enter the program in **Start program on the remote computer** and its directory in **Remote working directory**. Use paths on the remote computer. Use **Negotiate Kerberos (NLA)** if the host is set up for Kerberos authentication.
- **Exchange settings:** In **New Connection → RDP**, choose **Import .rdp** to fill in the address, port, user, domain, multi-monitor setting, and remote startup options. Enter the password separately. **Export .rdp** writes these direct-connection settings without credentials. Import supports direct desktop files; for connections using RD Gateway or RemoteApp, use the client that supports those settings.

### VNC: connection modes and color depth

In **New Connection → VNC**, fill in the server host and port. Under **VNC connection preferences**, choose a **Connection mode**:

| Mode | What to enter |
| --- | --- |
| **Direct** | The VNC server's host and port on the main form. |
| **Repeater** | The repeater's address and port (for example, `repeater:5900`) and the **Repeater ID** supplied by the administrator. |
| **Reverse connection** | A **Listen address** on the OxideTerm device. Open the viewer first, then tell the VNC server to initiate a connection to that address and port. Use a local address the server can reach; `127.0.0.1:5500` listens on this machine only. |

In the same panel, keep **Color depth → RGB888** for full color, or choose **RGB565** (16-bit) or **RGB332** (8-bit) to trade color detail for lower bandwidth. Use **Image quality** and **Compression** for further tuning. **Verified encryption** is the default **Security policy**. Use **Shared** under **Server session** to keep other viewers connected; **Exclusive** asks the server to disconnect them.

For a TightVNC server that supports file transfer, enable **Session features → Clipboard → Files** before connecting. In the footer, choose **Remote files**. Select remote files and click **Download** to choose a local folder, or open a remote directory and choose **Upload** when the server supports uploads.

### SPICE: connect to a virtual machine

1. For a Proxmox console, download a fresh SPICE console file for the VM. Choose **New Connection → SPICE → Import .vv File**, review the imported host and ports, and use the arrow beside **Save & Connect** to choose **Connect**. Import fills in the ticket, proxy, and TLS fields from the file if present. The ticket is not marked for saving; if it expires, download and import a fresh file.
2. For a manual connection, enter the host, port, and password or ticket. Under **Session features**, set **TLS Port** if the server provides one. Use **Load CA Certificate** to add the administrator's PEM CA, and fill **TLS Host Subject** and **TLS Ciphers** when provided. For a proxy-based console, set **SPICE Proxy** to the supplied URL, for example `http://proxy.example:3128`. This is the SPICE console proxy, not the RDP/VNC SOCKS5 setting.
3. To observe the VM without sending keys or clicks, turn on **View only** on the main connection form. For sound or voice input, use **Session features → Audio → Play remote audio** and **Use microphone** before connecting. In the guest, play sound or select the redirected microphone in the app that needs it.

#### Share a folder, send files, or mount an ISO

Choose the action that matches what the guest needs:

| Task | Where to do it |
| --- | --- |
| Use a local folder from the guest | With a WebDAV-capable SPICE plugin, choose **Session features → Share a read-only folder for this connection** before connecting. Pick the folder, and turn on **Allow write access (this session only)** if the guest needs to change it. The VM must expose the SPICE WebDAV channel and run `spice-webdavd`. Open the share from the guest file manager, for example under Network in GNOME Files. See [SPICE guest folder setup](https://spice.pages.freedesktop.org/spice-space/spice-user-manual.html#_folder_sharing). |
| Send one or more files to the guest | With the guest SPICE agent running and **View only** off, click **Send Files** in the connected viewer's footer, then select the local files. The guest agent handles the files on arrival. |
| Attach local installation media | When the session offers **Mount ISO**, click it in the footer and select a local ISO. Open the virtual USB CD-ROM inside the guest. When finished, select **Eject ISO** in the same place. |
| Attach a local USB device | Enable **USB redirection** in **Session features**, then open **USB Devices** in the viewer footer and choose a listed device. Use the same menu to release it. |

For a slow connection, use **Display** in the footer, when available, to adjust **Image Compression** or **Video Codec** while connected. Hover over the SPICE status in the footer to see which capabilities the session has detected. If a file or device control is missing, check that the installed plugin supports it and the VM exposes the corresponding channel or device.

## File Manager and SFTP

In the local File Manager, drag saved favorites to reorder them. System folders and drives stay in place. Drag the favorites sidebar's right edge to resize it, or double-click the edge to restore its default width. Your order and preferred width are saved; narrow windows temporarily reduce the sidebar to leave room for files.

For remote browsing, uploads, downloads, and previews, open SFTP for the intended host. Before overwriting a remote file, check its path and back up anything you need to keep.

When a connection is unstable, pause large transfers and reconnect before retrying. Saved connection state and transfer state are separate; a failed transfer should not require deleting the connection.

To jump to your terminal's working directory, use **Go to terminal directory** beside the remote SFTP refresh button. The default shortcut is **Command+Shift+G** on macOS or **Ctrl+Shift+G** on Windows and Linux; you can change it in **Settings → Keybindings**. The action uses the active terminal on the same server, or that server's most recently used terminal when the SFTP page is active. It is also available in detached SFTP windows. The button is disabled until a terminal directory is known. Changing directories in the terminal does not change the folder shown in SFTP.

### SFTP access when opening an SSH terminal

By default, opening an SSH terminal leaves the SFTP panel closed. Remote Shell integration can still use SFTP in the background.

| Goal | Action |
| --- | --- |
| Keep the SFTP panel closed by default | In **Settings → SFTP Transfer → Opening & Transfer Method**, turn off **Auto-open SFTP on SSH connect**. This applies only to connections set to **Follow global setting**. |
| Set a preference for one host | Edit the connection. Under **SSH Options → Open SFTP panel with the connection**, select **Never** or **Always** and save. Both override the global setting. |
| Open both for this session only | Leave **Enable SFTP file browser** on and Ctrl-click **Connect** or **New Terminal**. You can also open SFTP manually after connecting. |

**Why does the server still log SFTP requests?** With **Working Directory Awareness** on, the default **Ask when needed** policy checks the remote Shell integration over SFTP before deciding whether to prompt you to install or update it.

To skip this background check, go to **Settings → Terminal → Highlight & Triggers → Terminal Awareness** and set **Deployment policy** to **Do not install**. This applies to new SSH terminals on all hosts. Existing shell hooks stay in place, and actions such as opening the file browser can still use SFTP.

### Transfer files through a terminal

In an SSH terminal, start the matching transfer program on the remote host. OxideTerm recognizes its transfer request and opens the local file or destination picker.

| Task | Remote command | Local action |
| --- | --- | --- |
| Upload with trzsz | `trz` | Choose local files |
| Download with trzsz | `tsz report.txt` | Choose a destination folder |
| Upload with ZMODEM | `rz` | Choose local files |
| Download with ZMODEM | `sz report.txt` | Choose a destination folder |

The remote host needs the corresponding program installed. For a download that should replace an existing local file, run `tsz -y report.txt` or `sz -y report.txt`. Without that overwrite request, a conflicting filename is renamed. OxideTerm keeps the existing file while receiving its replacement: trzsz commits after validation, and ZMODEM commits replacements after the batch succeeds. Cancelling the transfer preserves the existing file.

For serial devices, open **Binary transfer** in the terminal control bar and choose the matching XMODEM, YMODEM, or ZMODEM upload/receive action. Put the device into its matching transfer mode first. XMODEM reception also needs a destination filename because the protocol does not carry one.

XMODEM uploads use 128-byte blocks by default. For devices that support larger blocks, select 1024 bytes under **Settings → Terminal → File transfer → XMODEM**. Manual uploads and automatically detected single-file XMODEM uploads share this setting, which takes effect on the next transfer.

Use SFTP when you want to browse directories and manage a transfer queue. See [transfer troubleshooting](troubleshooting.md#connection-and-transfer-checks) if a terminal transfer does not start.

## Session logs

To save terminal output as text, open **Terminal recording** on the command bar and choose **Start Session Log**. Choose a folder if prompted. For automatic logging, turn on **Log New Sessions Automatically** under **Settings → Terminal → Transfer & Logging → Session Logging**. To export the current terminal buffer as a one-off snapshot without running a continuous log, choose **Save output to file...** from the same menu.

You can follow the file while the session stays connected. OxideTerm writes buffered output to the file about every 500 ms, even if the last line has no newline. For example, on macOS or Linux, run `tail -f "/path/to/session.log"` in another terminal, using the actual log path. Under **Settings → Terminal → Transfer & Logging → Session Logging**, set **Maximum File Size (MiB)** and choose **When Maximum File Size Is Reached** to either **Stop Logging** or **Split Into New File** for automatic numbered size-based rotation.

Choose **Browse Logs...** in the **Session log** menu to open the built-in read-only **Terminal Logs** browser, switch between **Terminal** (ANSI-rendered) and **Plain Text** views, navigate large files in chunks (**Start** / **Prev** / **Next** / **End**), copy selections, or **Open Externally**. Choose **Open Current Log** to flush any pending output before opening the file. **Pause Session Log** also writes pending output and skips new output until you resume. **Stop Session Log** closes the file and leaves the terminal connected. OxideTerm redacts sensitive patterns before enqueueing log writes and safely drops oversized lines, but logs remain plain text and may still contain sensitive output—review them before sharing.

## Audit and session recordings

For a one-off recording, use the terminal's recording controls to start, pause/resume, stop and save a `.cast` file, or discard it. This records output rather than direct keystrokes. Open the file in the cast player for playback and search. Manual `.cast` files are plaintext; review their output before sharing. This is separate from the encrypted automatic audit recordings below.

Open **Notifications & Audit** from the activity bar. Notifications show recent messages; **Audit**, **Sessions**, and **Session recordings** provide operation history and playback.

### Record and find operations

1. Select **Audit** and turn on **Enable audit**. It is off by default and records subsequent operations.
2. Perform the connection, command, file, or forwarding operation you want to inspect, then return and click **Refresh**.
3. Choose a time range and other filters. Enter a search and press Enter to apply it.
4. Open a record to inspect its target, source, result, and result evidence. **Sent** means the input was sent; an exit code or protocol result provides stronger evidence of completion.
5. Use **Sessions** to find related operations for one session, then open that session's history or recordings.

Disabling audit stops new collection; existing records remain readable. Retention and capacity can be changed in the page's settings and applied with **Save**.

### Record and replay terminal output

1. With audit enabled, select **Session recordings** and turn on **Record terminal output**.
2. Read and accept the recording prompt. Future displayed output from local terminals, SSH, Telnet, Mosh, and serial sessions is recorded.
3. Return to Session recordings, refresh the list, and open a recording. Use play/pause, the position control, playback speed, or restart to inspect it.
4. Turn off Record terminal output when you no longer want new output captured. Disabling audit also stops new output recording.

Recordings contain displayed output and terminal size changes. Typed keys and terminal file-transfer payloads are excluded, but text echoed by a shell or program can still appear in the output. Recordings are encrypted on this device and are not included in cloud sync. An incomplete or expired-content indicator means some output is unavailable for playback.

| Data | Default retention | Default capacity |
| --- | --- | --- |
| Operation records | 90 days | 512 MiB |
| Terminal output | 7 days | 2 GiB |

Both switches are off initially. Each retention setting accepts 1–3650 days and each capacity accepts 1–65536 MiB. Save changes in the corresponding Audit or Session recordings view.

### Export records

Use **Export summaries as JSON** or **Export summaries as CSV** for the selected audit filters. **Export protected details** asks for confirmation and includes commands, paths, endpoints, accounts, and operation details in a plaintext file; it does not include session recordings. Review that file before sharing it. Export records you need to keep before clearing them or reducing retention.

## IDE Workspace

Open IDE from a connected node and choose a remote folder, or use **Convert to IDE** from an idle terminal to work in that shell's directory. See [IDE workflows](workspace.md#work-with-project-files-in-the-ide) for choosing an access mode, transferring a single file, editing, and returning to the terminal.

If a save fails or detects a conflict, your edits stay in the editor for you to resolve. With autosave enabled, switching away from a modified editor tab triggers a save; edits made during that save are still unsaved. On reconnect, a node IDE can restore the project, open files, and unsaved edits to the editor. To write those edits to the remote files, save them. An IDE opened by converting a terminal stays with the source shell and does not use node IDE recovery.

## AI Sidebar

Use the AI sidebar when the current terminal, connection, file, or settings context matters. Keep the relevant tab open before asking for help. If tool use is enabled, review approval prompts for writes, terminal input, and dangerous commands.

For command execution, prefer asking the AI to target a specific saved connection, SSH node, terminal session, SFTP session, or IDE workspace. Avoid asking it to infer a host from a command string.

## Settings

Settings are grouped by feature area. Use the desktop UI for interactive changes such as appearance, terminal behavior, AI provider setup, cloud sync, portable runtime, and help/about.

For scripted or repeatable changes, use the CLI with `--dry-run` first. The CLI and desktop app read the same configuration files.

### App Lock

Lock OxideTerm before stepping away if you want to hide your workspace without disconnecting your sessions.

#### Set a Password and Lock

1. Open **Settings → General → Application Lock → Set Password**. Enter and confirm a password of at least six characters.
2. Click the lock at the bottom of the right sidebar to **Lock OxideTerm**. If you click the lock before setting a password, it opens setup and locks the workspace as soon as you save. Setting a password from Settings leaves the workspace unlocked.

The lock is manual; there is no inactivity timeout that locks the app. If you quit while locked, it is still locked at the next launch. **Show application lock icon in the sidebar** hides or shows the shortcut without changing the password. To change the password or remove the lock, use **Change Password** or **Remove Lock** on the same Settings page and enter the current password.

#### Unlock and Know What Stays Running

Enter your app-lock password in the main window and click **Unlock** or press **Enter**. Detached windows unlock with it. If available, you can use macOS biometrics or **Windows Hello** instead. If system verification is unavailable or fails, use the app-lock password. Wrong passwords cause a one-second wait; from the fifth failed attempt onward, wait 30 seconds before trying another password.

Locking hides the workspace in all its windows, blocks workspace input, and suspends external MCP access. Active SSH, SFTP, forwarding, and other background sessions keep running. The lock protects access through the app; it does not encrypt the workspace or replace the operating system's screen lock. OxideTerm saves a password verifier, not the password itself, in the system credential store or, in portable mode, the portable encrypted credential store.

### Privacy Protections

Alongside App Lock, OxideTerm provides three-layer privacy protection under **Settings → General → Privacy**, the Command Palette, and the persistent titlebar **Privacy** pill (shown whenever any protection is active):

1. **OS screen-capture protection:** Turn on **Prevent screen capture** (or run **Toggle Screen Capture Protection**) to hide OxideTerm windows from OS screenshots and screen-sharing tools using native platform APIs (`NSWindowSharingType` on macOS and `SetWindowDisplayAffinity` on Windows).
2. **Hover-to-peek Privacy Curtain & titlebar pill:** Run **Toggle Privacy Curtain** (or toggle **Curtain** from the titlebar **Privacy** pill dropdown) to cover the workspace behind a frosted curtain that peeks through only on hover. Clicking the titlebar **Privacy** pill opens a one-click menu to toggle **Privacy Mode**, **Curtain**, **Capture Protected**, or **Turn off all protections** at once. You can also enable **Blur inactive panes in Privacy Mode** to obscure unfocused splits.
3. **Real-time terminal redaction & workspace-wide masking:** Enable **Redact secrets in terminal output** and **Redact IPs and emails in terminal output** to mask tokens, keys, passwords, IP addresses, and emails live in the terminal display, and use **Copy Redacted** from the terminal context menu to copy already-redacted text for bug reports or screenshots. When **Privacy Mode** is active, OxideTerm extends presentation masking across the workspace: dynamic OSC titles, toasts and notifications, Security Audit views, Host Tools, Remote Desktop headers, Known Hosts, AI Runbooks and approval cards, SQLite data grids/paths/inspector, Dashboard host names (**Mask host names in Dashboard**), and SFTP / Local File Manager paths (**Mask file names and paths in SFTP** and **Mask file names and paths in Local File Manager**). Masking alters display only and does not mutate your saved profiles or files.

### Light, Dark, and Motion

Under **Appearance**, select fixed light, fixed dark, or system appearance. Configure application and terminal themes separately for both schemes, or save the current appearance into a scheme. The top-bar icon shows the current mode; clicking switches to the other configured scheme. Missing configuration produces a prompt rather than an arbitrary theme choice.

Motion offers **Normal**, **Fast**, **Reduced**, and **Off**. Reduced retains fades but omits movement and rotation; Off applies changes immediately. Interrupted or reversed transitions continue from their current state. Theme files contain colors; fonts, density, motion, and background choices remain application settings.

### Local Shell Paths and Fonts

Under **Settings → Terminal → Local**, edit or browse for the selected shell's executable path and open a new terminal. Enter a program path, not a command with arguments. Reset returns to automatic detection. This override is device-local and excluded from cross-device export and sync. To launch a specific program with startup arguments, save a local terminal profile in **New Connection** and fill in its **Executable** and **Arguments** fields instead.

Terminal and **UI Font** pickers group bundled and system fonts with instant search and support custom font stacks. Bundled JetBrains Mono ships as `JetBrainsMono NF` (Meslo is no longer bundled; install it on your system and re-select it if needed). Terminal font stacks are tried in order. Unavailable fonts produce a notice and use a monospace fallback. Check the preview when selecting a custom font; an installed bitmap font may not be usable by the application.

## Command Palette and Navigation

Use tabs and the activity bar for normal navigation. Use the command palette when you know the action name but do not want to leave the keyboard.

If a surface opens the wrong context, switch back to **Active Sessions**, select the intended connection or tab, and reopen the surface from there.

For context-sensitive helpers such as privilege prompts or modem transfers, make the intended terminal pane active first. The helper should act on the active pane/session rather than on a prompt string, tab title, or saved host label.

## Updates

Use Settings → Help & About to check the active version and update channel. Stable and beta builds use separate update channels, so choose the channel that matches the build you installed.

## Bells, history and AI feedback

Choose a **Visual Bell Style** in terminal settings for programs that emit BEL. To draw attention to one saved connection, set its **Bell policy** to **Highlight tab**; choose **Silent** to suppress its bell instead. OLED bloom and CRT effects change how text is drawn. Turn those off first if the characters look distorted.

Enable **Command Bar: Local Shell History** to include commands from the local Bash, Zsh, or Fish history in the command bar. The app uses the history file reported by that shell. If the shell has disabled history, it contributes no file. Inline suggestions while typing have a separate setting.

When an AI tool card asks for approval or a selection, answer the card in the conversation. The prompt-cache display distinguishes the last request from session totals; a provider reporting cache usage has not granted permission to run a tool.
