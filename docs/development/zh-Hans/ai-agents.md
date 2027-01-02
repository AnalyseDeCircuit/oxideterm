# OxideSens Agent 与 Public MCP

[English](../ai-agents.md)

根据调用方选择对应的入口和权限边界。OxideSens 在应用内运行自己的模型与工具循环；Public MCP 为外部客户端提供桌面自动化入口。两者都把获准执行的操作交给现有运行时所有者，但各自负责身份验证、权限范围和审批。

| 调用方 | 入口 | 权限依据 |
| --- | --- | --- |
| OxideSens 原生父 Agent 或子 Agent | [共享工具循环](../../../crates/ai/oxideterm-ai/src/tool_loop/)、[桌面工具适配器](../../../crates/app/oxideterm-gpui-app/src/workspace/sidebar/ai/actions/tools.rs) | 对话的安全模式、已启用的工具和限定范围的运行时句柄 |
| 调用已配置 MCP 服务器的 OxideSens | [出站 MCP 注册表](../../../crates/ai/oxideterm-ai/src/mcp.rs)、[进程与协议处理器](../../../crates/ai/oxideterm-ai/src/mcp/process.rs)、[提供商设置与操作](../../../crates/app/oxideterm-gpui-app/src/workspace/settings/ai/mcp.rs) | 已配置的服务器、单服务器请求超时（`5–300s`，默认 `30s`）、各工具的策略以及原生工具审批 |
| 调用 OxideTerm 的外部客户端 | [Public MCP 服务器](../../../crates/ai/oxideterm-public-mcp/src/service.rs)、[宿主 crate](../../../crates/ai/oxideterm-public-mcp-host/src/lib.rs)、[工作区桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs) | 各客户端的 Bearer 凭据、工具组、审批模式和不透明引用 |

ACP Agent 会话使用自己的[宿主桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/acp_workspace.rs)和 [ACP 运行时](../../../crates/ai/oxideterm-ai/src/acp/runtime.rs)，不为原生子 Agent 运行提供后端。协议调用绑定到显式的 `turn_id` 以防迟到响应跨轮次串扰，协议应答与诊断输出分走独立的有序通道，且诊断与技能读取均有界（仅暴露诊断类型而不泄露私有工作区文本）。浏览器不托管原生子 Agent 或本地 MCP 服务器进程。

## 原生运行的所有权与委派

在**设置 → OxideSens → 工具**中打开**允许子代理**。[此设置](../../../crates/settings/oxideterm-gpui-settings-view/src/ai/subagents.rs)在应用全局生效，委派默认关闭。[Agent 运行时](../../../crates/ai/oxideterm-ai/src/agent/)负责组、Agent 和运行 ID，以及消息邮箱、预算、运行许可和资源租约。[GPUI Agent 状态](../../../crates/ai/oxideterm-gpui-ai/src/state/agents.rs)保留任务状态和界面记录；应用级服务在各工作区之间共享同时可运行的子 Agent 数量上限（1–4，默认 2）。

- 只有父 Agent 能向子 Agent 委派任务、发消息或停止其运行；子 Agent 可以汇报进度或向父 Agent 提问。模型输出最终回复即结束本次运行。给已完成的子 Agent 追加任务时，复用活动组内的上下文，并分配新的运行 ID，避免旧回调或审批误结束新运行。
- 只授予任务所需的终端、SFTP 或 IDE 句柄。查看节点的句柄不赋予操作该节点各消费者的权限。子 Agent 在发现资源和执行操作时都受同一范围限制，并取得新句柄，不继承父 Agent 的权限。设置、凭据、调度器和不透明 MCP 工具仍由父 Agent 操作。
- 选择继承时，会保存父 Agent 模型配置的快照；显式指定默认模型时，使用已配置的模型。排队中的子 Agent 在首次取得运行许可之前可以更改模型。因审批或资源等待而重新排队，不会解除模型锁定。缺少模型配置或凭据时，该次运行失败。
- 等待审批、父 Agent 回复或资源时，释放运行许可。组内的委派、补充信息和追加任务共用工具调用轮次预算。耗尽后，未完成的子 Agent 停止，父 Agent 仍可在禁用工具的情况下给出总结。提供商的 token 用量按请求和运行记录，缺少计数时保留为未知。进度只更新界面，不唤醒父 Agent 的模型；子 Agent 提问或完成时会唤醒正在等待的父 Agent。收到消息与实际处理消息是两个独立状态。

## 原生审批、终端控制与历史记录

Default、ReadOnly、Auto 和 Bypass 是原生工具策略模式。ReadOnly 拒绝写入；已禁用的工具在任何模式下都不可用。即使处于 Bypass，涉及敏感凭据的操作仍须审批。通过 `select_chat_safety_mode`（[`state/message_actions.rs`](../../../crates/ai/oxideterm-gpui-ai/src/state/message_actions.rs)）切换安全模式时，会立即生效于当前活动运行以及 [`conversation_queue.rs`](../../../crates/ai/oxideterm-gpui-ai/src/state/conversation_queue.rs) 中已排队的轮次。工具结果可以附带受限的 PNG、JPEG 或 WebP 图片；共享循环在把结果交给支持图像输入的模型前，会把图片与文本分开。

- **对话工作台、大纲与统一工作日志：** [`conversation_workbench.rs`](../../../crates/ai/oxideterm-ai/src/conversation_workbench.rs) 与 [`sidebar/transcript/workbench.rs`](../../../crates/ai/oxideterm-gpui-ai/src/sidebar/transcript/workbench.rs) 提供覆盖标题和消息正文的全文搜索、主机/活跃/归档筛选以及批量多选归档与删除。[`sidebar/transcript/outline.rs`](../../../crates/ai/oxideterm-gpui-ai/src/sidebar/transcript/outline.rs) 增加可切换的对话大纲栏/浮层，[`sidebar/transcript/message.rs`](../../../crates/ai/oxideterm-gpui-ai/src/sidebar/transcript/message.rs) 将多轮 Agent 思考与工具步骤合并为一个可折叠的统一工作日志，同时将警告、错误与护栏提醒保留在折叠托盘之外。
- **提供商请求头与知识库整合：** 按提供商配置的自定义 HTTP 请求头（[`provider_headers.rs`](../../../crates/ai/oxideterm-ai/src/provider_headers.rs)、[设置界面](../../../crates/settings/oxideterm-gpui-settings-view/src/ai/providers/headers.rs)）在设置中仅持久化请求头名称，将值加密存入本地密钥库，拒绝受保护的传输/认证请求头，并在对话、子 Agent、嵌入与模型发现中按提供商严格隔离。知识库设置已整合到**设置 → OxideSens**（`SettingsTab::Ai`，[`knowledge_page.rs`](../../../crates/settings/oxideterm-gpui-settings-view/src/knowledge_page.rs)），[`rag/bm25.rs`](../../../crates/ai/oxideterm-ai/src/rag/bm25.rs) 使用按查询采集的集合快照批量重建 BM25 索引，防止旧快照覆盖新索引。
- **出站 MCP 超时与会话复用：** [`mcp/model.rs`](../../../crates/ai/oxideterm-ai/src/mcp/model.rs) 与 [`mcp/registry_protocol.rs`](../../../crates/ai/oxideterm-ai/src/mcp/registry_protocol.rs) 在初始化、发现、SSE 和工具调用全流程中强制执行单服务器 `request_timeout_secs`（`5–300s`，默认 `30s`），复用已协商的 MCP `session_id`，并将工具输出上限限制在 8,192 个字符。在 stdio 传输上，[`mcp/process.rs`](../../../crates/ai/oxideterm-ai/src/mcp/process.rs) 通过 `McpStdioRequestGuard` 清理并取消单次超时请求，同时保持健康的 stdio 服务进程存活以继续处理后续调用。

[运行时上下文桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/ai_runtime_context/mod.rs)将句柄解析为现有所有者。交互式终端上的命令通过租约串行执行。超时或屏幕不再变化都不能证明命令已完成：租约持续到命令边界结束且输出读完，或者用户接管或连接断开。持有租约的运行可以继续发送交互输入，无须先释放租约。用户输入优先，广播目的地也不例外。接管会使先前排队的操作失效，但不一定能停止状态不明的远程命令。

[输入框的消息队列](../../../crates/ai/oxideterm-gpui-ai/src/state/conversation_queue.rs)处理三种路径：忙碌时正常发送会将后续消息排入队列；引导会向正在运行的原生 Agent 补充信息，不改变模型或权限；中断并发送会取消当前轮次，先于旧的排队消息发送替换消息。仅停止或运行失败时，待处理消息会保留，需显式继续。每条排队消息保留自己的模型和上下文，用户导航到别处时仍归属原对话。草稿和待处理消息保存在工作区内存，重启后不会重新发送。

关闭 AI 面板或切换对话不会取消运行。停止操作作用于所选的组或子 Agent。删除对话或关闭工作区会取消相关运行并撤销其工具会话，不影响无关的 SSH、SFTP 和转发消费者。[历史记录](../../../crates/ai/oxideterm-gpui-ai/src/state/history.rs)把子 Agent 的摘要和详情保存在父 Agent 条目下，不保存运行时句柄或内部推理。重新打开时，未完成的运行显示为已中断，不保留可执行的审批。子 Agent 详情复用对话记录界面，不提供把代码块插入当前选中终端的操作。

## Public MCP：从请求入口追踪到实际所有者

1. **监听器与凭据。** [协议运行时](../../../crates/ai/oxideterm-public-mcp/src/runtime.rs)在 IPv4 环回地址的 `/mcp` 上提供 Streamable HTTP 服务，明确限制 Host 和 Origin。[宿主端点](../../../crates/ai/oxideterm-public-mcp-host/src/endpoint.rs)负责启动、端口选择和替换。如果原端口被占用，自动模式可另选端口；显式指定的端口必须按配置绑定。`public-mcp-endpoint.json` 记录端口；客户端注册表 `public-mcp-clients.json` 持久化的是凭据摘要，而非 Bearer 令牌。两个文件都与设置文件在同一目录。注册、重命名、复制权限、轮换或撤销客户端凭据，以及设置工具组或切换模式（完整支持输入法），都在 [Public MCP 设置页](../../../crates/settings/oxideterm-gpui-settings-view/src/mcp_page.rs)进行。
2. **目录与准入。** [服务](../../../crates/ai/oxideterm-public-mcp/src/service.rs)验证客户端身份并按组筛选可见工具；执行时再次校验所有必需的组。参数和结果使用带类型的调用和封装结构。传入不透明的公开引用，不要传入内部节点、标签页或窗格 ID。宿主在正确的客户端和运行时范围内解析引用；能列出引用不代表有权使用工具组。
3. **审批与执行。** 标准模式等待适用的应用内审批，并在原调用中返回业务结果。无人值守模式只对已启用的工具组跳过提示，身份验证、应用锁、资源范围、秘密数据边界和审计仍然适用。[审批状态](../../../crates/ai/oxideterm-public-mcp/src/approval.rs)和[业务请求代理](../../../crates/ai/oxideterm-public-mcp/src/broker.rs)跟踪请求 ID 和取消。[工作区桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs)把调用交给仍在运行的所有者；客户端权限发生变化时，[宿主策略](../../../crates/ai/oxideterm-public-mcp-host/src/policy.rs)会使受影响的操作失效。不要因为请求已经审批，就在桥接层重复实现命令，或跳过所有者处的重新校验。

诊断调用时，把发现与执行分开检查。先确认实际端口和已启用的客户端，再查工具目录与组、引用范围、待处理审批和仍在运行的工作区所有者。引用失效时要重新发现；已在等待的审批仍归原请求。用[审计集成](audit-integration.md)获取证据，不要记录凭据、请求负载或私密终端内容。

## 聚焦验证

选择覆盖改动边界的检查；何时运行请参见[验证矩阵](verification.md)。

- 原生委派：`cargo test -p oxideterm-ai --lib agent::tests` 覆盖[运行时合同](../../../crates/ai/oxideterm-ai/src/agent/tests.rs)，包括许可释放、限定范围的取消和终端接管。
- 队列和停止行为：`cargo test -p oxideterm-gpui-ai --lib message_queue_is_fifo_scoped_and_retained_on_stop` 检查负责管理队列的状态。
- 公共端点：`cargo test -p oxideterm-public-mcp --test http_server` 通过[环回测试夹具](../../../crates/ai/oxideterm-public-mcp/tests/http_server.rs)检查 Bearer 身份验证、原请求上的审批和带类型的结果。

修改交互时，在同一个父 Agent 下安排已完成的子任务、等待审批的子任务和一条待回答的问题；拒绝一次审批，再在任务仍运行时切换对话。修改 Public MCP 策略时，用已注册的客户端验证受影响的工具组，覆盖拒绝访问，以及取消或锁定。修改流式内容渲染时，在相同的终端负载下对比关闭 Agent、显示两个正在流式输出的子 Agent、隐藏详情这三种情况；仅看消息邮箱吞吐量无法解释窗口每帧的开销。
