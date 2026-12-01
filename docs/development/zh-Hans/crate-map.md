# Crate 职责一览

[English](../crate-map.md)

在[工作区清单](../../../Cargo.toml)中确认包名、工作区成员和依赖来源。`oxideterm-gpui-app` 是默认构建成员，新代码应按职责归入对应的 crate。

## 把新行为放到负责它的 crate 中

| 改动 | 归属 |
| --- | --- |
| 校验、存储、协议处理，或不依赖窗口的服务 | 不依赖 GPUI 的 `oxideterm-*` 领域 crate。状态转换和后台任务与它们操作的数据放在一起。 |
| 独立的页面、面板、编辑器或对话框 | 现有或新建的 `oxideterm-gpui-*` 功能 crate。它负责实体、草稿、列表和缓存状态、`impl Render` 以及局部 `cx.notify()`。把相关视图句柄收拢在一起，不要每个对话框都在 `WorkspaceApp` 中加一个字段。 |
| 可复用的控件，或多个宿主共用的工作区交互 | 控件放在 [GPUI 界面基础组件](../../../crates/oxideterm-gpui-ui/src)中；窗口外框、标签页、分屏交互、快捷键和共享工作区界面放在 [GPUI 外壳](../../../crates/oxideterm-gpui-shell/src)中。 |
| 原生窗口操作、新挂载点、焦点或 IME 路由、全局快捷键、运行时绑定 | [桌面工作区](../../../crates/oxideterm-gpui-app/src/workspace)。这里负责调度窗口、标签页和窗格，持有活动节点和会话注册表，以及职责明确的 `HostBridge` 或窗口请求适配器。 |

功能 crate 不依赖 `oxideterm-gpui-app`。将功能实体作为视图挂载，跨层传入宿主服务或传递类型化请求。不要在[根视图初始化](../../../crates/oxideterm-gpui-app/src/workspace/root/init.rs)中用 `cx.observe(..., |_, _, cx| cx.notify())` 把功能更新扩成整窗重绘。先读完类似交互的实现；参阅 [GPUI 产品界面](gpui-product-ui.md)和 [crate 职责指南](../../../.agents/skills/split-crate-by-responsibility/SKILL.md)。

部分桌面集成仍在应用 crate 中，包括[插件管理](../../../crates/oxideterm-gpui-app/src/workspace/plugin_manager.rs)及部分[设置](../../../crates/oxideterm-gpui-app/src/workspace/settings)。排查时可从这些源码入口开始，但不要照此在根实体中新增功能状态。

## 宿主入口

- **桌面端：**[应用启动](../../../crates/oxideterm-gpui-app/src/main.rs)挂载[原生工作区窗口](../../../crates/oxideterm-gpui-app/src/workspace/window_shell.rs)。[标签页状态](../../../crates/oxideterm-gpui-app/src/workspace/tabs/entity.rs)跟踪页面、窗格和窗口挂载。[工作区模型](../../../crates/oxideterm-workspace/src/lib.rs)定义 `TabKind` 和 `PaneNode`，[共享外壳](../../../crates/oxideterm-gpui-shell/src/panes.rs)渲染分屏树。
- **浏览器端：**[启动入口](../../../crates/oxideterm-gpui-web/src/boot.rs)通过[平台选择](../../../crates/oxideterm-gpui-platform/src/lib.rs)挂载浏览器[工作区宿主](../../../crates/oxideterm-gpui-web/src/host.rs)。没有网关 URL 时进入 Demo；有网关时使用 [WSS 消息适配器](../../../crates/oxideterm-gpui-web/src/transport.rs)。浏览器授权的本地目录与 [BLE](../../../crates/oxideterm-gpui-web/src/ble.rs)不依赖该套接字。即使共用视图，宿主提供的服务也可能不同。
- **框架：**[GPUI 第三方依赖维护](gpui-pre.md)说明了本地修改的核心、平台和渲染包，以及 Linux XIM crate。产品行为应从所属的产品层开始排查。工作区清单中的 `russh` 补丁指向外部 Git 修订；[`russh-sftp`](../../../crates/russh-sftp) 和 [`vte`](../../../crates/vte) 则是本地工作区包。

## 从视图追到所属服务

| 范围 | 功能或宿主入口 | 领域归属与边界 |
| --- | --- | --- |
| 终端输入、选择与绘制 | [共享终端画布](../../../crates/oxideterm-gpui-terminal-view/src)、[桌面画布适配器](../../../crates/oxideterm-gpui-terminal/src/terminal_view.rs)、[Web 会话分派](../../../crates/oxideterm-gpui-web/src/terminal.rs) | [原生终端会话](../../../crates/oxideterm-terminal/src)负责 PTY 和会话投递。[模拟器](../../../crates/oxideterm-terminal-emulator/src)、[终端模型](../../../crates/oxideterm-terminal-model/src)、[网格](../../../crates/alacritty-terminal/src)和[图形](../../../crates/oxideterm-terminal-graphics/src)负责解析器状态、快照和图像协议状态，不管理窗格。 |
| SSH、跳板机和重连 | [运行时实体](../../../crates/oxideterm-gpui-app/src/workspace/runtime_entity.rs)、[终端创建](../../../crates/oxideterm-gpui-app/src/workspace/tabs/create.rs) | [SSH](../../../crates/oxideterm-ssh/src)管理节点路由、会话注册表、已认证连接和通道。[SSH 启动](../../../crates/oxideterm-ssh-launch/src)、[连接](../../../crates/oxideterm-connections/src)和[网络代理](../../../crates/oxideterm-network-proxy/src)分别负责启动、目录和路由契约。 |
| SFTP、文件管理器和转发 | [SFTP 视图](../../../crates/oxideterm-gpui-sftp/src)、[文件管理器](../../../crates/oxideterm-gpui-file-manager/src)、[转发界面](../../../crates/oxideterm-gpui-forwards/src) | [SFTP](../../../crates/oxideterm-sftp/src)、[本地文件](../../../crates/oxideterm-local-files/src)、[FTP](../../../crates/oxideterm-ftp/src)和[转发](../../../crates/oxideterm-forwarding/src)负责文件和传输行为。[`ForwardingRuntimeService`](../../../crates/oxideterm-gpui-app/src/workspace/forwards/runtime_service.rs)独立于页面挂载，持续持有监听器和 SSH 消费者绑定。 |
| IDE 和共享编辑器 | [IDE 界面](../../../crates/oxideterm-gpui-ide/src/surface.rs)、[桌面 IDE 适配器](../../../crates/oxideterm-gpui-app/src/workspace/ide.rs)、[共享编辑器](../../../crates/oxideterm-gpui-editor/src) | [IDE 核心](../../../crates/oxideterm-ide-core/src)负责项目状态和文件系统契约，[IDE 文件系统](../../../crates/oxideterm-ide-fs/src)绑定本地和远端后端。[编辑器核心](../../../crates/oxideterm-editor-core/src)管理文本和光标，[编辑器语法](../../../crates/oxideterm-editor-syntax/src)负责语法处理。 |
| 远程桌面 | [桌面工作区适配器](../../../crates/oxideterm-gpui-app/src/workspace/remote_desktop.rs)、[查看器和会话实体](../../../crates/oxideterm-gpui-remote-desktop/src/session.rs) | [远程桌面](../../../crates/oxideterm-remote-desktop/src)负责配置、提供方与辅助进程的契约和帧接收规则；[PCM 音频](../../../crates/oxideterm-pcm-audio/src)负责原生音频 I/O。协议实现以 RDP、VNC 和 SPICE 插件在主仓库之外发布。 |
| 主机工具 | [主机工具实体](../../../crates/oxideterm-gpui-host-tools/src/entity.rs)、[宿主采集和命令边界](../../../crates/oxideterm-gpui-host-tools/src/bridge.rs) | [连接监控](../../../crates/oxideterm-connection-monitor/src)负责 Docker、Podman、nerdctl、WSL 容器 CLI（`wslc`）和 Redis 的命令、发现与解析。[`oxideterm-docker`](../../../crates/oxideterm-docker/src)服务于单独的[独立容器连接路径](../../../crates/oxideterm-gpui-app/src/workspace/standalone_connections.rs)。 |
| 插件安装和发现 | [桌面插件生命周期](../../../crates/oxideterm-gpui-app/src/workspace/plugin_lifecycle)、[发现功能的工作区适配器](../../../crates/oxideterm-gpui-app/src/workspace/discovery.rs) | [清单](../../../crates/oxideterm-plugin-manifest/src)、[注册表](../../../crates/oxideterm-plugin-registry/src)、[宿主 API](../../../crates/oxideterm-plugin-host-api/src)、[进程协议](../../../crates/oxideterm-plugin-protocol/src)和 [WASM 运行时](../../../crates/oxideterm-plugin-wasm-runtime/src)各有分工。[发现](../../../crates/oxideterm-discovery/src)管理发现结果目录及其来源模型，不会把发现结果自动保存为连接配置。 |
| AI、ACP 和 Public MCP | [AI 功能界面](../../../crates/oxideterm-gpui-ai/src)、[Public MCP 工作区分派](../../../crates/oxideterm-gpui-app/src/workspace/public_mcp.rs) | [AI](../../../crates/oxideterm-ai/src)和 [AI 任务](../../../crates/oxideterm-ai-tasks/src)协调模型和任务运行；[ACP 宿主工具](../../../crates/oxideterm-acp-host-tools/src)和 [Public MCP 宿主](../../../crates/oxideterm-public-mcp-host/src)是不同的适配器。[Public MCP](../../../crates/oxideterm-public-mcp/src)负责公共服务、授权、代理和不透明句柄。 |
| 设置、存储和同步 | [设置视图](../../../crates/oxideterm-gpui-settings-view/src)、[云同步界面](../../../crates/oxideterm-gpui-cloud-sync/src)、[向当前所有者投递结果](../../../crates/oxideterm-gpui-app/src/workspace/cloud_sync/delivery.rs) | [设置](../../../crates/oxideterm-settings/src)管理持久化值，[设置模型](../../../crates/oxideterm-settings-model/src)为视图提供设置模型。[凭据存储](../../../crates/oxideterm-secret-store/src)管理凭据；[云同步](../../../crates/oxideterm-cloud-sync/src)负责同步和发布。 |
| 本地化、设计和审计 | [语言资源](../../../crates/oxideterm-i18n/locales)、[主题令牌](../../../crates/oxideterm-theme/src)、[审计视图](../../../crates/oxideterm-gpui-audit/src) | [I18n](../../../crates/oxideterm-i18n/src)负责查找和插值；[审计](../../../crates/oxideterm-audit/src)与[终端录制](../../../crates/oxideterm-terminal-recording/src)各有独立的存储契约。 |

## 查找支撑 crate

### 连接配置与传输

| Crate | 职责 |
| --- | --- |
| [`oxideterm-session-adapter`](../../../crates/oxideterm-session-adapter/src/lib.rs) | 将已保存的连接记录和设置转换为运行时配置，包括 SSH 认证、SSH/RDP 代理设置和 SFTP 会话设置。运行时需要凭据时加载已保存的值。 |
| [`oxideterm-local-command`](../../../crates/oxideterm-local-command/src/lib.rs) | 执行用户编写的连接前本地命令，支持超时和取消。 |
| [`oxideterm-backend-classification`](../../../crates/oxideterm-backend-classification/src/lib.rs) | 将 I/O 错误种类和后端错误消息映射到 SSH 相关功能共用的错误类别。 |
| [`oxideterm-security-key`](../../../crates/oxideterm-security-key/src/lib.rs) | 实现 SSH 认证与 FIDO 提供方之间有明确边界的私有签名协议及客户端。 |
| [`oxideterm-mosh`](../../../crates/oxideterm-mosh/src/lib.rs) | 经专用 SSH 连接启动 Mosh，随后管理 UDP 会话所用的插件进程。 |
| [`oxideterm-ble`](../../../crates/oxideterm-ble/src/lib.rs) | 枚举原生 Bluetooth LE 适配器，发现和解析设备，并检查 GATT 服务。[终端运行时](../../../crates/oxideterm-terminal/src/session/ble.rs)管理终端会话。 |
| [`oxideterm-x11-forwarding`](../../../crates/oxideterm-x11-forwarding/src/lib.rs) | 解析 X11 显示端和授权信息，处理连接建立时的认证，并将数据流桥接到本地 X 服务器。[SSH 传输](../../../crates/oxideterm-ssh/src/transport/x11.rs)负责建立通道连接。 |
| [`oxideterm-wsl-graphics`](../../../crates/oxideterm-wsl-graphics/src/lib.rs) | 处理 `wsl.exe` 命令、检测 WSLg，并管理 WSL 应用和桌面会话的后端进程。 |

### 终端文本与流协议

| Crate | 职责 |
| --- | --- |
| [`oxideterm-terminal-encoding`](../../../crates/oxideterm-terminal-encoding/src/lib.rs) | 增量解码终端输出，编码输入，并检测可能的编码不匹配。 |
| [`oxideterm-terminal-unicode`](../../../crates/oxideterm-terminal-unicode/src/lib.rs) | 将终端单元格归为字素簇，在逻辑列与双向文本显示顺序之间进行双向映射。 |
| [`oxideterm-terminal-semantic`](../../../crates/oxideterm-terminal-semantic/src/lib.rs) | 校验并编译语义方案，为终端文本划分字节区间并标注角色。颜色由渲染器决定。 |
| [`oxideterm-terminal-triggers`](../../../crates/oxideterm-terminal-triggers/src/lib.rs) | 存储带版本的触发规则，在有界缓冲中扫描已解码输出，并展开匹配的操作模板。运行时负责分派操作。 |
| [`oxideterm-environment`](../../../crates/oxideterm-environment/src/lib.rs) | 提供工作目录推断，以及对 Git、项目元数据和归档工具的本地和 SSH 探测逻辑。调用方负责执行命令。 |
| [`oxideterm-tmux`](../../../crates/oxideterm-tmux/src/lib.rs) | 解析 tmux 控制模式的事件、输出和布局，传输仍由现有 PTY 或 SSH 通道负责。 |
| [`oxideterm-modem-transfer`](../../../crates/oxideterm-modem-transfer/src/lib.rs) | 在原始终端字节流中检测并处理 X/Y/ZMODEM 传输，不直接执行文件系统 I/O。 |
| [`oxideterm-trzsz`](../../../crates/oxideterm-trzsz/src/lib.rs) | 处理 trzsz 协议传输、受保护的本地文件 I/O，并清理限定在所属对象内的传输句柄。 |

### 桌面功能与渲染

| Crate | 职责 |
| --- | --- |
| [`oxideterm-desktop-presence`](../../../crates/oxideterm-desktop-presence/src/lib.rs) | 管理 Windows 通知区域图标和 macOS 菜单栏状态项。应用分派窗口和菜单操作。 |
| [`oxideterm-gpui-background`](../../../crates/oxideterm-gpui-background/src/lib.rs) | 管理 GPUI 背景布局、静态图片缓存、预览和原生窗口内的播放。 |
| [`oxideterm-gpui-onboarding`](../../../crates/oxideterm-gpui-onboarding/src/lib.rs) | 管理首次运行视图、步骤布局与过渡，以及语言切换后的刷新。 |
| [`oxideterm-gpui-quick-commands`](../../../crates/oxideterm-gpui-quick-commands/src/lib.rs) | 管理快捷命令栏、管理器和编辑器。宿主处理终端命令执行和原生输入。 |
| [`oxideterm-render-policy`](../../../crates/oxideterm-render-policy/src/lib.rs) | 根据检测到的图形能力解析渲染配置，确定画面效果、图像预算以及每次处理终端输出的上限。 |
| [`oxideterm-notification-center`](../../../crates/oxideterm-notification-center/src/lib.rs) | 管理有界的内存通知和运行时事件日志状态，包括筛选和已读状态。 |

### 存储与内容服务

| Crate | 职责 |
| --- | --- |
| [`oxideterm-app-lock`](../../../crates/oxideterm-app-lock/src/lib.rs) | 保存并检查工作区锁定密码的验证值，并提供平台生物识别认证。 |
| [`oxideterm-atomic-file`](../../../crates/oxideterm-atomic-file/src/lib.rs) | 提供持久的原子写入和替换，以及持久删除和目录同步。数据格式由调用方负责。 |
| [`oxideterm-preview`](../../../crates/oxideterm-preview/src/lib.rs) | 管理 SFTP 与本地文件管理器共用的文件预览分类、资源生命周期和媒体后端状态。 |
| [`oxideterm-skills`](../../../crates/oxideterm-skills/src/lib.rs) | 解析 Agent Skills，负责原生端技能的发现、编目和有界内容加载。 |

## 沿故障边界排查

1. 找出界定操作范围的标识：窗格、节点、文件端点、项目、桌面会话或 Public MCP 句柄。标签页标题和当前聚焦的窗格不能代替这些标识。
2. 从回调追到功能实体或宿主适配器，再追到拥有该操作的服务。修改任一端前，先找到取消路径及结果投递时的标识或版本检查。
3. 找到能验证该契约的最小检查。例如，过期的 IDE 保存结果从[保存完成处理](../../../crates/oxideterm-gpui-ide/src/surface/editor_actions.rs)附近查起；过期帧从[帧队列](../../../crates/oxideterm-remote-desktop/src/frame_queue.rs)附近查起。终端绘制过慢时先查[共享绘制路径](../../../crates/oxideterm-gpui-terminal-view/src/element/paint.rs)，不从 SSH 认证查起。

依赖方向不明确时，使用 `cargo tree -p <package>`。长时间运行的工作参阅[运行时所有权](runtime-ownership.md)；如何选择检查参阅[验证矩阵](verification.md)。
