# CLI 伴侣工具

使用 `oxideterm` 查看设置、自动迁移数据，或在桌面应用中打开终端与连接。

## 安装命令行工具

打开**设置 → 常规 → CLI 伴侣工具**，点击**安装**。应用更新后若出现**需要重新安装**，点击**重新安装**，使用当前版本随附的工具。如果终端找不到命令，将此处显示的安装目录加入 `PATH`，再运行 `oxideterm --help`。当前命令名为 `oxideterm`；仍使用 `oxt` 的脚本请改用新命令。

## 配置与输出

```sh
oxideterm --config-dir <path> <command>
oxideterm --profile <name> <command>
OXIDETERM_CONFIG_DIR=<path> oxideterm <command>
```

`--profile` 使用所选配置目录下的 `profiles/<name>` 子目录。用与脚本相同的选项运行 `oxideterm paths --json`，即可查看实际读取的文件路径。

多数写命令共享同一组安全选项：

- `--dry-run`：只显示计划，不写入。
- `--yes`：确认真实写入。
- `--json`：输出机器可读结果。在 `connections export` 中，`--format` 选择的是连接数据格式（`sync` 或 `raw-safe`）。

## 按任务选命令

| 任务 | 命令 |
|---|---|
| 查找数据或诊断问题，不改配置 | `paths`、`diagnose`、`doctor`、`errors`。生成支持报告用 `report`；带 `--bundle` 时会写入文件。 |
| 在桌面应用中打开目标 | `terminal` 打开本地终端，`ssh user@host` 建立临时 SSH 会话，`open` 接受受支持的连接 URI，`connections open` 使用保存的配置。 |
| 查询或修改配置 | `settings`、`connections`、`forwards`、`quick-commands`、`plugins`、`secrets`。修改前先列出或查看对应记录。 |
| 迁移或恢复数据 | 加密归档用 `oxide`，本地配置快照用 `backup`，便携密钥库用 `portable`，共享后端同步用 `cloud-sync`。 |
| 接入其他工具 | `batch` 应用已审阅的计划；`mcp bridge` 将已授权的 stdio 客户端连到桌面应用；`completion` 生成或安装 Shell 补全。 |

用 `oxideterm <命令> --help` 查看子命令，再用 `oxideterm <命令> <子命令> --help` 查看参数。并非所有写操作都需要 `--yes`：`oxide export` 会写入指定文件，`secrets set` 会直接修改受保护存储。演练时让 `--config-dir` 指向空目录，使用虚构记录，不操作系统凭据库。

## 打开终端或连接

```sh
oxideterm terminal --cwd ~/project
oxideterm terminal --cwd ~/project -- python3 -i
oxideterm ssh alice@example.com -p 2222
oxideterm ssh alice@example.com --name '生产网关'
oxideterm open 'rdp://alice@desktop.example.com'
oxideterm open 'vnc://desktop.example.com:5901'
oxideterm open 'spice://vm.example.com:5900'
```

`ssh --name` 只设置临时 SSH 连接的显示名称（同时适用于 `user@host` 和 `ssh://` 目标），不改变用户名、主机、端口或认证方式。未提供名称、名称为空白、按 UTF-8 编码超过 512 字节或含有控制字符时，仍显示 `用户名@主机`。通过检查后才会去掉首尾空格。名称会显示在侧栏和命令行输出中，请勿填写敏感信息。

省略 `--cwd` 时，本地终端从发起命令的 Shell 当前目录打开。要在新标签页运行程序，把程序及其参数放在 `--` 后。需要管道等 Shell 语法时，显式启动 Shell，例如 `-- /bin/sh -lc 'git log --oneline | head'`。

`open` 接受 `ssh://`、`telnet://`、`mosh://`、`rdp://`、`vnc://` 和 `spice://`，在桌面应用里打开临时连接。使用远程桌面 URI 前，先安装并启用对应的协议插件。要传入 SSH 密码，使用 `ssh --password-stdin`，无需将密码写进 URI。`terminal` 和 `connections open` 使用桌面应用当前的数据目录，执行时请省略配置路径覆盖选项。

## 诊断

```sh
oxideterm paths --json
oxideterm diagnose --json
oxideterm doctor --strict
oxideterm report --json
```

若要在 CI 中把警告视为失败，使用 `doctor --strict`。用 `report --bundle <path>` 保存支持包，检查内容后再分享。

## 设置

```sh
oxideterm settings validate --strict
oxideterm settings sections --json
oxideterm settings get ai.providers --json
oxideterm settings set terminal.fontSize 14 --dry-run
oxideterm settings export --section appearance > ./settings-snapshot.json
oxideterm settings diff ./settings-snapshot.json --section appearance
```

`settings export` 不加 `--json` 时直接输出快照。像上例那样写入文件，就可交给 `settings diff` 或 `settings import`；加 `--json` 时，快照位于结果的 `data.snapshot` 字段。

`set` 和 `unset` 只修改已有的 JSON 路径。实际写入时加 `--yes`。

## 连接

```sh
oxideterm connections list
oxideterm connections search prod --json
oxideterm connections open prod
oxideterm connections create --name prod --host example.internal --user deploy --port 22 --dry-run
oxideterm connections edit prod --auth login-credential --login-credential "Team SSH" --dry-run
oxideterm connections edit prod --totp-credential "Shared MFA" --dry-run
oxideterm connections edit prod --clear-totp-credential --dry-run
oxideterm connections rename prod production --yes
oxideterm connections validate --strict
oxideterm connections export --format raw-safe --json
```

连接和凭据优先按准确 ID 匹配，再按完整名称匹配（忽略 ASCII 大小写）。重名时用 ID。`connections open` 在桌面应用中按已保存的配置打开连接。`connections edit` 会在写入前校验已保存配置的修订版本，避免并发修改被静默覆盖，同时保留远端环境检测和 OpenSSH 身份限制等逐配置选项。

省略 `--auth` 时，`create` 默认使用 `agent`，`edit` 保留原认证，即使更改主机、端口或用户名也会保留共享凭据绑定。切换到 `--auth agent` 等其他方式即可解绑。空密码登录用 `--auth empty-password`。

已启用 Kerberos 优先认证时，`--auth` 只更换备用方式。单独使用 `--clear-kerberos` 可直接使用原备用方式，配合 `--auth agent` 则改为只用 Agent。JSON 中可为主机或单个跳板设置 `"clearKerberos": true`。主机和跳板端口均须为 1–65535。

JSON 中的主机和跳板可用 `"auth": {"type": "login_credential", "credential": "Team SSH"}` 绑定共享凭据，或用 `"auth": {"type": "empty_password"}` 指定空密码。修改 `proxyChain` 时列出全部跳板，新增或更换端点时须指定 `auth`。

`--totp-credential` 可独立指定已有验证码凭据。JSON 中的主机和跳板用 `totpCredential` 绑定，用 `clearTotpCredential: true` 解绑。验证码密钥仍保存在受保护的存储中。

密码或密钥口令输入优先使用 `--password-stdin`、`--password-env`、`--passphrase-stdin` 或 `--passphrase-env`。不要把凭据值直接写进 shell 参数。

`connections batch-create` 依据一份 OpenSSH 风格模板和每台主机一行的数据一次创建多条连接。

模板：最多一个 `Host` 块，`HostName` 必须写 `{host}` 或省略。占位符 `{host}`、`{profile}`、`{user}`、`{port}`、`{name}`、`{group}` 会在 `User`、`IdentityFile`、`CertificateFile`、`ProxyCommand` 中替换；`Port` 取字面数字。以 `#` 开头的注释行会被丢弃，其他不受支持的指令会按行号报错。

数据：`[user[:auth]@]host[:port][?name=…&group=…&profile=…&tags=a,b]`，每行一个连接，`#` 开头为注释。每行都需要用户名，来自行内或模板。当该行真正用到的模板值包含 `{profile}`（模板用户名、其 `ProxyCommand`，或该行没有自身凭据时用到的模板身份文件）时，这一行必须提供 `profile=`。冒号后的 `auth` 含 `/`、`\` 或以 `~` 开头时视为私钥路径，其余视为密码；用 `key=` 明确指定密钥路径，用 `pass=` 明确指定看起来像路径的密码。行内凭据优先于模板 `IdentityFile`；没有行内凭据的行使用模板身份文件；模板没有身份文件时，才由共享的 `--password-env`/`--password-stdin`/`--key-path` 提供认证，模板带 `IdentityFile` 或 `CertificateFile` 时这些参数会被拒绝。空槽（`user:@host`）是错误，一个批次最多 2,000 行。

输入：`--spec <路径>` 指向含 `template`、`data` 与可选 `duplicate` 策略的 JSON 文件，不能与 `--template-file`/`--data-file` 同时使用。`--dry-run` 列出将新增、跳过、拒绝的行而不写入；`--json` 输出 JSON 报告。写入需要 `--yes`，且只要有任何行无效就拒绝写入，批次不会部分落盘。

重复：只有账号与凭据都相同（`user@host:port` 加同一个密钥或密码）的行才算同一条连接，这类重复行始终跳过；显示名已存在且 `user@host:port` 相同时，默认跳过策略下完全一致的行报告为 `batchUnchanged`，有差异的行报告为 `batchUpdate`（新增的 `group=`/`tags=` 落到原连接上）；同名但目标不同时默认跳过，传 `--duplicate rename` 才自动改名。模板包含 `ProxyCommand` 时，需要在应用设置中开启 ProxyCommand 授权。

```sh
oxideterm connections batch-create --template-file ./template.conf --data-file ./hosts.txt --dry-run
oxideterm connections batch-create --template-file ./template.conf --data-file ./hosts.txt --password-env OX_SSH_PW --yes
```

数据文件或 spec 文件中的行内凭据是磁盘上的明文：共享密码优先使用 `--password-stdin`/`--password-env`，并保护或删除携带凭据的文件。

ProxyCommand 按独立参数替换占位符，数据中的空格和引号不会产生额外参数。建议直接调用可执行文件，例如 `ProxyCommand aws ssm start-session --profile {profile} --target %h --document-name AWS-StartSSHSession --parameters portNumber=%p`。程序名和内联 Shell 脚本必须固定；POSIX Shell 的动态值应通过独立的位置参数传入。批量模板不允许向 Windows 命令解释器或 `env -S` 传入动态值。

## 备份与恢复

```sh
oxideterm backup create --output ./oxideterm-backup.json --json
oxideterm backup inspect ./oxideterm-backup.json --summary
oxideterm backup restore ./oxideterm-backup.json --section settings --dry-run --json
```

恢复命令应先用 `--dry-run` 检查计划，再用 `--yes` 确认真执行。

## 云同步

```sh
oxideterm cloud-sync status --json
oxideterm cloud-sync diff --dirty-only --format table
oxideterm cloud-sync backend webdav configure --endpoint https://example.invalid/sync --dry-run
oxideterm cloud-sync sync --dry-run --json
oxideterm cloud-sync sync --yes --json
oxideterm cloud-sync secrets status --json
```

运行 CLI 同步前先关闭桌面应用，包括试运行：命令需要独占配置。`sync --dry-run` 从远端后端准备计划，不应用也不发布；`preview` 和 `diff` 查看缓存状态。检查计划后再使用 `--yes`。

当前因果同步会合并独立变更。保留的 `push`、`pull` 和 `apply --from remote` 命令使用同一合并协调器，名称不表示仅上传或仅下载。`pull` 和 `apply` 只接受 merge 策略。逐项选择远端冲突候选应使用桌面预览；`resolve --strategy local-wins` 为冲突选择本地候选，应用前先检查试运行结果。skip、rename、replace 等归档导入策略用于 `.oxide` 导入。

本地变更已应用而远端发布失败时，保留配置并重试同步。参见[冲突与中断恢复](cloud-sync-and-backups.md#冲突与中断恢复)。

## 连接使用 stdio 的 MCP 客户端

`oxideterm mcp bridge` 将 stdio 客户端连到正在运行的桌面应用。按 [Public MCP](ai-and-mcp.md#public-mcp) 创建客户端、授权工具组并获取 JSON 配置。由 MCP 客户端启动桥接命令，向其标准输入发送请求。

- 端点发现读取当前配置目录。如果桌面应用使用自定义数据目录或命名配置档，给客户端的 CLI 参数加上对应的 `--config-dir PATH` 或 `--profile NAME`；用相同参数运行 `oxideterm paths --json` 核对目录。
- 自动发现不可用时，用 `--endpoint` 或 `OXIDETERM_MCP_ENDPOINT` 提供从设置复制的本机 HTTP 端点，例如 `http://127.0.0.1:31415/mcp`。
- 客户端凭据默认从 `OXIDETERM_MCP_TOKEN` 读取。`--token-env NAME` 改的是变量名；在客户端的秘密环境配置中填写变量值。

用 `oxideterm mcp bridge --help` 查看参数。连接失败时，参阅 [Public MCP 排障](troubleshooting.md#oxidesensacp-与-public-mcp)。

## 批量操作计划

batch plan 可以把多个变更合并成一次可审查操作：

```sh
oxideterm batch apply ./plan.json --dry-run
oxideterm batch apply ./plan.json --yes --json
```

当设置、连接快照和云同步配置需要一起审查时，使用批处理模式。

## Shell 补全

```sh
oxideterm completion zsh > ~/.zfunc/_oxideterm
oxideterm completion path zsh
oxideterm completion install zsh
```

只有在确定要覆盖已有 completion 文件时才给 `completion install` 加 `--force`。
