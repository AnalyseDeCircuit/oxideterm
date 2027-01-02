# Crate 职责一览

[English](../crate-map.md)

在[工作区清单](../../../Cargo.toml)中确认包名、工作区成员和依赖来源。`oxideterm-gpui-app` 是默认构建成员，新代码应按职责归入对应的 crate。

## 按业务领域找包

从 `crates/<领域>/<包名>` 开始找。同一功能的界面和后端放在同一目录下，仍然独立编译。例如，`transfer/` 同时包含 `oxideterm-gpui-sftp` 和 `oxideterm-sftp`。只检查界面包时，在仓库根目录执行 `cargo check -p oxideterm-gpui-sftp`。

| `crates/` 下的目录 | 内容 |
| --- | --- |
| `app/`、`ui/` | 桌面、浏览器和 CLI 入口；共用外壳、控件、主题和渲染策略 |
| `terminal/`、`connection/`、`transfer/`、`desktop/` | 终端内核与工具、连接与转发、文件与传输、远程桌面 |
| `editor/`、`database/`、`ai/`、`plugin/` | 编辑器与 IDE、SQLite 与插件数据库工作台、AI 与 MCP、插件运行时与管理 |
| `security/`、`settings/`、`media/`、`foundation/` | 凭据与审计、设置与同步、媒体、公共基础设施 |
| `vendor/`、`gpui/`、`fernomade/` | 自行维护的 russh-sftp 和 suppaftp 分支；GPUI 和 Fernomade 保留各自的目录结构 |

在根清单登记工作区成员及内部依赖路径。调用方用 `workspace = true` 继承依赖，并在使用处保留平台条件、可选依赖标记和 feature 选择。

## 把新行为放到负责它的 crate 中

| 改动 | 归属 |
| --- | --- |
| 校验、存储、协议处理，或不依赖窗口的服务 | 不依赖 GPUI 的 `oxideterm-*` 领域 crate。状态转换和后台任务与它们操作的数据放在一起。 |
| 独立的页面、面板、编辑器或对话框 | 现有或新建的 `oxideterm-gpui-*` 功能 crate。它负责实体、草稿、列表和缓存状态、`impl Render` 以及局部 `cx.notify()`。把相关视图句柄收拢在一起，不要每个对话框都在 `WorkspaceApp` 中加一个字段。 |
| 可复用的控件，或多个宿主共用的工作区交互 | 控件放在 [GPUI 界面基础组件](../../../crates/ui/oxideterm-gpui-ui/src)中；窗口外框、标签页、分屏交互、快捷键和共享工作区界面放在 [GPUI 外壳](../../../crates/ui/oxideterm-gpui-shell/src)中。 |
| 原生窗口操作、新挂载点、焦点或 IME 路由、全局快捷键、运行时绑定 | [桌面工作区](../../../crates/app/oxideterm-gpui-app/src/workspace)。这里负责调度窗口、标签页和窗格，持有活动节点和会话注册表，以及职责明确的 `HostBridge` 或窗口请求适配器。 |

功能 crate 不依赖 `oxideterm-gpui-app`。将功能实体作为视图挂载，跨层传入宿主服务或传递类型化请求。不要在[根视图初始化](../../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs)中用 `cx.observe(..., |_, _, cx| cx.notify())` 把功能更新扩成整窗重绘。先读完类似交互的实现；参阅 [GPUI 产品界面](gpui-product-ui.md)和 [crate 职责指南](../../../.agents/skills/split-crate-by-responsibility/SKILL.md)。

部分桌面集成仍在应用 crate 中，包括[插件管理](../../../crates/app/oxideterm-gpui-app/src/workspace/plugin_manager.rs)及部分[设置](../../../crates/app/oxideterm-gpui-app/src/workspace/settings)。排查时可从这些源码入口开始，但不要照此在根实体中新增功能状态。

## 宿主入口

- **桌面端：**[应用启动](../../../crates/app/oxideterm-gpui-app/src/main.rs)挂载[原生工作区窗口](../../../crates/app/oxideterm-gpui-app/src/workspace/window_shell.rs)。[标签页状态](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs)跟踪页面、窗格和窗口挂载。[工作区模型](../../../crates/foundation/oxideterm-workspace/src/lib.rs)定义 `TabKind` 和 `PaneNode`，[共享外壳](../../../crates/ui/oxideterm-gpui-shell/src/panes.rs)渲染分屏树。
- **浏览器端：**[启动入口](../../../crates/app/oxideterm-gpui-web/src/boot.rs)通过[平台选择](../../../crates/ui/oxideterm-gpui-platform/src/lib.rs)挂载浏览器[工作区宿主](../../../crates/app/oxideterm-gpui-web/src/host.rs)。没有网关 URL 时进入 Demo；有网关时使用 [WSS 消息适配器](../../../crates/app/oxideterm-gpui-web/src/transport.rs)。浏览器授权的本地目录与 [BLE](../../../crates/app/oxideterm-gpui-web/src/ble.rs)不依赖该套接字。即使共用视图，宿主提供的服务也可能不同。
- **框架：**[GPUI 第三方依赖维护](gpui.md)说明了本地修改的核心、平台和渲染包，以及 Linux XIM crate。产品行为应从所属的产品层开始排查。工作区清单中的 `russh` 补丁指向外部 Git 修订；[`russh-sftp`](../../../crates/vendor/russh-sftp) 是本地工作区包。[终端引擎](../../../crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)与 [Fernomade](../../../crates/fernomade/state/UPSTREAM.md) 共用字节解析器。

## 从视图追到所属服务

| 范围 | 功能或宿主入口 | 领域归属与边界 |
| --- | --- | --- |
| 终端输入、选择与绘制 | [共享终端画布](../../../crates/terminal/oxideterm-gpui-terminal-view/src)、[桌面画布适配器](../../../crates/terminal/oxideterm-gpui-terminal/src/terminal_view.rs)、[Web 会话分派](../../../crates/app/oxideterm-gpui-web/src/terminal.rs) | [原生终端会话](../../../crates/terminal/oxideterm-terminal/src)负责[原生 PTY](../../../crates/terminal/oxideterm-pty/src) 调度和会话投递。[引擎](../../../crates/terminal/oxideterm-terminal-engine)、[模拟器](../../../crates/terminal/oxideterm-terminal-emulator/src)、[终端模型](../../../crates/terminal/oxideterm-terminal-model/src)、[网格](../../../crates/terminal/oxideterm-terminal-engine/core/src/grid)和[图形](../../../crates/terminal/oxideterm-terminal-graphics/src)负责解析器状态、快照和图像协议状态，不管理窗格。 |
| SSH、跳板机和重连 | [运行时实体](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs)、[终端创建](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/create.rs) | [SSH](../../../crates/connection/oxideterm-ssh/src)管理节点路由、会话注册表、已认证连接和通道。[SSH 启动](../../../crates/connection/oxideterm-ssh-launch/src)、[连接](../../../crates/connection/oxideterm-connections/src)和[网络代理](../../../crates/connection/oxideterm-network-proxy/src)分别负责启动、目录和路由契约。 |
| SFTP、文件管理器和转发 | [SFTP 视图](../../../crates/transfer/oxideterm-gpui-sftp/src)、[文件管理器](../../../crates/transfer/oxideterm-gpui-file-manager/src)、[转发界面](../../../crates/connection/oxideterm-gpui-forwards/src) | [SFTP](../../../crates/transfer/oxideterm-sftp/src)、[本地文件](../../../crates/transfer/oxideterm-local-files/src)、[FTP](../../../crates/transfer/oxideterm-ftp/src)和[转发](../../../crates/connection/oxideterm-forwarding/src)负责文件和传输行为。[`ForwardingRuntimeService`](../../../crates/connection/oxideterm-forwarding/src/service.rs)独立于页面挂载，持续持有监听器和 SSH 消费者绑定。 |
| IDE 和共享编辑器 | [IDE 界面](../../../crates/editor/oxideterm-gpui-ide/src/surface.rs)、[桌面 IDE 适配器](../../../crates/app/oxideterm-gpui-app/src/workspace/ide.rs)、[共享编辑器](../../../crates/editor/oxideterm-gpui-editor/src) | [IDE 核心](../../../crates/editor/oxideterm-ide-core/src)负责项目状态和文件系统契约，[IDE 文件系统](../../../crates/editor/oxideterm-ide-fs/src)绑定本地和远端后端。[编辑器核心](../../../crates/editor/oxideterm-editor-core/src)管理文本和光标，[编辑器语法](../../../crates/editor/oxideterm-editor-syntax/src)负责语法处理。 |
| 数据库工作台与 `db.*` 插件驱动 | [数据库工作台界面](../../../crates/database/oxideterm-gpui-database/src/lib.rs)、[虚拟化 DataGrid](../../../crates/ui/oxideterm-gpui-datagrid/src/lib.rs)、[SQLite 工作区桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/sqlite.rs)、[插件数据库桥接](../../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs) | [数据库核心](../../../crates/database/oxideterm-db-core/src/lib.rs)定义引擎无关的 `DatabaseBackend` 契约、值类型、查询、变更和能力；[SQLite 引擎](../../../crates/database/oxideterm-sqlite/src/lib.rs)负责 `rusqlite` 连接、结构自省、暂存事务编辑、ER 图布局、图表以及导入导出。外部驱动在[连接清单](../../../crates/plugin/oxideterm-plugin-manifest/src/connection.rs)中选择 `workbench: "database"`，通过 `PluginDatabaseBackend` 经 `db.*` 协议接入，并由宿主管理临时 SSH 隧道和凭据清零。 |
| 远程桌面 | [桌面工作区适配器](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop.rs)、[查看器和会话实体](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session.rs) | [远程桌面](../../../crates/desktop/oxideterm-remote-desktop/src)负责配置、提供方与辅助进程的契约和帧接收规则；[远程表面](../../../crates/desktop/oxideterm-remote-surface/src/lib.rs)负责宿主创建的共享内存映射和原生 GPU 表面传输；[PCM 音频](../../../crates/media/oxideterm-pcm-audio/src)负责原生音频 I/O。协议实现以 RDP、VNC 和 SPICE 插件在主仓库之外发布。 |
| 主机工具 | [主机工具实体](../../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs)、[宿主采集和命令边界](../../../crates/connection/oxideterm-gpui-host-tools/src/bridge.rs) | [连接监控](../../../crates/connection/oxideterm-connection-monitor/src)负责 Docker、Podman、nerdctl、WSL 容器 CLI（`wslc`）和 Redis 的命令、发现与解析。[`oxideterm-docker`](../../../crates/connection/oxideterm-docker/src)服务于单独的[独立容器连接路径](../../../crates/app/oxideterm-gpui-app/src/workspace/standalone_connections.rs)。 |
| 插件安装和发现 | [桌面插件生命周期](../../../crates/app/oxideterm-gpui-app/src/workspace/plugin_lifecycle)、[发现功能的工作区适配器](../../../crates/app/oxideterm-gpui-app/src/workspace/discovery.rs) | [清单](../../../crates/plugin/oxideterm-plugin-manifest/src)、[注册表](../../../crates/plugin/oxideterm-plugin-registry/src)、[宿主 API](../../../crates/plugin/oxideterm-plugin-host-api/src)、[进程协议](../../../crates/plugin/oxideterm-plugin-protocol/src)和 [WASM 运行时](../../../crates/plugin/oxideterm-plugin-wasm-runtime/src)各有分工。[发现](../../../crates/connection/oxideterm-discovery/src)管理发现结果目录及其来源模型，不会把发现结果自动保存为连接配置。 |
| AI、ACP 和 Public MCP | [AI 功能界面](../../../crates/ai/oxideterm-gpui-ai/src)、[Public MCP 工作区分派](../../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs) | [AI](../../../crates/ai/oxideterm-ai/src)和 [AI 任务](../../../crates/ai/oxideterm-ai-tasks/src)协调模型和任务运行；[ACP 宿主工具](../../../crates/ai/oxideterm-acp-host-tools/src)和 [Public MCP 宿主](../../../crates/ai/oxideterm-public-mcp-host/src)是不同的适配器。[Public MCP](../../../crates/ai/oxideterm-public-mcp/src)负责公共服务、授权、代理和不透明句柄。 |
| 设置、存储和同步 | [设置视图](../../../crates/settings/oxideterm-gpui-settings-view/src)、[云同步界面](../../../crates/settings/oxideterm-gpui-cloud-sync/src)、[向当前所有者投递结果](../../../crates/app/oxideterm-gpui-app/src/workspace/cloud_sync/delivery.rs) | [设置](../../../crates/settings/oxideterm-settings/src)管理持久化值，[设置模型](../../../crates/settings/oxideterm-settings-model/src)为视图提供设置模型。[凭据存储](../../../crates/security/oxideterm-secret-store/src)管理凭据；[云同步](../../../crates/settings/oxideterm-cloud-sync/src)负责同步和发布。 |
| 本地化、设计和审计 | [语言资源](../../../crates/foundation/oxideterm-i18n/locales)、[主题令牌](../../../crates/ui/oxideterm-theme/src)、[审计视图](../../../crates/security/oxideterm-gpui-audit/src) | [I18n](../../../crates/foundation/oxideterm-i18n/src)负责查找和插值；[审计](../../../crates/security/oxideterm-audit/src)与[终端录制](../../../crates/terminal/oxideterm-terminal-recording/src)各有独立的存储契约。 |

## 查找支撑 crate

### 连接配置与传输

| Crate | 职责 |
| --- | --- |
| [`oxideterm-gpui-ssh-runtime`](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/lib.rs) | [工作区节点](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/nodes.rs)维护已保存连接的索引和非敏感元数据；[运行时实体](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs)负责终端消费者登记、节点事件、探测与重连任务。 |
| [`oxideterm-session-adapter`](../../../crates/connection/oxideterm-session-adapter/src/lib.rs) | 将已保存的连接记录和设置转换为运行时配置，包括 SSH 认证、SSH/RDP 代理设置和 SFTP 会话设置。运行时需要凭据时加载已保存的值。[路由复用条件](../../../crates/connection/oxideterm-session-adapter/src/routes.rs)与[重启后的会话树重建](../../../crates/connection/oxideterm-session-adapter/src/restore.rs)不依赖 GPUI。 |
| [`oxideterm-local-command`](../../../crates/connection/oxideterm-local-command/src/lib.rs) | 执行用户编写的连接前本地命令，支持超时和取消。 |
| [`oxideterm-backend-classification`](../../../crates/foundation/oxideterm-backend-classification/src/lib.rs) | 将 I/O 错误种类和后端错误消息映射到 SSH 相关功能共用的错误类别。 |
| [`oxideterm-security-key`](../../../crates/security/oxideterm-security-key/src/lib.rs) | 实现 SSH 认证与 FIDO 提供方之间有明确边界的私有签名协议及客户端。 |
| [`oxideterm-mosh`](../../../crates/connection/oxideterm-mosh/src/lib.rs) | 经专用 SSH 连接启动 Mosh，随后管理 UDP 会话所用的插件进程。 |
| [`oxideterm-ble`](../../../crates/connection/oxideterm-ble/src/lib.rs) | 枚举原生 Bluetooth LE 适配器，发现和解析设备，并检查 GATT 服务。[终端运行时](../../../crates/terminal/oxideterm-terminal/src/session/ble.rs)管理终端会话。 |
| [`oxideterm-x11-forwarding`](../../../crates/connection/oxideterm-x11-forwarding/src/lib.rs) | 解析 X11 显示端和授权信息，处理连接建立时的认证，并将数据流桥接到本地 X 服务器。[SSH 传输](../../../crates/connection/oxideterm-ssh/src/transport/x11.rs)负责建立通道连接。 |
| [`oxideterm-wsl-graphics`](../../../crates/terminal/oxideterm-wsl-graphics/src/lib.rs) | 处理 `wsl.exe` 命令、检测 WSLg，并管理 WSL 应用和桌面会话的后端进程。 |

### 终端文本与流协议

| Crate | 职责 |
| --- | --- |
| [`oxideterm-terminal-encoding`](../../../crates/terminal/oxideterm-terminal-encoding/src/lib.rs) | 增量解码终端输出，编码输入，并检测可能的编码不匹配。 |
| [`oxideterm-terminal-unicode`](../../../crates/terminal/oxideterm-terminal-unicode/src/lib.rs) | 将终端单元格归为字素簇，在逻辑列与双向文本显示顺序之间进行双向映射。 |
| [`oxideterm-terminal-semantic`](../../../crates/terminal/oxideterm-terminal-semantic/src/lib.rs) | 校验并编译语义方案，为终端文本划分字节区间并标注角色。颜色由渲染器决定。 |
| [`oxideterm-terminal-triggers`](../../../crates/terminal/oxideterm-terminal-triggers/src/lib.rs) | 存储带版本的触发规则，在有界缓冲中扫描已解码输出，并展开匹配的操作模板。运行时负责分派操作。 |
| [`oxideterm-terminal-lens`](../../../crates/terminal/oxideterm-terminal-lens/src/lib.rs) | 将命令输出解析为结构化 Lens 文档和终端命令大纲，不执行命令也不访问宿主。 |
| [`oxideterm-user-regex`](../../../crates/foundation/oxideterm-user-regex/src/lib.rs) | 提供线性优先的用户正则匹配，支持按需启用有界 `fancy-regex` 环视/反向引用、严格的回溯/输入/捕获预算和取消控制，供 SSH 登录前序输出匹配、终端搜索和编辑器查找替换使用。 |
| [`oxideterm-environment`](../../../crates/foundation/oxideterm-environment/src/lib.rs) | 提供工作目录推断，以及对 Git、项目元数据和归档工具的本地和 SSH 探测逻辑。调用方负责执行命令。 |
| [`oxideterm-tmux`](../../../crates/terminal/oxideterm-tmux/src/lib.rs) | 解析 tmux 控制模式的事件、输出和布局，传输仍由现有 PTY 或 SSH 通道负责。 |
| [`oxideterm-modem-transfer`](../../../crates/transfer/oxideterm-modem-transfer/src/lib.rs) | 在原始终端字节流中检测并处理 X/Y/ZMODEM 传输，不直接执行文件系统 I/O。 |
| [`oxideterm-trzsz`](../../../crates/transfer/oxideterm-trzsz/src/lib.rs) | 处理 trzsz 协议传输、受保护的本地文件 I/O，并清理限定在所属对象内的传输句柄。 |

### 桌面功能与渲染

| Crate | 职责 |
| --- | --- |
| [`oxideterm-desktop-presence`](../../../crates/app/oxideterm-desktop-presence/src/lib.rs) | 管理 Windows 通知区域图标和 macOS 菜单栏状态项。应用分派窗口和菜单操作。 |
| [`oxideterm-gpui-background`](../../../crates/media/oxideterm-gpui-background/src/lib.rs) | 管理 GPUI 背景布局、静态图片缓存、预览和原生窗口内的播放。 |
| [`oxideterm-gpui-datagrid`](../../../crates/ui/oxideterm-gpui-datagrid/src/lib.rs) | 负责虚拟化数据网格、单元格选择、剪贴板顺序（`GridCopyTicket`）和列宽调整，供数据库工作台和声明式插件界面共用；排序和编辑作为类型化请求发往快照所有者。 |
| [`oxideterm-pixels`](../../../crates/media/oxideterm-pixels/src/lib.rs) | 为远程桌面和媒体管线提供跨 NEON 与 x86_64 的 SIMD 加速 4 字节打包像素转换（`SwapRedBlue`、`RgbaToOpaqueBgra`、`ForceOpaque`）。 |
| [`oxideterm-remote-surface`](../../../crates/desktop/oxideterm-remote-surface/src/lib.rs) | 负责辅助进程与桌面查看器之间由宿主创建的共享内存像素映射和原生 GPU 表面传输（Metal、D3D11、Vulkan/DMA-BUF）；帧排序、代次和像素格式仍由 `oxideterm-remote-desktop` 管理。 |
| [`oxideterm-gpui-onboarding`](../../../crates/ui/oxideterm-gpui-onboarding/src/lib.rs) | 管理首次运行视图、步骤布局与过渡，以及语言切换后的刷新。 |
| [`oxideterm-gpui-quick-commands`](../../../crates/terminal/oxideterm-gpui-quick-commands/src/lib.rs) | 管理快捷命令栏、管理器和编辑器。宿主处理终端命令执行和原生输入。 |
| [`oxideterm-render-policy`](../../../crates/ui/oxideterm-render-policy/src/lib.rs) | 根据检测到的图形能力解析渲染配置，确定画面效果、图像预算以及每次处理终端输出的上限。 |
| [`oxideterm-notification-center`](../../../crates/foundation/oxideterm-notification-center/src/lib.rs) | 管理有界的内存通知和运行时事件日志状态，包括筛选和已读状态。 |

### 存储与内容服务

| Crate | 职责 |
| --- | --- |
| [`oxideterm-app-lock`](../../../crates/security/oxideterm-app-lock/src/lib.rs) | 保存并检查工作区锁定密码的验证值，并提供平台生物识别认证。 |
| [`oxideterm-atomic-file`](../../../crates/foundation/oxideterm-atomic-file/src/lib.rs) | 提供持久的原子写入和替换，以及持久删除和目录同步。数据格式由调用方负责。 |
| [`oxideterm-db-core`](../../../crates/database/oxideterm-db-core/src/lib.rs) | 定义本地 SQLite 与插件驱动共用的引擎无关数据库工作台契约（`DatabaseBackend`、值类型、结构元数据、查询请求、变更批次和结构化错误码）。 |
| [`oxideterm-sqlite`](../../../crates/database/oxideterm-sqlite/src/lib.rs) | 不依赖 GPUI 的纯领域 SQLite 引擎，负责 `rusqlite` 连接、SQL 执行、暂存编辑、可视化 DDL、ER 图自动布局、BI 图表、搜索与对比、代码生成、片段和导入导出。 |
| [`oxideterm-gpui-database`](../../../crates/database/oxideterm-gpui-database/src/lib.rs) | 原生数据库工作台界面，负责按标签页划分的会话（`SqliteWorkbenchEntity` / `DatabaseWorkbenchEntity`）、对象树、SQL 编辑器集成、检查器、ER 图和 DBA 视图，覆盖 SQLite 和 `db.*` 插件。 |
| [`oxideterm-preview`](../../../crates/transfer/oxideterm-preview/src/lib.rs) | 管理 SFTP、本地文件管理器与 Remote IDE 共用的文件预览分类、资源生命周期和媒体后端状态。 |
| [`oxideterm-skills`](../../../crates/ai/oxideterm-skills/src/lib.rs) | 解析 Agent Skills，负责原生端技能的发现、编目和有界内容加载。 |

## 沿故障边界排查

1. 找出界定操作范围的标识：窗格、节点、文件端点、项目、桌面会话或 Public MCP 句柄。标签页标题和当前聚焦的窗格不能代替这些标识。
2. 从回调追到功能实体或宿主适配器，再追到拥有该操作的服务。修改任一端前，先找到取消路径及结果投递时的标识或版本检查。
3. 找到能验证该契约的最小检查。例如，过期的 IDE 保存结果从[保存完成处理](../../../crates/editor/oxideterm-gpui-ide/src/surface/editor_actions.rs)附近查起；过期帧从[帧队列](../../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs)附近查起。终端绘制过慢时先查[共享绘制路径](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint.rs)，不从 SSH 认证查起。

依赖方向不明确时，使用 `cargo tree -p <package>`。长时间运行的工作参阅[运行时所有权](runtime-ownership.md)；如何选择检查参阅[验证矩阵](verification.md)。
