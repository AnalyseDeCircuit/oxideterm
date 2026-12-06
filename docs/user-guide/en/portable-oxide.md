# Portable `.oxide` Bundles

Encrypted `.oxide` bundles move selected OxideTerm settings, connections, and credentials between machines or profiles. Use **Settings → Portable Runtime → Portable Migration** to export from the source and import on the destination. You can use bundles in both installed and portable copies of OxideTerm.

## Preview Before Import

1. Click **Import Portable Bundle**, select the `.oxide` file, enter its encryption password, and choose a conflict strategy. Click **Preview** (`预览`).
2. Choose which connections, forwarding rules, settings groups, Quick Commands, and plugin preferences to import. To transfer included remote desktop profiles, select at least one other item such as a settings group to enable confirmation; the profiles are imported along with that selection. Install the matching protocol providers on the destination separately.
3. To bring over stored credentials, use **Restore saved credentials** and the managed-key options in the preview. Click the confirmation button (`确认导入`) to apply your selection.

## Import Strategies

| Strategy | Result on a conflict |
|---|---|
| Skip conflicts (`skip`, `跳过冲突项`) | Keep the local record. |
| Rename on conflict (`rename`, `冲突时重命名`) | Keep both, importing the incoming record under a new name. |
| Replace existing (`replace`, `替换现有项`) | Use the incoming record in place of the local one. |
| Merge existing (`merge`, `合并到现有项`) | Combine compatible records. |

## Export

1. Click **Export Portable Bundle**. Select the SSH and plugin connection profiles to include and choose their forwarding rules. Choose additional sections such as application settings, Quick Commands, plugin preferences, or **Include Remote Desktop Connections**. For a remote desktop transfer, include a settings group too so there is a selectable item in the import preview. Select **Include local terminal environment variables** only if you want those values on the destination.
2. Pick the credential options for your move:

   - **Include saved server passwords** is off by default. Turn it on to transfer saved login passwords.
   - **Embed Private Keys** copies external SSH private key files; **Include external key passphrases** controls saved passphrases for those keys or certificates.
   - **Include managed keys** transfers keys managed by OxideTerm; **Include managed-key passphrases** transfers their saved passphrases.
   - **Include Portable Secrets** adds items such as AI provider keys. The portable migration entry preselects this option, embedded keys, and managed-key passphrases.

3. Enter and confirm an encryption password, optionally add a description, then click **Export** and choose where to save the file.

An exported SSH, Mosh, or standalone SFTP profile includes the shared SSH login credentials used by its endpoints and jump hosts. A credential used by multiple profiles appears once. The password and key options above control its secret material. On import, a matching local credential ID is kept separate so the import cannot change other profiles that use it. Dynamic discovery sources and their credential selections stay on the source device.

## Managed SSH Keys

Managed keys are OxideTerm-owned credentials. A connection stores only a managed key reference, while the private key material stays in the local keychain or portable keystore.

When importing a bundle with managed keys, leave managed-key restoration enabled to keep using those connections as before. If you turn it off, the app can use embedded key files if the bundle contains them; otherwise, edit the imported connections to select a key.

Duplicate managed keys are matched by fingerprint; certificate-backed keys also require the same certificate before reuse. A complete embedded certificate/private-key pair restores through managed authentication and retains its passphrase. An incomplete pair is rejected before application.

## Bundles and Cloud Sync

Cloud Sync uploads encrypted snapshots according to its selected scope. Passwords, managed private keys, AI keys, and other supported credentials require the separate sensitive-sync opt-in. Use a manual `.oxide` export for a one-time credential transfer, and check its individual inclusion options. See [cloud sync setup](cloud-sync-and-backups.md#configure-sync).

## Set up a portable installation

1. Put the application in a writable folder. On macOS, use the folder containing `OxideTerm.app`; for an AppImage, use the folder containing the AppImage; for an unpacked executable, use its folder.
2. With OxideTerm closed, create an empty file named `portable` in that folder. On the next launch, data will use its `data` subfolder.
3. Alternatively, create `portable.json` there to choose a relative data directory:

   ```json
   { "enabled": true, "dataDir": "data" }
   ```

   `dataDir` must stay inside the portable folder: absolute paths and `.` or `..` path components are rejected. `portable.json` takes precedence over the empty marker.
4. Launch OxideTerm and follow the password setup or unlock prompt. Open **Settings → Portable Runtime** to check the active data directory and keystore status. Use **Import Portable Bundle** there to bring in existing profiles and settings.
5. After unlocking, use **Change Portable Password** to change the keystore password, **Remember Unlock on This Device** for automatic unlock, or **Enable Biometric Unlock** if supported by your device.

To move the whole portable installation, quit OxideTerm, then copy the app, marker or configuration file, and complete data directory, including `keystore.vault`. Keep the portable password for the new device. See [OpenSSH configuration](connections-and-forwards.md#openssh-configuration) for SSH settings in portable mode.

## Back up the data directory

Find the active location under **Settings → General → Data Directory** or run `oxideterm paths --json`. A normal installation may use a custom directory; portable mode uses the directory selected above.

Quit OxideTerm and stop CLI operations before copying the entire directory. This preserves local databases, history, and recordings together with their files. In an installed profile, protected keys also depend on the original operating system's credential store; a directory copy alone is not a complete credential migration. Use an encrypted `.oxide` export with the needed credential options when moving to another device. Portable profiles instead need their complete keystore and password.

Changing Data Directory requires a restart and does not automatically move existing files. Record the old location, copy the needed data while the app is closed, then check the selected location and data after restarting. Keep the original copy until the restored configuration has been verified.

## CLI Companion

Use the CLI companion for automation, CI validation, or scripted migration:

```sh
oxideterm oxide validate ./profile.oxide
oxideterm oxide export ./profile.oxide --connection prod --password-env OXIDE_PASSWORD
oxideterm oxide preview-import ./profile.oxide --strategy rename --password-env OXIDE_PASSWORD
oxideterm oxide import ./profile.oxide --strategy rename --password-env OXIDE_PASSWORD --dry-run
```

`validate` checks the file without decrypting it. Use `preview-import` (or `diff`) for its contents and conflicts. To apply a reviewed import, replace `--dry-run` with `--yes`. To include or restore portable secrets, pass `--include-portable-secrets` on export or `--import-portable-secrets` on import. Use `--password-env` or `--password-stdin` for the bundle password.

`oxideterm portable status --json` shows the portable data directory and keystore status. The `portable` subcommands act on the keystore, not on `.oxide` files: `setup` creates the keystore, `change-password` changes its password, and `unlock` unlocks it only for the CLI process. Use `portable <subcommand> --help` for password input options.
