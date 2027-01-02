# 便携 `.oxide` 包

`.oxide` 是加密包，用于在设备或配置档之间迁移选定的 OxideTerm 设置、连接和凭据。在**设置 → 便携运行时 → 便携迁移**中，从原配置导出，再在目标配置导入。普通安装和便携安装都可以使用这种包。

## 导入前预览

1. 点击**导入便携包**，选择 `.oxide` 文件，输入导出时设置的加密密码，选择冲突处理策略，再点击**预览**。
2. 勾选要导入的连接、转发规则、设置分组、快捷命令和插件偏好。包内含远程桌面配置时，至少勾选一项其他内容（如一个设置分组）才能确认导入；远程桌面配置会随所选内容一并导入。对应的协议插件需要在目标设备单独安装。
3. 需要一并迁移已保存的凭据时，在预览里使用**恢复已保存的凭据**及托管密钥选项，再点击**确认导入**。

## 导入策略

| 策略 | 发生冲突时 |
|---|---|
| **跳过冲突项**（`skip`） | 保留本地记录。 |
| **冲突时重命名**（`rename`） | 两条记录都保留，导入项使用新名称。 |
| **替换现有项**（`replace`） | 用导入项替换本地记录。 |
| **合并到现有项**（`merge`） | 合并兼容的记录。 |

## 导出

1. 点击**导出便携包**，选择要带走的 SSH 和插件连接以及相关转发规则。按需勾选应用设置、快捷命令、插件偏好或**包含远程桌面连接**。迁移远程桌面配置时，一并导出一个设置分组，以便在导入预览中勾选。需要将本机环境变量带到目标设备时，勾选**包含本地终端环境变量**。
2. 选择需要迁移的凭据：

   - **包含已保存的服务器密码**默认关闭。需要迁移已保存的登录密码时，开启它。
   - **嵌入私钥**复制外部 SSH 私钥文件；**包含外部密钥口令**用于迁移这些密钥或证书已保存的口令。
   - **包含托管密钥**迁移 OxideTerm 管理的密钥；**包含托管密钥口令**迁移这些密钥已保存的口令。
   - **包含便携秘密项**迁移 AI 提供商密钥等凭据。从便携迁移入口导出时，默认勾选此项、嵌入私钥和托管密钥口令。

3. 输入并确认加密密码，可按需填写描述，再点击**导出**并选择保存位置。

导出 SSH、Mosh 或独立 SFTP 配置时，连接包会包含端点和跳板引用的共享 SSH 登录凭据。多个配置共用的凭据只保存一份。密码和密钥材料由上述导出选项控制。导入时，即使本机已有相同 ID 的凭据，也会单独保存导入项，以免改动其他连接使用的凭据。动态发现来源、其凭据选择以及 SSH **登录动作 (Expect / Send)** 保留在源设备，不包含在 `.oxide` 导出包中。

导入第三方 **WindTerm** 配置（在**设置 → 连接 → 导入**中选择配置目录或 `user.sessions` + `user.config`）时，解密后的 SSH 用户名、密码和私钥口令会保存在清零缓冲区中，并直接写入当前系统凭据存储或便携 `keystore.vault`（也可跳过解锁，仅导入主机列表）。这些凭据只有在之后导出 `.oxide` 时手动勾选对应的凭据导出选项，才会进入便携包。

## 托管 SSH 密钥

托管密钥是 OxideTerm 自己管理的凭据。连接配置只保存托管密钥引用，私钥材料保存在本地钥匙串或便携密钥库中。

导入含托管密钥的包时，保留托管密钥恢复选项即可继续使用原来的连接。关闭此选项后，如果包内有可用的内嵌密钥文件，应用可改用这些文件；否则请编辑导入的连接并选择密钥。

重复托管密钥按指纹匹配；证书密钥还必须具有相同证书才能复用。完整的内嵌证书与私钥对通过托管认证恢复，并保留私钥口令；缺少其中一项时，在应用前拒绝导入。

## 便携包与云同步

云同步按所选范围上传加密快照。密码、托管私钥、AI 密钥等受支持的凭据需要单独开启敏感凭据同步。一次性迁移凭据时可以手动导出 `.oxide` 文件，并检查各项包含选项。参阅[云同步配置](cloud-sync-and-backups.md#配置同步)。

## 设置便携安装

1. 将应用放在可写的文件夹中。macOS 使用 `OxideTerm.app` 所在文件夹，AppImage 使用文件本身所在文件夹，解压运行的程序使用可执行文件所在文件夹。
2. 关闭 OxideTerm，在该文件夹中新建名为 `portable` 的空文件。下次启动时，数据将使用其中的 `data` 子目录。
3. 也可以在该文件夹创建 `portable.json`，指定相对数据目录：

   ```json
   { "enabled": true, "dataDir": "data" }
   ```

   `dataDir` 必须位于便携文件夹内，不能使用绝对路径或包含 `.`、`..` 的路径。`portable.json` 的优先级高于空标记文件。
4. 启动 OxideTerm，按提示设置便携密码或解锁（解锁页会自动换行显示较长的便携数据目录路径，现代界面风格下采用单行解锁与生物识别布局）。打开**设置 → 便携运行时**，查看当前数据目录和密钥库状态；用这里的**导入便携包**迁移已有连接和设置。
5. 解锁后，可用**更改便携模式密码**修改密钥库密码，开启**在此设备上记住解锁状态**实现自动解锁，或在设备支持时**启用生物识别解锁**。

对便携密钥库 `keystore.vault` 的修改会以原子方式发布，并与应用的优雅退出及锁定启动生命周期协同处理，避免中断操作留下写到一半的密钥库文件。要移动整套便携安装，先退出 OxideTerm，再一起复制应用、标记或配置文件，以及含 `keystore.vault` 的完整数据目录。保留便携密码，以便在新设备上解锁。便携模式的 SSH 设置见 [OpenSSH 配置](connections-and-forwards.md#openssh-配置)。

## 数据目录备份

在“设置 → 常规 → 数据目录”查看实际位置，或运行 `oxideterm paths --json`。普通安装可能使用自定义目录，便携模式使用上述选定目录。

完整复制目录前，退出 OxideTerm 并停止命令行操作，以便一起保存本地数据库、历史和录制文件。普通安装中的受保护密钥还依赖原系统的凭据存储，单独复制数据目录不足以完成凭据迁移。换设备时，应通过加密 `.oxide` 导出所需凭据；便携配置则需要完整的密钥库和便携密码。

更改数据目录需要重启，不会自动搬移已有文件。先记下原位置，在应用关闭时复制需要的数据，重启后核对所选目录和恢复结果。在确认恢复成功前保留原副本。

## CLI 伴侣工具

自动化、CI 校验或脚本化迁移使用 CLI 伴侣工具：

```sh
oxideterm oxide validate ./profile.oxide
oxideterm oxide export ./profile.oxide --connection prod --password-env OXIDE_PASSWORD
oxideterm oxide preview-import ./profile.oxide --strategy rename --password-env OXIDE_PASSWORD
oxideterm oxide import ./profile.oxide --strategy rename --password-env OXIDE_PASSWORD --dry-run
```

`validate` 校验文件，不会解密。`preview-import` 或 `diff` 可以查看包的内容和冲突。核对导入计划后，将 `--dry-run` 换成 `--yes` 应用。需要迁移便携凭据时，导出加 `--include-portable-secrets`，导入加 `--import-portable-secrets`。用 `--password-env` 或 `--password-stdin` 提供包密码。

`oxideterm portable status --json` 显示便携数据目录和密钥库状态。`portable` 操作的是密钥库，不是 `.oxide` 文件：`setup` 创建密钥库，`change-password` 更改密码，`unlock` 只为当前 CLI 进程解锁。用 `portable <子命令> --help` 查看密码输入选项。

## `.oxide` 格式规范与自主解包

出于安全原则，OxideTerm 界面不提供一键明文批量导出密码和私钥的功能；但 `.oxide` 并非私有黑盒——文件结构、加密参数和字段定义全部开源公开（源码位于 `crates/connection/oxideterm-connections/src/oxide_file/`）。使用你自己在导出时设置的密码即可随时离线解包，并将连接、密码、内嵌/托管私钥转换为其他工具所需的任意格式。

### 二进制结构

当前版本为 **Container v2**（旧版导出为 **v1**），所有整数字段均采用小端序（little-endian）：

| 偏移 | 长度 | 字段 | 说明 |
|---|---|---|---|
| `0` | `5` | `magic` | 固定 ASCII 字节 `OXIDE`（`4F 58 49 44 45`） |
| `5` | `4` | `version` | `u32`：当前版本为 `2`，旧版为 `1` |
| `9` | `4` | `flags` | `u32`：低 8 位（`flags & 0xFF`）表示 KDF 版本；第 8 位（`1 << 8`）仅用于本地密钥库文件，归档包为 `0` |
| `13` | `4` | `metadata_length` | `u32`：v2 固定为 `0`（元数据一并加密）；v1 为明文 JSON 元数据长度 |
| `17` | `4` | `encrypted_data_length` | `u32`：v2 为明文长度（含 1 字节用途标记）；v1 为密文长度（不含 16 字节认证标签） |
| `21` | `32` | `salt` | Argon2id 随机盐值 |
| `53` | `12` | `nonce` | ChaCha20-Poly1305 随机 Nonce |

### 密钥派生与加密参数

- **KDF**：`Argon2id`（`Version 0x13`，输出 32 字节密钥）：
  - `KDF_V1`（`kdf_version = 0` 或 `1`，当前默认）：`memory_cost = 262144` KiB（256 MiB），`iterations = 4`，`parallelism = 4`
  - `KDF_V2`（`kdf_version = 2`）：`memory_cost = 524288` KiB（512 MiB），`iterations = 6`，`parallelism = 4`
- **AEAD**：`ChaCha20-Poly1305`（16 字节认证标签附在密文末尾）：
  - **v2**：`AAD` 为文件前 65 字节（`header + salt + nonce`），密文为 `bytes[65..]`。解密后第 1 字节为文档用途标记（归档包为 `1`），其余字节为 MessagePack（named map）编码的二元数组 `[metadata, payload]`。
  - **v1**：`bytes[65 .. 65 + metadata_length]` 为 UTF-8 JSON 元数据，`AAD` 为空，后续 `encrypted_data_length + 16` 字节解密后直接是 MessagePack 编码的 `payload`。

### 载荷核心字段

解密出的 `payload` 包含导出的全量结构化数据：

- `connections`：SSH 连接列表（`name`、`group`、`host`、`port`、`username`、`auth`、`proxy_chain`、`forwards`、`notes`、`tags`、`options` 等）。
- `ssh_login_credentials`：共享 SSH 登录凭据列表（当 `auth.type == "shared"` 时，按 `credential_id` 在此表中查找）。
- `auth`（按 `type` 区分）：
  - `"password"`：`password`（密码）、`empty_password`
  - `"key"`：`key_path`、`passphrase`（口令）、`embedded_key`（Base64 编码的私钥 PEM 原文，含外部嵌入私钥和托管私钥）、`managed_key`（托管密钥元数据）
  - `"certificate"`：在 `"key"` 基础上附加 `cert_path` 与 `embedded_cert`（Base64 编码证书）
  - `"shared"` / `"agent"` / `"keyboard_interactive"` / `"kerberos_preferred"`
- 其余按导出勾选包含：`portable_secrets`、`app_settings_json`、`quick_commands_json`、`serial_profiles_json`、`container_profiles_json`、`telnet_profiles_json`、`mosh_profiles_json`、`et_profiles`、`standalone_sftp_profiles_json`、`remote_desktop_profiles_json`、`ble_profiles_json`、`plugin_settings`。

### Python 离线解包示例

> 提示：解包后的输出包含明文密码与私钥，请仅在可信本机操作，使用完毕后及时清理临时文件，切勿上传或同步到网盘。

安装依赖：

```sh
pip install argon2-cffi cryptography msgpack
```

参考脚本（支持 v2 与 v1 `.oxide` 归档，将结构化 JSON 输出到标准输出）：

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
