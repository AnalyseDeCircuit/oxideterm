# Connections and Forwards

Use **Connection Manager** to open a saved host, or run `oxideterm connections open <name>` to open it in the desktop app. Use Connection Monitor to inspect its live SSH node.

Start with the address you want to reach, then describe the route separately. A saved profile can be edited while no session is running. An active SSH node, by contrast, may already serve several terminal, SFTP, IDE and forwarding consumers.

New Connection groups the target, route and protocol settings in one editor across SSH, local terminals, SQLite databases, Serial, Telnet, FTP/FTPS, Mosh/ET, and Remote Desktop (RDP, VNC, SPICE). For standalone SFTP, check both endpoints on a server-to-server transfer. For SSH, open **SSH Algorithms** only if the server needs a different negotiation order: choose a category, reorder enabled algorithms, and leave at least one enabled. Other categories can continue to follow the preset. The underlying SSH stack (`russh 0.67.1` and `ssh-key 0.7.0`) honors OpenSSH `IdentityFile`, `IdentitiesOnly`, and agent policies across imports and jump hops. The connection progress display helps distinguish a route or authentication failure from a terminal that has already opened.

Each jump host has its own authentication settings. Expand the hop's verification-code picker to bind its TOTP credential; editing the destination alone does not configure that hop.

## Saved Connections

Saved SSH profiles hold the host, account, port, authentication method, and your choice of name, group, tags, and color.

To prepare the local machine first, for example by starting a VPN, use **Run before connect (this device only)**. OxideTerm waits for the local command to finish before starting the connection. A nonzero exit or a 60-second timeout stops the attempt. Cloud Sync and encrypted `.oxide` exports omit this command; configure it separately on each device. Use **Run after connect** for a command that should run in the remote terminal after login instead.

Open **Connection Manager** in the sidebar or in a tab to create and edit saved connections. For a new host, fill in the profile, choose an authentication method, then save and open the connection.

Use groups, colors, and tags for navigation. Do not put passwords, tokens, or environment secrets in names, groups, tags, notes, or post-connect labels.

### Organizing, batch editing, and restoring sessions

- **Custom manual ordering:** Switch the sort mode in Connection Manager or the sidebar host tree to **Custom Order**, or drag any connection or standalone tunnel directly onto another row to insert it before or after that item. Drag onto a group header to move between groups, or drag sibling group headers to reorder groups. Unordered items fall back to the previous field sort, and custom order is persisted locally in `settings.json`.
- **Batch edit:** Select multiple saved connections in Connection Manager and choose **Batch edit** to update shared properties—such as group, tags, color, SSH options, or remote desktop display/keyboard presets—across the selected profiles in one pass.
- **Local terminal profiles:** Saved local terminal profiles support an optional custom **Executable** (overriding the selected shell) and space-separated **Arguments**, alongside **Startup directory**. When command or rc-override flags are supplied, OxideTerm bypasses shell-integration hooks so the custom command runs cleanly.
- **Active Sessions and Disconnect & Remove:** In the **Active Sessions** sidebar, click **Reconnect All** in the header to trigger reconnection across disconnected sessions, or use **Disconnect & Remove** on any live session (SSH, local terminal, Serial, Telnet, Mosh, Remote Desktop, or Database) to terminate it and clear it from the active list consistently.
- **Restore previous workspace on startup:** Under **Settings → General → Startup**, set **Restore previous workspace** to **Off**, **Restore tabs (connect on demand)** (default), or **Restore tabs and reconnect**. OxideTerm persists lightweight, non-sensitive layout metadata (tab order, split trees and ratios, active tab, environment colors, local working directories, and connection references—never credentials) in `workspaces/last_layout.json`. On launch, local tabs and pure-local splits reopen automatically, while remote tabs appear as restored placeholders with proportional split previews and auth cues. In **Restore tabs and reconnect** mode, connections that require interactive password, passphrase, or verification-code prompts are skipped during automatic reconnect and wait for you to connect manually.

### SSH Login actions (Expect / Send)

For bastions, interactive menus, or multi-stage logins after SSH authentication completes, open **Login actions (Expect / Send)** on a saved SSH profile to configure up to 32 ordered steps (save the connection first):

1. For each step, set **Wait for** to plain text or **Regular expression**, and choose **Send** as non-sensitive **Text** or a **Credential** (an enabled, password-only elevation credential saved for that connection), with optional **Press Enter**.
2. Set **Step timeout (seconds)** from `1` to `300` (default `30`). Steps start matching once the interactive channel is ready, handle prompts split across packets, and wait for fresh output after each reply so repeated `Password:` prompts can receive distinct responses.
3. Turn on **Also match previous lines** (with a **Look back (1–100 lines)** window) when a reply depends on earlier output lines, and reuse `${match}`, numbered groups, or named regex captures from the current or previous match in the sent text. Previous-output matching uses OxideTerm's bounded advanced regex engine (`oxideterm-user-regex`, supporting lookaround and backreferences within strict backtrack and deadline budgets), while live prompt matching, triggers, and TOTP matchers remain strictly linear-time.

Configured login actions also run when Host Tools, port-forward probes, or IDE shells open fresh channels on the same transport. Credential steps require confirmation in the terminal, login echoes are redacted from probe diagnostics, and login actions stay local to this device. You can take over manually at any point if a step times out or a menu changes.

### Shared SSH login credentials

In **Settings → Credentials → SSH login credentials**, add a credential or choose **Create from a saved connection** to move an existing host or jump host's authentication into a named credential. Select credentials separately for an SSH host and its jumps, for either remote endpoint of a standalone SFTP connection and its jumps, or for the SSH login that starts Mosh. Each endpoint keeps its own username. For Agent authentication, the credential selects the signing agent. Leave its endpoint empty for local auto-detection. Agent forwarding still uses the connection’s forwarding settings. If a credential specifies a signing agent and the connection uses automatic detection for forwarding, the OpenSSH export disables forwarding. Set a forwarding socket on the connection to include it in the export.

Edit the shared credential to update the password or key for every connection and discovery source that uses it. Existing sessions remain open. The new value takes effect at the next SSH authentication, including reconnects. Remove all bindings before deleting a credential.

## Dynamic discovery

Use a discovery plugin when a service already maintains your host list. Set up one source per account, site, or inventory you want to browse.

### Add and refresh a source

1. Install and enable the discovery provider in [Plugin Manager](plugins-and-secrets.md).
2. Open **Settings → Dynamic discovery → Add source**, then choose the provider. Give the source a recognizable name, such as `Production`, and fill in the fields supplied by the plugin. For a provider that opens SSH connections, you can select a shared **SSH login credential** for targets opened from this source and a separate **TOTP credential**. This selection stays on this device. The plugin does not receive the login secret. Leave **Confirm connection form before connecting** enabled to review the SSH form each time; turn it off to connect directly when the provider supplies a username.
3. Click **Save**, turn on the source if it is disabled, then click **Refresh list**. The source shows the last refresh time and number of targets. Enable **Scheduled refresh** and set **Refresh interval (minutes)** if you want to keep the list up to date automatically.

In the **Connection Manager** tree, right-click a source group and choose **Refresh** (or **Retry** if a refresh failed) or **Edit source**. Expanding the group also loads its list if needed.

### Find and open a target

- In the **Connection Manager** tree, expand the source and double-click a target. Each source has its own top-level group, separate from saved connection groups. The provider can put a target in several subgroups; those entries open the same target.
- In the **Command Palette** (search icon on the top bar), type the target name, source name, or a provider group name. Select the entry under **Dynamic discovery**. The source and group details help distinguish targets with the same name.

If the provider asks you to choose an account or access option, make that selection first. Depending on the provider, OxideTerm opens an SSH connection or a terminal supplied by the plugin. Discovered targets stay in the source group as temporary connections rather than being added to your saved profiles.

### Reconnect a discovered session

When the SSH connection drops, click **Reconnect** in the lower-right corner of the terminal. OxideTerm asks the provider for fresh connection details; when it confirms the same access identity, the existing session reconnects in place. If prompted to **Open a new session**, choose it to start a separate session instead. For a terminal launched directly by the plugin, click **Reopen target** in the same corner to restart it in that pane.

If the target has changed, use **Refresh list** and open it from the updated results. To remove a source, close its sessions in all windows and disconnect any idle nodes under **Active Sessions**, then click **Delete** beside the source in Settings.

## FIDO2 Security Keys

Use a hardware security key for SSH public-key authentication. OxideTerm supports OpenSSH `ed25519-sk` and `ecdsa-sk` keys.

### Prepare the Plugin and Key

1. In the desktop [Plugin Manager](plugins-and-secrets.md#plugin-manager), install **FIDO Security Key** and make sure it is enabled under **Installed**. This plugin is needed when OxideTerm talks to the device directly.
2. Have the OpenSSH private-key file for the device, such as `id_ed25519_sk`. If you do not have the file yet, use OpenSSH and the device to generate a key pair outside OxideTerm. Authorize the corresponding public key for your SSH account on the server, typically in `~/.ssh/authorized_keys`. Select or import the file **without** the `.pub` suffix on the client. It contains the credential handle; signing still requires the device.

### Choose the Key in the Connection

In **New Connection** or the saved SSH connection editor, choose **Key** in the authentication section, then set **Key source**:

- **Key file:** browse to the OpenSSH private-key file. If the file is encrypted, supply its passphrase in **Passphrase (optional)**. The passphrase opens the file; your device PIN goes in a separate prompt during sign-in.
- **Managed key:** first open **Settings → Connections → SSH Keys → Managed keys**. Choose **Import key file** or **Paste private key**, give the entry a recognizable name, and supply the file passphrase if needed. Then return to the connection and select that entry. Import copies the OpenSSH key file contents into OxideTerm's encrypted credential storage; the connection refers to the managed entry and you still need the hardware.
- **Default key:** where this choice is available, OxideTerm selects a suitable key from the default SSH directory. Use **Key file** to select one specific security key.
- **Certificate:** if your administrator issued an OpenSSH user certificate for the security key, select both the private-key file and the certificate.

If your system SSH agent already handles the device, choose **Agent** instead of **Key** and load the key in that agent. The agent handles signing and any device prompts; this route does not use the FIDO Security Key plugin.

### Connect, Enter the PIN, and Confirm on the Device

1. Connect the matching device to the computer, then open the SSH connection. Configure a jump host's key separately if that hop also needs one.
2. If **Security-key PIN** appears, enter the device PIN in the masked field and submit. If the prompt asks you to retry, check the PIN before entering it again. OxideTerm does not save it.
3. If **Security key** asks you to touch or verify, complete the action on the device. OxideTerm waits for the device; there is no on-screen confirmation button to press instead. Prompts appear as needed, so a key may ask for touch without a PIN.

If no device is found or the credential is missing, reconnect the device or check that it matches the selected file. If the PIN is blocked, follow the device vendor's recovery instructions. Cancelling the prompt or letting signing time out ends that authentication attempt; start a new connection attempt when ready.

## Kerberos authentication

Use Kerberos when your organization provides a current system sign-in or ticket and the SSH server accepts Kerberos authentication.

1. Create or edit an SSH connection and enable **Prefer Kerberos** under authentication.
2. Check the credential-availability message. OxideTerm uses credentials from the current operating-system session; obtain or renew them through your organization's sign-in procedure if none are available.
3. Leave **Kerberos server identity (optional)** empty to use `host/<SSH host>`. When connecting through an alias or load balancer, enter the service identity provided by your administrator, such as `host/server.example.com`.
4. Choose the **Fallback authentication** method and configure its password, key, or agent as needed.
5. Save and connect. If authentication fails, check the connection progress, ticket availability, server identity, and the server's Kerberos support.

**Delegate Kerberos credentials to this server** allows the remote host to use delegated credentials to access other Kerberos services as you. Enable it only when that workflow is needed on a trusted server. Configure each jump host's authentication separately.

## Automatic verification codes (TOTP)

1. Open **Settings → Credentials → TOTP credentials**, then choose **Add credential**.
2. Give it a recognizable name and enter the Base32 secret or `otpauth://` link from the service. This is the setup secret, not the current six-digit code.
3. Check the algorithm, 6- or 8-digit length, and period of 1–300 seconds against the service. An imported link supplies its own parameters; save it before editing those parameters separately.
4. Review the prompt-matching regular expression, leave the credential enabled, and save.
5. Edit the SSH connection and select the credential in **TOTP credential**. Select it separately on each jump host that needs it, then reconnect.

OxideTerm generates a code when a matching SSH authentication prompt appears. Both hidden and visible-input verification prompts are supported, including matching JumpServer prompts. Other prompts still require their own answers. If the code is not filled in, check that the credential is enabled, bound to the correct host, and matches the actual prompt. If it is rejected, check the device clock and the service's code parameters. Existing custom prompt expressions are preserved when updating OxideTerm.

When editing a credential, leave the secret empty to keep its saved value. Remove its bindings from connections and jump hosts before deleting it. See [troubleshooting](troubleshooting.md#connection-and-transfer-checks) for authentication checks.

## Mosh connections

Mosh is useful for a terminal that must continue across brief network changes. First install and enable **Mosh** in **Plugin Manager → Plugin Marketplace** on this device. The plugin supplies the local transport; the remote host still needs `mosh-server` installed and a reachable UDP port.

1. Open New Connection and choose **Mosh**. Enter the host, username, SSH port, and authentication used to start the remote session.
2. In **Mosh Settings**, leave **mosh-server executable** as `mosh-server`, or set its remote path if it is not on the server's command search path.
3. Leave **UDP port or range** empty for automatic selection, or enter an allowed port such as `60001` or a range such as `60000:61000`. Allow the selected UDP port or range through the server firewall and any network address translation.
4. Use **UDP host override** if the UDP endpoint must use a different public host or address. Set the remote UTF-8 locale if the server requires one. Local prediction defaults to **Adaptive**.
5. Save the profile if you want to reuse it, then open the connection and confirm that the terminal accepts input.

SSH and any jump hosts are used to start the remote session. The subsequent UDP connection must be directly reachable from this device; an SSH jump route does not carry it. Each Mosh connection opens one UTF-8 terminal. Open a separate SSH connection for SFTP, IDE, or port forwarding. If startup succeeds but the terminal cannot communicate, check the UDP host, selected port, firewall, and address-family settings.

## Importing Connections

### OpenSSH configuration

**Settings → Connections → Import from SSH Config** shows the configuration file being scanned. Host discovery, alias lookup, and automatic synchronization use this same path. In portable mode, `<data directory>/.ssh/config` takes priority when it exists; otherwise OxideTerm reads the current user's `~/.ssh/config`. An empty portable config keeps the host list empty. Portable private-key discovery, imported keys, and `known_hosts` continue to use the portable data directory.

### Export to OpenSSH

Use **Settings → Connections → Export SSH Config** to save a separate config for OpenSSH, then try it with `ssh -F ./oxideterm_ssh_config <alias>`. The export leaves the existing default configuration alone and excludes passwords, passphrases, managed private keys, and custom ProxyCommand text. Review the export summary and supply any needed credentials or omitted proxy configuration in OpenSSH.

### Other clients

Open Settings, go to Connections, and use **Import from Other Clients**. Select a source, choose its file or folder, review the preview, then import the selected connections. Existing names can be skipped or renamed, and an optional target group can override source groups.

Supported sources and inputs:

| Source | Input |
|--------|-------|
| SecureCRT | Session `.ini` files, a Sessions folder, or a SecureCRT `.xml` export |
| Xshell | `.xsh` files, a Sessions folder, or an `.xts` archive |
| Termius | Exported JSON |
| MobaXterm | `.mxtsessions`, `.mobaconf`, or `MobaXterm.ini` |
| WindTerm | `user.sessions` JSON or a WindTerm profile folder (with `user.config`) |
| Electerm | Bookmarks JSON containing `bookmarkGroups` and `bookmarks`, or a legacy bookmark array |
| FinalShell | The `conn` folder, or the FinalShell data folder that contains `conn` |
| XTerminal | Text exported from the SSH list, with optional original private-key files |

Imports carry connection metadata. MobaXterm, WindTerm, and XTerminal can also import saved credentials into protected storage. For a MobaXterm export whose saved passwords are protected by a master password, enter it before previewing. Review warnings about credentials or unsupported proxy, jump-host, and forwarding settings before importing.

For **WindTerm**, choose either the WindTerm profile folder or `user.sessions` alongside `user.config`. OxideTerm decrypts saved SSH usernames, passwords, and private-key passphrases using WindTerm's PBKDF2-HMAC-SHA3-512 + AES-256-CBC scheme—handling both master-password-protected and unprotected profiles. If a profile is protected by a master password, enter it and preview again to import credentials, or leave it blank to import hosts only. Decrypted secrets stay in zeroized short-lived buffers and move directly into protected credential storage; they are never written to previews or plaintext configuration.

In the XTerminal **SSH** list, select the connections, use **Copy to Clipboard**, and save the result as a text file. Select **XTerminal (SSH)** in OxideTerm and choose that file. Passwords and key passphrases supplied in the export go to protected credential storage and are never displayed in the preview.

To copy private keys, select the original key files alongside the export. When the export includes key paths, OxideTerm matches the selected files by name. If it only contains a credential ID, export that connection separately and select the text file and its key together. A key path without a selected file is saved as a reference. Encrypted OpenSSH keys can be copied as they are; if the export lacks the passphrase, add it in OxideTerm. XTerminal jump chains and non-SSH connections are out of scope.

### Batch adding

The Connection Manager toolbar's **Batch Add** creates many connections at once from an SSH config-style template plus one data line per host.

Saved templates, including any credentials in ProxyCommand, are kept in the system credential store or the encrypted portable vault. The AWS preset invokes `aws` directly. ProxyCommand placeholders preserve argument boundaries; executable names and inline scripts must remain fixed. Pass changing values to a POSIX shell as separate positional arguments, or use a direct executable. Windows command hosts and `env -S` do not accept dynamic values in batch templates.

The template holds at most one `Host` block, whose `HostName` is `{host}` or omitted, plus the shared directives. `{host}`, `{profile}`, `{user}`, `{port}`, `{name}`, and `{group}` are substituted in `User`, `IdentityFile`, `CertificateFile`, and `ProxyCommand`; `Port` takes a literal number, quoted values lose their quotes, and any other directive is reported with its line number. Braces are reserved for placeholders, so a value containing `}` outside one is rejected as well. `IdentityFile` is the fallback credential for rows without one of their own, while `ProxyCommand` applies to every row, and a row must supply `profile=` when a template value it actually uses contains `{profile}`.

Data lines look like `[user[:auth]@]host[:port][?name="…"&group=…&profile=…&tags=a,b]`, one connection per line, and `#` starts a comment. Every row needs a username, from the row or the template. A credential after the colon is classified by shape: a value containing `/` or `\`, or starting with `~`, is a private key path (`ops:~/.ssh/id_ed25519@db1`); anything else is a password (`ops:example-pw`). Use `pass=` to force a password that happens to look like a path, and `key=` to force a key path that does not. The row credential overrides the template's `IdentityFile`, which overrides the dialog-level default; the preview shows the resulting method per row. An empty slot (`user:@host`) is an error.

Two rows describe the same connection only when the account and the credential match (`user@host:port` plus the same key or password); such a repeated row is always skipped, while the same host reached with a different key is a separate connection. A display name that already exists for the same `user@host:port` is compared with the stored connection: under the default skip policy identical rows are reported as already existing and write nothing, while a row that differs (a new `group=` or `tags=`, another key) updates that connection in place instead of creating a renamed copy; with rename chosen, an identical row is suffixed and added like any other name conflict. The same name on a different target follows the duplicate policy: skipped by default, or suffixed after choosing rename — Passwords and `ProxyCommand` text live in the keychain, so the comparison cannot verify their values: a row with the same shape counts as identical, and rotating one of those secrets means editing the connection directly. Applying is one transaction, so a failed row leaves the catalog and the protected store untouched, and the Add button stays disabled while any issue is listed. Connection secrets go to the system keychain rather than the settings file.

## Connection Runtime

Saved profiles and live runtime nodes are different things:

- Saved profile: the host and connection settings OxideTerm should use.
- SSH node: the live or reconnecting runtime state for a host.
- Terminal session: a visible shell attached to an SSH node.
- SFTP session: a file browsing or transfer surface attached to an SSH node.
- Host Tools snapshot: a resource view sampled through the owning SSH node.
- Remote desktop session: a viewer for an RDP, VNC, or SPICE connection.
- Database session: a built-in SQLite workbench tab or a plugin-backed database workbench session.

Use **Connection Pool** and **Connection Monitor** to check the SSH node when the terminal or a tool using the same node stops responding.

## Connecting

Typical flow:

1. Open **Connection Manager**.
2. Select a saved connection or create one.
3. Open the connection.
4. Wait for the SSH node and terminal tab to become live.
5. If needed, open SFTP, IDE, Host Tools, or forwarding from the same connected node.

To control whether the SFTP panel opens with the terminal or to skip the background check for remote Shell integration, see [SFTP access when opening an SSH terminal](desktop.md#sftp-access-when-opening-an-ssh-terminal).

For unstable hosts, keep Connection Monitor open while testing. It shows whether a node is connected, connecting, stale, or unavailable.

## Host Tools

Open a tool from the right-side activity bar and choose its host in the panel. Alongside processes, services, terminal multiplexers, packages, logs, ports, filesystems, scheduled tasks, and metrics, Host Tools include [Containers](workspace.md#manage-containers) and [Redis](workspace.md#browse-and-edit-redis-keys). If the results are out of date, refresh the tool; if the host is disconnected, reconnect it first.

## SQLite and Database Connections

SQLite is a first-class connection and active session type alongside SSH, Serial, Telnet, FTP/FTPS, Mosh/ET, and Remote Desktop.

1. Open **New Connection → SQLite Database** (or run **Open SQLite Database…** / **New SQLite Database** from the Command Palette) and choose or create a local SQLite 3 file. OxideTerm verifies the SQLite file header before opening or saving the connection.
2. Open the saved connection from **Connection Manager** or the **Databases** quick menu to launch the built-in **Database Workbench**.
3. Browse tables, views, indexes, and triggers in the object tree; inspect and edit rows in the virtualized DataGrid (inline editing, multi-step undo/redo with SQL preview, atomic commits, visual `WHERE` filter builder, PK/FK badges with foreign-key jumps, multi-cell copy as values / JSON / `INSERT` SQL, and custom page sizes `1–5000`); write SQL with syntax highlighting, contextual completion, formatting, parameter placeholders, bookmarks, and destructive-SQL confirmation; or use the Cell Inspector (formatted JSON, hex/ASCII dump, inline image preview, Unix timestamp to UTC conversion, binary export), interactive ER Diagram (auto-layout, minimap, SVG export), BI charts, and DBA tools (visual DDL, Overview & PRAGMA tools with read-only guards, global search, schema/data diff, table transfer, mock data, codegen, and CSV/JSON/XLSX/SQL import/export).

Previewing `.sqlite`, `.sqlite3`, or header-verified `.db` / `.db3` files in the Local File Manager or SFTP opens directly in the built-in read-only workbench (reusing SFTP's secure snapshot directory and WAL/journal consistency checks) without needing a separate SQLite Preview plugin.

External database engines (such as PostgreSQL or MySQL) can also plug into the same native Database Workbench through marketplace database plugins using the open `db.*` protocol. When a plugin declares `supportsSshTunnel`, OxideTerm manages the ephemeral SSH jump-host tunnel automatically while keeping database credentials zeroized and isolated from plaintext configuration.

## Remote Desktop

In **Plugin Manager → Plugin Marketplace**, install and enable the **RDP**, **VNC**, or **SPICE** plugin. Open **New Connection** and choose that protocol to set up a connection. Use **Connection Manager** to open a saved profile. Install the corresponding plugin on each device where you use that profile, including profiles received through cloud sync.

See [Remote Desktop](desktop.md#remote-desktop) for protocol setup, `.rdp` and `.vv` import, file and device sharing, audio, video decode policies, startup resolution presets, and viewer controls. Windows WSL Graphics uses a separate built-in viewer.

## FTP and FTPS Connections

Choose **New Connection → FTP / FTPS** to browse and transfer files over FTP or explicit FTPS (**Use FTPS (explicit TLS)**).

- **Passive mode:** Set **Passive mode** to **Auto** (default), **EPSV**, or **PASV** when a server or firewall requires a specific passive data-channel mode.
- **Unsaved passwords:** If you leave the password unsaved in a profile, OxideTerm prompts for it when connecting rather than failing immediately. Passwords saved to the profile live in protected credential storage.

## X11 Forwarding

Enable X11 forwarding on an SSH connection when remote GUI tools need a local X server. OxideTerm bounds X11 forwarding handshake timeouts and hardens frame handling on the X11 channel bridge.

- **macOS:** OxideTerm detects XQuartz status directly in the connection form and attempts to start an installed XQuartz instance on demand when you connect. If XQuartz is not installed, use the form's download link or copy the Homebrew install command.
- **Windows:** Use the VcXsrv runtime plugin or a locally installed VcXsrv / Xming server.
- **Linux:** Ensure a local X server is running with `DISPLAY` and `XAUTHORITY` available before launching OxideTerm.

## Telnet Line Endings

Telnet exposes separate transmit and receive line-ending controls in the connection form and terminal control bar. Use transmit settings when Enter does not submit correctly, and receive settings when output lines are laid out incorrectly; these are separate from Backspace key mapping. Changes apply to the live terminal and are saved back to its associated Telnet profile when it has one.

Telnet does not encrypt traffic. Use it only on an appropriate trusted network or protected route; choose SSH where encrypted remote login is available.

## Serial Terminals

Use a serial terminal for a USB-UART adapter, development board, router console, switch console, or other local serial device.

Choose **New Connection → Serial**, or run **Open Serial Terminal** from the Command Palette. Fill in **Serial port**, **Baud rate**, **Data bits**, **Stop bits**, **Parity**, and **Flow control**, then choose **Open Serial**.

Common port names:

| Platform | Examples |
|----------|----------|
| macOS | `/dev/cu.usbserial-0001`, `/dev/cu.usbmodem*` |
| Linux | `/dev/ttyUSB0`, `/dev/ttyACM0` |
| Windows | `COM3`, `COM10` |

Use **Save serial profile** and **Profile name** to reuse the device settings from Connection Manager. Serial devices open in a single terminal pane.

## Privilege Credentials

In Settings → Credentials, use **SSH common** to save sudo, su, or custom-prompt credentials for your SSH sessions. Connection-specific matches take priority; local terminals have a separate scope.

SSH-common credentials can also define **host patterns** such as `hktkosl*` or `i-*`. The field starts with `*`, which matches every host. Matching supports `*` and `?`, is case-insensitive, and uses the active terminal's SSH host. The helper first keeps only enabled credentials that match the current prompt, then applies this order: connection-specific credential, then a host-matched SSH-common credential, then an SSH-common credential whose patterns are empty or only `*`. A disabled or non-matching connection-specific credential does not hide a matching shared credential.

Enable **Fill automatically and press Enter** to send a matching password without pressing Enter first. It applies only when exactly one credential matches. For SSH common, use a specific host pattern when you do not want the automation to apply to every host; the default `*` matches all hosts.

**Prompt type** and **Response mode** are independent. Prompt type tells the helper whether it is answering a sudo prompt, an su prompt, or a custom prompt fragment. Response mode selects **Password only**, **Password, then TOTP prompt**, or **Password + TOTP in one response**. Separate mode uses **Second-stage prompt patterns** plus an optional **Second-stage user hint** to identify the verification-code prompt; combined mode sends the password and code together and does not use the second-stage fields. Both TOTP modes require an existing verification-code credential for the seed. After the password is filled, the helper sends one code automatically when auto-fill is enabled, otherwise it shows an inline hint for Enter. A repeated second-factor prompt falls back to manual input.

When a password prompt has one matching credential, press Enter at the inline hint to fill it. With several matches, Enter opens a chooser showing each credential's name, type, and source. Use arrow keys and Enter, click an entry, or press Esc to cancel. Starting manual input or changing the terminal closes the chooser.

Full connection sync includes the common scope when sensitive-credential sync is enabled; selecting only some connections leaves that shared scope unchanged. An encrypted connection export with passwords includes scoped copies of common credentials whose host patterns match the exported connection, plus only the verification-code credentials those copies reference. Importing that package attaches the copies to the imported connections without creating a global default.

## Port Forwards

Use the forwarding UI to create and manage local, remote, and dynamic forwards.

Forward types:

- Local: a local port connects through SSH to a remote target.
- Remote: a remote port connects back to a local target.
- Dynamic: a SOCKS-style tunnel.

Attach forwards to the owning connection so their lifecycle is clear. Enable auto-start only for forwards that should start whenever the connection opens. When testing a new forward, confirm both the forwarding row and the owning connection are healthy. Both the **Port Forwarding** rules table and the **Remote Listening Ports** table use tabular metrics and responsive column layout so addresses, ports, status badges, and traffic counters remain legible in narrow panes.

## Standalone SSH Tunnels

Use a standalone tunnel when you need a forwarded port without opening a terminal.

1. Open **New Connection → Advanced Connections → SSH Tunnel**.
2. Enter a name and optional group, then select the saved SSH host that will carry the tunnel.
3. Choose **Local**, **Remote**, or **Dynamic (SOCKS5)**. Set the bind address and port; local and remote forwards also need a destination host and port.
4. Choose **Save** for later use, or **Save and Start** to connect now.
5. Enable **Connect on application startup** only if this tunnel should connect whenever OxideTerm starts. Authentication may still require your input.

To start a single saved tunnel, click its ▶ button in **Connection Manager**. To start several, select their rows and click **Start selected tunnels**. You stay on the same tab. Tunnels using the same saved SSH host share one connection and start in sequence; a failure notice names the affected tunnel. **Port Forwarding** lists saved tunnel names alongside their addresses and status.

A tunnel retains its own SSH connection usage, so closing an unrelated terminal does not stop it. Stop the tunnel explicitly when it is no longer needed. Exiting OxideTerm stops its tunnels; they do not run as an independent background service.

Tunnel profiles participate in cloud sync and encrypted `.oxide` import/export. Running connections are not synchronized. After moving a profile to another device, check the associated SSH host, authentication, and local bind port before starting it.

## Validation And Export

Use the app to inspect visible connection and forward state. Use the CLI companion for CI, reviewable exports, or support workflows:

```sh
oxideterm connections validate --strict
oxideterm connections export --format raw-safe --json
oxideterm forwards validate --json
```

`raw-safe` output is intended for review and automation without credential values.
