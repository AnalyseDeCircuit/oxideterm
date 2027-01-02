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

An exported SSH, Mosh, or standalone SFTP profile includes the shared SSH login credentials used by its endpoints and jump hosts. A credential used by multiple profiles appears once. The password and key options above control its secret material. On import, a matching local credential ID is kept separate so the import cannot change other profiles that use it. Dynamic discovery sources, their credential selections, and SSH **Login actions (Expect / Send)** stay on the source device and are not included in `.oxide` exports.

When importing third-party **WindTerm** profiles (`Settings → Connections → Import` with a profile folder or `user.sessions` + `user.config`), decrypted SSH usernames, passwords, and private-key passphrases are held in zeroized buffers and written directly to the active system credential store or portable `keystore.vault` (or skipped for a host-only import). Those credentials only enter a `.oxide` bundle if you later opt into the corresponding credential export options above.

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
4. Launch OxideTerm and follow the password setup or unlock prompt (long portable data-directory paths wrap cleanly on the unlock screen, with single-row unlock and biometrics in Modern UI). Open **Settings → Portable Runtime** to check the active data directory and keystore status. Use **Import Portable Bundle** there to bring in existing profiles and settings.
5. After unlocking, use **Change Portable Password** to change the keystore password, **Remember Unlock on This Device** for automatic unlock, or **Enable Biometric Unlock** if supported by your device.

Portable vault mutations to `keystore.vault` are published atomically and coordinated with graceful app exit and locked-startup lifecycles so interrupted operations do not leave a partially written vault. To move the whole portable installation, quit OxideTerm, then copy the app, marker or configuration file, and complete data directory, including `keystore.vault`. Keep the portable password for the new device. See [OpenSSH configuration](connections-and-forwards.md#openssh-configuration) for SSH settings in portable mode.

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

## `.oxide` Format Specification and Offline Unpacking

For security reasons, OxideTerm does not provide a one-click plaintext dump of saved server passwords and private keys in the UI. However, `.oxide` is not a proprietary black box: its binary layout, cryptography, and schema are fully open source (see `crates/connection/oxideterm-connections/src/oxide_file/`). With the encryption password you chose at export time, you can decrypt an archive offline at any time and convert connections, passwords, and embedded or managed private keys into any format you need.

### Binary Layout

Current archives use **Container v2** (legacy archives use **v1**). All integer fields are little-endian:

| Offset | Size | Field | Description |
|---|---|---|---|
| `0` | `5` | `magic` | Literal ASCII bytes `OXIDE` (`4F 58 49 44 45`) |
| `5` | `4` | `version` | `u32`: `2` for current archives, `1` for legacy |
| `9` | `4` | `flags` | `u32`: low byte (`flags & 0xFF`) is the KDF version; bit 8 (`1 << 8`) is reserved for local-only files (`0` in archives) |
| `13` | `4` | `metadata_length` | `u32`: `0` in v2 (metadata is encrypted with the payload); JSON metadata byte length in v1 |
| `17` | `4` | `encrypted_data_length` | `u32`: plaintext length including the 1-byte purpose tag in v2; ciphertext length excluding the 16-byte tag in v1 |
| `21` | `32` | `salt` | Random Argon2id salt |
| `53` | `12` | `nonce` | Random ChaCha20-Poly1305 nonce |

### Key Derivation and Encryption

- **KDF**: `Argon2id` (`Version 0x13`, 32-byte key):
  - `KDF_V1` (`kdf_version = 0` or `1`, current default): `memory_cost = 262144` KiB (256 MiB), `iterations = 4`, `parallelism = 4`
  - `KDF_V2` (`kdf_version = 2`): `memory_cost = 524288` KiB (512 MiB), `iterations = 6`, `parallelism = 4`
- **AEAD**: `ChaCha20-Poly1305` (16-byte authentication tag appended to the ciphertext):
  - **v2**: `AAD` is the first 65 bytes (`header + salt + nonce`), and ciphertext+tag is `bytes[65..]`. Byte `0` of the decrypted plaintext is the document kind (`1` = Archive); the remaining bytes are a MessagePack (named maps) 2-element array `[metadata, payload]`.
  - **v1**: `bytes[65 .. 65 + metadata_length]` is UTF-8 JSON metadata, `AAD` is empty, and the next `encrypted_data_length + 16` bytes decrypt directly to the MessagePack `payload`.

### Key Payload Fields

The decrypted `payload` holds all exported structured data:

- `connections`: SSH connection profiles (`name`, `group`, `host`, `port`, `username`, `auth`, `proxy_chain`, `forwards`, `notes`, `tags`, `options`, etc.).
- `ssh_login_credentials`: shared SSH login credentials referenced by `credential_id` when `auth.type == "shared"`.
- `auth` (tagged by `type`):
  - `"password"`: `password`, `empty_password`
  - `"key"`: `key_path`, `passphrase`, `embedded_key` (Base64-encoded private key PEM for both embedded external keys and managed keys), `managed_key` (managed key metadata)
  - `"certificate"`: same as `"key"`, plus `cert_path` and `embedded_cert` (Base64-encoded certificate)
  - `"shared"` / `"agent"` / `"keyboard_interactive"` / `"kerberos_preferred"`
- Optional sections according to export selections: `portable_secrets`, `app_settings_json`, `quick_commands_json`, `serial_profiles_json`, `container_profiles_json`, `telnet_profiles_json`, `mosh_profiles_json`, `et_profiles`, `standalone_sftp_profiles_json`, `remote_desktop_profiles_json`, `ble_profiles_json`, `plugin_settings`.

### Reference Python Unpack Script

> Warning: Decrypted output may contain plaintext passwords and private keys. Run this only on a trusted local machine, remove temporary plaintext files when done, and never sync them to cloud storage.

Install dependencies:

```sh
pip install argon2-cffi cryptography msgpack
```

Reference script (supports both v2 and v1 `.oxide` archives and writes JSON to stdout):

```python
#!/usr/bin/env python3
"""Decrypt an OxideTerm .oxide archive and print [metadata, payload] as JSON."""

import base64
import getpass
import json
import struct
import sys
from pathlib import Path

from argon2.low_level import Type, hash_secret_raw
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
import msgpack

MAGIC = b"OXIDE"
HEADER_LEN = 21
SALT_LEN = 32
NONCE_LEN = 12
TAG_LEN = 16
PREFIX_LEN = HEADER_LEN + SALT_LEN + NONCE_LEN

KDF_PARAMS = {
    0: (262_144, 4, 4),
    1: (262_144, 4, 4),
    2: (524_288, 6, 4),
}


def decrypt_oxide(path: Path, password: str) -> tuple[dict, dict]:
    data = path.read_bytes()
    if len(data) < PREFIX_LEN + TAG_LEN or data[:5] != MAGIC:
        raise ValueError("Not a valid .oxide file")

    version, flags, meta_len, enc_len = struct.unpack("<IIII", data[5:HEADER_LEN])
    kdf_ver = flags & 0xFF
    if kdf_ver not in KDF_PARAMS:
        raise ValueError(f"Unsupported KDF version: {kdf_ver}")

    salt = data[HEADER_LEN : HEADER_LEN + SALT_LEN]
    nonce = data[HEADER_LEN + SALT_LEN : PREFIX_LEN]
    mem_cost, time_cost, parallelism = KDF_PARAMS[kdf_ver]
    key = hash_secret_raw(
        secret=password.encode("utf-8"),
        salt=salt,
        time_cost=time_cost,
        memory_cost=mem_cost,
        parallelism=parallelism,
        hash_len=32,
        type=Type.ID,
    )
    aead = ChaCha20Poly1305(key)

    if version == 2:
        if flags & ~0xFF:
            raise ValueError("Expected a password-encrypted .oxide archive")
        plaintext = aead.decrypt(nonce, data[PREFIX_LEN:], data[:PREFIX_LEN])
        if not plaintext or plaintext[0] != 1:
            raise ValueError("Unexpected .oxide document kind")
        metadata, payload = msgpack.unpackb(plaintext[1:], raw=False)
        return metadata, payload

    if version == 1:
        meta_end = PREFIX_LEN + meta_len
        metadata = json.loads(data[PREFIX_LEN:meta_end].decode("utf-8"))
        ct = data[meta_end : meta_end + enc_len + TAG_LEN]
        plaintext = aead.decrypt(nonce, ct, None)
        payload = msgpack.unpackb(plaintext, raw=False)
        return metadata, payload

    raise ValueError(f"Unsupported .oxide version: {version}")


def main() -> None:
    if len(sys.argv) != 2:
        print(f"Usage: {sys.argv[0]} <file.oxide>", file=sys.stderr)
        sys.exit(2)
    password = getpass.getpass("Archive password: ")
    metadata, payload = decrypt_oxide(Path(sys.argv[1]), password)

    # Example: embedded/managed SSH private keys in `auth["embedded_key"]` are Base64-encoded:
    # pem_bytes = base64.b64decode(conn["auth"]["embedded_key"])
    _ = base64
    json.dump({"metadata": metadata, "payload": payload}, sys.stdout, ensure_ascii=False, indent=2)
    print()


if __name__ == "__main__":
    main()
```
