# Plugins and Secrets

Install and enable a plugin on the device where you use it, then configure the feature it adds. If a connection works on one device but not another, check two things separately: whether the provider is installed and enabled, and whether the connection's credential was restored. Importing a saved profile does not install its provider.

## Plugin Manager

Click **Plugins** in the activity bar or choose **Open Plugin Manager** from the command palette. Use **Plugin Marketplace** to find packages and **Installed** to verify what is available in the current profile.

### Install from the Marketplace

1. Open **Plugin Marketplace**. Browse the two-column card grid, search by plugin name, or narrow the list by category. For example, use **Remote connections** to find the provider for VNC.
2. Check the description, platform availability, and OxideTerm version requirement. Click **Install** on the matching entry. Marketplace packages are checked against the catalog's plugin ID and checksum.
3. Switch to **Installed → Details**. Check the version, author, contributions, and requested permissions. If the plugin is disabled, review the request before using the power button to enable it.
4. Open the feature that uses the plugin. For example, open a VNC connection form, or reopen an IDE file after enabling its language support. Test the feature with a known host or file before using it for your normal work.

### Install from a URL

Use this route for a trusted publisher's release that is not in the Marketplace, or when you need a specific package.

1. In **Plugin Marketplace**, expand **Install from URL**. Paste a direct HTTPS link to the plugin ZIP, such as `https://github.com/OWNER/REPO/releases/download/v1.2.3/plugin.zip`. Replace the example with the publisher's actual asset for your OS and CPU architecture.
2. If a GitHub repository supplies the plugin as a source archive, use the direct ZIP download URL for the selected tag or branch and check that the archive contains a usable plugin. The installer fetches the URL as entered: a repository homepage is HTML, and adding `#tag` or `#branch` alone does not make it a ZIP download.
3. If the publisher supplies a digest, paste it into **Optional SHA-256 Checksum** and click **Install**. If verification fails, get the asset and digest for the same version and platform. A checksum compares the downloaded bytes with the publisher's digest; still verify who published it before enabling native code.
4. If prompted about an existing plugin ID, use **Overwrite** only after checking the replacement version and closing any sessions that depend on the old one. Otherwise choose **Cancel**. Check the resulting version in **Installed**.

### Load a Local Plugin Folder or ZIP

1. To install a local plugin ZIP directly, use the Plugin Manager's local package import flow; confirm replacement if an existing plugin ID is detected. For unpacked development folders, open **Installed** and click **Open Directory** to find the active profile's plugin directory rather than guessing the directory of an installed or portable copy.
2. Copy the unpacked plugin folder directly under that directory. The folder must contain its own `plugin.json` alongside the other files that the manifest references. For example, `plugins/com.example.demo/plugin.json` is in the right place; a ZIP left in `plugins/` or an extra wrapper directory is not.
3. Click **Refresh**, look for the plugin and any diagnostics, then review **Details** before enabling it. If a duplicate ID is reported, check which copy the manager loaded. The managed installation under the canonical ID directory takes precedence over an extra manual copy.

## Review Permissions Before Enabling

Open **Installed → Details → Requested permissions**. Match the request to the job: a plugin that previews a file and one that edits files should not need the same access.

| Package type | What enabling means |
| --- | --- |
| Manifest-only | Loads declarations without starting a plugin process. For example, a package can contribute resources for the host to load. |
| WASM (Wasmtime) | Runs inside the WASM runtime with isolated module caching and permission checks. Access to sensitive host data or actions, such as reading file contents, sending terminal input, or using plugin secrets, goes through OxideTerm's capability checks. Plugins can receive baseline redacted metadata even when they request no sensitive permissions. |
| Trusted process or protocol helper | The **runtime.process.trusted** permission means the executable runs as a local program with your account's OS permissions. OxideTerm still checks its own host APIs, but those checks do not restrict what the program itself can access on disk or over the network. Check the publisher, package, and startup command before enabling it. |

The permission warning is shown in **Details**. Clicking the power button to enable the plugin approves the whole current request; there is no per-capability picker. Leave the plugin disabled if you do not want to grant the request. When an update adds a sensitive capability or changes the runtime boundary for such a request, review the new list and enable it again. A version change alone does not require a new approval.

## Updates and Host Compatibility

1. Close sessions that use the provider before updating, disabling, or uninstalling it. Finish file transfers and save work in the remote application first.
2. In **Plugin Marketplace**, click **Refresh** if the release is missing, then look for **Update**. The catalog offers the highest version that matches both your OxideTerm version and platform and is newer than your installed plugin. An app requirement next to a higher version tells you why that version is not offered.
3. Updates to helper and protocol plugins are staged in the background and verified for readiness before OxideTerm retires and replaces the previous helper process, reducing the risk of a broken half-upgrade. After updating, check **Installed** for the new version and status. Complete any permission review and reopen the affected feature. Disabling or replacing a provider can stop active instances without removing the saved profiles.

An app upgrade or downgrade can make a previously working plugin incompatible. Its files, settings, and enable preference are retained while activation is blocked. Check **Details → Requires** and the row's diagnostic, then use a supported app version or install a compatible package. If an old OxideTerm build still reads the frozen v1 catalog, update OxideTerm to discover later marketplace releases. Offline, the app can use its last valid catalog.

> **SQLite Preview plugin (v2.7.0+):** Starting in OxideTerm v2.7.0, local, SFTP, and Remote IDE previews for `.sqlite`, `.sqlite3`, and header-verified `.db` / `.db3` files are handled natively by the built-in read-only SQLite workbench. The official `SQLite Preview` plugin is capped to `<2.7.0` and can be safely uninstalled.

Use the power button to stop using a plugin while keeping it installed. The trash button removes the package while retaining its preferences. If you also need to revoke a plugin's access to an external service, revoke the token with that service.

## Use a Connection or Discovery Provider

### Connect with a Protocol Plugin

1. Install and enable the matching provider on the machine running OxideTerm. RDP, VNC, and SPICE each have their own provider. Use [Mosh connections](connections-and-forwards.md#mosh-connections) for an SSH-bootstrapped terminal and [FIDO2 Security Keys](connections-and-forwards.md#fido2-security-keys) for hardware key authentication.
2. For a desktop protocol, open **New Connection**, choose RDP, VNC, or SPICE, and enter the endpoint and authentication details. Use **Save & Connect** to keep the profile, or **Connect** for a one-off. An existing saved profile with an unavailable provider offers **Manage plugin** in the connection form.
3. If a session opens but a feature such as file transfer or audio is unavailable, check both the plugin and server capabilities. See [Remote desktop](desktop.md#remote-desktop) for protocol-specific options and checks.

### Use a Dynamic Discovery Source

1. Install and enable the discovery provider. Open **Settings → Dynamic discovery → Add source**, select the provider, and name the source for the inventory it represents, such as `Production`.
2. Fill in the provider's service address, account, and credential fields where supplied. If the provider opens SSH sessions, set SSH authentication and, if needed, the **TOTP credential** for this source. Keep **Confirm connection form before connecting** on until you have verified the proposed account and target.
3. Save and enable the source, then click **Refresh list**. Check the target count, expand the source group under **Connection Manager**, and open a known target. Once a manual refresh succeeds, turn on **Scheduled refresh** and set the **Refresh interval (minutes)** if you need automatic updates.

If the provider is absent from **Add source**, check that its plugin is installed, enabled, and compatible in this profile. If refresh fails, check the source's endpoint and credential and retry; if the target changed, refresh before choosing it again. See [Dynamic discovery](connections-and-forwards.md#dynamic-discovery) for finding and reconnecting to discovered targets.

## Plugin Settings

Configure each plugin where you use it. For an ACP adapter, open **Installed → Details** to set its working directory, extra arguments, and environment where applicable. Install or sign in to the external program as the adapter requires; see [AI and MCP](ai-and-mcp.md). Configure discovery provider instances in **Settings → Dynamic discovery**.

To copy ordinary plugin preferences, select them when [exporting an encrypted portable bundle](portable-oxide.md#export) or use the CLI workflow below. Install the plugin on the destination and configure its credential separately. Use fields or actions specifically meant for credentials; ordinary preferences, labels, and arguments can be readable in exports or visible to a local process.

## Fix Installation and Load Errors

| What you see | Likely cause and what to do |
| --- | --- |
| Marketplace fails to load or a release is missing | Refresh the Marketplace; check network access, any application proxy, the current app version, and the platform filter outcome. If a newer release is marked incompatible, use a supported app version rather than forcing that package in by hand. |
| URL install fails | Open the asset URL and check that it downloads a ZIP, not a sign-in or repository page. Use the correct platform asset and its matching digest. The ZIP must have a `plugin.json` at its root or in a single package directory beneath it. |
| A local folder does not appear in **Installed** | Use **Open Directory** to verify the profile, put `plugin.json` at the top of the plugin's folder, and click **Refresh**. Read any diagnostic for an invalid manifest, missing runtime entry, or duplicate ID. |
| Installed but disabled, or a feature no longer appears after updating | Open **Details**. Review any new permission request, check **Requires**, and enable only after correcting the problem. Reopen the affected view or connection after enabling. |
| Enabled but the runtime reports an error | Read the plugin's row diagnostic. If the build reports that WASM support is unavailable, use a build that includes it. For a native provider, verify package platform and any required local program. After resolving the cause, use the row's **Reload** action when available, then reopen the feature. |

For manifest formats and supported capabilities, see [Native Plugin Development](plugin-development.md). For runtime and data flow, see [Plugin Architecture](architecture.md#plugin-architecture).

## Secrets

An installed profile uses the operating system's credential store for protected secrets: Keychain on macOS, Credential Manager on Windows, and Secret Service on Linux. A portable profile uses its encrypted `keystore.vault`. Connection records keep credential references. Managed private keys normally use the protected store; a managed key kept in an encrypted local file still depends on a protected configuration key.

Use the field that owns the credential. Enter a connection password or key passphrase in its connection form, an API key or custom HTTP header value in the AI provider's settings (only header names are saved in settings while header values stay encrypted in the credential store), and a plugin token through the plugin's credential flow if it offers one. Do not place credential values in ordinary preferences, prompt text, command arguments, or diagnostics.

- **Verified SSH credential persistence:** Saving a newly entered SSH password or passphrase is bound to the matching verified transport attempt so credentials are not persisted prematurely across unrelated or failed connections.
- **WindTerm profile imports:** When importing WindTerm profiles or `user.sessions` + `user.config` (`Settings → Connections → Import`), decrypted SSH usernames, passwords, and private-key passphrases are held in zeroized buffers and written directly to the active credential store rather than plaintext configuration (you can also skip unlocking for a host-only import).
- **Three-layer privacy & redaction:** OxideTerm protects sensitive data on screen and in output through three layers—OS-level screen-capture protection (macOS and Windows), hover-to-peek frosted privacy curtains (controllable from the titlebar privacy pill dropdown), and real-time terminal secret/token/IP redaction plus **Redacted Copy**. Privacy masking also extends across dynamic OSC titles, notifications, audit previews, Host Tools, Remote Desktop, Known Hosts, AI Runbooks/approval cards, SQLite views, and SFTP/Local File Manager paths, and log records are redacted before queueing.

| Task | Where to start |
| --- | --- |
| Save a sudo, su, or custom privilege password | Open **Settings → Credentials → Privilege Credentials** and choose **Local Shell**, **SSH common**, or the saved connection's scope. Prefer a connection-specific SSH credential when it has its own password. Use the terminal's inline action at a matching prompt. Enable **Fill automatically and press Enter** only when you want the helper to send the credential on a unique match without waiting for you. See [Privilege Credentials](connections-and-forwards.md#privilege-credentials) for host patterns and prompt matching. |
| Enter an SSH verification code automatically | Use **Settings → Credentials → TOTP credentials**, then bind it to the relevant SSH host or jump host. See [Automatic verification codes](connections-and-forwards.md#automatic-verification-codes-totp). |
| Move credentials to another device | Use [encrypted `.oxide` export and import](portable-oxide.md#export) with the needed credential options. For ongoing [Cloud Sync](cloud-sync-and-backups.md#configure-sync), explicitly select sensitive credential sync for supported records. Copying only the installed profile's data folder does not move its system credentials. |

## Import and Manage SSH Private Keys

Use a **Key file** when you want to keep managing the file at its current path. Use a **Managed key** when you want OxideTerm to keep a protected copy that saved profiles can share by reference.

1. Open **Settings → Connections → SSH Keys → Managed keys**. Choose **Import key file** for an existing private key or **Paste private key** for the complete OpenSSH private key text, including its header, footer, and line breaks. Choose the private key, not the `.pub` file. Import copies the key and leaves the source file in place.
2. Give the key a recognizable **Display name (optional)**. For encrypted keys, fill in **Passphrase (optional)** with that key's passphrase to validate the import. Click **Import**. If the app says the key already exists, select the existing entry instead of importing it again; duplicates are identified by fingerprint.
3. Create or edit the SSH connection. Choose **Key**, set **Key source** to **Managed key**, then select the desired **Managed SSH key**. Test and save the profile. Set authentication independently for a jump host that uses this key. If the connection asks for the passphrase again, enter it in the connection form; the import passphrase validates the key and does not save a connection passphrase.
4. In **Managed keys**, use **Rename** to change the display name without changing existing references. The row shows the origin, whether the key requires a passphrase, and how many saved entries use it.

To rotate a key, authorize the replacement public key on the server, import the replacement private key, switch the affected profiles and jump hosts, and verify a fresh connection before retiring the old public key. **Delete** blocks removal while a saved entry still references a key. Check jump hosts and standalone SFTP endpoints as well as the primary SSH profiles when the use count is not zero.

## Unlock and Recover Credentials

### System Credential Store

If a credential is unavailable or fails to save, first confirm the active OxideTerm profile and OS account:

1. In an installed profile, unlock the system credential store in the same desktop session. On macOS, respond to the OS Keychain prompt for the OxideTerm operation you started (OxideTerm bounds macOS Keychain waits so an unanswered or blocked prompt times out cleanly rather than freezing the app); on Windows, check that you are in the intended Windows account (multi-chunk Credential Manager writes roll back automatically if a write fails mid-way so partial records are not left behind); on Linux, make sure the desktop session has a running, unlocked Secret Service collection. Then retry the operation.
2. If only one connection, provider, or plugin is affected, reopen its own credential field. On a new device, restore the needed credential from an encrypted export or enter it again. If a managed-key reference exists but its private material is unavailable, restore the key from a backup. If you have the original private-key file and must reimport it, detach the stale entry from every profile and delete it first if its fingerprint blocks the import, then rebind the profiles.
3. If an SSH key import reports an invalid private key, check that you selected the private-key file or pasted the full multiline text. If it reports an invalid or required passphrase, use the key's passphrase, not the server password. If the import succeeds but the server rejects authentication, check the selected user and the public key authorized on that server.

### Portable Keystore

1. Start the intended portable copy. Enter the portable password at startup and choose **Unlock & continue**. In **Settings → Portable Runtime**, check the active data directory. The portable password unlocks this vault; a `.oxide` import asks for the bundle's own encryption password.
2. For regular use on this device, use **Remember Unlock on This Device** or **Enable Biometric Unlock** when offered. After moving the folder or switching devices, use the portable password, then set up device-specific unlock again if needed.
3. If the vault is missing after a move, check that the marker or `portable.json` still points to the copied data and that the original `keystore.vault` is present. Restore the complete [portable backup](portable-oxide.md#back-up-the-data-directory) if needed. When a vault cannot be decrypted, keep the original file and use the correct password or restore a known backup with its matching password. Resetting the vault deletes the stored secrets.

## CLI Companion

`plugins list`, `enable`, and `disable` manage headless plugin state. Use the desktop **Plugin Manager** for desktop packages and approvals. To move ordinary plugin preferences between profiles, export them and preview the import:

```sh
oxideterm plugins settings list --json
oxideterm plugins settings export > ./plugin-preferences.json
oxideterm --config-dir ./target-profile plugins settings import ./plugin-preferences.json --dry-run
```

Review the export and plan, then replace `--dry-run` with `--yes` to apply. Close the target desktop app before writing to its profile from the CLI.

Use `secrets status` to check flags or hints for the selected scope without printing secret values. `secrets set` and `secrets clear` write immediately; use the exact provider or plugin ID and key. In these examples the variables already contain the replacement values, and `demo.plugin` stands for the ID of a plugin that uses the key `token`.

```sh
oxideterm secrets status --scope ai --id builtin-openai --json
printf '%s' "$OPENAI_API_KEY" | oxideterm secrets set --scope ai --id builtin-openai --stdin
oxideterm secrets set --scope plugin --plugin-id demo.plugin --key token --env PLUGIN_TOKEN
```

For example, `oxideterm secrets clear --scope cloud-sync --key token` removes the stored Cloud Sync token for the selected profile. Use it when you intend to disconnect that credential and can sign in or supply a replacement.

To diagnose a portable profile, use `oxideterm portable status --json`. The `portable unlock` command unlocks only that CLI process; it does not unlock the running desktop app or a later CLI invocation. See [CLI Companion](cli.md) for profile selection and [portable CLI commands](portable-oxide.md#cli-companion) for keystore options.
