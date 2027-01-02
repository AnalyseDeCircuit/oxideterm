# 运行时所有权

[English](../runtime-ownership.md)

先确定要改变哪个对象的生命周期。已保存的配置描述连接方式；`NodeId` 标识逻辑路由；连接 ID 标识实际的 SSH 传输；终端会话标识一个通道消费者。窗格和窗口仅用于显示会话。关闭或移动窗格时，不得断开仍被 SFTP、转发、IDE 或跳板子节点使用的节点。

## 从连接找到运行时所有者

| 资源 | 所有者与入口 | 释放或替换 |
| --- | --- | --- |
| 已认证的传输与已注册的消费者 | [`SshConnectionRegistry`](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs)保存实际连接及消费者租约。[`NodeRouter`](../../../crates/connection/oxideterm-ssh/src/router/node_router.rs)将逻辑路由解析到当前传输；[路由事件](../../../crates/connection/oxideterm-ssh/src/router/events.rs)发布节点状态。 | 释放对应的消费者。显式断开会终止路由；保活与空闲清理由注册表策略决定。 |
| 节点初始化、探测与重连 | 共享注册表和路由器在 [`root/init.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs) 中组装。[`WorkspaceRuntimeEntity`](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs)负责运行中的探测、重试、宽限期任务和重连恢复。 | 取消受影响节点或子树上的任务。应用任务结果前核对任务标识；过期任务不得绑定替换后的对象。 |
| 终端通道 | [标签页创建逻辑](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/create.rs)使用已映射的节点；[SSH PTY 后台任务](ssh-terminal-parsing.md)持有自己的通道和租约。 | 关闭窗格会结束对应的终端会话并释放租约。有隔离要求时，可以使用专用连接而不使用共享路由。 |
| SFTP 浏览与传输 | [工作区 SFTP 桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/sftp.rs)和 [SFTP 浏览器](../../../crates/transfer/oxideterm-gpui-sftp/src/browser.rs)使用基于节点的 SFTP。`NodeRouter::acquire_sftp` 返回带独立租约的路由会话；传输会话通过另一条路径获取。 | 共享通道的就绪状态有自己的世代标识和事件。显式断开节点时，先撤销 SFTP，再发布断开状态；链路丢失时可以保留逻辑状态，用于重连。 |
| 端口转发与独立 SSH 隧道 | [转发运行时服务](../../../crates/connection/oxideterm-forwarding/src/service.rs)和[转发管理器](../../../crates/connection/oxideterm-forwarding/src/manager.rs)负责监听器与通道桥接。[独立隧道入口](../../../crates/app/oxideterm-gpui-app/src/workspace/ssh_tunnels.rs)获取不依赖终端的隧道消费者。 | 停止相应规则或隧道，或关闭所属节点或应用。主窗口的标签页状态不决定转发的生命周期。 |
| 跳板子节点 | 注册表记录父连接 ID；路由器跟踪逻辑拓扑。 | 只要子节点的路由使用父传输，就保留对它的依赖。级联重连和断开按记录的标识处理，不按主机名处理。 |
| 远程桌面 | [远程桌面会话与后台任务](remote-desktop.md)持有辅助进程，以及已配置的 SSH 网关租约。 | 关闭或重连查看器时，不断开无关的 SSH 消费者。移到独立窗口只改变会话的挂载位置，所有者不变。隐藏标签页会暂停帧投递但保持辅助进程存活；关闭和销毁时会释放已停用的 GPU 帧纹理与图像（`take_retired_textures` / `take_retired_images`）。 |
| SQLite 与插件数据库 | 内置 SQLite 通过 [`workspace/sqlite.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/sqlite.rs) 挂载到 [`oxideterm-gpui-database`](../../../crates/database/oxideterm-gpui-database/src/session.rs) 和与引擎无关的 [`oxideterm-db-core`](../../../crates/database/oxideterm-db-core/src/backend.rs)（后者同时通过 SFTP `SnapshotDir` 支持本地与 SFTP 的只读 SQLite 预览）。数据库插件在绑定到单个插件进程世代的 `db.*` 协议上运行 [`PluginDatabaseBackend`](../../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs)，并由宿主在 [`plugin_connections/runtime.rs`](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_connections/runtime.rs) 中基于非敏感路由字段管理临时 SSH 端口转发隧道租约。 | 关闭或销毁会话时发送 `db.disconnect`、取消运行中的查询、擦除 `SensitiveJson` 凭据，并仅释放一次临时 SSH 隧道租约。关闭数据库工作台不会断开共用同一跳板或堡垒节点的无关 SSH 消费者。 |
| 插件分阶段升级 | [插件安装](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity/install.rs)与[注册表暂存](../../../crates/plugin/oxideterm-plugin-registry/src/install.rs)在修改已安装文件前先校验暂存的原生包。 | 升级时先暂存并校验，再停用匹配的运行中辅助程序（`retire_x11_for_install`、`RemoteDesktopWorkspaceEntity::stop_plugins`、`MoshPluginSessions`、`retire_security_key`），并在非 UI 线程上等待停用后台任务句柄结束，然后才替换磁盘上的可执行文件。 |
| Mosh | [`MoshPluginSessions`](../../../crates/connection/oxideterm-mosh/src/session.rs)在 SSH 引导前注册会话；引导消费者在 UDP 引擎启动前释放。 | 停用插件时，阻止创建新会话，取消启动中的会话和运行中的引擎，等租约释放后再替换插件包。 |
| WSL 图形 | [`WslGraphicsState`](../../../crates/terminal/oxideterm-wsl-graphics/src/session.rs)负责 VNC 和桌面或应用进程；查看器连接 VNC。 | 重连使用原有会话；停止会话或退出应用时终止后端进程。 |
| 主机工具 | [`HostToolsEntity`](../../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs)负责所选连接和视图状态。[生命周期管理](../../../crates/connection/oxideterm-gpui-host-tools/src/lifecycle.rs)根据页面可见性采样；[结果投递](../../../crates/connection/oxideterm-gpui-host-tools/src/delivery.rs)将快照与必须可靠送达的结果分开。 | 隐藏界面可以停止采样，但不得丢弃已提交操作的结果。[窗口桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/root/host_tools.rs)处理需要标签页或窗口的请求。 |

功能需要 SSH 时，通过路由器解析节点，获取所需的 `ConnectionConsumer` 或租约。查找节点上的第一个终端会把界面上的窗格误当成使用连接的依据；没有打开终端时，这种方式也无法工作。获取失败时，不要另开不受管理的 SSH 传输来绕过失败。终端、SFTP 和转发数据应分别沿各自所有者的路径流转。

### 区分关闭消费者、链路丢失与断开节点

这三种状态转换各有处理方式：

1. **关闭消费者：** 取消其任务、关闭其通道或监听器并释放租约。其他消费者保持连接。
2. **传输丢失：** 将注册表或路由器事件传入运行时。运行时负责探测、重试和消费者恢复；页面渲染类型化的状态，不再另起一套重试循环。
3. **显式断开、协同移除或关闭：** 停止受影响的任务和依赖该节点的子路由。在旧结果更新路由前使其失效。协同执行的**断开并移除**（[`tabs/navigation.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/navigation.rs) 中的 `disconnect_and_remove_ssh_node` 与 [`standalone_connections.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/standalone_connections.rs) 中的 `disconnect_and_remove_standalone_connection`）会一并回收活动标签页、消费者与待定连接尝试；删除已保存的控制台配置（[`terminal_command_bar/history.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/terminal_command_bar/history.rs) 中的 `delete_saved_console_profile`）会同步停用对应的历史记录作用域。关闭终端会话时还会取消尚未执行的延迟触发器快捷命令（[`terminal_triggers_runtime.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/terminal_triggers_runtime.rs) 中的 `cancel_terminal_trigger_quick_command`），避免延迟自动化误发到已关闭或替换后的窗格。若启动仅部分成功，释放未能进入活动状态的新消费者、任务和待处理的 UI 状态。认证被拒、主机密钥被拒或操作取消时，不安排新的全局重连。

任务若会在当前调用结束后继续运行，应把句柄放在其生命周期负责终止任务的对象上。保留取消路径并处理迟到结果；关闭对话框或丢弃一次性运行时并不等于清理。见[后端会话不变量](../../SYSTEM_INVARIANTS.md#backend-sessions)。

## 由 IDE 界面持有文件访问权限

[工作区 IDE 注册表](../../../crates/app/oxideterm-gpui-app/src/workspace/ide.rs)将内容标签页映射到 `IdeSurface` 实体。[界面生命周期](../../../crates/editor/oxideterm-gpui-ide/src/surface/lifecycle.rs)负责项目状态和后台任务的生命周期；[IDE FS](../../../crates/editor/oxideterm-ide-fs/src/lib.rs)提供文件后端。本地文件、基于节点的文件和由终端转换而来的 IDE 共享编辑器与文件操作流程，但各自的文件访问权限不同：

- 本地界面通过[本地文件访问](../../../crates/editor/oxideterm-ide-fs/src/local.rs)读写。节点界面有独立的 IDE 消费者，使用[基于节点的 SFTP](../../../crates/editor/oxideterm-ide-fs/src/node_sftp.rs)或选定的文件代理后端。隐藏界面时，停止依赖可见性的监视和采样，保留缓冲区与租约。
- [由终端转换而来的界面](../../../crates/app/oxideterm-gpui-app/src/workspace/ide/shell_ide.rs)保留已选 Shell 的绑定关系，包括用户、容器和目录。不要用节点 SFTP 替换该绑定，也不要将它纳入节点 IDE 的重连快照。该界面有自己的返回终端流程。
- [保存完成事件](../../../crates/editor/oxideterm-gpui-ide/src/surface/editor_actions.rs)确认已提交的文本及修订号和预期文件版本。提交之后的新编辑仍标为未保存；失败时，待处理的关闭操作继续等待。重连快照恢复项目和内存中的编辑器状态，不会补做远端写入；本地更新且未保存的文本优先于快照文本。

## 页面、窗格与窗口挂载

[工作区模型](../../../crates/foundation/oxideterm-workspace/src/lib.rs)区分关联 `TerminalSessionId` 的 `PaneNode::Leaf`、关联内容 `TabId` 的 `PaneNode::Page`，以及为各子项记录尺寸比例的组。[`WorkspaceTabHostEntity`](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs)管理这些对应关系：

| 标识 | 操作需要什么时使用 |
| --- | --- |
| 内容 `TabId` | 页面描述及功能状态，包括置于组合工作区标签页中的页面 |
| 容器 `TabId` | 顶层布局或标签栏选中项 |
| `PaneId` | 分屏几何、焦点或挂载于该处的视图 |
| `TerminalSessionId` | 活动的终端通道及其消费者 |
| `TabMountId` 和窗口标识 | 当前有效的独立窗口挂载与回调 |

- 根据需要用 `container_tab_id`、`focused_page_id` 和 `focus_content_page` 解析嵌入页面。重新打开单实例页面会聚焦其内容，即使它位于独立窗口。根级对话框也会解析当前聚焦的内容页；见[产品界面](gpui-product-ui.md)。
- 拆分、组合与平铺在修改布局树或会话位置前检查 `MAX_PANES_PER_TAB`（16）。[分屏拖放处理](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/split_drop.rs)确定实际落点。组只剩一个页面时，显示标题取自该页面。
- [分离窗口](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/detach.rs)先预留挂载，再创建窗口，随后提交或回滚预留。释放回调必须匹配当前挂载，避免旧窗口关闭新窗口。
- [标签页范围](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/scope.rs)过滤可见列表，不移动或关闭资源。窗口范围、页面归属和工具中所选连接是三项不同的输入。导航与批量标签页操作使用同一份可见列表。
- [启动工作区布局恢复](../../../crates/app/oxideterm-gpui-app/src/workspace/workspace_layout.rs)通过 [`layout_persistence.rs`](../../../crates/foundation/oxideterm-workspace/src/layout_persistence.rs) 以及按世代校验的串行 `LayoutWriter`，将非敏感布局元数据（标签页顺序、分屏树与比例、活动标签页、环境配色、本地当前目录与连接引用，不含任何凭据）持久化到 `workspaces/last_layout.json`。在 `StartupWorkspaceRestoreMode`（`Off`、`Restore tab layout` 或 `Restore and reconnect`）下，本地标签页和纯本地分屏会自动重新打开，远端标签页则挂载为带需认证提示的恢复占位标签页（`PendingRestoredTab`），按需或经非交互式自动重连准入恢复；活动会话中的**全部重连**使用同一套启动路径，不会将连接所有权转移给布局存储。

## 在发生变化的边界诊断

如果关闭一个终端会中断 SFTP 或转发，按同一个连接 ID 核对消费者的获取与释放。保持 SFTP 或转发运行，关闭最后一个无关终端，检查它仍能传输数据。再断开所属节点，确认传输停止。对于跳板链，检查记录的父连接依赖和级联顺序。对于拖放到独立窗口的操作，分别确认两个窗格保留各自标识，以及过期的窗口回调不能释放新挂载。

针对受影响行为使用[路由器生命周期用例](../../../crates/connection/oxideterm-ssh/src/router/tests.rs)、[使用真实回环传输的转发夹具](../../../crates/connection/oxideterm-forwarding/tests/ssh_forwarding_e2e.rs)或[验证矩阵](verification.md)。仅断言布局正确，无法证明后端仍可用。
