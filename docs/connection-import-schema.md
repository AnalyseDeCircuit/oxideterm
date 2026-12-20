# OxideTerm Connection Import JSON Schema (v1)

This document defines the canonical JSON format accepted by OxideTerm's **External AI** and **Local Conversion Script** connection importer (clipboard paste or JSON file import).

External AI assistants and local conversion scripts should follow this schema so exported connections import cleanly in one pass.

- **Authoritative parser implementation**: [`crates/connection/oxideterm-connections/src/connection_import/ai_import/clipboard.rs`](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/crates/connection/oxideterm-connections/src/connection_import/ai_import/clipboard.rs) — web-capable agents may read this file directly to verify exact validation rules, aliases, and edge cases.
- **Unfamiliar source formats**: When converting from or writing a script for another client whose export format is unfamiliar, web-capable agents should inspect the source client's public repository source code or official public documentation first rather than guessing field names or crypto parameters from memory. Never include user connection data, hostnames, usernames, or secrets in web searches or requests.

---

## 1. Root Envelope

```json
{
  "schema": "oxideterm-connections",
  "version": 1,
  "connections": [ ... ]
}
```

- `connections` (**required**): Non-empty JSON array of connection objects.
- `schema`, `format`, `version` (optional): Root metadata. Plain `{"connections": [...]}` and bare `[...]` arrays are also accepted.
- Do not include other unexpected top-level keys.
- Maximum payload size: **32 MiB** (UTF-8).

---

## 2. Supported Protocols

| `protocol` value | Default port | Accepted aliases (case-insensitive) | Protocol-specific fields |
| --- | ---: | --- | --- |
| `ssh` *(default if omitted)* | `22` | `ssh2`, `openssh` | `auth_type`, `key_path`, `cert_path`, `proxy_chain`, `password` |
| `sftp` | `22` | — | `initial_remote_path`, `auth_type`, `key_path`, `cert_path`, `password` |
| `ftp` | `21` | — | `initial_remote_path`, `password` |
| `ftps` | `21` | `ftp-tls`, `ftpes`, `ftp_tls` | `initial_remote_path`, `password` |
| `rdp` | `3389` | `mstsc` | `domain`, `password` |
| `vnc` | `5900` | `rfb` | `password` |

> **Unsupported protocols** (such as `telnet`, `serial`, `mosh`, `et`, `local`, `http`/`https`): Do **not** silently convert them to `ssh`. Skip them (or report a skipped count in a conversion script).

---

## 3. Connection Entry Fields

Omit optional fields when unknown. Do not emit unknown keys (unrecognized keys cause that entry to be rejected so malformed conversions are caught instead of silently dropping data).

| Field | Type | Required | Accepted aliases | Notes |
| --- | --- | --- | --- | --- |
| `host` | `string` | **Yes** | `hostname`, `address`, `ip` | Hostname, IPv4, or IPv6 only. Must **not** contain `scheme://`, `user@`, or `:port`. |
| `name` | `string` | No | `label`, `title` | Display name in OxideTerm. |
| `protocol` | `string` | No | — | Lowercase protocol from the table above (defaults to `"ssh"`). |
| `port` | `integer` | No | — | Integer `1`–`65535` (numeric strings like `"2222"` are also tolerated). Omit if default/unknown. |
| `username` | `string` | No | `user`, `login` | Login username. |
| `password` | `string` | No | `passwd`, `pass`, `pwd` | Optional login password. Imported into OxideTerm's secure credential storage only when the user enables **Include passwords**. See Section 6. |
| `group` | `string` | No | `folder`, `category` | Group path; join nested folders with `/` (e.g. `"Production/Web"`). |
| `domain` | `string` | No | — | Windows/AD domain (mainly for `rdp`). |
| `initial_remote_path` | `string` | No | `remote_path`, `remote_dir` | Starting remote directory (for `sftp`, `ftp`, `ftps`). |
| `auth_type` | `string` | No | `auth` | One of `"password"`, `"key"`, `"certificate"`, `"agent"` (aliases: `private_key`, `publickey`, `cert`, `ssh_agent`). |
| `key_path` | `string` | No | `identity_file`, `private_key_path` | Local private key **file path** (e.g. `"~/.ssh/id_ed25519"`). Never put PEM/OpenSSH key contents here. |
| `cert_path` | `string` | No | `certificate_path` | Local SSH certificate **file path**. |
| `proxy_chain` | `array<object>` | No | `jump_hosts` | Ordered SSH jump hosts (`ssh` protocol only). See Section 4. |
| `tags` | `array<string>` | No | — | List of tag strings (e.g. `["web", "prod"]`). |
| `note` | `string` | No | `notes`, `description`, `comment` | Free-text notes (must not contain secrets). |

> Do not specify both a canonical field and one of its aliases on the same entry.

---

## 4. SSH Jump Hosts (`proxy_chain`)

For `ssh` entries routed through one or more bastion/jump hosts, supply `proxy_chain` in connection order (first hop → last hop → target `host`):

| Hop field | Type | Required | Accepted aliases | Notes |
| --- | --- | --- | --- | --- |
| `host` | `string` | **Yes** | `hostname`, `address`, `ip` | Bastion hostname or IP only. |
| `port` | `integer` | No | — | Integer `1`–`65535` (defaults to `22`). |
| `username` | `string` | No | `user`, `login` | Bastion login username. |
| `auth_type` | `string` | No | `auth` | `"password"`, `"key"`, `"certificate"`, or `"agent"`. |
| `key_path` | `string` | No | `identity_file`, `private_key_path` | Local key path for this hop (never key contents). |
| `cert_path` | `string` | No | `certificate_path` | Local certificate path for this hop. |
| `agent_forwarding` | `boolean` | No | — | Defaults to `false`. |

---

## 5. Multi-Protocol Complete Example

All hosts below use RFC 2606 `.invalid` domains and placeholder credentials for format illustration only.

```json
{
  "schema": "oxideterm-connections",
  "version": 1,
  "connections": [
    {
      "name": "Prod Web 01",
      "protocol": "ssh",
      "host": "web01.example.invalid",
      "port": 22,
      "username": "deploy",
      "auth_type": "key",
      "key_path": "~/.ssh/id_ed25519",
      "group": "Production/Web",
      "tags": ["web", "production"],
      "note": "Primary Nginx node"
    },
    {
      "name": "Internal DB via Bastion",
      "protocol": "ssh",
      "host": "10.0.4.25",
      "port": 2222,
      "username": "ops",
      "password": "replace-with-local-password",
      "group": "Production/Database",
      "proxy_chain": [
        {
          "host": "bastion.example.invalid",
          "port": 22,
          "username": "jump",
          "auth_type": "agent",
          "agent_forwarding": false
        }
      ],
      "tags": ["db", "internal"]
    },
    {
      "name": "Release Artifacts SFTP",
      "protocol": "sftp",
      "host": "files.example.invalid",
      "port": 22,
      "username": "release",
      "key_path": "~/.ssh/release_ed25519",
      "initial_remote_path": "/srv/releases",
      "group": "Storage/SFTP"
    },
    {
      "name": "Legacy Partner FTPS",
      "protocol": "ftps",
      "host": "ftp.partner.invalid",
      "port": 21,
      "username": "partner-upload",
      "password": "replace-with-local-password",
      "initial_remote_path": "/incoming",
      "group": "Storage/FTP"
    },
    {
      "name": "Windows Jump Box",
      "protocol": "rdp",
      "host": "win-ops.example.invalid",
      "port": 3389,
      "username": "administrator",
      "domain": "CORP",
      "password": "replace-with-local-password",
      "group": "Windows/Ops",
      "tags": ["windows"]
    },
    {
      "name": "Lab Console VNC",
      "protocol": "vnc",
      "host": "192.0.2.50",
      "port": 5901,
      "password": "replace-with-local-password",
      "group": "Lab/Console"
    }
  ]
}
```

---

## 6. Password & Privacy Rules

- **Allowed field**: `"password"` (optional UTF-8 string) is supported across all 6 protocols (`ssh`, `sftp`, `ftp`, `ftps`, `rdp`, `vnc`).
- **Local / offline conversion & local scripts**: Including `"password"` directly in the output JSON is fully supported. OxideTerm only stages and saves passwords when the user enables **Include passwords** during import.
- **Cloud AI chat**: Never ask the user to paste real passwords, passphrases, or private keys into cloud chat. Either omit `"password"`, preserve user-supplied placeholders for local replacement, or generate a local conversion script (Section 7) so credentials stay on the user's machine.
- **Never** place private key bodies (`-----BEGIN ... PRIVATE KEY-----`) or secrets inside `key_path`, `note`, `group`, or `tags`—OxideTerm rejects entries whose metadata contains key material or token patterns.

---

## 7. Local Conversion Script Contract

When generating a local script for large, sensitive, or encrypted client exports:

- Prefer a single-file **Python 3 standard library** script (`python3 convert.py <input_path> <output.json>`).
- Make **no network requests** and **never modify** the input file.
- If the source format uses documented encryption, prompt for the passphrase locally via `getpass` (never hardcode secrets). If encryption is undocumented, instruct the user to export/decrypt from the source client first.
- Write UTF-8 JSON matching this schema to `<output.json>`.
- Print only summary counts (`converted`, `skipped`) to stdout—never print passwords, private keys, hostnames, or credentials.
