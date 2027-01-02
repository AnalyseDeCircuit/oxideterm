# 集成审计与会话录制

[English](../audit-integration.md)

在操作实际执行的位置记录操作，包含实际目标的标识和能说明结果的证据。“通知与审计”读取这些记录；页面是否可见不影响采集。产品操作流程见[审计与会话录制](../../user-guide/zh-Hans/desktop.md#审计与会话录制)。

## 审计服务与各端的职责

| 所有者 | 职责 |
| --- | --- |
| [审计服务](../../../crates/security/oxideterm-audit/src/service.rs) | 提供写入器、读取器、录制接收端和健康状态。[存储](../../../crates/security/oxideterm-audit/src/store.rs)和[密钥处理](../../../crates/security/oxideterm-audit/src/key.rs)负责本地数据的加密边界。 |
| [桌面审计功能](../../../crates/security/oxideterm-gpui-audit/src/surface.rs) | `AuditState` 持有服务、注册句柄和客户端，负责查询、设置和录制页面的任务。工作区负责[启动](../../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs)和[挂载](../../../crates/app/oxideterm-gpui-app/src/workspace/audit.rs)，并转接打开回放等操作。确认弹窗（`ClearAudit`、`EnableRecording`、`ExportDetails`）使用应用内可滚动的 `AuditConfirmDialog`（绝不使用系统 `window.prompt()`），事件元数据以紧凑的可滚动双列详情网格渲染（[`events.rs`](../../../crates/security/oxideterm-gpui-audit/src/events.rs)），严重级别与类型筛选使用支持键盘导航的浮层下拉菜单（[`filters.rs`](../../../crates/security/oxideterm-gpui-audit/src/filters.rs) 中的 `select_overlay_popup`）。 |
| [CLI 入口](../../../crates/app/oxideterm-cli/src/main.rs) | 在命令的整个生命周期内管理自身的服务和审计上下文。执行代码复用传入的客户端或上下文，不为每个操作新建写入器。 |
| [Public MCP 审计视图](../../../crates/ai/oxideterm-public-mcp/src/audit.rs) | 独立的审计视图，记录条数有上限，按客户端隔离。包含工具名、目标的哈希摘要、授权与结果。此视图不能访问应用加密存储的历史记录或录制内容。 |

## 为操作添加审计记录

以 [SFTP 文件操作](../../../crates/transfer/oxideterm-sftp/src/session/file_ops.rs)为例。`delete_recursive` 开始操作，将子操作关联到该操作 ID，统计已完成的删除；如果部分删除已成功，后续才发生失败，结果记为 `Partial`。

1. 使用实际执行方的 [`AuditContext`](../../../crates/security/oxideterm-audit/src/operation.rs)关联会话、消费者、传输和目标。通过 `for_request` 或 `with_request` 传递请求来源和父操作标识。广播或跨主机复制时，每个目的地都保留自己的标识；源终端不替其他目标提供标识或证据。
2. 用 `AuditOperation::in_request`、`in_context` 或所有者的操作方法，在副作用发生前创建审计记录。审批应在作出决定的位置记录。代理请求与子操作可能有不同结果，应保留关联，不要把同一结果记录两次。
3. 用当前能取得的最确凿[证据](../../../crates/security/oxideterm-audit/src/model.rs)结束记录。协议操作已完成时用 `result`；区分实际写入与 `Unchanged` 时用 `changed`；要明确记录结果、证据、退出码和字节数时用 `finish`。`Sent` 和派发证据只说明输入已从客户端发出，不代表远程命令成功。未结束的操作被丢弃时记为 `Unknown`；取消时应记录实际停止了什么。
4. 同一种操作复用稳定的动作 ID。新增动作时，在[全部 16 个语言包](../../../crates/foundation/oxideterm-i18n/locales/)的 `eventLog.json` 中加入 `event_log.actions.<id>`（涉及计数时一并补充必需的 CLDR 复数键），并运行 [i18n 校验](i18n-and-product-copy.md)。存储的记录保留原始 ID。

### 跨任务传递请求来源

`AuditContext::scope` 随当前被轮询的 future 生效。另行启动的任务不会继承它；应捕获上下文，并在新任务内部应用。没有上下文时用 `scope_optional`；`with_sync_request` 只用于同步处理函数的生命周期。参见[作用域实现和测试](../../../crates/security/oxideterm-audit/src/scope.rs)。

## 在终端输出边界录制

操作采集和自动输出录制默认关闭。录制需要同时启用审计采集并明确同意录制。在实际终端的输出路径上复用 `RecordingSink`；已渲染的窗格并不是完整且顺序可靠的字节来源。

SSH 路径上，[`ssh_parser.rs`](../../../crates/terminal/oxideterm-terminal/src/session/ssh_parser.rs)先消费协议数据，[录制输出路径](../../../crates/terminal/oxideterm-terminal/src/recording_output.rs)再接收显示输出。保留私有控制数据过滤、录制出现背压时按序排空，以及关闭或中断时的行为。自动录制捕获显示输出和终端尺寸，不捕获原始按键；如果敏感信息被回显，仍可能录入。录制在设备上加密保存，不进入云同步。手动保存的 `.cast` 是独立的明文录制文件。

路径或命令等操作文本应通过[脱敏](../../../crates/security/oxideterm-audit/src/redact.rs)和受保护详情 API 处理。不要将凭据、原始工具输入、剪贴板内容或远程桌面帧添加到审计详情。[JSON/CSV 导出](../../../crates/security/oxideterm-audit/src/export.rs)以明文写出审计记录；受保护字段只能通过另行确认的受保护详情导出流程包含（写出前会在 `AuditConfirmDialog` 内展示受限且使用 `Zeroizing` 管理的 1,000 字符脱敏预览），不进入摘要导出。工作区启用隐私模式时，桌面端审计与通知视图还会通过 [`privacy.rs`](../../../crates/ui/oxideterm-gpui-ui/src/privacy.rs)（`mask_if_privacy_endpoint`、`mask_if_privacy_text`、`redact_sensitive_text`）对[事件](../../../crates/security/oxideterm-gpui-audit/src/events.rs)、[会话](../../../crates/security/oxideterm-gpui-audit/src/sessions.rs)和[录制](../../../crates/security/oxideterm-gpui-audit/src/recordings.rs)中展示的目标、端点和详情载荷进行遮罩。

## 诊断与验证

| 现象 | 优先检查 |
| --- | --- |
| 操作没有记录 | 先检查策略、服务健康状态和查询筛选条件，再确认产生记录的一方是否在正确的作用域上下文中创建了记录。 |
| 记录的来源、目标或结果有误 | 检查请求传递、目的地上下文和结束记录的调用；对比记录证据与实际副作用。 |
| 录制缺失或不完整 | 检查录制开关、受保护存储是否可用，以及[录制服务的健康状态](../../../crates/security/oxideterm-audit/src/service/health.rs)。比较接收端实际接纳的输出和完成状态，不要用窗格的回滚缓冲区大小判断。 |

使用合成标识、临时存储和测试密钥提供器。在受影响的记录产生方断言真实操作对应的动作、目标、来源、父级关联、结果和证据。早期操作的效果可能在后续失败后保留时，要覆盖部分成功的情况。改动录制时，扩展相关的[服务测试](../../../crates/security/oxideterm-audit/tests/recording_service.rs)，覆盖受影响的策略禁用、接收字节、存储错误或完成状态。改动桌面控件时，验证实际改动的筛选、导出确认或播放交互，并按[验证矩阵](verification.md)选择对应的单 crate 检查。
