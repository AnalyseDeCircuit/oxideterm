# Troubleshooting

Start on the device where the problem occurs. Keep the saved connection: the profile can be correct even when its live SSH node, terminal, SFTP channel, or remote viewer has failed.

| Symptom | Start here |
| --- | --- |
| SSH never opens, drops on Wi-Fi, or rejects a hardware key | [Connection and transfer checks](#connection-and-transfer-checks) |
| SSH works but a file will not copy, or a transfer reappears after restart | [SFTP, SCP, and interrupted transfers](#sftp-scp-and-interrupted-transfers) |
| A remote desktop is blank, cropped, hard to control, or silent | [Remote desktop: RDP, VNC, and SPICE](#remote-desktop-rdp-vnc-and-spice) |
| Containers, Redis keys, or discovered hosts are missing | [Containers and Redis](#containers-and-redis) or [Dynamic discovery](#dynamic-discovery) |
| Two devices disagree, or sync was interrupted | [Cloud Sync v3 conflicts and recovery](#cloud-sync-v3-conflicts-and-recovery) |
| A plugin is installed but does not load, or a credential is unavailable | [Plugins and credentials](#plugins-and-credentials) |
| A conversation, ACP agent, or MCP operation is stuck | [OxideSens, ACP, and Public MCP](#oxidesens-acp-and-public-mcp) |
| You need the active paths, validation results, or a support bundle | [CLI companion diagnostics](#cli-companion-diagnostics) |

## First checks in the app

1. In **Connection Manager**, check the saved host, port, account, and authentication. For a jump route, check the hop named in connection progress, not just the final host.
2. In **Connection Monitor**, check whether the node is connected, connecting, stale, reconnecting, or unavailable. An open terminal tab does not establish that its node is live. If only one pane has stopped responding, first check whether its shell is busy or a prompt is waiting for input.
3. Check the selected host, endpoint, or pane in the tool that failed, then read its error and recent **Notifications**. For missing files, confirm that you are in SFTP rather than the local File Manager; for Host Tools, refresh the panel after verifying the host.
4. If the problem began with a settings change, revert the smallest relevant change and retry the original profile or action. Before a restore, import, sync apply, or manual file repair, [create or verify a backup](cloud-sync-and-backups.md#create-a-backup).

If only a forward fails, check that its SSH node is live, then verify the listening address, port, and destination. See [port forwards](connections-and-forwards.md#port-forwards).

## Connection and transfer checks

### SSH times out or stops at sign-in

| Where it stops | Likely cause | What to do |
| --- | --- | --- |
| **Preparing connection** or a pre-connect error | The local preparation command failed or timed out | In the saved connection, review **Terminal Behavior → Run before connect (this device only)**. Check its exit status under the same local account; OxideTerm waits up to 60 seconds. This setting needs separate configuration on each device. |
| **Opening transport** | Wrong host or port, missing VPN/proxy, or an inaccessible jump route | Check the route in the connection editor. If **ProxyCommand** is enabled, check that command first: it replaces the ordinary upstream-proxy and jump-server route. Otherwise verify each hop in order and retest the failed hop before changing the destination authentication. |
| **SSH handshake** times out but the device is reachable | Slow device or timing out before negotiation finishes | Edit the profile's **SSH Options → SSH connection timeout** for this host. This covers TCP setup, host-key preflight, and the handshake. If the error names an algorithm instead, follow the next section. |
| **Checking host key** waits, or a changed key is reported | First contact, an authorized key rotation, or a different host than expected | Compare the displayed fingerprint with a trusted record or the server administrator. If it does not match, stop and check the route. Approve an expected new key only after verifying it. |
| **Authenticating** fails | Wrong account, key, passphrase, or second factor on this hop | Check the authentication method and key source on the failing hop. After a move to another device, point a file-based key at an available path or choose a managed key present on this device. |
| **Allocating PTY** or **Starting shell** fails | Login succeeded but the account or device cannot open the requested session | Ask the administrator to verify shell and PTY access for this account. If only the second channel fails, check whether this is a single-channel server. |

For Kerberos, check the current OS credentials, the service identity for aliases or load balancers, and the configured fallback; see [Kerberos authentication](connections-and-forwards.md#kerberos-authentication). For TOTP, check the binding on the failing hop, the enabled state, the prompt match, the local clock, and the code settings; see [automatic verification codes](connections-and-forwards.md#automatic-verification-codes-totp).

### Legacy devices: no matching algorithm or second channel

1. If negotiation reports **no common** algorithm, compare **Client offered** and **Server offered** for the named category: key exchange, host key, cipher, integrity, or compression. Prefer upgrading the device or configuring a modern algorithm on the server.
2. If you must connect to a known legacy device, edit only its profile or affected jump hop. In **SSH Options → SSH Algorithms**, adjust the category named in the error, keeping at least one algorithm enabled. **Compatible with legacy SSH servers** is a per-connection preset that enables older algorithms across categories; use it when the device needs that preset. A custom category has its own negotiation order; return it to **Use Default** if you want the preset to control it. Verify the host fingerprint independently, and restore the modern settings after the server is upgraded.
3. If the first shell works but additional terminals or SFTP/monitor channels are rejected, confirm the device's channel limit. **SSH Options → Single-channel server compatibility** opens a separate SSH connection per consumer and disables Agent, X11, and port forwarding for that profile. If only each additional terminal needs its own login or hardware-key approval, use **Authenticate each new terminal separately** instead.

### Weak network: idle disconnects or repeated reconnects

- **Works while typing, disconnects while idle:** the firewall or NAT may be expiring the mapping. In **SSH Options**, shorten **Keepalive interval** below the observed idle cutoff, then reconnect and leave the session idle long enough to check.
- **Drops during latency or packet loss:** raise **Keepalive max retries** so a short run of missed probes does not end the session. The interval controls probe frequency; retries control loss tolerance. The command-bar latency display is separate from SSH keepalive.
- **Output stops during a network change:** watch **Connection Monitor**. OxideTerm probes the existing connection before replacing it. After reconnection, inspect the terminal, transfer queue, and editor before repeating an upload or a command that may already have finished.
- **Mosh bootstraps through SSH but the terminal is unusable:** the SSH login succeeded; Mosh still needs direct UDP reachability. Check the [Mosh configuration](connections-and-forwards.md#mosh-connections), including the host override, UDP port or range, firewall, and NAT on the path.

### FIDO2: key prompt, missing device, or blocked PIN

1. For direct hardware access, check that **FIDO Security Key** is installed, enabled, and compatible in **Plugin Manager**. If the connection uses **Agent**, check the system agent and the identities loaded there instead; it handles the signing prompt.
2. With **Key** authentication, select the matching OpenSSH key file (without `.pub`) or managed key and plug in its matching device. A file passphrase unlocks the file; **Security-key PIN** is a separate device prompt. Touch the key or complete verification on the device when **Security key** appears.
3. If the device is found but the credential is missing, check that the connected key matches the selected file. If the server refuses authentication, check that the corresponding public key or certificate is authorized for that account. Follow the vendor's recovery instructions for a blocked PIN; after a cancellation or timeout, start a fresh connection. See [FIDO2 setup](connections-and-forwards.md#fido2-security-keys).

### SSH connects on Windows but X11 windows do not open

1. Enable X11 forwarding in the SSH connection options. Prefer untrusted forwarding, turn off single-channel server compatibility and open a new terminal.
2. For the **VcXsrv X11 Runtime** plugin, install the x64 or ARM64 package matching OxideTerm, approve native execution and enable it. Leave local `DISPLAY` unset when starting OxideTerm. The shared server starts on demand and listens only on `127.0.0.1`. Disabling or updating the plugin closes its windows.
3. For an external X server, check that it accepts local TCP connections. Set `DISPLAY` before starting OxideTerm. For example, `:0` selects `127.0.0.1:6000`. An explicit address takes precedence over the plugin. If you set `XAUTHORITY`, the file must contain a matching authorization record. Untrusted mode requires the SECURITY extension. Keep access control enabled.
4. Run `echo "$DISPLAY"` on the remote host. If it is empty, check the terminal's forwarding notice, the remote sshd `X11Forwarding` setting and the remote `xauth` installation. If a display was assigned, try `xdpyinfo`. Keep the remote display value assigned by sshd.

### SFTP, SCP, and interrupted transfers

**Why does the server log SFTP requests when I only opened an SSH terminal?** OxideTerm may be checking the remote Shell integration in the background. Review the [SFTP panel and remote Shell integration settings](desktop.md#sftp-access-when-opening-an-ssh-terminal).

1. **The terminal works but SFTP cannot list files:** check that the selected SSH node in **Connection Monitor** is still live, that the server allows the SFTP subsystem, and that the account can list the requested directory. For standalone or server-to-server transfer profiles, check each endpoint separately. Try an accessible directory and refresh before concluding the channel cannot open.
2. **The server has no SFTP subsystem:** **Settings → File Transfer → Default Transfer Protocol → Auto (prefer SFTP)** falls back to legacy SCP only when that subsystem is unavailable and the host supports SCP. It does not switch protocols to recover from directory permissions or a broken connection. If browsing cannot supply a selection but you know the file path, enter its full remote path in the address bar and use **Download path with SCP**, when offered. SCP does not provide SFTP browsing, previews, or IDE features.
3. **A copy fails or only some files arrive:** open **Transfer Queue**, read the failing row, and check read access at the source and write access and free space at the destination. Test one small file in the same destination. If large or parallel transfers fail on a weak link, pause the queue and lower **Max Concurrent Transfers** or **Directory Transfer Parallelism** in **Settings → File Transfer** before retrying.
4. **An unfinished transfer reappears after restart:** check its source, destination, and protocol in **Incomplete Transfers**, then choose **Resume transfer** rather than starting a duplicate. Legacy SCP restarts from byte zero after a channel or app restart. Keep the temporary file if you intend to resume; the discard action deletes it.
5. **A destination already exists, or the IDE reports a save conflict:** use **Keep Both** in the transfer prompt to preserve both versions, or **Overwrite** only when replacement is intended. For an IDE save conflict, keep a copy of your unsaved edits, compare them with the current remote version, then reload or overwrite deliberately.
6. **File previews fail on large files or open in read-only streaming mode:** in **Settings → SFTP Transfer** (File Transfer performance settings), adjust **SFTP preview size limit** and **Local preview size limit** (`1–512 MB`, default `10 MB`). In Remote IDE, oversized text and log files automatically open in chunked streaming read-only preview mode instead of loading the entire file into memory.
7. **Built-in SQLite preview is rejected or warns about WAL/journal consistency:** starting in v2.7.0, local, SFTP, and Remote IDE previews of `.sqlite`, `.sqlite3`, and header-verified `.db` / `.db3` files open natively in the built-in read-only SQLite workbench (the older `SQLite Preview` plugin is no longer required and can be uninstalled). Remote previews check WAL and rollback journals before and after transfer; if the remote database is actively being written to or has a non-empty WAL/journal, checkpoint it (`PRAGMA wal_checkpoint(TRUNCATE)`) or create a consistent snapshot (such as `sqlite3 app.db ".backup app-copy.db"`) before previewing.

For `trz`/`tsz` or `rz`/`sz` rather than SFTP, check that the matching remote program is installed and use [terminal file transfer](desktop.md#transfer-files-through-a-terminal). Cancel an unexpected transfer prompt before retrying. Downloads keep an existing file by renaming the incoming one unless the sender explicitly requests overwrite.

## Remote desktop: RDP, VNC, and SPICE

### Viewer does not connect

1. On this device, check **Plugin Manager → Installed** for the enabled, compatible plugin for the profile's protocol. If the connection form offers **Manage plugin**, open it there. Windows **WSL Graphics** uses its own built-in viewer; check the selected distribution and graphics session instead.
2. Check the saved server address, port, and credentials. When the server intentionally expects no password, select **Use an empty password**; clearing a saved password field can leave the old value in place. If an **SSH gateway** is configured, verify the gateway connection and reachability from that gateway. For a SPICE console proxy, check the **SPICE Proxy** settings separately.
3. For a reverse VNC session, open the viewer first and have the server connect to its **Listen address**; a loopback address is reachable only from the same machine. For a repeater, check the repeater address and ID. For TLS or identity errors, confirm the server settings with its administrator before changing the **Security policy**.
4. For a SPICE console imported from a `.vv` file, a rejected ticket may have expired. Download and import a fresh file and check its proxy and TLS fields. After correcting the issue, use the viewer footer's **Reconnect** or reopen the updated profile.

### Screen is black, cropped, distorted, or frozen

- **Black before the first frame:** read the viewer status first. If connected, check that the remote session or VM console actually has an active screen. In SPICE, hover over its status in the footer to check negotiated capabilities; a missing channel or unsupported feature will not appear just by reconnecting.
- **Cropped or distorted:** note **Current remote size**, active displays, local scaling, and the viewer sizing mode. Compare a screenshot taken inside the remote OS with the viewer. If the remote screenshot includes the missing area, check viewer sizing or monitor layout. For RDP with **Use all local displays**, the remote layout comes from your local monitors at connection time; reconnect without it to test a single remote display.
- **Resizing does nothing or freezes:** **Fit current window** and **Follow window size** request a remote resolution change. If the viewer says **Server fixed size**, use **Stretch to fill window** when you want to fill the local viewport; it scales the picture and may change its proportions. If the remote resolution changes but the frame stops updating, update the protocol plugin and reopen the session.
- **Slow VNC or SPICE display:** lower VNC **Image quality** or **Color depth**, or adjust **Compression** in the connection profile. In SPICE, use the footer's **Display** controls for compression or codec when the session offers them. Retest with the same remote activity after changing one setting.
- **Hardware video decode glitches, fallback, or unexpected initial resolution:** inspect the viewer's live decode status/fallback diagnostics and switch **Remote desktop decoding** (**Automatic**, **Prefer hardware**, or **Software only**) in global Remote Desktop settings, the connection profile, or the live session controls (some policy changes show **Reconnect to apply**). If the session opens at an unexpected initial size, check the profile's saved launch resolution preset (fit-to-window or 1280×720 through 3840×2160).

### Pointer drifts, capture will not release, or input is ignored

- With two cursors or a hard-to-see guest cursor, open the footer's size menu and turn on **Use local pointer** to display the system pointer. If you need relative-pointer capture, turn that option off and click the remote image on a session that negotiates relative mode.
- To release a captured pointer, press **Esc**, click **Press Esc to release the pointer** in the footer, or switch windows, tabs, or panes. Click the image again to recapture. Turning **Use local pointer** on also releases capture.
- If input is ignored, check **View only** and the connection state. If a Public MCP client was controlling the viewer, local mouse or keyboard input interrupts its gesture. See [viewer controls](desktop.md#viewer-size-pointer-decoding-and-audio).

### No audio or macOS AirPods go to the wrong device

1. In the connection profile, check **Session features → Audio → Play remote audio** if the protocol and plugin offer it. Reconnect after changing it, play a known audible sound in the guest, and verify the guest's output and volume.
2. If the Mac plays through speakers instead of AirPods, open macOS **Sound** settings and select the intended output. Test actual playback; a connected but silent remote desktop does not hold active playback routing. If AirPods stay with the Mac when you want another device to take them, stop playback in the last audible remote session or disconnect it, then check the system output again.
3. If playback works but the guest cannot hear you, check whether **Use microphone** is available and enabled before connecting, allow microphone access on the local system, and select the redirected microphone inside the remote app.

## Containers and Redis

### No container engine appears, or the inventory is wrong

1. Open **Container** from the right activity bar (or **More**) and check **This machine** versus the SSH host. For SSH, reconnect the node if it is unavailable, then refresh beside the engine selector. On a Windows target with a missing shell error, make Git Bash (`bash.exe`) available on that host and refresh.
2. Verify that the engine responds on that host as the same user, without relying on an alias or an elevated interactive shell. Use the matching read-only check: `docker version`, `podman info`, `nerdctl ps`, or `wslc version --format json`. A printed client version alone does not establish daemon access. Check that the intended daemon, socket, or Podman machine is running and accessible to that user. For nerdctl, check the containerd address and namespace; for WSL containers, check the `wslc` CLI, not just whether WSL is installed.
3. If the panel is reachable but lists different containers, check the selected engine, runtime endpoint, and account. Rootless and system engines can have different inventories. If only one action is absent, check the engine's capabilities for that action. See [container workflows](workspace.md#manage-containers).

### Redis endpoint is missing, authentication fails, or the key tree is empty

1. Open **Redis**, check the selected host, and refresh. On a Windows target, the probe needs Git Bash. The host endpoint is loopback port 6379 with `redis-cli` available on the host. Running Redis-family containers are detected from Docker or Podman; the container needs its own `redis-cli`. If a detected container publishes host port 6379, the panel suppresses the duplicate host endpoint.
2. For the host endpoint, check `redis-cli -h 127.0.0.1 -p 6379 PING` on the selected host. **Connection refused** points to the listener or endpoint, while `NOAUTH` means the service answered. Enter the password in the panel's password field; if authentication still fails, check that it belongs to the selected endpoint. Keep passwords out of commands and reports.
3. If the endpoint opens but a key is missing, check the database, clear the current search, then enter a narrow prefix and press **Enter** to search on the server. A key may have expired or the account may not have permission to scan the database. If reads work but an edit fails, check the server's write policy and whether the endpoint is a read-only replica; do not retry against another endpoint until you have verified it is the intended one. See [Redis workflows](workspace.md#browse-and-edit-redis-keys).

## Dynamic discovery

| Symptom | Likely cause | What to do |
| --- | --- | --- |
| **Add source** has no provider, or the source is unavailable | Missing, disabled, or incompatible discovery plugin; or disabled source | Check **Plugin Manager → Installed**, then **Settings → Dynamic discovery**. Save and enable the intended source before using **Refresh list**. |
| Refresh fails with **Access denied** or **Invalid provider response** | The account lacks access, its credential expired, or the provider/plugin no longer understands the service response | Open **Edit source**, verify the account, endpoint, and credential, then save and refresh. For an invalid response, check the provider's service status and plugin compatibility. Compare the last successful refresh time and target count. |
| The list has the host but opening it fails | The selected access identity changed, the target is stale, or its SSH sign-in needs different credentials | Refresh the source, select the target again, and choose the intended account if prompted. Turn on **Confirm connection form before connecting** to inspect the resolved SSH details and source credentials before you connect. |
| Reconnect offers a new session | The provider cannot confirm the original access identity | Choose **Open a new session** if you recognize the new identity and intend to use it. For plugin-launched terminals, use **Reopen target**. To delete a source, first close its sessions in every window and disconnect its idle nodes in **Active Sessions**. |

See [Dynamic discovery](connections-and-forwards.md#dynamic-discovery) for source setup, scheduling, and target search.

## Cloud Sync v3 conflicts and recovery

### Devices changed the same item

1. Back up the device whose local configuration you need to keep. Open **Cloud Sync → Configure** and compare the backend, account, namespace, and selected categories with the other device. Sync scope can differ between devices, and credentials excluded from sync can leave an imported profile unusable until you supply them locally.
2. Click **Synchronize** and compare conflicting fields in **Sync preview**. **Current device** labels the local candidate; **Protected value** hides the secret content. Choose one version for each conflict. Leaving a field unselected keeps its local value and leaves the conflict unresolved. Automatic upload pauses on unresolved conflicts.
3. Click **Apply and synchronize** once you have checked the selections. Review the result and latest sync time on this device, then synchronize the other device. If you are adding a device and only want to load the existing cloud configuration, choose **Use cloud configuration** on that first-sync prompt instead of **Update cloud from this device**.

### Upload, decryption, or local apply was interrupted

| Symptom | Likely cause | What to do |
| --- | --- | --- |
| Storage access or authentication fails | Wrong location or provider login, expired token, missing storage permission | Check the backend and storage location under **Configure**, renew the provider login or credentials, and save before retrying. For a self-hosted HTTP JSON protocol-upgrade message, update the server before retrying. |
| The remote data cannot be decrypted | Wrong sync password or namespace | Compare the exact location and sync password with the working device; the sync password is distinct from the provider login. If a password change is pending, retry with the same new password. |
| Local apply succeeded but upload failed, or cleanup is pending | The local change and remote publication or cleanup finished at different times | Keep the applied local state. Resolve the reported backend problem, then **Synchronize** again to finish publishing or cleanup. |
| The app exited during local apply | A pending operation needs recovery | Reopen OxideTerm to recover the pending operation, then check **Overview** and synchronize again. If recovery is still blocked, keep the data directory and report the error; do not delete its recovery files. |

If the selected result was wrong, open **Cloud Sync → History**, choose a rollback backup, and use **Restore Selected Backup**. Review the restore preview: this changes local configuration first. Synchronize separately only when you want other devices to receive the restored state. See [conflicts and interrupted sync](cloud-sync-and-backups.md#conflicts-and-interrupted-sync) for the CLI recovery path and its write effects.

## Plugins and credentials

1. **Installed but absent from a connection form or tool:** in **Plugin Manager → Installed**, find the plugin and open **Details**. Check that it is enabled, supports the current app and OS, and provides the expected capability. A saved or synced profile does not install RDP, VNC, SPICE, Mosh, ACP, or FIDO helpers on this device. After enabling or updating the plugin, reopen the affected connection or feature.
2. **An update is unavailable, or a plugin stopped loading after an app upgrade or downgrade:** refresh the marketplace. An update is offered only for a newer release compatible with the current app and platform. An incompatible installed plugin keeps its files and settings but cannot activate. Use a supported host and plugin combination rather than editing package metadata. For **Wasm plugin support** errors, check that your OxideTerm build includes the runtime.
3. **Approval is required, or a plugin action is denied:** open **Details → Requested permissions** and review the permissions before enabling or reloading. A Wasmtime plugin uses host-granted capabilities; a trusted process with `runtime.process.trusted` can access the system directly. Approve only a plugin whose publisher and requested access you trust. If a feature works until a permission or package update, recheck the current review and retry the failed action after approving just that plugin.
4. **Configured profile but missing or locked credential:** check whether this installation uses the system credential store or the portable keystore. Unlock the intended store before retrying; re-enter credentials that were intentionally omitted on another device. For managed keys, check the linked entry under **Settings → Connections → SSH Keys → Managed keys**. For sudo/su, check the dedicated privilege credential settings and the active terminal's prompt; never put the password in a quick command, connection note, or AI message.

See [Plugins and credentials](plugins-and-secrets.md) for installation, credential storage, and managed key recovery.

## OxideSens, ACP, and Public MCP

### Conversation cannot connect, cannot see context, or is waiting

- **No response or provider error:** in **Settings → OxideSens → Providers**, check the provider type/protocol, **Base URL**, **Model**, and whether the **API Key** is stored. A 401/403 points first to the key, account, or model permissions; a 404 points first to the Base URL/protocol or model identifier. If the endpoint times out, check **Settings → Network & Access → Application Network** and retest with a short conversation and no attachments.
- **The model cannot see a terminal, file, or screenshot:** confirm the intended pane or file and its attachment before resending. Check that the selected model supports the content, such as images. If a tool never appears, check the conversation's tool-use setting and **Settings → OxideSens → Tools → Enabled tools** before changing its safety mode.
- **A tool or subagent appears stuck:** inspect the conversation for approval, a choice, a terminal input prompt, or reconnect status. Approve only the intended operation; complete password, sudo, or passphrase prompts yourself in the relevant interface. Subagents follow the parent task's tool scope and approval rules. If waiting has expired, inspect the terminal or transfer queue for the actual outcome before rerunning.
- **An external MCP server tool call times out:** open **Settings → OxideSens → MCP** (in v2.7.0, Knowledge Base embedding settings live under **Settings → OxideSens → Providers** and MCP settings under **Settings → OxideSens → MCP**) and adjust the server's **Request Timeout (s)** (`5–300` seconds, default `30` seconds). A single-request timeout keeps a healthy stdio MCP server process alive, so you can retry or increase the timeout without restarting the server.

See [AI and MCP](ai-and-mcp.md) for setup and [safety modes and approvals](ai-and-mcp.md#safety-modes-and-approvals) for which actions are offered, blocked, or reviewed.

### ACP agent does not start or needs permission

1. In the OxideSens model picker, choose **Manage ACP agents**. In the Plugin Manager, open the agent's **Details** or expand **Custom ACP agents**, then use **Test**. A marketplace agent appears after its ACP plugin is installed and enabled; check the matching plugin before adding another entry.
2. For **Command not found**, check that the adapter is installed and reachable by the desktop app, or enter the executable's absolute path for a custom agent. For **Invalid configuration** or **Initialization failed**, check **Working directory** and **Arguments** (one argument per line) and make sure the executable speaks ACP on stdio rather than running its ordinary interactive mode. Read **Last error** and retest.
3. For **Auth required** or expired authentication, sign in using that agent's own client or supported authentication flow, then test again. For denied host actions, check that the intended **Host capabilities** are enabled and review the permission request in the conversation. See [ACP external agents](ai-and-mcp.md#acp-external-agents).

### Public MCP bridge cannot connect, or a call will not finish

1. **Endpoint unavailable:** keep the desktop app running. Check **Settings → Network & Access → External MCP Control**, then restart the client with `oxideterm mcp bridge`. Verify the CLI executable path if the client cannot launch it. Remove a stale endpoint override after a listening-port change, or copy the new loopback endpoint. An external server added to OxideSens's **Tools** page is a different connection direction.
2. **Credential missing or HTTP 401:** check that the bridge process has the intended credential in `OXIDETERM_MCP_TOKEN`, or in the variable named by `--token-env`. Check the client is enabled and not revoked. If the one-time credential was lost, create a replacement client and revoke the old one. Never put a credential in command arguments or a support report.
3. **Tool missing or call waits:** enable the smallest needed tool group under **External Clients → Manage permissions** for that client. With **Approve on demand**, open **Pending Actions** in OxideTerm, review the frozen action, then **Approve** or **Reject**. The original client call gets the result; do not send a duplicate while approval is pending. If the app is locked, unlock it locally before retrying. No chat safety mode changes the client's Public MCP approval settings.
4. **Desktop input was interrupted or a background operation is pending:** local input takes control back from `desktops_act`. Before another remote action, check the current viewer and capture a fresh frame. Pass a returned `operation_ref` to `mcp_operation` to check progress or to `mcp_cancel_operation` to request cancellation; check the resulting status before retrying. See [Public MCP setup and tool examples](ai-and-mcp.md#public-mcp).

## Tabs, themes, and terminal display

- **Missing tabs:** choose **All tabs** in the top-bar scope. A filtered tab remains open.
- **Restored tabs stay disconnected on startup:** check **Settings → General → Startup → Restore previous workspace** (`Off`, `Restore tabs (connect on demand)` by default, or `Restore tabs and reconnect`). Local tabs reopen automatically, while remote tabs restore as placeholders with split wireframe previews until you connect them or click **Reconnect All** in the Active Sessions header. Even with **Restore tabs and reconnect**, sessions that require interactive authentication (such as a password prompt, verification code, or hardware-key touch) are intentionally skipped for auto-reconnect and must be connected manually.
- **Theme button does not switch, or terminal glyphs are wrong:** configure both light and dark application/terminal schemes in **Appearance**. The icon shows the current mode and its hint describes the action. For glyph problems, check font availability and use a known available monospace font in the preview; an installed bitmap font does not establish that its file format can be rendered. Note that starting in v2.7.0, the bundled JetBrains Mono font switched to `JetBrainsMono NF` and `Meslo` is no longer bundled—select `JetBrainsMono NF` in the grouped font picker or install Meslo on your OS and reselect it.
- **Modern UI frosted glass, blur, or wallpaper does not look as expected:** check **Settings → Appearance** for the active shell style (**Classic** or **Modern**), **Frosted Glass** / **In-App Frosted Glass**, **Frosted Glass Opacity**, and **Frosted Glass Blur Strength**. On macOS, window vibrancy scales with the blur strength slider; on Windows and Linux, translucency depends on platform glass support and the active render profile, and a configured wallpaper takes priority over window translucency.
- **Background missing, or a full-screen program leaves stale image blocks:** verify that the background is enabled for the surface, the intended material is selected, and opacity is visible. Try a static image to separate media playback from display. If a full-screen TUI leaves old blocks, try `clear` or reopen the pane; record the program name (for example `yazi`) and media format if reproducible, and note whether rapidly changing backgrounds triggers the issue.
- **The [session log](desktop.md#session-logs) looks empty or stops updating.** Check that logging is active in the right pane, then produce some new output. Choose **Open Current Log** to flush the buffer and confirm the file path. If your editor shows an older copy, reload it or use `tail -f` in another terminal. You can keep the connection open.
- **No audit recording:** check both **Enable audit** and **Record terminal output**. Both start off, and output from before activation cannot be replayed. See [session recordings](desktop.md#audit-and-session-recordings).
- **The app does not open at macOS login:** open system **Login Items** from the startup setting and check the OxideTerm entry. This does not require changing how you verify the app's signature.

## Serial terminal does not open or transfer

- **No port listed:** verify the OS sees the device, then try the actual path, such as `/dev/cu.*`, `/dev/ttyUSB*`, `/dev/ttyACM*`, or `COMx`.
- **Permission denied:** on Linux, check membership in the distribution's serial group (often `dialout` or `uucp`), then log out and back in after a group change. On macOS, check system permissions and the USB serial driver.
- **Device busy or unplugged:** close other terminals, debuggers, flash tools, or tabs holding the device. If it was unplugged, close the current pane, reconnect the device, and use the newly assigned path if it changed.
- **Binary transfer stalls:** put the device in the matching send or receive mode before using **Binary transfer**. Choose the matching protocol; XMODEM reception needs a destination filename. See [terminal file transfer](desktop.md#transfer-files-through-a-terminal) for settings and supported modes.

## CLI companion diagnostics

Run the CLI under the same OS user and against the same configuration as the affected app or script. If the CLI is not on your PATH, see [Install the CLI](cli.md#install-the-cli).

```sh
oxideterm paths --json
oxideterm diagnose --json
oxideterm doctor --strict
oxideterm settings validate --strict
oxideterm connections validate --strict
```

- **Desktop and CLI disagree:** compare the resolved settings and connection paths from `paths`. If a script uses `--config-dir` or `--profile`, use the same options for its diagnostics.
- **Startup or configuration check fails:** use `diagnose` to distinguish missing files from load failures. Use the appropriate `validate` command to narrow it to settings or saved connections. `doctor --strict` treats warnings as failures, useful for CI; read the affected check before changing data.
- **Sync state, plugin inventory, or an AI credential needs checking:** the following commands inspect rather than change state. `secrets status` shows hints without printing values.

```sh
oxideterm cloud-sync status --json
oxideterm cloud-sync history --failed-only --json
oxideterm plugins list --json
oxideterm secrets status --scope ai --json
```

For a fresh remote sync preview, close the desktop app and run `oxideterm cloud-sync sync --dry-run --json`. Unlike cached `cloud-sync preview`, it reads the remote backend without applying or publishing the plan. See the [CLI guide](cli.md) for command details.

## Bug reports

Attach a redacted bundle instead of raw configuration files:

```sh
oxideterm report --bundle ./oxideterm-report.json --json
```

Include the app version, platform, the failing action, the exact error or stage, and whether the issue also occurs on a smaller test case. Include the protocol and plugin versions for an RDP, VNC, SPICE, or plugin problem. Review the bundle and any screenshots before sharing; remove private hostnames, usernames, paths, project names, and any credentials.
