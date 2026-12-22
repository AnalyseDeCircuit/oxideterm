# OxideTerm 公开 MCP 服务端工具契约

## 1. 服务范围

外部 MCP 客户端通过本机运行的 OxideTerm 浏览连接、使用终端和文件、管理转发及调用其他工具。OxideTerm 持有连接和会话，按客户端凭据、工具组与批准模式处理请求。服务仅在本机回环地址监听。

本契约适用于外部客户端调用 OxideTerm。OxideTerm 的 AI 功能连接外部 MCP 服务时使用独立配置。ACP 会话也有自己的临时工具桥接。这三个入口各自管理凭据和权限。

- [工具目录](#public-mcp-tools)列出工具、参数和返回结果。客户端可从 `tools/list` 读取自己获准使用的工具及其输入 schema。
- [已打开的终端和动态发现主机](#public-mcp-terminals-and-discovery)说明如何读取原窗格里的报错、定向发送输入，以及从发现目录打开新终端。
- 密码、私钥、口令、令牌和认证头等已存秘密只能由应用在获准的操作中使用。公开接口不提供秘密读取、任意内部函数调用、插件 RPC 或桌面辅助进程的原始协议。
- 对外操作使用客户端作用域内的引用。终端、SFTP、IDE 和转发分别持有自己的连接资源。关闭窗格不影响仍在使用共享 SSH 节点的 SFTP 或转发。关闭文件会话会一并清理从该会话派生的工作区和传输。

## 2. 服务形态与协议

### 2.1 传输和认证

应用在本机 IPv4 回环地址 `127.0.0.1` 提供 Streamable HTTP，路径为 `/mcp`。端口设为 `0` 时自动选择，设为 `1–65535` 时使用指定端口。更换固定端口失败会保留原监听和端点记录。服务限制 HTTP Host 和浏览器 Origin，每个请求都需要当前有效的客户端 Bearer。设置页在创建或轮换凭据时显示一次明文，供用户复制到客户端。OxideTerm 的客户端登记文件只保存凭据摘要和授权配置，端点发现记录只保存连接服务所需的非秘密信息。客户端自报的名称和版本不参与身份认证。

| 入口 | 用法 |
|---|---|
| Streamable HTTP | 使用设置页显示的回环 URL 和客户端 Bearer。服务通过 `rmcp` 支持 MCP `2026-07-28` 的 `server/discover` 和按协议版本进行的请求头校验，也兼容旧客户端的 `initialize` 握手。 |
| stdio 桥接 | 运行 `oxideterm mcp bridge`。桥接程序从本机发现记录或显式端点取得 URL，从 `OXIDETERM_MCP_TOKEN` 或 `--token-env` 指定的变量取得凭据，然后逐行转交 JSON-RPC。桥接程序转发握手协商的协议版本，不生成新版 HTTP 的 `Mcp-Method` 和 `Mcp-Name` 请求头。需要这些请求头的客户端可直接连接 HTTP。 |

锁定工作区会拒绝领域操作、撤销待批动作并清理客户端运行时资源。解锁后凭据仍然有效，已收回的引用需重新取得。停用和撤销客户端会拒绝其后续调用。轮换凭据后旧 Bearer 失效。退出应用会停止监听，重新启动后仍需使用已登记且启用的客户端凭据。

### 2.2 工具发现

`tools/list` 按固定顺序返回客户端已具备主工具组及全部静态附加工具组的工具，使用私有缓存范围和一秒有效期。工具可见后，给定对象是否存在、传输后端支持哪些操作，以及特定参数是否需要额外权限，仍由调用时检查。

`mcp_overview` 返回协议版本、批准策略和工具组。`mcp_catalog` 列出可选工具组及其启用状态，以及当前可见工具的权限和审批信息。`mcp_access_state` 返回本客户端的授权配置和申请状态。授权发生变化后可重新查询。

### 2.3 请求和结果

每个工具接受其 schema 声明的参数。需要乐观并发控制的工具单独声明 revision 字段。没有通用幂等键或 `dry_run` 参数，丢失写操作响应后应先查询产品状态。

领域工具的成功结果通常在 `structuredContent` 中返回 `{"outcome":"completed","data":{…}}`。领域失败设置 MCP 错误标记，返回 `outcome: "failed"` 和 `error`，有稳定原因码时才附 `data`。`mcp_overview`、`mcp_catalog` 和 `mcp_access_state` 直接返回各自的结构化对象。参数或授权错误可返回 `error_code` 和 `message`，HTTP 认证或 JSON-RPC 格式错误由协议层处理。

`terminals_history` 通过 `data.reason` 区分 `invalid_request`、`invalid_revision`、`terminal_unavailable`、`buffer_unavailable`、`unsupported`、`snapshot_unavailable`、`snapshot_too_large` 和 `resource_limit`。后两项分别表示单个快照过大和资源预算不足。连续性为 `unknown` 属于成功结果的元数据。

### 2.4 内容传递与状态查询

发现终端打开、后台命令和 SFTP 传输通过 `operation_ref` 查询或请求取消。命令和传输也可用各自的状态工具查询。应用运行时持有任务、取消和清理所需的资源。

有界二进制内容可以使用客户端私有的 `artifact_ref`，由 `artifacts_read` 分段读取。`desktops_frame` 返回帧的 PNG 临时对象，`desktops_act` 直接返回操作后的 PNG 图像。SFTP 直接文件传输可以使用指定的本机路径，详见第 4.4 节。

### 2.5 确认和撤销

需要确认时，服务固定目标和参数，让原调用等待应用内决定，最长五分钟。批准后复查权限并执行一次，结果返回原调用。拒绝、等待超时、取消原调用或撤销所需权限都会使等待失效。两种批准模式的例外见第 5.2 节。

可精确撤销的云同步本地应用会返回 `undo_ref`。`mcp_revert` 重新检查客户端的云同步权限、批准策略和目标版本。已经投递的终端输入、命令、SFTP 写入和云端发布没有通用撤销句柄。

## 3. 外部句柄与生命周期

客户端直接使用服务端返回的不透明引用。资源引用绑定客户端，不能跨客户端使用，也不能从主机名、窗口位置或内部 ID 推导。

| 句柄 | 指向 | 有效期与失效 | 重要语义 |
|---|---|---|---|
| `client_ref` | 已批准的外部客户端 | 标识该客户端记录。轮换 Bearer 凭据不改变此标识 | 单凭此标识不能通过认证。 |
| `connection_ref` | 已保存连接的安全投影 | 应用重启后需重新浏览目录。连接被删除后原引用失效 | 同一保存配置可用于不同运行时节点。 |
| `node_ref` | NodeRouter 拥有的 SSH 逻辑节点 | 租约释放、节点断开或移除、授权撤销时收回 | 指向逻辑节点。重连更换物理连接时可保留同一租约。 |
| `target_ref` | 一个发现目标在目录中的当前实例 | 目标被替换、删除、来源失效或引用被回收时失效 | 仅用于打开对应发现终端。 |
| `terminal_ref` | 自建终端或借用的手动窗格 | 关闭窗格或撤销对应权限时收回。借用引用在释放或更换后端时失效 | 自建引用可随重连保留，旧后端的在途输入和读取结果失效。释放借用引用保留用户窗格。 |
| `input_state` | 一次借用取得的实时屏幕和交互状态 | 已接受的输入、可识别的特权提示、主备屏或后端变化时失效 | 与客户端和该次借用绑定。普通日志输出不单独使它失效。 |
| `snapshot_ref` | 客户端私有的冻结终端历史 | 固定 5 分钟、槽替换、释放、会话替换或读取资格撤销时失效 | 分页固定读取冻结正文。同会话输出、缩放和缓冲区切换不撤销它。 |
| `content_revision` | 客户端私有的终端内容版本令牌 | 固定 5 分钟、数量淘汰或授权/终端撤销时失效 | 不含正文，不是分页游标，不授予权限。快照释放不影响版本。 |
| `recording_ref` | 一个客户端拥有的终端录制 | 客户端撤销或有界句柄回收时失效 | 活动录制绑定 `terminal_ref`。停止后正文与终端生命周期分离并保留十五分钟，内容授权关闭时立即不可读取。 |
| `command_ref` | 一次受跟踪的命令执行 | 结束后保留 15 分钟，撤权可提前收回 | 指向 SSH exec 通道，可查询其退出状态与有界输出。 |
| `file_session_ref` | SSH 节点上的 SFTP 文件会话 | 节点断开、会话关闭、客户端撤销时失效 | 使用节点的 SFTP 通道，路径受授权根目录限制。 |
| `workspace_ref` | IDE 工作区视图 | 挂载关闭、来源文件会话失效时失效 | 不是 GPUI 编辑器实体。 |
| `transfer_ref` | 有进度、可取消的传输 | 结束后保留 15 分钟，撤权可提前收回 | 可查询进度，下载到临时对象时可取得 `artifact_ref`。 |
| `forward_ref` | 端口转发规则和其 listener/bridge 所有者 | 删除、所属节点断开或撤销时失效 | 终端关闭后仍存活。显式停止或节点断开才终止。 |
| `desktop_ref` | RDP/VNC 实时会话 | 关闭、provider 终止或授权撤销时失效 | 不暴露 helper 进程或 framebuffer 内部对象。 |
| `sync_plan_ref` | 带远端 revision 的同步预览 | 远端/本地变更、过期或应用后失效 | 只能按预览内容应用。 |
| `artifact_ref` | 有大小和时间限制的临时输入/输出内容 | 创建后 15 分钟过期，撤权可提前收回 | 支持分段读取，可承载文件、录制导出和截图。 |
| `approval_ref` / `undo_ref` | 不可变待批准动作 / 可回滚记录 | 单次、过期、对象变更或撤销时失效 | 只适用于原动作与原客户端。 |
| `operation_ref` | 后台操作状态 | 操作记录到期或相应权限撤销时失效 | 用 `mcp_operation` 查询状态或用 `mcp_cancel_operation` 请求取消。 |

### 3.1 终端历史快照与版本

每个客户端有两个跨终端共享的快照槽，默认使用槽 0。并行读取不同快照时应分配不同槽。同一槽的操作依次执行。成功冻结会替换所选槽中的快照，失败或 `unchanged` 都保留原快照。分页游标只读取签发它的快照。

单快照最多 16 MiB。所有客户端的快照缓存和正在冻结的内容合计最多 128 MiB，替换期间同时计入新旧快照。单个快照过大返回 `snapshot_too_large`，总预算不足返回 `resource_limit`。可用 `release_slot` 释放自己的槽，再发起新的冻结。服务不会驱逐其他客户端的快照或自行缩小所选范围。

快照和新签发的内容版本自冻结时起有效 5 分钟。分页、重读和复用版本均不续期。每客户端最多保留 256 条版本记录，满额时淘汰最早签发的记录。释放快照不会删除仍有效的版本。翻页时快照已过期或被替换会返回 `snapshot_unavailable`，需从新快照的第一页重新读取。

`release` 只释放本客户端指定的快照。快照不属于本客户端或已经释放时同样返回 `released`。`release_slot` 释放执行时指定槽中的快照，用于丢失首次响应时的回收。客户端在提交新的快照请求后不应重放之前的槽释放请求。

取消冻结不影响终端和正在运行的命令。关闭终端、撤销观察权限、锁定或退出应用会阻止继续读取相关快照。后端替换时，原快照、分页游标和进行中的冻结失效。仍有效的旧版本可用来识别 `gap/session_replaced`，不能读取旧正文。版本不可用时，新快照的连续性为 `unknown`。

### 3.2 节点租约与资源配额

`nodes_connect` 为客户端取得受 NodeRouter 管理的 SSH 节点租约。终端、SFTP 和端口转发分别管理自己的通道。Host Tools 使用客户端已有的节点租约。

批量连接或需要等待动态验证码时，可指定 `background: true`。若返回 `operation_ref`，用 `mcp_operation` 查询 `kind: "node_connect"` 的操作。进行中的阶段为 `queued`、`connecting` 或 `authenticating`。只有 `ready` 返回 `node_ref`，其他终态为 `failed` 和 `cancelled`。查询不会延长 5 分钟等待期限。取消只撤销本次等待，其他消费者仍可使用共享连接。终态保留 15 分钟，过期时释放未领取的租约。

| 资源 | 每客户端上限 | 全局上限 |
|---|---:|---:|
| SSH 节点租约，含等待连接的节点 | 32 | 128 |
| 自建终端，含等待交付的发现终端 | 32 | 128 |
| 借用的手动终端引用 | 512 | 4,096 |
| RDP/VNC 桌面会话 | 8 | 32 |

- `terminals_close` 关闭指定的自建终端。其他仍在使用同一节点的终端、SFTP 和转发可继续工作。
- `files_close` 关闭该文件会话、撤销派生工作区并取消该会话的传输。`workspaces_close` 只释放指定的 IDE 工作区。
- `nodes_release` 释放本客户端的节点租约，取消该租约下正在执行的 SSH 命令，并移除相应命令及操作引用。
- `nodes_disconnect` 显式断开物理节点及其运行时子树，清理依赖这些节点的终端、SFTP、转发和后台任务。

<a id="public-mcp-tools"></a>

## 4. 完整工具目录

表格列出工具组、权限等级和按需模式的确认条件。`D` 表示脱敏读取，`R` 表示敏感读取，`W` 表示写入，`X` 表示影响较大的操作。免审模式只可使用已启用的工具组。打开动态发现终端、向借用或动态发现终端发送输入和控制操作，在两种模式下都需要应用内确认。

### 4.1 服务、授权、操作和审计

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `mcp_overview` | 基础 / D / 否 | 无 | 返回服务名称、协议版本、批准策略、已启用与可选工具组，以及对发现和借用终端的确认要求。 |
| `mcp_catalog` | 基础 / D / 否 | 无 | `tools` 列出可见工具的名称、主工具组、附加工具组和审批要求。特殊确认条件由 `always_confirm_for` 说明。`tool_groups` 列出各可选组是否启用。完整输入 schema 见 MCP `tools/list`。 |
| `mcp_request_access` | 基础 / W / 新授权须确认 | `groups` | 按需模式下经用户确认后启用额外工具组。免审模式只报告已授权或要求在设置中启用，不会弹出审批。 |
| `mcp_access_state` | 基础 / D / 否 | 无 | 当前客户端的模式、已授予组、全部可选组，以及自己的授权请求状态。 |
| `mcp_revoke_access` | 基础 / W / 否 | `groups` | 客户端主动关闭自己的工具组，立即收回该组对应的待批准动作、操作和运行时句柄。基础组不可撤销。 |
| `mcp_operation` | 基础 / D / 否 | `operation_ref` | 查询后台节点连接、命令、SFTP 传输或发现终端打开操作的阶段、可取消性、脱敏错误与产出句柄。仍会重新检查创建该操作的原工具组。 |
| `mcp_cancel_operation` | 基础 / W / 否 | `operation_ref` | 返回 `operation_ref`、`cancel_requested` 和 `undo_ref: null`。命令和 SFTP 传输另返回 `side_effects_may_remain`。取消发现终端打开操作只对尚未交付的终端有效。 |
| `mcp_revert` | 基础 + 原工具组 / X / 必须 | `undo_ref` | 接受云同步本地 apply 返回的 `undo_ref`，同时要求云同步组。本地状态已变更时返回冲突。 |
| `mcp_audit_search` | 审计读取 / R / 否 | `after_ms?`、`before_ms?`、`tool?`、`target_ref?`、`cursor?`、`limit?` | 返回本客户端的 `records` 和可选的 `next_cursor`。记录含审计引用、工具名、目标摘要哈希、授权方式、结果状态和时间。每页默认 50 条，范围 1–200 条。 |

### 4.2 连接、凭据和 SSH 节点

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `connections_browse` | 连接目录 / D / 否 | `query?`、`connection_types?`、`origin?`、`limit?`、`cursor?` | 省略 `origin` 时只返回 `connections`，含所有符合筛选条件的已保存连接，此时传入 `limit` 或 `cursor` 会报错。显式 `saved`、`discovered` 或 `all` 时按页返回 `connections`、`discovered_targets`、`sources` 和 `next_cursor`。每页默认 200 条，范围 1–500 条。已保存连接使用 `connection_ref`，发现项返回 `target_ref`、名称、来源及分组。发现项的传输类型在打开时协商，指定非空 `connection_types` 时全部排除，在查询发现来源时以 `discovered_targets_excluded_by_type` 标明。 |
| `connections_describe` | 连接读取 / R / 否 | `connection_ref` | 经授权的主机/端口、用户名、跳板与代理元数据、保存转发摘要。秘密字段仅以存在标记表示。 |
| `connections_save` | 连接管理 / W / 确认新建或覆盖 | `connection_ref?`、`profile`、`expected_revision?` | 新建或更新可保存的 SSH、Mosh、ET、Telnet、串口、RDP/VNC 配置。更新必须携带当前 revision，结果返回 `connection_ref`、新 revision 与是否新建。`profile` 中的秘密字段一律拒绝，必须使用 `credentials_store`。`local` 一律拒绝保存。不返回撤销句柄。 |
| `connections_remove` | 连接管理 / X / 必须 | `connection_ref`、`forget_credentials?` | 删除保存配置及其公开映射。若存在受保护凭据，默认拒绝删除，只有显式设为 `true` 才同时遗忘凭据，避免静默删除或留下孤儿引用。 |
| `credentials_status` | 凭据管理 / D / 否 | `connection_ref` | 返回 `connection_ref`、配置 `revision` 和 `slots`。每个槽含种类、是否可写、是否已配置和来源，不返回秘密值或存储键。 |
| `credentials_store` | 凭据管理 / X / 必须 | `connection_ref`、`slot`、`new_secret` | 将新值写入指定受保护槽，返回 `connection_ref`、`slot`、`stored` 和 `revision`。 |
| `credentials_forget` | 凭据管理 / X / 必须 | `connection_ref`、`slot` | 删除指定受保护槽中的凭据，返回 `connection_ref`、`slot`、`forgotten` 和 `revision`。 |
| `nodes_connect` | 节点会话 / X / 必须 | `connection_ref`、`background?` | 从已保存的 SSH 配置经 NodeRouter 建立或复用节点。默认同步等待最多 30 秒。就绪时返回 `node_ref` 和 `state: "ready"`。指定 `background: true` 且尚未就绪时返回 `operation_ref`，后台等待最多 5 分钟。 |
| `nodes_inspect` | 节点会话 / R / 否 | `node_ref` | 返回 readiness 与当前主机、端口、用户名投影。不返回 NodeId、pool key、transport 或内部拓扑身份。 |
| `nodes_release` | 节点会话 / W / 否 | `node_ref` | 释放该客户端的节点租约。其他消费者仍可保留节点。 |
| `nodes_disconnect` | 节点会话 / X / 必须 | `node_ref` | 显式断开指定节点及其子节点，撤销依赖句柄、关闭对应标签并停止转发和后台任务。级联范围由 NodeRouter 的真实父子关系决定，不接受客户端自定义内部节点范围。 |

保存配置时提供非敏感元数据，凭据以 `credentials_store` 单独写入。连接时由应用消费凭据，MCP 没有读取已保存秘密值的工具。

### 4.3 终端与非 SSH 终端

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `terminals_open` | 终端会话 / W / 按来源 | `source`、`cols?`、`rows?`、`title?` | `node` 使用 `node_ref`，无需再次确认。`connection` 使用已保存的串口、Telnet、Mosh 或 ET 的 `connection_ref`，`local` 打开本地终端，两者在按需模式下确认。这三种来源均在 `terminal` 对象中返回 `terminal_ref`。`{kind:"discovery",target_ref}` 在所有模式下确认，受理后返回 `operation_ref`，通过 `mcp_operation` 取得 `terminal_ref`。提供方选择原生 SSH 时另需节点会话权限，插件 PTY 只需终端会话权限。发现流程不签发 `node_ref`。 |
| `terminals_browse` | 终端观察 / D / 否 | `query?`、`limit?`、`cursor?` | 每页含实际范围 `scope`、`terminals` 和 `next_cursor`。列出引用、安全显示名、窗口、标签、分屏位置、来源和传输类型。分离窗口也在范围内。列表不含屏幕、命令、当前目录或动态窗口标题。 |
| `terminals_release` | 终端观察 / W / 否 | `terminal_ref` | 释放本客户端的借用引用。重复释放不关闭窗格。自建终端仍用 `terminals_close`。 |
| `terminals_state` | 终端观察 / D / 否 | `terminal_ref` | 生命周期、尺寸、标题、退出码、活动缓冲区、交互性、缓冲区计数与按引用来源和客户端权限投影的能力（含 `history_read`）。状态响应不含屏幕文字，借用引用和发现终端均不返回节点引用。 |
| `terminals_read` | 终端观察 / R / 否 | `terminal_ref`、`cursor?`、`line_limit?`、`tail?` | 当前视口快照、变化检测游标和截断标记。借用引用有输入权限且实际返回可交互的实时视口时可取得 `input_state`。原始内容按敏感数据处理。 |
| `terminals_history` | 终端观察 / R / 否 | `request`、`line_limit?`、`byte_limit?`。terminal_ref 仅属于 snapshot 分支 | 按 primary/alternate 与 all/screen 冻结并分页。返回正文片段、内容版本、覆盖范围和缺口状态。支持 snapshot/page/release/release_slot。具体字段见本节，句柄与限额见第 3 节。 |
| `terminals_find` | 终端观察 / R / 否 | `terminal_ref`、`query`、`limit?`、`buffer?`、`context_lines?` | 字面量搜索，默认使用活动缓冲区，指定 `primary` 搜索保留的主屏。省略 `context_lines` 保留既有坐标及顺序。显式传 0–8 时优先选取最近命中，0 返回命中行，正数附每侧相邻行。重叠区段合并，原文按阅读顺序排列，正文上限 256 KiB，含坐标和上下文的结果数据上限 512 KiB。搜索达到扫描或响应预算时返回 `truncated: true`，此时零命中也仅覆盖已搜索部分。 |
| `commands_start` | 命令执行 / X / 按需 | `node_ref`、`command`、`working_directory?` | 在已取得的 SSH node 上使用当前物理连接的独立 exec channel。固定超时 5 分钟、合并输出上限 1 MiB，返回 `command_ref` 与 `operation_ref`。交互终端精确输入使用 `terminals_submit`，命令退出状态通过 `commands_state` 查询。 |
| `commands_state` | 命令观察 / R / 否 | `command_ref` | `running/succeeded/cancelled/failed`、真实退出码、截断状态和脱敏错误。 |
| `commands_output` | 命令观察 / R / 否 | `command_ref`、`offset?`、`limit?` | 分段返回 SSH exec 的 stdout/stderr，单次最多 256 KiB。内容按终端敏感读取处理。 |
| `commands_cancel` | 命令执行 / W / 否 | `command_ref` | 取消该客户端拥有的 SSH exec channel。取消不会撤销远端已经发生的变更。交互终端 interrupt 必须显式调用 `terminals_control`。 |
| `terminals_submit` | 终端输入 / X / 必须 | `terminal_ref`、`text` 或 `bytes_base64`、`append_enter?`、`input_state?` | 借用引用必传同次借用的有效标识。借用或动态发现终端每次都须应用内批准。向目标终端写入指定文本或字节。响应只表示输入是否已投递。确认页展示目标和输入类型、长度、回车意图，隐藏输入正文。 |
| `terminals_resize` | 终端会话 / W / 否 | `terminal_ref`、`cols`、`rows` | 调整真实终端。已有布局测量的窗格以可视容量为上限，返回实际接受的尺寸。SSH 网格由解析器按顺序异步应用。 |
| `terminals_control` | 终端输入 / X / 必须 | `terminal_ref`、`action`、`input_state?` | 借用引用仅支持 `interrupt`，须有效输入标识和应用内批准。动态发现终端中断也须应用内批准。`action.kind` 在本地 PTY 可选 `terminate` 或 `kill`。串口支持 `serial_break`、`serial_reconnect`、`serial_data_terminal_ready` 和 `serial_request_to_send`，Telnet 使用 `telnet` 与 `command`。 |
| `terminals_close` | 终端会话 / W / 否 | `terminal_ref` | 关闭本客户端创建的终端。其他消费者仍可继续使用共享 SSH 节点。 |

下表概括各传输方式的范围。单个 `terminal_ref` 可用的操作由 `terminals_state` 返回的 `capabilities` 给出。

| 传输 | 可用能力 | 使用限制 |
|---|---|---|
| SSH | 从保存的 SSH 连接取得 `node_ref` 后可打开终端、SFTP、IDE、转发和 Host Tools。 | 通过发现目标或借用已有窗格取得的终端引用只供终端操作使用。 |
| Mosh、ET（Eternal Terminal） | 可从已保存的配置打开终端，观察、输入和调整大小。 | 此入口不返回 SSH 节点、SFTP 或转发句柄。 |
| Telnet | Telnet 终端、输入、尺寸、Telnet 控制 | 不提供 SSH/SFTP/转发/Host Tools。 |
| 串口 | 可打开配置的端口，收发终端数据，读取控制线状态，发送 break 或设置 DTR、RTS。 | 不产生网络节点、SFTP 或转发句柄。 |
| 本地终端 | 实际本地 PTY、输入、尺寸、录制 | 一次性启动，不能用 `connections_save` 保存或同步。 |

`commands_start` 只接受已取得的 SSH `node_ref`，通过独立 exec 通道执行。客户端凭返回的引用查询输出和退出状态。`terminals_submit` 仅向交互式终端发送输入。该工具不报告命令完成或退出状态，输出暂时稳定也不能证明命令已结束。

**历史读取请求与结果**

`terminals_history` 顶层仅接受 `request`、`line_limit?`、`byte_limit?`。`request` 为严格联合类型，未知字段、混用分支参数均拒绝。`terminal_ref` 仅属于 snapshot，page/release/release_slot 不接受终端、缓冲区或范围参数。

| 请求 | 语义 |
|---|---|
| `{kind:"snapshot", terminal_ref:string, buffer:"primary", selection, slot?: 0或1, after_revision?: string}` | 原子冻结主缓冲区所选范围。范围相同且有效内容版本未变化时返回 unchanged，不复制正文。 |
| `{kind:"snapshot", terminal_ref:string, buffer:"alternate", selection, slot?: 0或1, after_revision?: string}` | 原子冻结当前备用屏幕所选范围。备用屏幕不活动时返回 buffer_unavailable，不退回主缓冲区。 |
| `{kind:"page", cursor:string}` | 继续读取同一个不可变快照。不重新查询实时网格。 |
| `{kind:"release", snapshot_ref:string}` | 提前释放本客户端的快照及其分页游标。未找到属于本客户端的快照也统一返回 `released`，不查询或暴露其他客户端的记录。 |
| `{kind:"release_slot", slot:0或1}` | 显式放弃本客户端指定槽中的快照。不需要 snapshot_ref。槽为空也返回 released，不分配正文缓存。用于首次响应丢失且预算不足以替换时的恢复。 |

`selection` 必填，仅接受 `{kind:"all"}`（最早保留行至实时屏幕最后一行）或 `{kind:"screen"}`（所选缓冲区完整实时屏幕，含空行、排除历史）。screen 的 `total_rows=screen_rows`，`coverage.start_row=retained_rows-screen_rows`，`end_row_exclusive=retained_rows`。备用屏幕无历史时两种选择正文可相同，仍保留原 selection。buffer 决定目标，不自动选择活动屏幕。主屏幕在备用屏幕活动时仍独立可读。备用屏幕未活动返回 `buffer_unavailable`。不接受 tail、任意行数或实时网格偏移，不因预算不足改变范围。

`line_limit` 默认 200、范围 1–1,000。`byte_limit` 默认及最大 256 KiB、最小 4 字节，仅限 snapshot/page 使用，release/release_slot 携带时拒绝。限额不改变冻结范围：line_limit 计本页涉及的不同物理行，byte_limit 只计 text 的 UTF-8 字节。单次序列化响应另限 512 KiB，JSON 转义及元数据超限时减少本页片段并保留续读位置。句柄和令牌最长 256 字节。

| 字段 | 含义 |
|---|---|
| `status` | `snapshot`、`unchanged` 或 `released`。page 成功同样为 `snapshot`。失败的稳定 `reason` 位于既有信封的 `data.reason`。 |
| `snapshot_ref` | 客户端私有的不可变快照句柄。仅 `snapshot` 状态存在。 |
| `content_revision` | 后端内容版本的不透明令牌。用于下一轮变化检测，不能作为分页游标。 |
| `buffer`、`active_buffer` | 本次读取的缓冲区与冻结时实际活动缓冲区。 |
| `screen_rows` | 与本次冻结或 unchanged 判定在同一后端同步边界取得的实时屏幕高度。不是视口滚动偏移或所选范围行数。 |
| `captured_at`、`expires_at` | 冻结时间和固定失效时间。 |
| `total_rows`、`total_text_bytes` | 所选快照的物理行数与各行 text 的 UTF-8 字节数之和。不计人为添加的换行、JSON 转义或元数据，不是进程累计输出量。 |
| `rows` | 有序片段 `{row_index, text, byte_start, row_complete, soft_wrapped}`。索引仅在本快照内稳定。 |
| `next_cursor`、`has_more` | 是否还有此快照的正文。最后一页为 `null`、`false`。 |
| `coverage` | `{selection, retained_rows, start_row, end_row_exclusive, has_earlier}`，以冻结时全部保留物理行为坐标描述实际覆盖范围。与 snapshot 内从零开始的 row_index 分开。 |
| `continuity` | `baseline`、`no_retention_loss`、`gap` 或 `unknown`，描述相对 after_revision 的后端保留连续性。不是 screen 覆盖了两轮之间全部输出的证明。 |
| `gap_reasons` | 仅在 gap 时非空，例如 `history_evicted`、`buffer_cleared`、`session_replaced`。 |
| `continuity_reason` | unknown 时为 `revision_unavailable`，其他状态为 null。无法判断不等于确认丢失。 |
| `revision_expires_at` | 内容版本令牌的固定失效时间。独立于快照 expires_at。 |

**冻结与文字语义**

- 正文、尺寸、范围、缓冲区、版本和丢失标记对应同一冻结时刻。尚未解析的输出属于下一版本。选择 `screen` 只读取实时屏幕。滚动、选区、焦点和标签可见性不影响所选范围和分页顺序。读取隐藏标签也不会激活标签、改变视口或发送按键。
- 快照冻结后，同一会话内输出、清屏、历史淘汰、resize 和主/备用切换均不改变已冻结正文及观察元数据。分页只读原快照。同一有效游标与相同限额重试返回同一页。游标绑定客户端、终端、缓冲区、快照及位置，不暴露内部坐标或接受任意偏移。每次 `has_more=true` 必须推进，超长行跨页而不丢字。
- `row_index` 从快照内零开始。`byte_start` 位于 UTF-8 字符边界，`row_complete` 表示物理行传完，不表示程序输出了换行。text 包含组合字符、排除宽字符占位单元。保留所有物理行和末尾未换行提示符。仅非软换行裁剪末尾 U+0020，软换行保留末尾空格，同一行分片的 `soft_wrapped` 一致。非软换行全空白行 text 为空串，软换行全空格行保留空格。重建时仅在完整的非软换行物理行之间加换行，分片间及最后一行后不额外加换行。
- `has_more=false` 仅说明本快照所选范围读完，不受 `has_earlier` 影响，最后一页不自动释放。客户端读完后保存版本并 release。后续版本必须从新快照第一页读取，不按跨快照行号或文本前后缀拼接增量，不同 screen 快照反映各自的读取时刻。

**内容版本与连续性**

- 每个缓冲区的内容写入、擦除、清屏、历史淘汰、resize/reflow 和缓冲区切换更新相关版本。纯滚动、焦点、选择、光标闪烁与绘制不更新。主屏幕版本也反映活动缓冲区切换，不能复用视口 generation 或 damage。真实淘汰不能由历史长度推断。清除历史必须改变世代或丢失标记，局部滚动等实际删行必须更新丢失标记，不能只更新内容版本。缩高丢弃非空行、备用屏幕缩窄截断非空内容时更新丢失标记，保留到历史区或仅丢弃空白时不误报。重连/后端替换改变会话世代。
- 省略 `after_revision` 必须创建新快照并返回 `baseline`。只有有效版本、相同 selection、内容及活动缓冲区均未变化时返回 `unchanged`，其包含版本和有效期、缓冲区、screen_rows、coverage、连续性信息，无正文、快照或游标。改变 selection 必须重新冻结。每个新快照独立计算并固定相对本次基线的观察元数据，不复用其他快照的正文或响应。
- `no_retention_loss` 仅表示相对基线未确认后端保留损失。`gap` 报告真实损失，`unknown` 表示版本记录不可用，不能混同。screen 未选择的历史由 `has_earlier` 描述，不自动构成 gap，也不保证取得两次观察间全部输出。格式非法的版本或当前客户端已知记录的终端/缓冲区不匹配返回 `invalid_revision`。格式合法但不存在、过期、被淘汰或属于其他客户端的版本统一按 `unknown / revision_unavailable` 重新冻结，不泄露记录存在性。
- “完整”仅指冻结时所选保留网格范围全部返回，不是原始 PTY 录制。被覆盖、清除、淘汰的文字及备用屏幕旧帧无法恢复，非软换行尾部填充空格也无法与实际尾空格区分。`unchanged`、空页、读完或输出稳定均不证明命令完成。等待提示符可轮询 screen 并读完分页，全部保留输出需显式 all。不自动滚屏、退出 TUI、重跑命令或录制。需要 SSH 命令的退出状态时，可用 `commands_start` 启动命令，再以 `commands_state` 查询。

### 4.4 SFTP、IDE 和文件传输

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `files_open` | 远端文件读取 / W / 否 | `node_ref`、`root?` | 在 SSH 节点上打开 SFTP 会话，返回 `file_session_ref` 和规范化授权根目录。 |
| `files_close` | 远端文件读取 / W / 否 | `file_session_ref` | 释放 SFTP/IDE 消费者，不断开 node。 |
| `files_list` | 远端文件读取 / R / 否 | `file_session_ref`、`path?`、`pattern?`、`show_hidden?`、`cursor?`、`limit?` | 返回授权根目录或指定路径下的目录项、类型、大小、修改时间、链接标记和分页游标。 |
| `files_stat` | 远端文件读取 / R / 否 | `file_session_ref`、`path` | `file` 含名称、路径、类型、大小、修改时间、权限、符号链接标记及版本。 |
| `files_read` | 远端文件读取 + 传输数据 / R / 否 | `file_session_ref`、`path`、`offset?`、`maximum_bytes?` | 将有界范围写入 `artifact_ref`，连同总大小和下一偏移量。大文件不塞入无限制工具结果。 |
| `files_compare` | 远端文件读取 + 传输数据 / R / 否 | `file_session_ref`、`path`、`artifact_ref` | 在大小上限内比较二进制正文与摘要，返回远端 revision。不改变文件。 |
| `files_write` | 远端文件写入 + 传输数据 / X / 必须 | `file_session_ref`、`path`、`artifact_ref`、`overwrite?`、`expected_revision?` | 写入或尽可能原子替换。先检查 metadata revision，并准确报告 `atomic_write`。不返回 `undo_ref`。 |
| `files_move` | 远端文件写入 / X / 必须 | `file_session_ref`、`source_path`、`destination_path`、`overwrite?`、`expected_revision?` | 在同一授权根内重命名/移动。不返回撤销句柄。 |
| `files_remove` | 远端文件写入 / X / 必须 | `file_session_ref`、`path`、`recursive?`、`expected_revision?` | 永久删除文件或目录。批准时固定是否递归删除。删除不经过回收站。 |
| `artifacts_stage` | 传输数据 / W / 否 | `content` 或 `bytes_base64`、`media_type?`、`name?` | 将客户端提供的有界数据写入临时 artifact，返回 `artifact_ref`、大小和 digest。不接受任意本机路径。 |
| `artifacts_read` | 传输数据 / R / 否 | `artifact_ref`、`offset?`、`length?` | 有界下载、媒体类型、digest。客户端只可读取自己有权访问的 artifact。 |
| `transfers_start` | 传输数据 + 远端文件写入（上传）或读取（下载） / X / 上传及下载到本机路径须确认 | `direction`、`file_session_ref`、`remote_path`、`overwrite?`、`resume?`。上传时 `artifact_ref` 与 `local_path` 必须恰选一个，下载可选 `local_path` | 返回 `transfer_ref`、`operation_ref` 和初始状态。通过 artifact 传输时只支持单文件，上限 64 MiB。使用本机绝对路径可流式传输文件或目录，不受此上限约束。目录优先使用 tar，必要时改用 SFTP 递归传输。`resume` 仅支持 `false`。 |
| `transfers_status` | 传输数据 / D / 否 | `transfer_ref` | 返回传输状态、方向、远端路径、指定的本机路径、类型、策略、项目数、字节进度、速度、错误码及远端残留标记。下载到 artifact 成功时另返回 `artifact`。 |
| `transfers_cancel` | 传输数据 / W / 否 | `transfer_ref` | 请求现有传输控制器取消。上传会准确报告可能的远端部分文件，关闭传输不等于断开共享 SSH 节点。 |
| `workspaces_mount` | IDE 工作区读取 / W / 否 | `file_session_ref`、`root?`。同时要求远端文件读取组 | 在既有 SFTP 授权根下规范化子目录，创建独立 IDE owner，返回 `workspace_ref`、项目名、Git 摘要和真实能力。 |
| `workspaces_tree` | IDE 工作区读取 / R / 否 | `workspace_ref`、`path?`、`cursor?`、`limit?` | 有界目录页、相对路径、类型、版本和基础元数据。不泄露内部节点或 UI 实体。 |
| `workspaces_read` | IDE 工作区读取 / R / 否 | `workspace_ref`、`path` | 最多 4 MiB 的可编辑 UTF-8 文本和 conflict revision。二进制和超限正文明确拒绝，不塞进 JSON base64。 |
| `workspaces_apply_edits` | IDE 工作区编辑 / X / 必须 | `workspace_ref`、`files[]`，每项含 `path`、`expected_revision`、UTF-8 字节范围 edits。同时要求远端文件写入组 | 先预检所有文件，再按各自的远端版本写回。多文件更新不保证原子性。中途失败时尝试按版本回滚已写入的文件，并报告回滚结果。 |
| `workspaces_search` | IDE 工作区读取 / R / 否 | `workspace_ref`、字面量 `pattern`、`root?`、`case_sensitive?`、`maximum_results?` | 在工作区根目录内搜索字面量，优先使用 Node Agent，不可用时使用有界的远端 grep。最多返回 500 条结果，每个片段最多 4 KiB。 |
| `workspaces_close` | IDE 工作区读取 / W / 否 | `workspace_ref` | 关闭指定工作区，释放其连接资源。共享 SSH 节点仍可供其他会话使用。 |

### 4.5 Host Tools 和端口转发

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `hosttools_catalog` | Host Tools 观察 / D / 否 | `node_ref` | 返回 `platform` 及固定的 `resources` 和 `actions` 列表。资源包括系统、进程、Docker、服务、日志、tmux、端口、文件系统、软件包和计划任务。 |
| `hosttools_capture` | Host Tools 观察 / R / 否 | `node_ref`、`resource`、`log_preset?`、`limit?` | 为指定资源采集有界快照。`limit` 默认 200，范围 1–500。日志预设支持 `all`、`errors`、`auth`、`kernel` 和 `system`。 |
| `hosttools_operate` | Host Tools 操作 / X / 必须 | `node_ref`、`operation` | `operation.action` 指定操作，其余字段随操作而变，例如 `{"action":"service_restart","service_id":"…"}`。支持固定的进程、Docker、服务、tmux 和计划任务操作。返回 `success`、`exit_code` 和 `truncated`。 |
| `forwards_list` | 转发读取 / R / 否 | `node_ref?`、`include_stopped?` | 外部 `forward_ref`、类型、绑定/目标、状态、保存状态和统计摘要。 |
| `forwards_open` | 转发管理 / X / 必须 | `node_ref`、`kind`、`bind_address`、`bind_port`、`target_host?`、`target_port?`、`description?`、`persist?`、`check_health?` | 创建本地、远程或动态转发。本地和远程类型必须指定目标主机和端口。`forward` 对象含 `forward_ref` 和状态，由转发管理器持有运行任务。 |
| `forwards_change` | 转发管理 / X / 必须 | `forward_ref`、`patch`、`expected_revision` | 更新已停止规则或受控重启活动规则。返回新 revision。不返回 `undo_ref`。 |
| `forwards_stop` | 转发管理 / W / 必须 | `forward_ref` | 停止 listener 和 bridge。保存规则可随后重启。 |
| `forwards_restart` | 转发管理 / W / 必须 | `forward_ref` | 重新建立原规则，返回实际状态。 |
| `forwards_remove` | 转发管理 / X / 必须 | `forward_ref`、`remove_saved?` | 删除运行时规则，可选删除保存定义。 |
| `forwards_metrics` | 转发读取 / R / 否 | `forward_ref` | `metrics` 含累计连接数、活跃连接数、发送和接收字节数。 |
| `forwards_discover_ports` | 转发读取 / R / 否 | `node_ref` | 扫描远端监听端口，返回 `new_ports`、`closed_ports` 和 `all_ports`，不创建转发规则。 |

`hosttools_catalog` 只列出内置资源和操作。已安装插件的监视器命令不会加入该目录，MCP 也没有调用插件自定义 RPC 的入口。

### 4.6 RDP、VNC、画面、键鼠和剪贴板

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `desktops_open` | 远程桌面 / X / 必须 | `connection_ref` | 使用保存的 RDP/VNC 连接打开桌面会话，返回 `desktop_ref`、连接状态、协商能力、安全状态和 framebuffer epoch。认证只通过设备受保护槽移交，不接受秘密明文或内部凭据引用。 |
| `desktops_state` | 远程桌面观察 / D / 否 | `desktop_ref` | provider、连接状态、尺寸、epoch、加密/证书状态、支持的输入和剪贴板方向。不返回画面。 |
| `desktops_frame` | 远程桌面观察 + 传输数据 / R / 否 | `desktop_ref`、`after_generation?` | 与最新帧版本相同时，返回 `unchanged: true`、`generation` 和 `graphics_epoch`。否则返回 `unchanged: false`、帧尺寸及客户端私有的 PNG `artifact`，可用其中的 `artifact_ref` 读取。操作后直接返回 MCP 图像的工具是 `desktops_act`。 |
| `desktops_input` | 远程桌面控制 / X / 按需 | `desktop_ref`、`graphics_epoch`、`event` | 可发送鼠标移动、按钮、滚轮、按键或文本，坐标以远端帧为准。释放所有输入的 `release_all` 无需确认，其余事件在按需模式下须确认。 |
| `desktops_act` | 远程桌面控制 + 观察 + 传输数据 / X / 必须 | `desktop_ref`、`graphics_epoch`、`action` | 一次执行一个 `click`、`drag` 或 `key_chord`，以 MCP 图像内容直接返回操作后的最新 PNG。坐标使用远端帧像素。静止画面也会返回。用户在该桌面移动鼠标、滚动或按键会中断当前操作并释放输入。 |
| `desktops_resize` | 远程桌面控制 / W / 否 | `desktop_ref`、`width`、`height` | 请求远端 resize，实际结果以协商能力为准。 |
| `desktops_clipboard_read` | 远程桌面剪贴板（图像另需传输数据） / R / 否 | `desktop_ref`、`kind` | 在双方都授权且 provider 支持时读取会话实际收到的最新远端文本或图像 artifact。不读取本机系统剪贴板，也不支持文件剪贴板。 |
| `desktops_clipboard_write` | 远程桌面剪贴板（图像另需传输数据） / X / 必须 | `desktop_ref`、严格 `payload`（文本或图像 `artifact_ref` + 格式） | 写入远端剪贴板。校验 artifact media type 和 16 MiB 限额，不把剪贴板正文写进审计。 |
| `desktops_reconnect` | 远程桌面 / X / 必须 | `desktop_ref` | 用原配置请求受控重连。继续由会话所有者持有 helper 生命周期与秘密。 |
| `desktops_close` | 远程桌面 / W / 否 | `desktop_ref` | 关闭 provider/helper 及会话，撤销帧和剪贴板句柄。界面直接关闭 tab 具有相同的公开句柄清理语义。 |

桌面工具只返回会话状态、画面和声明的输入能力。它们不暴露辅助进程、原始协议或认证凭据。

例如按 Ctrl+S 时，传入 `"action": {"kind":"key_chord","code":"s","ctrl":true}`。按需模式一次确认整个操作，原调用直接返回截图。免审模式直接执行。用户接管后不要自动重试。

### 4.7 云同步、插件、快速命令和终端录制

| 工具 | 权限 | 关键参数 | 关键结果与约束 |
|---|---|---|---|
| `sync_status` | 云同步 / D / 否 | 无 | 后端类型、是否配置、最近 revision、是否有本地脏数据和秘密存在标记。不返回 token、密码、远端 URL 或受保护引用。 |
| `sync_pull_preview` | 云同步 / R / 否 | `selection.sections?`、`conflict_strategy?` | 下载并构造结构化预览，返回客户端私有、十分钟有效且只可消费一次的 `sync_plan_ref`、分区和冲突摘要。凭据引用在预览前剥离。 |
| `sync_publish_preview` | 云同步 / R / 否 | `selection.sections?`、`force?` | 生成本地上传预检、脏分区、冲突和预期远端 revision。返回与 pull 相同生命周期的 `sync_plan_ref`。 |
| `sync_apply_plan` | 云同步 / X / 必须 | `sync_plan_ref` | 应用已预览的 pull 或 publish 计划。再次比较完整本地状态和远端 revision/etag/content hash，失配即拒绝。只有能精确恢复的本地 pull 分区返回 `undo_ref`。publish 不可撤销。 |
| `sync_restore` | 云同步 / X / 必须 | `undo_ref` | 在本地状态仍等于 apply 后快照时恢复严格 checkpoint。句柄绑定客户端、十五分钟过期且只可消费一次。云端发布和不可恢复的密钥删除不提供此句柄。`mcp_revert` 是保持相同工具组与检查的通用入口。 |
| `addons_list` | 插件读取 / D / 否 | `include_disabled?` | 插件引用、ID、版本、运行时种类、启用状态、申请的能力、是否需审查权限，以及扩展内容摘要。 |
| `addons_install` | 插件管理 + 传输数据 / X / 必须 | `artifact_ref`、`expected_identity`、`checksum`、`replace_existing?` | 从客户端私有 artifact 安装 ZIP，校验 SHA-256 和清单中的插件身份，安装完成后同步返回插件信息。不执行客户端提供的任意命令。撤权发生在工作线程启动前会取消。原子文件替换已经开始时会完成磁盘一致性收尾，但不会在撤权后启动插件运行时或返回成功。 |
| `addons_set_enabled` | 插件管理 / X / 必须 | `addon_ref`、`enabled` | 启用或禁用，重新核对所需权限并返回状态。 |
| `addons_remove` | 插件管理 / X / 必须 | `addon_ref`、`retain_settings?` | 卸载插件，选择保留或删除其设置。绝不调用插件自定义 RPC。 |
| `quickcommands_list` | 快速命令读取 / R / 否 | `query?` | 名称、描述、分类、主机匹配规则、适用协议、参数个数、确认策略、风险分类和整个存储 revision。不返回命令正文。 |
| `quickcommands_describe` | 快速命令正文读取 / R / 否 | `quickcommand_ref` | 在独立正文读取组下返回保存的精确命令、元数据和当前存储 revision。 |
| `quickcommands_save` | 快速命令管理 / X / 必须 | `quickcommand_ref?`、`name`、`command`、`category`、`description?`、`host_pattern?`、`host_patterns?`、`parameters?`、`protocols?`、`confirmation?`、`expected_revision` | 新建或更新命令及参数定义、适用协议、主机匹配规则和确认策略。返回 `quickcommand_ref` 和新版本。保存不会执行命令。 |
| `quickcommands_remove` | 快速命令管理 / X / 必须 | `quickcommand_ref`、`expected_revision` | 在 store revision 匹配时删除保存命令并刷新应用状态。不返回撤销句柄。 |
| `quickcommands_run` | 快速命令执行 / X / 按需 | `quickcommand_ref`、`node_ref`、`expected_revision`、`arguments?` | 校验版本、目标与参数后展开命令。按需模式展示并执行同一份展开结果。标记为始终确认的命令即使只读也会询问。免审模式直接执行。 |
| `recordings_control` | 录制控制 / X / 仅 `start` 必须 | 严格 tagged action：`start {terminal_ref,title?,capture_input?}`，或 `pause/resume/stop {recording_ref}` | 返回 `recording_ref`、状态和时长。仅录制输出，拒绝 `capture_input=true`。录制可能包含敏感终端文本，默认不公开。 |
| `recordings_status` | 录制控制 / D / 否 | `target` 严格为 `{kind:"recording",recording_ref}` 或 `{kind:"terminal",terminal_ref}` | 状态、时长、尺寸、事件数、是否由当前客户端管理、是否可读取正文及截断状态，不含事件正文。 |
| `recordings_search` | 录制内容 / R / 否 | `recording_ref`、`query`、`limit?` | 有界时间点与片段。内容按终端敏感读取策略处理。 |
| `recordings_export` | 录制内容 + 传输数据 / X / 必须 | `recording_ref`、`format:"asciicast_v2"`、`name?` | 将已停止的录制导出为 asciicast 格式的 `artifact_ref`。不接受任意路径，确认页明确该记录可能含凭据或业务数据。 |

## 5. 授权、确认和审计策略

### 5.1 工具组默认值

**设置页创建新客户端时会启用当前全部可选工具组。** 新建表单默认选择普通模式（按需确认），默认不包含用户手动打开的终端。把凭据交给客户端前，可逐项关闭不需要的组。`basic` 始终启用，其余权限按实际工具组清单持久化。完全权限模式（免审）与普通模式使用同一套工具组设置。

目录和详情、会话与输入、录制控制和内容、文件读取和写入、远程桌面画面和控制等均可分开授权。工具组列表以 `mcp_catalog` 为准。访问已有资源还需要相应的客户端句柄。例如借用手动终端须启用终端观察组及手动终端范围。IDE 工作区须从客户端自己的 SFTP 根派生。

按需模式下，`mcp_request_access` 可以请求用户批准额外工具组。免审模式下，新增工具组必须由用户在设置中启用。客户端可用 `mcp_revoke_access` 关闭自己的可选组。

### 5.2 哪些行为需要动作确认

按需模式根据工具和参数决定是否询问。直接执行的例子包括状态查询、在已取得的节点上打开终端，以及不指定工作目录、符合诊断命令规则的 `pwd`、`ls -la`。终端原始输入不使用诊断命令规则。已保存的快速命令先按目标和参数展开，再检查命令及其确认策略。

需要询问的例子包括连接或断开节点、修改配置或凭据、终端输入与控制、文件写入或删除、上传、下载到本机路径、修改转发、桌面键鼠输入、写远端剪贴板、修改插件、应用云同步计划，以及开始或导出录制。具体条件见第 4 节各工具。

免审模式跳过已启用工具组的一般动作确认。**打开动态发现目标，或向借用终端、动态发现终端发送输入或中断，在两种模式下都需要应用内确认。** 批准不会替代工具组、应用锁、对象所有权或当前输入状态检查。

### 5.3 审计记录

`mcp_audit_search` 需要 `audit_read`，从最多 2,048 条记录的进程内日志中查询本客户端的记录。返回字段为 `audit_ref`、时间、工具名、目标摘要的 SHA-256、授权路径和结果状态。目标摘要由工具构造。查询不会返回原摘要、客户端标识、原始输入、命令或内容。

这份日志记载进入产品工具执行路径的结果，等待应用批准时也记载受理状态。基础目录查询、HTTP 认证失败、协议解析错误等不会逐项出现在其中。它与应用的审计存储分开。应用审计已接入 MCP 操作的授权决定和完成结果，并在对应审计上下文中记录客户端创建、停用、轮换、权限变更等安全事件。`mcp_audit_search` 不提供跨客户端或应用审计库查询。

## 6. 数据与秘密规则

- 连接目录、详情、节点和桌面工具返回各自的公开字段。公网或内网端点、用户名等连接详情受单独授权。资源身份使用公开句柄，工具结果不提供底层传输对象、密钥串账户或内部节点标识。
- `credentials_status` 只报告槽位元数据和凭据是否存在。`credentials_store` 将新值移入零化容器并交给受保护的连接存储。`credentials_forget` 可删除指定槽。保存连接的公开配置不接受内嵌密码或私钥，使用已有凭据进行认证不会将其值返回给客户端。
- 终端、文件、录制、远程桌面画面和剪贴板的授权可以返回用户请求的实际内容，其中可能含敏感数据。按各工具的大小边界、读取权限和资源作用域交付。冻结的终端历史使用有期限的进程内快照，二进制临时内容使用客户端私有、有大小和期限限制的 artifact。
- MCP 查询审计保存工具构造的目标摘要哈希。命令或终端输入正文、文件正文、剪贴板、截图像素和凭据值不属于其返回字段。应用内确认界面可以展示执行所需的命令或路径，终端输入确认只展示类型、长度和回车意图。

<a id="public-mcp-terminals-and-discovery"></a>

## 7. 已打开的终端和动态发现主机

### 7.1 读取原窗格里的报错

1. 调用 `terminals_browse`，按安全显示名、窗口、标签和分屏位置确定目标。同名的窗格各有自己的 `terminal_ref`。读取、搜索和定向输入均不会切换焦点或重新登录。
2. 报错在视口内时调用 `terminals_read`。报错已滚出视口且知道关键字时，调用 `terminals_find`，指定 `buffer: "primary"` 和 `context_lines`，可从保留的主屏历史中取得最近命中及邻行。
3. 需要全文时，用 `terminals_history` 冻结所选范围并翻页。单份快照超过 16 MiB 时返回 `snapshot_too_large`，减小每页大小不会缩小快照。没有搜索结果并不能证明报错已被清除，历史缺口也不能确定具体丢失了哪一行。

### 7.2 借用手动打开的终端

客户端的终端范围默认为自建终端。用户在 OxideTerm 为该客户端启用“包含我手动打开的终端”后，具有终端观察权限的客户端也能读取手动窗格中已保留的输出，包括借用前的历史。该设置同时适用于保存连接和动态发现连接，无需逐标签授权。用户从发现目录手动打开的插件 PTY 也在范围内。插件自行发起或由后台打开的窗格、其他客户端的终端和录制回放不属于手动终端。

借用引用绑定客户端、窗格和后端实例。改名、移动窗格或分离窗口不影响定位。关闭窗格、替换后端、缩小客户端范围或撤销观察权限会使借用引用失效。同一客户端重复浏览可复用有效引用，各客户端独立借用。释放借用引用会清理其快照、游标、输入标识和待发动作，保留原窗格及其他客户端的引用。借用不占新建终端配额，也不授予节点租约。

借用引用支持状态、视口读取、字面搜索、历史快照和释放。仅本地 PTY、SSH 和 Telnet 窗格在授予终端输入权限后支持输入与中断。借用的 Mosh、ET、串口、BLE 和容器窗格仅供观察。缩放、关闭、终止进程、串口控制和录制均不对借用引用开放。`terminals_state` 按引用来源和客户端权限返回能力。

只有 `terminals_read` 返回可交互终端实时视口（`display_offset = 0`）的正文时，才签发 `input_state`。终端退出后仍可读取保留的最后一屏，不能取得或使用输入标识。历史视口、快照及 `unchanged` 响应均不会刷新标识。已接受的输入（含无回显输入）、可识别的特权提示变化、主备屏切换或后端替换会使原标识失效，普通日志输出不会。标识失效时，客户端须省略 `cursor` 重读实时屏，重新核对目标后再请求输入。

向借用或动态发现终端输入或中断，两种批准模式均需本次应用内确认。借用终端还会在请求和实际投递时校验 `input_state`。本地 PTY、SSH 和 Telnet 在开始写入前复核交互状态，每次续写前检查取消状态。部分投递与未投递会返回不同的错误。已写出的字节无法撤回。响应不表示远端命令执行成功。撤销后重新授权不能恢复旧审批。自建终端重连可保留引用，重连前的搜索、历史读取和输入审批均不能据此切换到新后端。

### 7.3 从发现目录打开新终端

1. **搜索。** 用 `connections_browse` 指定 `origin: "discovered"` 或 `"all"`。发现项按公开显示名、来源和分组匹配。各显示字段隐藏可识别的凭据和 URI，并限制在 128 个 UTF-8 字节以内。每个目标最多公开 16 条分组路径，每条最多 8 段。搜索仅匹配这些显示值，忽略首尾空白和大小写。来源状态区分加载中、就绪、失败和不可用，并说明是否有完整快照。搜索不会登录主机。发现项在打开前没有已知传输类型，指定非空 `connection_types` 会排除这些项。
2. **分页和选定目标。** 显式指定 `origin` 时，匹配项按固定顺序共同分页，默认每页 200 项，最多 500 项。游标绑定客户端与筛选条件。结果集或匹配目标实例改变导致游标失效时，需重新查询。每页只为本页发现项签发 `target_ref`。目标被替换、删除后用同一 ID 重建或来源失效时，原引用不能用于打开。无关项刷新不撤销该目标引用，发现缓存淘汰也不影响已保存连接的引用。
3. **打开与认证。** 将 `target_ref` 传给 `terminals_open` 的 `discovery` 来源。两种批准模式都需用户在应用内确认。账号选择、主机密钥核验和认证由 OxideTerm 与提供方处理。所需窗口正忙时，本次操作失败，可在窗口空闲后重试。原有表单、草稿和焦点保持不变。插件 PTY 需要 `terminal_session`，原生 SSH 在握手前还会检查 `node_session`。
4. **查询结果。** 请求受理后返回 `operation_ref`。用 `mcp_operation` 查询同一次打开，等待上限为 5 分钟，查询不续期。原生 SSH 在远端确认 PTY 和 shell 请求且终端通道交给对应窗格后返回 `terminal_ref`。插件 PTY 在进程已启动且窗格可访问时返回，终端内可能仍显示提供方的登录提示。打开请求响应丢失时不应自动重发。具有观察权限的客户端可浏览自建终端核对结果。
5. **取消和失效。** 成功交付前取消、到期、锁屏、撤权、关闭发起窗口或销毁工作区会停止打开并清理本次资源。操作已结束时，取消请求返回 `cancel_requested: false`。用 `mcp_operation` 可查询原终态，成功的操作始终返回同一个终端引用。终态记录保留 15 分钟，到期不关闭终端。撤权后不能用原操作引用领取结果。只撤销节点会话权限时，无关的插件 PTY 和手动窗格不受影响。

动态发现打开只交付终端。发现目标不写入保存连接库，打开结果不包含 `node_ref`，也不自动授予 SFTP 或端口转发权限。
