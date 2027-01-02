# SSH 命令通道

[English](../ssh-command-channels.md)

**同一条物理 SSH 连接共享通道能力，每个调用方独占执行通道。** OxideTerm 基于 `russh 0.67.1` 和 `ssh-key 0.7.0` 构建。新增远端操作时，通过 `SshConnectionHandle` 或所属模块的现有入口执行。调用方负责授权、取消、超时和输出上限，`oxideterm-ssh` 负责选择通道、登录和验证就绪。业务模块无需先跑探测命令或自行回退。

## 按用途选择入口

| 用途 | 入口与生命周期 |
| --- | --- |
| 系统识别 | [`ensure_remote_env`](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs) 合并并发识别请求。识别逻辑直接使用已选通道，避免递归调用依赖系统类型的执行入口。 |
| 一次性命令 | [`execute_command`](../../../crates/connection/oxideterm-ssh/src/transport/command.rs) 返回通道类型、输出、退出码和截断状态。带 PTY 时标准错误并入标准输出，检查 `stderr_merged`。 |
| 主机工具只读查询 | 通过[主机工具执行目标](../../../crates/connection/oxideterm-gpui-host-tools/src/exec.rs)调用 `capture_snapshot_observed`。每个工具实例用自己的 [`SshSnapshotShell`](../../../crates/connection/oxideterm-ssh/src/transport/command/snapshot.rs) 串行复用 Shell，完整读到结果边界后才能归还。容器、日志、软件包、端口与服务等大规模远端清单使用[有界流式探测](../../../crates/connection/oxideterm-connection-monitor/src/bounded.rs)，将标准输出直接流式送入记录读取器，同时限制诊断输出与退出状态的内存上限。 |
| 持续采样与转发页端口扫描 | [采样任务](../../../crates/connection/oxideterm-ssh/src/monitor.rs)和[端口扫描任务](../../../crates/connection/oxideterm-forwarding/src/profiler.rs)各自持有 `ResourceSampler::open_shell` 返回的采样器，任务结束时释放。 |
| 敏感输入 | 使用 [`capture_host_input`](../../../crates/connection/oxideterm-ssh/src/transport/controlled_input.rs) 的独占通道。握手成功后才通过标准输入发送敏感数据。命令行中不得包含敏感值，通道用完即关闭。 |
| 独立打开 SSH IDE | [`bind_node`](../../../crates/editor/oxideterm-ide-fs/src/agent/binding.rs) 通过 [`IdeChannel::open`](../../../crates/editor/oxideterm-ide-fs/src/agent/channel.rs) 申请独占双向流。首次使用时单独协商流协议，结果只影响 IDE 的 SSH 选项。 |
| 从终端当前目录打开独立 IDE | [目录入口](../../../crates/app/oxideterm-gpui-app/src/workspace/terminal_cwd.rs)只传递路径，复用已有 IDE 页或选择文件访问方式。 |
| 将终端转换为 IDE | [`from_shell_channel`](../../../crates/editor/oxideterm-ide-fs/src/agent/binding.rs) 使用现有终端的 PTY，直接验证该 Shell，结束时归还终端。此路径不依赖独立命令通道。 |

## 通道选择与验证

[连接注册表](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs)在共享连接的首个可见终端启动后异步识别环境，避免后台 Shell 抢先登录。没有待启动或恢复的终端时，由连接运行时在目标节点就绪后启动探测。关闭「自动探测远端环境」会同时停用通道探测、系统识别与自动 Shell 集成。IDE 弹窗、主机工具、端口扫描和业务命令只消费连接层的结果。

[`initial_channel`](../../../crates/connection/oxideterm-ssh/src/transport/command/selection.rs) 合并并发请求，每条物理连接只探测一次。按 Exec、无 PTY Shell、带 PTY Shell 的顺序尝试，成功即停止。启用登录动作后跳过 Exec。

- Exec 探测要求退出码为 0、输出未截断且包含独占一行的随机标记。
- 每条[新 Shell](../../../crates/connection/oxideterm-ssh/src/transport/connection.rs)独立执行已配置的有序[登录动作](../../../crates/connection/oxideterm-ssh/src/login.rs)（最多 32 个 Expect/Send 步骤）。`ShellLogin::pool_suffix` 将通道选择共享限定在同一条 SSH 传输及完全相同的登录动作配置内。后台仅发送文本、模板和回车，遇到凭据确认或无效配置立即停止，禁止换通道绕过。各步骤可通过 [`PreviousMatch` 与 `OutputHistory`](../../../crates/terminal/oxideterm-terminal-triggers/src/previous.rs) 匹配并复用前序输出中的捕获组：SSH 登录的前序输出匹配经由 [`oxideterm-user-regex`](../../../crates/foundation/oxideterm-user-regex/src/lib.rs) 按需启用受限的 `fancy-regex` 环视与反向引用（线性优先，并施加严格的回溯、输入和资源上限），而实时终端提示、触发器、TOTP 与高亮匹配器仍严格保持线性时间。
- 新 Shell 在登录动作结束后[等待末行稳定](../../../crates/connection/oxideterm-ssh/src/transport/readiness.rs)。未配置动作时先检查已有输出，静默时立即验证。每次重发验证会使用新标记，仅最新一次响应可以交接通道。

## 传输认证、代理与凭据绑定

- **OpenSSH 身份与代理策略：** [`transport/identities.rs`](../../../crates/connection/oxideterm-ssh/src/transport/identities.rs) 在导入与跳板跳转中遵循 OpenSSH 的 `IdentityFile`、`IdentitiesOnly` 与代理选择策略。已保存的主密钥口令仅用于主密钥，不会泄露到次级 `IdentityFile` 条目；服务端拒绝继续尝试公钥认证时，公钥探测会立即停止。
- **上游代理与 TCP 保活：** [`upstream_proxy.rs`](../../../crates/connection/oxideterm-ssh/src/upstream_proxy.rs) 在拨号的 SSH 套接字上启用操作系统 TCP 保活，并将 SOCKS5 与 HTTP `CONNECT` 隧道交由 [`oxideterm-network-proxy`](../../../crates/connection/oxideterm-network-proxy/src/tcp/mod.rs) 处理；后者在校验状态行前会安全累积拆包或分块的 `CONNECT` 响应头，上限为 `HTTP_CONNECT_MAX_HEADER_BYTES`（16 KiB）。
- **绑定传输尝试的凭据持久化：** [`runtime/transport.rs`](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime/transport.rs) 通过 `AuthReceipt` 将认证结果绑定到当前活动的传输尝试。由于一次成功登录可能会绕过或替换已配置的凭据，凭据持久化仅在确认对应尝试成功后执行，避免过期或已被替代的尝试覆盖已保存的密钥。

## 生命周期与功能可用性

`PooledSshConnection.commands` 保存本次连接的探测结果，包含失败和超时。同一物理连接上的节点共享结果。刷新、切换工具、回收空闲 Shell 和业务命令失败都保留结果。只有重建物理连接才会重新探测通道。若通道可用但系统识别失败，主机工具和转发页可在用户主动请求时通过 `retry_remote_env_detection()` 在已选通道上重试系统识别。

- 在**共享连接**上，主机工具电源和 [IDE 的 SSH 选项](../../../crates/editor/oxideterm-gpui-ide/src/workspace/access.rs)仅在已授权且 `command_channel_state()` 为 `Available` 时允许启用。通道结果立即通知 IDE，系统识别成功后才能启动主机工具采集和端口扫描。IDE 还需检查 `command_stream_failures()`。命令通道不可用时，终端、SFTP 和手动转发仍可独立使用。
- 启用**单通道策略**时，通过 [`for_channel_strategy`](../../../crates/connection/oxideterm-connections/src/store/types.rs) 禁用独立 IDE、主机工具和端口转发，保留原有偏好。终端和 SFTP 使用独立连接，不在这些连接上启动后台命令探测。

## 执行失败与诊断

普通命令直接使用选定方式，失败时由调用方处理。命令可能已提交但响应丢失时返回 `CommandOutcomeUnknown`，禁止自动重放写入或重启等操作。持续只读采样优先使用 Shell，允许在本次采样的剩余时限内改用其他方式。采样与 IDE 流协商都跳过基础探测中已失败的方式。

[启动诊断](../../../crates/connection/oxideterm-ssh/src/connection_registry/probe.rs)只记录实际尝试的方式、阶段、原因和脱敏后的末条有效回显。保留未换行提示，排除凭据、登录回复和业务输出。

## 回归验证

修改选择或复用逻辑时，用[模拟 SSH 服务](../../../crates/connection/oxideterm-ssh/src/transport/command/tests.rs)核对探测次数、调用方隔离和业务提交次数。修改 IDE 时，补查[单通道限制、流握手和终端归还](../../../crates/editor/oxideterm-ide-fs/src/agent/channel_tests.rs)。按[验证矩阵](verification.md)选择受影响的用例。
