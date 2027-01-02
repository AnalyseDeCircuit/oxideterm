# OxideTerm 架构设计

> **范围**：原生桌面应用，以及它与独立 Web/WASM 构建目标复用的界面组件。
> **实现依据**：当前 Rust/GPUI 工作区。版本见 [Cargo.toml](../../../Cargo.toml)，贡献流程见[开发指南](../../development/zh-Hans/README.md)。

本文档说明原生应用的组件、数据与控制路径，以及生命周期归属。日常操作可先阅读[工作区导航](workspace.md)。

## 目录

1. [设计理念](#设计理念)
2. [整体架构概览](#整体架构概览)
3. [双平面架构](#双平面架构)
4. [Native 工作区分层](#native-工作区分层)
5. [节点优先运行时模型](#节点优先运行时模型)
6. [桌面工作区架构](#桌面工作区架构)
7. [终端架构](#终端架构)
8. [SSH 连接注册表与运行时](#ssh-连接注册表与运行时)
9. [SFTP 架构](#sftp-架构)
10. [IDE 架构](#ide-架构)
11. [端口转发架构](#端口转发架构)
12. [内置数据库工作台架构](#内置数据库工作台架构)
13. [远程桌面与 WSL 图形](#远程桌面与-wsl-图形)
14. [重连与恢复](#重连与恢复)
15. [设置与持久化](#设置与持久化)
16. [云同步、备份与便携包](#云同步备份与便携包)
17. [OxideSens AI 架构](#oxidesens-ai-架构)
18. [插件架构](#插件架构)
    - [插件动态发现数据流](#插件动态发现数据流)
19. [CLI 伴侣工具边界](#cli-伴侣工具边界)
    - [Public MCP 宿主与审批接管流](#public-mcp-宿主与审批接管流)
20. [安全设计](#安全设计)
21. [性能设计](#性能设计)
22. [详细模块结构](#详细模块结构)
23. [数据流详解](#数据流详解)
24. [状态机与生命周期](#状态机与生命周期)
25. [所有权与持久化矩阵](#所有权与持久化矩阵)
26. [事件与通知模型](#事件与通知模型)
27. [故障模型](#故障模型)
28. [Native Crate 对照](#native-crate-对照)

---

## 设计理念

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Desktop["GPUI 桌面工作区"]
    Fast["终端数据路径<br/>输入、输出、尺寸调整"]
    Control["管理操作<br/>文件、转发、AI、同步"]
    Owners["明确的运行时所有者<br/>节点、会话、任务"]
    Shared["SSH 节点能力<br/>消费者共用注册表持有的传输"]
    Local["本地设置与保存配置"]
    Secrets["独立凭据存储"]

    Desktop --> Fast
    Desktop --> Control
    Fast --> Owners
    Control --> Owners
    Owners -->|"需要 SSH 的操作"| Shared
    Control -->|"更改设置或连接配置时"| Local
    Control -->|"需要凭据时"| Secrets
```

### 核心原则

1. **桌面应用优先** - GPUI 桌面应用是主要用户界面，CLI 是自动化和诊断伴侣工具。
2. **终端响应优先** - 终端输入、输出、尺寸变化和渲染属于延迟敏感热路径。
3. **节点优先的远端工作区** - 通过 SSH 访问远端时，各项操作依托稳定的节点，而非临时终端窗格。
4. **默认共享连接** - 终端、SFTP、转发和 IDE 可以共享节点注册表连接；AI 与插件通过经过校验的能力句柄、快照或钩子使用节点能力，不成为物理连接消费者。
5. **生命周期归属明确** - 保存配置、在线节点、终端会话、SFTP 会话、转发、编辑器缓冲区和标签页分别有不同所有者。
6. **本地优先状态** - SSH、SFTP、本地终端、设置、插件和 AI 供应商配置不依赖 OxideTerm 云账号。
7. **凭据边界清晰** - 导航元数据、设置、AI 提示词、日志、支持包和插件标签不是凭据存储。
8. **减少用户可见耦合** - 用户界面不应要求用户理解内部传输句柄。

### 为什么选择 Rust + GPUI

| 关注点 | Native Rust/GPUI 方向 |
|---|---|
| 用户体验 | 在一个桌面工作区中统一终端、文件、转发、IDE、AI、设置和插件 |
| 后端所有权 | 核心规则和模型位于 Rust 领域 crate；`oxideterm-gpui-app` 持有协调 Entity、订阅和最终运行时关闭逻辑，而不是把它们当作临时界面状态 |
| 终端路径 | 终端输入输出与重型管理任务隔离 |
| 安全性 | SSH、SFTP、转发、持久化、凭据和 AI 边界都有明确 Rust 领域 |
| 可移植性 | 桌面包可以携带应用资源、agent 二进制、图标和 CLI 伴侣工具 |
| 可维护性 | crate 按责任拆分，而不是按屏幕或文件大小拆分 |

---

## 整体架构概览

### 原生桌面端与 Web/WASM 目标

OxideTerm 的主线产品是原生桌面应用，由 `oxideterm-gpui-app` 管理原生窗口、SSH 节点和本地进程。[`oxideterm-gpui-web`](../../../crates/app/oxideterm-gpui-web/src/boot.rs) 是单独编译、在网页浏览器中运行的 Web/WASM 前端，不是桌面应用内置的浏览器。两端都使用 [`WorkspaceShell`](../../../crates/ui/oxideterm-gpui-shell/src/frame.rs) 提供标签栏、侧栏和窗格布局，各自提供页面，并把输入和关闭操作交给对应的会话。

两端也复用终端模拟器和画布。`oxideterm-terminal-emulator` 解析字节并生成网格快照，`oxideterm-gpui-terminal-view` 负责排版、绘制和输入。桌面端的 `TerminalPane` 通过 `TerminalCanvasHost` 使用画布，由原生会话读写 PTY 或 SSH 通道。Web/WASM 前端挂载独立的 `TerminalView`，把输入、协议应答和尺寸变化交给自己的会话。

两端复用标签右键菜单，各自提供本端能执行的操作。Web/WASM 前端可通过 Web API 授权本机目录，用于文件管理和 IDE。它的 WSS 网关不提供远端 SFTP、IDE 文件桥或远程桌面。参见 [Web/WASM 与桌面端功能对照](../../development/zh-Hans/wasm-desktop-parity.md)。

未配置网关时，Web/WASM 演示版的终端和文件页面使用内存示例数据，主机工具显示示例采样。指定 `?gateway=wss://…` 后，终端改用 [WebSocket 协议](../../../crates/app/oxideterm-gpui-web/src/transport.rs)向网关请求会话；连接失败不会切回演示。运行环境支持 Web Bluetooth 时，前端可直接连接用户选中设备的 BLE GATT 服务。桌面插件的 Wasm 运行时独立于这个构建目标。

### 原生桌面运行时总览

下图及后面的 SSH、SFTP 生命周期说明均针对原生桌面应用。粗箭头表示管理生命周期或持有句柄，实线表示调用或数据流，虚线表示限定范围的访问或元数据传递。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    subgraph Core["应用编排与运行时领域"]
        direction TB
        Views["窗口与工作区控件<br/>标签、范围、侧栏、对话框"]
        App["WorkspaceApp<br/>动作分发、订阅、关闭流程"]
        Tabs["WorkspaceTabHostEntity<br/>窗格树、终端实体、窗口挂载"]
        Terminal["TerminalPane / TerminalSession<br/>本地、SSH、Mosh、Telnet、串口、BLE 和容器终端"]
        Grid["oxideterm-terminal-emulator / oxideterm-terminal-graphics<br/>ANSI、网格、历史、协议图像"]
        Paint["TerminalPane 快照与 oxideterm-gpui-terminal-view<br/>行布局、字形缓存、图像上传"]
        Media["背景媒体与特效<br/>解码、动画、合成"]
        Services["GPUI 功能实体<br/>SFTP、IDE、转发和主机工具"]
        Consumers["SFTP 与 IDE 文件适配器、转发运行时<br/>IDE 上传与下载走 Agent 或分阶段写入的 SFTP"]
        HostJobs["主机工具任务<br/>容器命令与 Redis 的发现、采集和操作"]
        Wsl["oxideterm-wsl-graphics<br/>检测 WSLg，管理 WSL 内的 VNC 服务与子进程"]
        X11["oxideterm-x11-forwarding<br/>SSH X11 通道桥接"]
        Runtime["WorkspaceRuntimeEntity<br/>连接、探测、重连、恢复"]
        Router["NodeRouter / NodeRuntimeStore<br/>节点标识、状态、路由"]
        Registry["SshConnectionRegistry<br/>共享连接与消费者租约"]
        DesktopSession["oxideterm-gpui-remote-desktop / oxideterm-remote-desktop<br/>查看器、会话任务、画面与相对指针捕获"]
        AudioRouting["GUI 进程中的 oxideterm-pcm-audio<br/>macOS AirPods 播放路由协调"]
        Plugins["PluginWorkspaceEntity<br/>安装、启用、事件交付、关闭"]
        PluginRuntime["插件注册表与宿主 API<br/>清单、能力、进程与 Wasm 运行时"]
        Discovery["oxideterm-discovery<br/>发现来源和解析后的目标"]
        AcpSessions["oxideterm-gpui-ai / AcpWorkspaceEntity<br/>智能体会话与进程消息"]
        AcpTools["oxideterm-acp-host-tools<br/>每个对话各自的回环工具转发"]
        PublicMcp["oxideterm-public-mcp / oxideterm-public-mcp-host<br/>回环授权、等待审批与宿主分发"]
        Sync["oxideterm-gpui-cloud-sync / oxideterm-cloud-sync<br/>v3 副本、预览、带恢复日志的应用与发布"]
        AiContext["AI 上下文与审批边界<br/>目标句柄、代次、权限"]
        AI["oxideterm-ai / ai-tasks<br/>供应商流、工具、RAG、MCP 客户端"]
    end
    subgraph Durable["配置、持久数据与凭据"]
        direction TB
        Stores["连接和设置存储<br/>校验与持久写入"]
        Bundles["本地备份和 .oxide 包"]
        Metadata["设置与保存配置<br/>插件元数据、凭据引用"]
        Secrets["系统钥匙串 / 加密凭据存储<br/>凭据值、供应商密钥、令牌"]
        Knowledge["AI 对话与 RAG 存储"]
        Audit["审计记录与受管理的会话录制"]
    end
    subgraph Outside["系统资源、辅助进程与远端端点"]
        direction TB
        LocalIO["本机文件、进程与 PTY<br/>Mosh、Telnet 端点、串口与 BLE 设备"]
        SSH["SSH 服务器与跳板机"]
        Helpers["插件提供的 RDP、VNC 和 SPICE 辅助程序<br/>协议通道与受支持的 PCM 播放和采集"]
        DesktopTargets["RDP、VNC 和 SPICE 端点"]
        AgentProcesses["ACP 智能体进程"]
        McpClients["已授权的本机 MCP 客户端"]
        Providers["AI 供应商 / 外部 MCP 服务器"]
        SyncRemote["云同步后端"]
    end

    Views --> App
    App ==> Tabs
    App --> Media
    App ==> Services
    App --> Wsl
    App --> X11
    App ==> Runtime
    App --> DesktopSession
    App ==> Plugins
    App ==> AcpSessions
    App ==> AiContext
    App ==> PublicMcp
    App ==> Sync
    App --> Stores
    App --> Audit
    Tabs ==> Terminal
    Terminal --> Grid
    Terminal -->|"SSH 消费者租约与 Shell 通道"| Registry
    Terminal --> LocalIO
    Grid --> Paint
    Media -->|"工作区场景的背景层"| Views
    Services --> Consumers
    Consumers -->|"通过 SSH 访问的目标"| Router
    Consumers -->|"本机和本地文件"| LocalIO
    Services --> HostJobs
    HostJobs -->|"所选 SSH 连接"| Registry
    HostJobs -->|"本机执行"| LocalIO
    Wsl --> LocalIO
    X11 -->|"SSH 会话通道"| Registry
    Runtime --> Router
    Runtime -->|"认证"| Secrets
    Router --> Registry
    Registry --> SSH
    DesktopSession -->|"可选 SSH 跳板经转发服务建立"| Consumers
    DesktopSession ==>|"会话工作任务"| Helpers
    Helpers -->|"播放状态"| DesktopSession
    DesktopSession -->|"申请或释放播放路由"| AudioRouting
    DesktopSession -.->|"当前代次的路由已就绪"| Helpers
    Helpers --> DesktopTargets
    Plugins --> PluginRuntime
    PluginRuntime -.->|"已校验的远程桌面提供方元数据"| DesktopSession
    PluginRuntime -.->|"已校验的 ACP 适配器包"| AcpSessions
    PluginRuntime -.->|"动态发现提供方"| Discovery
    Discovery -.->|"连接树和命令面板"| Views
    Discovery -->|"解析后的 SSH 目标"| Runtime
    AcpSessions ==> AgentProcesses
    AcpSessions -->|"公布当前对话轮次的工具"| AcpTools
    AgentProcesses -->|"调用应用工具"| AcpTools
    AcpTools --> AI
    McpClients --> PublicMcp
    PublicMcp -.->|"已授权的工作区调用"| App
    PublicMcp -.->|"已授权的节点操作"| Router
    AiContext --> AI
    AI -->|"供应商凭据"| Secrets
    AI --> Knowledge
    AI --> Providers
    Stores --> Metadata
    Stores -->|"写入凭据存储"| Secrets
    App -->|"导入或导出 .oxide 包"| Bundles
    Sync -->|"读取并应用所选本地状态"| Stores
    Sync -->|"独立的备份与恢复流程"| Bundles
    Sync -->|"获取与发布副本"| SyncRemote
```

### 系统上下文

```mermaid
flowchart LR
    User["用户"]

    subgraph Local["本机"]
        App["OxideTerm 原生桌面应用"]
        Cli["oxideterm CLI 伴侣工具"]
        Config["共享配置<br/>设置和保存的连接配置"]
        Secrets["凭据存储<br/>供应商密钥 · SSH 凭据 · 插件令牌"]
        Pty["本地 PTY"]
        Plugins["已安装的桌面端插件"]
        Helpers["远程桌面辅助进程"]
        McpClients["已授权的本机 MCP 客户端"]
    end

    subgraph Remote["远端环境"]
        SshHost["SSH 主机"]
        SftpHost["SFTP 子系统"]
        RemotePorts["SSH 转发端点"]
        Agent["可选远程文件/代码 Agent<br/>Linux musl 目标"]
        RemoteDesktop["RDP、VNC 或 SPICE 服务端"]
    end

    subgraph External["外部服务"]
        AiProviders["AI 供应商"]
        McpServers["外部 MCP 服务器"]
        SyncBackend["云同步 v3 后端"]
        UpdateServer["更新通道"]
    end

    User --> App
    User --> Cli
    McpClients -->|"回环地址上的 Public MCP"| App
    App --> Config
    Cli --> Config
    App --> Secrets
    Cli --> Secrets
    App --> Pty
    App --> Plugins
    Plugins -.->|"提供经过校验的辅助程序包"| Helpers
    App -->|"启动辅助进程并与之通信"| Helpers
    Helpers --> RemoteDesktop
    App -->|"SSH 会话与可选的远程桌面跳板"| SshHost
    SshHost --> SftpHost
    SshHost --> RemotePorts
    App -->|"经 SSH 使用可选的 IDE Agent"| Agent
    App --> AiProviders
    App --> McpServers
    App --> SyncBackend
    Cli --> SyncBackend
    App --> UpdateServer
```

### 用户侧摘要

应用是围绕稳定远端节点构建的桌面工作区。标签页和面板是视图；保存连接是配置；SSH 节点是在线或正在重连的运行时对象；终端会话、SFTP 会话、IDE 工作区和转发直接消费节点能力，AI 目标和插件页面则通过经过校验的能力句柄、宿主快照或终端钩子使用节点能力。

这种分离解释了常见行为：

- 关闭终端标签页不会删除保存连接。
- 面板关闭后，节点仍可能显示在连接监控中。
- SFTP 和 IDE 可以在重连后恢复，因为它们绑定到节点，而不是只绑定到终端面板。
- AI 工具运行命令或读取文件前必须选择明确目标。
- CLI 伴侣工具可以检查同一套状态，但不是主要交互界面。

---

## 双平面架构

原生应用将终端数据路径与结构化控制操作分离，二者在同一 Rust 进程中协作。

### 数据平面

数据平面处理高频终端活动：

```text
终端输入
  -> 终端运行时
  -> 本地 PTY 或 SSH shell 通道
  -> 终端输出
  -> 终端渲染器
```

特征：

- 低延迟。
- 事件频率高。
- 不依赖云同步或备份。
- 普通输入不需要用户确认流程。
- 渲染和输入焦点属于终端页面。

### 控制平面

控制平面处理结构化管理操作：

```text
用户操作或已批准 AI 工具
  -> 工作区命令
  -> 领域运行时
  -> 持久化 / 连接 / 文件 / 同步操作
  -> 结果、通知或恢复建议
```

示例：

- 创建保存连接。
- 打开 SSH 节点。
- 启动 SFTP。
- 创建转发。
- 检查进程、容器、Redis、服务、tmux、软件包、日志、端口和文件系统等主机工具。
- 打开 IDE 工作区。
- 打开远程桌面会话。
- 确认终端文件传输提示。
- 修改设置。
- 管理提权凭据。
- 执行云同步操作。
- 执行已批准 AI 工具。
- 生成支持包。

### 持久化平面

持久化平面保存长期状态：

- 设置。
- 保存连接。
- 转发规则。
- 插件状态。
- 提权凭据元数据。
- AI 对话和摘要。
- 云同步快照。
- 备份。
- 便携运行时元数据。

包含凭据的数据必须进入凭据感知存储，而不是普通 JSON 或文本字段。对于提权辅助，持久作用域元数据可以随设置或保存连接保存，但凭据值本身属于凭据存储。

### 平面交互

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Input["普通终端输入"]
    Pane["终端窗格<br/>焦点与输入编码"]
    Runtime["TerminalSession<br/>PTY 或协议后端"]
    Model["终端模拟器<br/>解析器、网格与历史"]
    Snapshot["TerminalPane<br/>带代次的行快照与展示状态"]
    Draw["GPUI 终端视图<br/>布局与绘制缓存"]
    Action["用户管理操作<br/>或已授权的应用工具"]
    Route["功能操作或宿主桥接<br/>校验目标与操作"]
    Owner["领域所有者<br/>节点、文件、转发、设置或同步"]
    Persist["持久配置存储<br/>元数据与安全引用"]
    Secret["凭据专用存储<br/>凭据值"]
    Result["结构化结果<br/>领域状态与对应界面更新"]

    Input --> Pane
    Pane --> Runtime
    Runtime -->|"终端输出"| Model
    Model -->|"协议应答"| Runtime
    Model --> Snapshot
    Snapshot --> Draw
    Action --> Route
    Route --> Owner
    Owner -->|"配置操作"| Persist
    Owner -->|"凭据操作"| Secret
    Owner --> Result
```

两条输入路径相互独立：普通输入不经过管理操作审批。管理结果更新对应页面，并非都写入终端。持久化是控制操作使用的存储边界，不是每帧终端绘制的一环。

实现参考：[workspace](../../../crates/app/oxideterm-gpui-app/src/workspace.rs), [terminal_entity](../../../crates/app/oxideterm-gpui-app/src/workspace/terminal_entity.rs).

---

## Native 工作区分层

### 第一层：GPUI 应用外壳

`oxideterm-gpui-shell` 提供外壳布局；`oxideterm-gpui-app` 将桌面窗口、功能视图和会话装配到其中。各功能实体管理自己的状态。

职责：

- 创建桌面窗口。
- 渲染窗口外壳、标签和窗格布局，挂载由功能实体负责的弹窗、侧栏和设置页面。
- 将用户操作路由到领域 crate。
- 区分界面状态和持久领域状态，同时持有运行时实体句柄、订阅、任务投递和最终关闭所有权。
- 提供应用级通知和命令面板动作。

代表模块：

```text
crates/app/oxideterm-gpui-app/src/workspace.rs
crates/app/oxideterm-gpui-app/src/workspace/tabs/
crates/ui/oxideterm-gpui-shell/src/panes.rs
crates/app/oxideterm-gpui-app/src/workspace/sidebar/
crates/app/oxideterm-gpui-app/src/workspace/settings/
crates/app/oxideterm-gpui-app/src/workspace/knowledge.rs
```

### 分层依赖形状

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    App["oxideterm-gpui-app<br/>装配原生界面、分发操作、关闭应用"]
    Shell["oxideterm-gpui-shell<br/>共享外壳、标签与窗格布局模型、导航"]
    TabHost["WorkspaceTabHostEntity<br/>窗格实体、订阅与窗口挂载"]
    Views["GPUI 功能 crate<br/>连接、SFTP、IDE、远程桌面、主机工具与设置"]
    Owners["工作区运行时与功能宿主桥接<br/>共享服务、操作与生命周期"]
    Terminal["终端领域<br/>协议、网格、图像与绘制"]
    Remote["远程领域<br/>SSH、SFTP、转发与连接监控"]
    Editor["IDE 与编辑器领域<br/>项目模型、文本与文件适配"]
    RemoteDesktop["远程桌面领域<br/>会话工作任务与辅助进程协议"]
    Extensions["AI、插件与动态发现领域<br/>能力、提供方与解析后的目标"]
    Persistence["配置与云同步 v3<br/>校验、本地应用与发布"]
    Pty["操作系统 PTY 与协议端点"]
    Node["NodeRouter 与连接注册表<br/>SSH 通道与消费者租约"]
    External["供应商响应流和外部辅助进程"]
    Disk["配置、文档与备份"]
    Vault["独立凭据存储边界"]

    App --> Shell
    App --> TabHost
    TabHost --> Shell
    TabHost --> Terminal
    App --> Views
    App --> Owners
    Views -.->|"需要工作区宿主的操作"| Owners
    Views -->|"功能自身的状态与逻辑"| Editor
    Views -->|"功能自身的会话与绘制"| RemoteDesktop
    Owners --> Terminal
    Owners --> Remote
    Owners --> Editor
    Owners --> RemoteDesktop
    Owners --> Extensions
    Owners --> Persistence
    Terminal --> Pty
    Terminal -->|"SSH 路径"| Node
    Remote --> Node
    Editor -->|"通过 SSH 访问文件的适配器"| Node
    RemoteDesktop -->|"协议辅助进程"| External
    Owners -->|"转发服务建立可选的远程桌面跳板"| Node
    Extensions --> External
    Persistence --> Disk
    Persistence -->|"凭据专用操作"| Vault
```

此图是职责分层图，不是完整 Cargo 依赖图。应用所有者把页面接到领域 API，可复用的文本与项目模型不依赖传输。转发监听器、图形辅助进程与采样器的具体运行时所有者见对应章节。保存连接文件属于连接存储，不属于 SSH 传输 crate。

实现参考：[workspace](../../../crates/app/oxideterm-gpui-app/src/workspace.rs), [lib](../../../crates/editor/oxideterm-ide-core/src/lib.rs), [lib](../../../crates/connection/oxideterm-connections/src/lib.rs).

### 第二层：领域 Crate

领域 crate 持有可复用业务逻辑和协议模型。

示例：

- `oxideterm-ssh`：SSH 配置、连接注册表、节点路由、重连模型。
- `oxideterm-sftp`：SFTP 协议、会话和传输语义。
- `oxideterm-connections`：保存连接存储和校验。
- `oxideterm-forwarding`：转发规则模型。
- `oxideterm-ai`：AI 供应商、上下文窗口、RAG、MCP、orchestrator 工具定义和策略。
- `oxideterm-settings`：设置加载、保存和变更逻辑。
- `oxideterm-cloud-sync`：同步和备份逻辑。
- `oxideterm-plugin-*`：插件清单、协议、注册表和宿主 API 类型。

### 第三层：运行时集成

运行时集成把界面请求连接到活跃资源：

- 本地终端进程。
- SSH shell 通道。
- SFTP 通道。
- 转发监听器或远端转发。
- IDE 文件系统访问。
- 插件宿主生命周期。
- 云同步后端。
- AI 供应商请求。

关键规则是所有权：一个运行时对象应有唯一清晰所有者。应用层可以持有负责协调的
Entity 及其生命周期，而可复用规则仍位于领域 crate；界面视图通过明确句柄、订阅或
快照消费运行时状态。

### 第四层：持久化与凭据存储

持久化状态由桌面应用和 CLI 伴侣工具共享。凭据值不能序列化进普通设置、支持包、AI 上下文或插件标签。

---

## 节点优先运行时模型

### 避免的问题

SFTP、IDE 和转发不应依赖临时终端会话 ID。终端会话可以重建，远端节点才是稳定工作单元。

### 当前拓扑

```text
保存连接
或动态发现提供方解析出的 SSH 目标
  -> 节点身份
       -> 节点运行时（`NodeRuntimeStore` + `NodeRouter`）
            -> 共享或独占 SSH 连接句柄
       -> 终端会话
       -> SFTP 会话
       -> 转发规则
       -> IDE 工作区
       -> AI 能力句柄
       -> 插件宿主快照和钩子
       -> 已授权的 Public MCP 节点租约
```

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    subgraph Ownership["工作区、消费者与共享 SSH 传输"]
        direction TB
        Owner["WorkspaceApp"]
        Host["WorkspaceTabHostEntity<br/>窗格实体、挂载、订阅"]
        PaneA["终端窗格 A"]
        SessionA["终端会话 A<br/>Shell 通道与消费者注册"]
        PaneB["终端窗格 B"]
        SessionB["终端会话 B<br/>Shell 通道与消费者注册"]
        ServiceOwner["工作区文件与转发运行时"]
        Files["SFTP / IDE 适配器<br/>文件通道与传输租约"]
        Forwards["ForwardingRuntimeService<br/>监听器、远端绑定与租约"]
        NodeOwner["WorkspaceRuntimeEntity<br/>连接尝试、健康探测、恢复"]
        Recovery["重连编排<br/>探测、重试、消费者恢复"]
        Profile["保存配置<br/>连接元数据与凭据引用"]
        Discovered["动态发现的 SSH 目标<br/>由插件提供方解析"]
        NodeRouter["NodeRouter<br/>节点路由与运行时状态"]
        ConnectionRegistry["SshConnectionRegistry"]
        Connection["共享 SSH 连接<br/>示例：允许复用节点路径的消费者"]
        Dedicated["消费者独占传输<br/>按策略单独注册"]
        Parent["跳板父连接传输<br/>由子连接的注册表条目持有"]
        Capabilities["AI / 插件目标投影<br/>经过校验的句柄与快照"]
        McpLease["已授权的 Public MCP 节点租约"]
    end

    Owner ==> Host
    Owner ==> ServiceOwner
    Owner ==> NodeOwner
    Host ==> PaneA
    Host ==> PaneB
    PaneA ==> SessionA
    SessionA -->|"通道与消费者租约"| Connection
    PaneB ==> SessionB
    SessionB -->|"通道与消费者租约"| Connection
    ServiceOwner ==> Files
    ServiceOwner ==> Forwards
    Files -->|"通道与消费者租约"| Connection
    Forwards -->|"通道与消费者租约"| Connection
    NodeOwner ==> Recovery
    NodeOwner --> NodeRouter
    Recovery -->|"重连与恢复"| NodeRouter
    Profile -->|"打开保存的 SSH 配置"| NodeOwner
    Discovered -->|"打开或重连解析后的目标"| NodeOwner
    NodeRouter --> ConnectionRegistry
    ConnectionRegistry ==> Connection
    ConnectionRegistry ==> Dedicated
    Connection ==>|"经跳板时持有父连接消费者租约"| Parent
    Dedicated ==>|"经跳板时持有父连接消费者租约"| Parent
    Capabilities -.->|"目标解析"| Host
    Capabilities -.->|"校验后访问"| NodeRouter
    McpLease -->|"通过路由器获取"| NodeRouter
    McpLease -->|"已注册的消费者租约"| Connection
```

粗箭头标出生命周期持有者，通道与消费者租约箭头标出连接的使用关系。关闭一个窗格只移除该终端消费者，SFTP、IDE 和转发保留各自的消费者；已授权的 Public MCP 客户端也能持有节点租约。工作区运行时协调重连，跳板路径在需要期间持有父连接。AI 和插件通过校验后的目标访问信息操作，不持有物理连接。独立连接有自己的运行时。

### 稳定对象与临时对象

| 对象 | 稳定角色 | 临时实现细节 |
|---|---|---|
| 保存连接 | 用户配置 | 当前传输状态 |
| 节点 | 远端工作区身份 | 当前连接句柄 |
| 终端标签页 | 可见 shell 视图 | 当前 PTY 或通道实例 |
| SFTP 视图 | 节点文件工作流 | 当前 SFTP 通道 |
| IDE 工作区 | 项目和编辑上下文 | 当前文件操作通道 |
| 转发规则 | 期望隧道 | 当前监听器或任务 |
| AI 目标 | 工具侧快照和能力句柄 | 当前目标状态与连接代次 |

### 用户规则

远端操作失败时，先检查节点。不要假设当前聚焦标签页就是整个运行时的所有者。

### 跳板机所有权

跳板机路由有两层相关但不同的所有权：

- `NodeRuntimeStore` 保存逻辑父子节点树。
- `ConnectionRegistry` 保存物理父连接关系；只要子连接依赖父连接，就保留父连接消费者。
- 子连接不能根据相同主机名猜测父节点，而要使用精确的节点和连接身份。
- 显式断开时先释放子树，再释放父连接，避免子节点终端静默拆掉仍被使用的跳板机。

---

## 桌面工作区架构

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Actions["标签、筛选与布局操作"]
    Host["WorkspaceTabHostEntity<br/>窗格实体、订阅与位置映射"]
    Filter["主窗口筛选范围<br/>标签归属、上次所选标签，并排除独立窗口标签"]
    Visible["主窗口当前范围内的标签<br/>导航、排序与批量关闭"]
    Validate["校验布局与窗格身份<br/>来源、目标与窗格上限"]
    Reject["拒绝布局变更<br/>两侧布局与位置映射不变"]
    Move["平铺或提取已有窗格 ID<br/>拆分可插入已有或新建的窗格"]
    Layout["PaneNode 树<br/>终端与工具叶节点，最多 16 个"]
    Detach["预留并提交原生窗口挂载<br/>分离失败时撤销预留"]
    Mount["标签页挂载与放大状态<br/>原生窗口和可见窗格"]
    View["绘制当前可见窗格页面"]
    Transport["已有会话与节点所有者<br/>不因布局移动而替换"]

    Actions --> Host
    Host --> Filter
    Filter --> Visible
    Host --> Validate
    Validate -->|"无效"| Reject
    Validate -->|"布局变更有效"| Move
    Host -->|"分离标签页"| Detach
    Detach -->|"已提交挂载"| Mount
    Host -->|"将标签页移回主窗口"| Mount
    Move --> Layout
    Layout --> Mount
    Mount --> View
    Mount -.->|"移动与重新挂载保留已有会话"| Transport
```

范围筛选改变显示结果，布局操作则在校验后移动已有资源，两者都不隐式重连。混合标签保留所有窗格的归属，不因筛选被拆散。

实现参考：[entity](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs), [scope](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/scope.rs), [split_drop](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/split_drop.rs).

### 工作区外壳

工作区外壳（由 `oxideterm-gpui-app` 组合装配的 `oxideterm-gpui-shell`）拥有可见布局，同时支持 **Modern**（OxideSens，新配置默认）与 **Classic** 两种外观风格，可随时在**设置 → 外观**中切换：

- 标签页（含 Modern 模式下的合并活跃标题栏标签与同心圆角层级）。
- 面板树。
- 活动栏。
- 侧边栏（固定停靠或浮动抽屉）。
- 命令面板。
- 对话框栈。
- 通知。
- 窗口毛玻璃与透明度预算：macOS 使用透明 `NSWindow` 配合随模糊强度滑块映射的原生 `CGSSetWindowBackgroundBlurRadius`；Windows 与 Linux 支持按平台毛玻璃能力与壁纸优先级门控的透明工作区，并在终端窗格、Dashboard、数据库、IDE 与首页间共享统一的跨页面毛玻璃不透明度预算，避免冗余的全画布模糊开销。

它不应拥有低层 SSH 传输或凭据。

### 本地化与启动工作区持久化

- **本地化（`oxideterm-i18n`）：**界面内置 16 种语言（`de`、`en`、`es-ES`、`fr-FR`、`id`、`it`、`ja`、`ko`、`pl`、`pt-BR`、`ru`、`tr`、`uk`、`vi`、`zh-CN`、`zh-TW`），由零依赖的 CLDR 基数复数引擎与零拷贝标签借用支撑。
- **启动工作区布局（`oxideterm-workspace`）：**轻量且不含敏感信息的工作区布局元数据——标签顺序、分屏树与比例、活动标签、标签环境色、本地工作目录与连接引用（绝不含凭据）——持久化到 `workspaces/last_layout.json`。依据**设置 → 常规 → 启动 → 启动时恢复工作区**，OxideTerm 会保持标签关闭、立即恢复本地标签并显示远端占位页，或在跳过交互式凭据提示的前提下发起非交互式重连。

### 标签页

标签页是可见页面。一个标签页可以表示：

- 本地终端。
- SSH 终端。
- SFTP。
- IDE 工作区。
- 设置。
- 文件管理器。
- 插件管理器。
- 连接监控。
- 云同步。
- 知识库工作区。
- 数据库工作台（SQLite 或插件驱动的数据库会话）。

标签页是可关闭视图，不是保存连接或凭据的长期真源。

标签范围是窗口内的筛选状态，包含全部标签、全局页面、本地终端、具体连接和独立文件传输端点。混合布局合并各窗格的归属，在所有匹配范围中保持完整。范围及上次活动标签只影响展示，不拥有连接，也不跨重启保存。绘制、快捷键导航、排序、批量关闭和滚动定位共用可见标签列表与按内容计算的宽度。

`PaneNode` 表示终端窗格、工具页面和嵌套分组。每个标签页最多容纳 16 个窗格，上限由 `MAX_PANES_PER_TAB` 定义，拆分和合并共用这一限制。宿主先校验来源和目标，再修改布局；拖放被拒绝时，两棵布局树及会话位置保持不变。

`WorkspaceTabHostEntity` 持有终端实体、订阅、窗口挂载关系和会话到窗格的位置映射。平铺操作将 2 至 16 个已有终端窗格放入同一布局，保留窗格 ID、会话和运行时消费者。单窗格放大只改变可见范围，保留原有布局树；提取窗格则将已有窗格移入另一个标签页。这些操作不会重新连接终端传输。

布局限制、校验和所有权变更见[窗格模型](../../../crates/foundation/oxideterm-workspace/src/lib.rs)与[标签宿主](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs)。

### 活动栏

左侧活动栏打开连接管理器和全局页面，右侧打开 OxideSens 与各个主机工具，仅在高度不足时显示溢出入口。顶栏负责范围选择、命令面板、禅模式、主题切换和后台任务摘要；全屏保留，禅模式隐藏。

### 知识库工作区

知识库是一级中央标签页，并拥有自己的内部左右分栏。左侧导航负责集合与文档浏览，右侧负责 Markdown 编辑；它不是全局伴随侧边栏面板，也不是设置卡片的堆叠。

源码模式和只读预览共享一份 Markdown 草稿。`TextEditorView` 负责编辑和撤销，`oxideterm-gpui-markdown` 渲染预览。[知识库工作区](../../../crates/ai/oxideterm-gpui-ai/src/knowledge/workspace.rs)管理文档选择、异步加载、自动保存、冲突和后台索引。离开未保存的文档时，由知识库处理保存或放弃的选择，主包执行相应的标签页或窗口操作。集合、文档版本、分块和搜索索引由 RAG 存储持久保存。

知识库的嵌入与检索设置位于**设置 → OxideSens**（**提供商 → 嵌入配置**下）；文档导航、编辑与行内 Runbook 执行留在知识库工作区。

### 通知

通知把异步领域事件转为用户可见消息。通知应帮助用户判断下一步检查哪里：连接监控、设置、SFTP、云同步、插件管理器或支持包。

### 知识库草稿与存储

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Select["集合与文档选择"]
    Owner["oxideterm-gpui-ai 的 KnowledgeWorkspaceEntity<br/>文档身份与加载代次"]
    Guard["草稿未保存<br/>处理完草稿后再切换"]
    Load["从 RAG 存储加载文档修订"]
    LoadError["报告当前文档加载失败"]
    Draft["可编辑的文档草稿<br/>TextEditorView 与撤销历史"]
    Preview["只读原生 Markdown 预览"]
    Save["手动或延迟自动保存<br/>检查预期版本，准备分块"]
    Store["RAG 文档存储<br/>提交内容、版本与分块"]
    Index["将关键词索引重建加入队列，合并重复请求<br/>分别报告关键词索引与嵌入状态"]
    Conflict["保存失败或版本冲突<br/>保留本地草稿"]
    Delivery["记录已保存的版本<br/>如有更新的编辑，则重新安排自动保存"]

    Select --> Owner
    Owner -->|"允许切换"| Load
    Owner -->|"选择另一篇文档且草稿有改动"| Guard
    Guard -->|"确认切换"| Load
    Load -->|"当前文档与加载代次"| Draft
    Load -->|"当前请求失败"| LoadError
    Draft -->|"Markdown 文档"| Preview
    Draft --> Save
    Save -->|"版本一致且事务提交"| Store
    Save -->|"版本冲突或写入错误"| Conflict
    Store --> Index
    Index --> Delivery
```

源码与预览使用同一份草稿。切换预览不创建另一份可编辑副本；索引是文档存储之后的派生工作，旧加载结果不能替换新选中的文档。

实现参考：[knowledge](../../../crates/app/oxideterm-gpui-app/src/workspace/knowledge.rs), [operations](../../../crates/ai/oxideterm-gpui-ai/src/knowledge/workspace/operations.rs).


---

## 终端架构

`oxideterm-terminal-triggers` 在流式终端输出中按严格线性时间匹配触发规则；`oxideterm-terminal` 解析 OSC 133/633 的 shell 集成标记（以及可选的无 Shell 集成边界推断），识别提示符和命令边界，`oxideterm-terminal-lens` 在不执行命令也不访问主机的前提下驱动命令解析与可开关的命令大纲，终端视图结合这些边界与 `oxideterm-terminal-semantic` 提供的文本语义分类来展示输出。桌面端交互式终端搜索、共享编辑器查找替换以及 SSH 登录动作前文匹配通过 `oxideterm-user-regex` 按需启用有界的环视断言与反向引用支持（线性优先，并施加严格的回溯、输入与耗时预算），而流式触发器、实时提示符、TOTP 与高亮仍保持严格线性时间。

### 本地终端

本地终端标签页运行在当前机器上。在涉及远端主机前，它可以验证渲染器、键盘输入、shell 启动、字体配置和终端设置。

本地终端职责：

- 启动配置的本地 shell。
- 渲染输出。
- 接收键盘输入。
- 处理尺寸变化。
- 应用终端外观设置。
- 应用终端背景和图像设置，但不把它们写进终端缓冲区。
- 检测终端原生文件传输提示和提权提示，但不记录凭据。
- 将本地命令状态与远端 SSH 节点状态分离。

### SSH 终端

SSH 终端标签页附着到在线节点。它是 SSH 连接的消费者，不是连接配置本身。

SSH 终端职责：

- 展示 shell 通道。
- 维护可见屏幕和滚动上下文。
- 发送输入。
- 渲染输出。
- 在批准后向 AI 工具暴露终端观察。
- 报告就绪状态和等待输入提示。
- 复用节点拥有的 SSH 传输，同时把 shell 通道状态保留在面板本地。
- 通过“活跃终端 -> 节点 -> 保存 owner”解析提权凭据作用域，而不是从 host、title 或 prompt 文本启发式反推。

终端会话接口还包含 Telnet、Mosh、串口、BLE 和容器执行后端，分别将传输适配为终端输入、输出、尺寸调整和生命周期操作。BLE 使用 GATT 通知与写入通道，共用串口的发送和显示选项，不会为了显示终端文本而创建 SSH 节点。传输专属状态由 `oxideterm-terminal/src/session/` 及对应协议 crate 管理。

### 终端渲染与图像

终端渲染器组合多层状态：

- 终端模拟器的文本网格和滚动历史。
- 光标、选择区、命令标记和行内提示。
- Kitty/Sixel/iTerm2 等终端图像协议。
- 应用级背景图片、视频、生成特效、不透明度和模糊。
- 原生整个窗口透明度，与背景图片不透明度分别应用。
- 右键菜单和命令栏浮层。

终端模拟器管理文本网格和滚动历史。`oxideterm-terminal-graphics` 根据网格事件维护协议图像及其放置状态。背景媒体和应用浮层属于展示状态。

Kitty 图像资源和放置记录区分普通屏幕与备用屏幕。进入备用屏幕时会清理该屏幕上一次使用的 Kitty 资源，保留普通屏幕的图像。屏幕选择、擦除、滚动、历史裁剪和重置分别更新对应的图像状态；Sixel 放置也随网格变化和单元格尺寸调整。渲染器只显示当前屏幕的放置记录，普通切屏并不意味着丢弃所有协议图像。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    subgraph TerminalFlow["PTY 与 SSH 输出：协议状态、展示缓存与 GPU 提交"]
        direction TB
        Transport["oxideterm-terminal<br/>本地 PTY 与 SSH 终端后端"]
        Ingress["oxideterm-terminal-graphics 中的 GraphicsIngress<br/>按序输出终端字节与图像事件"]
        ShellMarks["解码文本并扫描 Shell 集成标记<br/>录制过滤私有 OSC"]
        Parser["自研批量字节解析器<br/>Engine Core 解释 ANSI 控制序列"]
        TextGrid["oxideterm-terminal-engine-core<br/>屏幕网格与紧凑历史存储"]
        Snapshot["TerminalPane 为 terminal-model 快照标记代次<br/>共享单元格、稳定行 ID 与内容签名"]
        Roles["逻辑行与语义角色<br/>命令标记快照版本"]
        RowLayout["oxideterm-gpui-terminal-view 行布局<br/>选择区、光标、链接与主题"]
        RunCache["未变化文本片段<br/>字体排版与绘制缓存复用"]
        GlyphBatch["已准备的字形批次<br/>栅格基线、颜色、实时装饰线"]
        Scene["绘制指令构建<br/>字形、图像图元、裁剪、不透明度"]
        GPU["平台 GPU 后端<br/>提交与呈现"]
        ProtocolImages["协议图像与放置记录<br/>所属屏幕、网格锚点、像素租约"]
        ImageCache["图像渲染缓存<br/>图像版本、裁剪、动画时钟"]
        Replies["协议回复字节<br/>写回所属会话"]
        Visibility["标签 / 独立窗口 / 锁定 / 放大<br/>释放隐藏的展示资源"]
        Background["背景媒体与界面浮层"]
    end

    Transport -->|"输出字节"| Ingress
    Ingress -->|"终端字节片段"| ShellMarks
    Ingress -->|"图像与放置事件"| ProtocolImages
    Ingress -->|"图像协议回复"| Replies
    ShellMarks --> Parser
    ShellMarks -->|"命令标记"| Roles
    Parser --> TextGrid
    TextGrid -->|"终端控制序列回复"| Replies
    Replies -->|"写回"| Transport
    TextGrid --> Snapshot
    TextGrid -.->|"擦除、滚动与切屏"| Ingress
    Snapshot --> Roles
    Snapshot --> RowLayout
    Roles --> RowLayout
    RowLayout --> RunCache
    RunCache --> GlyphBatch
    GlyphBatch --> Scene
    Scene --> GPU
    ProtocolImages --> ImageCache
    ImageCache --> Scene
    Visibility -.->|"失效 / 重建"| RowLayout
    Visibility -.->|"重建展示资源，保留协议图像像素"| ImageCache
    Background --> Scene
```

终端绘制经过以下边界：

| 阶段 | 负责模块 | 复用与失效规则 |
|---|---|---|
| 传输输出与协议解析 | `oxideterm-terminal`、`oxideterm-terminal-graphics`、`oxideterm-terminal-engine` 和 `oxideterm-terminal-engine-core` | 图像与控制序列按顺序解析，配合 OxideTerm 自研批量字节解析器更新文本网格并产生图像事件。OSC 载荷批量扫描在 BEL 或 ESC 处停止，保留存储上限和分块输入状态。 |
| 网格与历史 | `oxideterm-terminal-engine-core` | 可写行使用完整单元格数组。历史行在有收益时采用重复尾部或打包存储；只读遍历不展开压缩行。 |
| 显示快照 | `oxideterm-terminal-model` 定义数据；`oxideterm-terminal-emulator` 从网格生成快照 | 行通过 `Arc` 共享单元格数据，并使用稳定行标识及绘制相关签名识别变化。 |
| 行布局与文字排版 | `oxideterm-gpui-terminal-view` 中的 `TerminalLayoutCache` | 行缓存键包含内容、选择区、光标、主题和高亮状态。行变化后，文本、列位置、单元格数和完整样式一致的片段仍可复用排版与绘制缓存；字号、单元格宽度或行高变化会使片段复用失效。 |
| 语义角色 | 终端逻辑行布局 | 分类依据逻辑行的绝对范围、当前输入状态和不可变命令标记快照。弱引用用于识别快照替换，不延长命令文本的生命周期。 |
| 字形批次与装饰线 | GPUI 的 `LinePaintCache` | 布局、颜色、缩放和渲染器资源有效时复用已准备的字形数据。整段统一的下划线和删除线复用字形，线条按当前样式绘制；局部装饰使用通用绘制路径。 |
| 协议图像显示 | 终端图像缓存和 GPUI 图像资源 | 图像标识、版本和来源裁剪区域决定缓存复用。共享像素租约统计解码内存；有容量限制的显示缓存和可见性共同控制渲染资源的保留。 |

对于共用基线且采用整数纵向栅格化的字形，批次以取整后的设备基线为锚点。纵向滚动时可以直接平移批次，避免重复准备字形，并保持原有栅格位置。带额外纵向排版偏移的字形继续按设备像素相位判断缓存是否有效。颜色在准备阶段完成色相归一化，每次绘制再应用当前不透明度。空白格跳过无用的前景色转换，主题默认背景复用已经转换的颜色。

这些职责分别位于[行布局](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element.rs)、[GPUI 字形绘制](../../../crates/gpui/gpui/src/text_system/line.rs)、[图像缓存](../../../crates/terminal/oxideterm-gpui-terminal/src/app/image_cache.rs)和[图像与网格同步](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/grid.rs)中。

### 提权与文件传输辅助

提权提示和 modem 传输是终端相邻辅助能力，不是普通输入文本：

- 提示检测只观察活跃终端输出。
- 凭据提交走专用 secret path，不得经过插件、AI 上下文、日志、录制或 shell history。
- 本地提权凭据作用于本地终端；SSH 提权凭据通过“活跃终端 -> 节点 -> 保存 owner”确定作用域。
- X/Y/ZMODEM 字节级状态由 `oxideterm-modem-transfer` 持有；GPUI 只负责请求文件/目录、显示进度，并把协议响应写回当前 PTY 或通道。
- 检测必须保持保守：除非协议上下文已被证明，普通命令输出和全屏 TUI 重绘都应回放为终端文本。

### 命令栏与右键动作

命令栏和终端右键菜单是工作区控件。它们可以发送文本、粘贴、选择、搜索、触发传输或路由命令，但其状态不应从终端标题或 prompt 文本推断。选择动作作用于终端 snapshot 和渲染坐标；会产生副作用的动作应通过明确的终端/session API 路由。

### 终端所有权规则

关闭终端面板会关闭该面板。不应把它解释为删除保存连接配置。根据运行时状态，SFTP、转发或 IDE 等其他消费者可能仍然需要这个节点，或者需要重连。

---

## SSH 连接注册表与运行时

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Node["NodeRouter<br/>逻辑节点、父节点路径与策略"]
    Registry["SshConnectionRegistry<br/>连接身份与物理状态"]
    Shared["共享物理连接"]
    Dedicated["消费者独占传输<br/>独立注册表键"]
    Consumers["已注册消费者<br/>终端、SFTP、IDE、转发、监控、路由器等"]
    External["获授权的 Public MCP 节点租约<br/>ConnectionConsumer::PublicMcp"]
    Release["释放单个消费者"]
    Retain["仍有活跃消费者<br/>保持传输可用"]
    Idle["共享传输只剩空闲持有者<br/>无消费者，或仅剩节点路由绑定"]
    Immediate["跳过空闲等待，移除连接条目"]
    Held["保持空闲<br/>已启用保活或未设置超时"]
    Cleanup["超时复核连接 ID、空闲代次和持有者<br/>移除满足条件的连接，并级联移除其已记录的后代连接"]
    Runtime["WorkspaceRuntimeEntity<br/>节点事件、探测与重连任务"]
    Monitor["连接监控<br/>运行时状态投影"]

    Node --> Registry
    Registry --> Shared
    Registry --> Dedicated
    Shared --> Consumers
    Dedicated --> Consumers
    External --> Consumers
    Consumers --> Release
    Release -->|"仍在使用"| Retain
    Release -->|"可进入空闲的共享连接"| Idle
    Release -->|"无持有者的独占、故障或已取消连接"| Immediate
    Idle -->|"不允许资源通道的临时发现连接"| Immediate
    Idle -->|"保活或无超时期限"| Held
    Idle -->|"到达超时期限"| Cleanup
    Registry -->|"经 NodeEventEmitter 传递物理连接状态"| Runtime
    Runtime -->|"探测与重连更新注册表状态"| Registry
    Registry -->|"连接快照"| Monitor
```

释放路径依据已注册消费者和连接身份，不依据前台标签是否可见。跳板子节点在使用传输期间保留父路径。原生 OxideSens 和插件钩子不单独占用 `ConnectionConsumer` 变体；外部 Public MCP 节点租约则有专用变体。

实现参考：[connection_registry](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs), [WorkspaceRuntimeEntity](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs).

SSH 连接池把远端运行时状态和界面标签页分离。

### 职责

- 跟踪活跃、空闲、已失效、正在重连和失败连接。
- 尽可能让消费者共享连接；节点通道策略要求独占时，为支持的消费者使用独占传输。
- 持有物理连接状态、注册表消费者、健康探测和空闲回收。
- 向工作区运行时和监控页面暴露连接快照。
- 将重连调度放在 `WorkspaceRuntimeEntity`，而不是监控页面。

### 消费者模型

```text
共享 SSH 连接
  |-- 终端消费者
  |-- SFTP 消费者
  |-- 转发消费者
  |-- IDE 消费者
  |-- Public MCP 节点租约
  `-- NodeRouter 消费者

消费者独占连接
  `-- 例如使用独立注册表键和物理传输的终端或 SFTP 消费者

原生 AI 和插件通过能力句柄、宿主快照或钩子使用能力。
注册表还可以跟踪 Monitor、X11Forward 与 MoshBootstrap 消费者。
```

### 监控模型

连接监控读取注册表和工作区运行时状态，应回答：

- 哪些节点在线？
- 哪些节点正在重连？
- 哪些节点失败？
- 哪些注册表消费者已附着？
- 哪些转发或传输需要处理？

### 主机工具模型

主机工具可使用选中的本机或 SSH 连接。原生应用负责挂载页面，接入窗口输入与终端启动；资源命令无需可见的终端窗格即可运行。

主机工具覆盖：

- 进程列表和进程动作。
- [容器和镜像管理](workspace.md#容器管理)。
- [Redis 端点发现和键浏览](workspace.md#浏览和编辑-redis-键)。
- 服务。
- tmux 会话、窗口和面板。
- 软件包清单。
- 系统日志。
- 监听端口和暴露风险提示。
- 文件系统和磁盘用量。
- 计划任务。
- CPU、内存、磁盘、GPU 和网络指标。

架构规则：

- `oxideterm-connection-monitor` 持有采样命令、解析逻辑、行签名、过滤器、动作命令构造和领域 DTO。
- `oxideterm-gpui-host-tools` 管理工具页面、选中目标、采样和操作状态；原生宿主挂载页面并接入工作区回调。
- 资源快照是运行时观察结果，可以刷新、失效或失败，但不会修改保存连接配置。
- `ConnectionRegistry` 持有物理 SSH 状态、健康探测、消费者登记和空闲清理。
- `WorkspaceRuntimeEntity` 调度活动探测、处理节点事件，并启动或取消重连任务。
- `ForwardingRuntimeService` 持有转发监听器和桥接任务。
- 监控页面不拥有 SSH 传输或重连生命周期。
- 重型或重复主机采样不得阻塞终端输入，也不能成为 SSH 连接归属的事实来源。

### 主机工具采样与操作

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Page["主机工具栏与面板<br/>选中主机、工具与可见性"]
    Owner["oxideterm-gpui-host-tools 的 HostToolsEntity<br/>采集、交互状态与结果投递"]
    Sample["随页面启停的资源与 GPU 采样"]
    Action["按需采集或用户操作"]
    Container["oxideterm-connection-monitor 中的容器命令构建器<br/>Docker、Podman、nerdctl 与 wslc"]
    Redis["oxideterm-connection-monitor 中的 Redis 命令构建器<br/>主机、Docker 或 Podman 上的 redis-cli"]
    Terminal["工作区终端桥接<br/>交互式容器 exec 与实时日志"]
    Route["主机命令执行目标<br/>本机 Shell 或所选 SSH exec 通道"]
    SampleState["资源采样状态或最新 GPU 样本"]
    Reliable["独立可靠队列<br/>包括容器采集与 Redis 操作"]
    Check["解析输出，仅接受匹配当前请求或目标的结果"]
    Ui["指标、资源列表与操作结果"]

    Page --> Owner
    Owner --> Sample
    Owner --> Action
    Action --> Container
    Action --> Redis
    Action -->|"其他主机采集和操作"| Route
    Container -->|"采集与操作命令"| Route
    Container -->|"交互式命令"| Terminal
    Redis -->|"发现端点，或经 stdin 浏览和编辑"| Route
    Sample -->|"本机采样 Shell 或 SSH 采样器"| SampleState
    Route --> Reliable
    Reliable --> Check
    SampleState --> Ui
    Check --> Ui
```

图中区分周期性观测与用户操作结果，采样流量不能拖延操作结果。隐藏页面改变采样活动，不会把 SSH 所有权交给页面。

实现参考：[主机工具状态](../../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs)、[桌面采集目标](../../../crates/connection/oxideterm-gpui-host-tools/src/entity/desktop.rs)、[容器发现](../../../crates/connection/oxideterm-connection-monitor/src/container/discovery.rs)、[Redis 操作](../../../crates/connection/oxideterm-connection-monitor/src/redis.rs)。


---

## SFTP 架构

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Ui["oxideterm-gpui-sftp 的 SftpWorkspaceEntity<br/>路径、选择与预览状态"]
    Node["NodeRouter 解析 SSH 节点<br/>浏览与传输后端持有路由租约"]
    Browse["SFTP 浏览会话<br/>按策略使用节点共享通道或独占 SSH 传输"]
    Preview["预览限制与内容渲染器<br/>经传输通道限量读取，不进入下载队列"]
    Request["传输请求<br/>方向、文件或目录、协议"]
    Manager["oxideterm-sftp 的 SftpTransferManager<br/>传输控制、并发与状态快照"]
    Resolve["SSH 传输执行器<br/>优先使用已保存或明确指定的协议，否则按设置选择"]
    Sftp["SFTP 传输通道<br/>支持时按偏移续传"]
    Scp["SCP 传输<br/>使用当前路由的 exec 通道，从头重试"]
    Control["暂停、恢复、取消或节点中断"]
    Outcome["进度与完成或错误"]
    ProgressStore["持久化传输进度<br/>协议、策略与受支持的续传偏移"]
    Resume["重连与重试决策<br/>SFTP 偏移或 SCP 从零开始"]

    Ui --> Node
    Node --> Browse
    Node -->|"为预览打开传输通道"| Preview
    Ui --> Request
    Request --> Manager
    Manager -->|"注册传输并获取并发许可"| Resolve
    Node --> Resolve
    Resolve -->|"选用 SFTP，或自动模式成功打开 SFTP"| Sftp
    Resolve -->|"选用 SCP，或自动模式找不到 SFTP 子系统但支持 SCP"| Scp
    Resolve -->|"通道错误或无可用协议"| Outcome
    Control --> Manager
    Sftp --> Outcome
    Scp --> Outcome
    Sftp -->|"保存受支持的传输进度"| ProgressStore
    Scp -->|"保存重试记录"| ProgressStore
    ProgressStore -->|"查找符合条件的未完成传输"| Resume
    Resume --> Request
```

节点上的浏览和预览使用 SFTP；SCP 使用传输路由上的 exec 通道。管理器负责传输控制，进度存储负责保留可续传或重试的记录，不依赖当前显示的进度行。

实现参考：[文件视图状态](../../../crates/transfer/oxideterm-gpui-sftp/src/state.rs)、[路由选择](../../../crates/app/oxideterm-gpui-app/src/workspace/sftp/runtime.rs)、[SSH 传输执行器](../../../crates/transfer/oxideterm-sftp/src/ssh_transfer.rs)、[传输管理器](../../../crates/transfer/oxideterm-sftp/src/transfer_manager.rs)。

图中展示的是节点支持的路径。独立 SFTP 和 FTP/FTPS 复用文件视图，各自管理端点运行时。SSH 路由在自动模式下优先使用 SFTP，只有 SFTP 子系统不可用且主机支持 SCP 时才切换；也可以在兼容的路由上显式选择 SCP。

### 职责

- 为已连接节点获取 SFTP 能力。
- 列出目录。
- 预览文件。
- 上传和下载文件。
- 在明确请求时写入文件内容。
- 管理传输进度。
- 在支持时于重连后重试或重新获取传输。

SCP 从现有 `NodeRouter` 连接句柄打开执行通道，绝不另建独立 SSH 传输。它遵循节点断开与取消的所有权规则，拒绝不安全的控制记录名称，把下载内容限制在用户选择的本地目标内，并使用生成的同级临时路径替换单文件。能力探测（包括否定结果）只在当前连接代次内缓存。

### 目录传输

目录传输和单文件传输使用不同执行路径。应用必须区分：

- 单文件上传。
- 单文件下载。
- 目录上传。
- 目录下载。
- 后台传输状态。

传输记录会保存所选协议。SFTP 可以从保存的字节偏移重新开始；SCP 只能在当前在线通道内暂停和继续，通道丢失后的失败记录只能从零字节重试，不能把已记录字节数当作续传偏移。

### 安全模型

远端文件写入就是目标主机上的真实写入。覆盖重要文件前，用户应确认路径、目标和备份状态。AI 和插件进行文件写入时应使用明确目标 和审批。

### 目录策略与路径边界

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Request["目录传输<br/>在当前 SSH 连接上确定使用 SFTP 或 SCP"]
    Sftp["SFTP 目录策略<br/>仍受支持时，续传沿用记录中的策略"]
    Archive["通过 SSH exec 传输 tar 归档流<br/>下载时在本地目标目录内解包"]
    Files["目录调度器<br/>有界文件并发"]
    Scp["通过 SSH exec 使用传统 SCP<br/>发送或解析有长度限制的控制记录"]
    Path["先暂存 SCP 下载<br/>落盘前校验接收的名称与本地目录边界"]
    Progress["记录传输字节、已完成条目和实际策略"]
    Complete["成功后删除续传记录"]
    Cleanup["取消或失败时停止当前操作<br/>SCP 重试从头开始"]

    Request -->|"SFTP"| Sftp
    Request -->|"SCP 可用，且已选 SCP 或自动模式下 SFTP 子系统不可用"| Scp
    Request -->|"没有可用协议"| Cleanup
    Sftp -->|"支持 tar，且目录特征或续传记录选用 tar"| Archive
    Sftp -->|"逐文件策略"| Files
    Archive -.->|"新传输因非控制类错误失败"| Files
    Archive -->|"取消、中断或关闭时不回退"| Cleanup
    Scp -->|"下载"| Path
    Scp -->|"上传"| Progress
    Archive --> Progress
    Files --> Progress
    Path --> Progress
    Progress -->|"成功"| Complete
    Progress -->|"取消或失败"| Cleanup
```

目录策略不能与单文件流式传输混为一谈。能力缓存限定在连接范围内。SCP 写入前校验协议名称与目标目录边界，不把持久记录中的字节数当作续传偏移。

实现参考：[directory_scheduler](../../../crates/transfer/oxideterm-sftp/src/session/directory_scheduler.rs), [tar_transfer](../../../crates/transfer/oxideterm-sftp/src/tar_transfer.rs), [paths](../../../crates/transfer/oxideterm-sftp/src/scp/paths.rs).


---

## IDE 架构

IDE 将项目状态、文本编辑、语法分析和文件访问交给不同的所有者。项目可以从 SSH 节点打开，也可以由终端的当前 Shell 环境转换而来。两个入口共用编辑器页面，但传输与恢复的生命周期不同。

### 职责

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Registry["oxideterm-gpui-app 的 IdeWorkspaceEntity<br/>页面注册表、节点索引、事件订阅"]
    Surface["oxideterm-gpui-ide 的 IdeSurface<br/>管理单个项目及其异步工作"]
    Model["oxideterm-ide-core 的 IdeWorkspace<br/>不依赖传输层的项目状态"]
    Editor["oxideterm-gpui-editor 的 TextEditorView<br/>输入、输入法、视口与绘制"]
    Fs["oxideterm-ide-fs 的 NodeAgentIdeFileSystem<br/>各页面持有所选后端"]
    Tasks["由 IdeSurface 管理的任务<br/>搜索、监控、后端准备与文件传输"]
    State["项目根目录、文件树、标签页<br/>已保存版本、修改与关闭状态"]
    Text["oxideterm-editor-core 的 TextBuffer<br/>文本、选区和撤销"]
    Lease["节点 IDE：独立的 SSH 消费者租约<br/>Shell IDE：绑定 ShellChannel"]
    Lifetime["页面隐藏时停用编辑器缓存和目录监控<br/>切换项目会使旧结果失效"]

    Registry -->|"注册 / 恢复 / 移除"| Surface
    Surface -->|"持有"| Model
    Surface -->|"持有各标签编辑器"| Editor
    Surface -->|"派发文件操作"| Fs
    Surface -->|"管理任务生命周期"| Tasks
    Model --> State
    Editor --> Text
    Fs -->|"持有当前页面的连接资源"| Lease
    Tasks --> Lifetime
```

| 层次 | 持有的状态与边界 |
|------|------------------|
| 应用层的 `IdeWorkspaceEntity` | 按标签页和节点注册项目页面，保留订阅与关闭历史，协调重连。它不拥有 SSH 传输。 |
| `oxideterm-gpui-ide` 的 `IdeSurface` | 持有单个项目的核心模型、编辑器视图、文件后端、搜索状态、Markdown 预览与后台任务句柄，将异步结果应用到当前项目。 |
| `oxideterm-ide-core` 的 `IdeWorkspace` | 持有根目录、文件树、编辑器标签元数据、缓冲区快照、已保存版本和未保存关闭决策，不依赖 GPUI、SSH 或 SFTP。 |
| `TextEditorView` 与 `oxideterm-editor-core` | 负责交互中的文本、光标、选区、撤销重做、查找替换、输入法处理和视口绘制。页面在保存、关闭和生成快照前，将当前文本同步到项目模型。 |
| `oxideterm-editor-syntax` | 根据文本快照计算语法元数据，不绘制 GPUI 元素，也不修改编辑器文本。 |
| `oxideterm-ide-fs` | 实现文件操作并持有限定范围的后端资源。节点 IDE 通过 `NodeRouter` 共享连接；终端绑定 IDE 使用选定的 Shell 通道。 |

### 编辑器与语法处理链

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Input["TextEditorView<br/>键盘、鼠标、输入法、查找替换"]
    Buffer["TextBuffer<br/>编辑事务与新文本版本"]
    Grammar["内置语法或 EditorLanguagePlugins<br/>语法与查询定义"]
    Request["原生编辑器缓存启用时发起语法请求<br/>跳过大文件和没有可用语法的文件"]
    Schedule["每个编辑器一次只运行一个专用任务<br/>忙碌时只保留最新请求的元数据"]
    Worker["oxideterm-editor-syntax 的 SyntaxSession<br/>解析共享文本快照，相邻版本有编辑信息时复用语法树"]
    Check["仅在缓存仍启用时发布<br/>代次、文本版本、语言均须匹配"]
    Metadata["高亮范围、折叠区域<br/>括号配对与缩进参考线"]
    Viewport["视口与布局缓存<br/>可见行、换行与选区"]
    Paint["GPUI 编辑器绘制"]
    Owner["IdeSurface 同步编辑器文本<br/>用于保存、关闭与快照"]

    Input --> Buffer
    Buffer --> Request
    Grammar --> Request
    Request --> Schedule
    Schedule -->|"任务开始时取快照"| Worker
    Worker --> Check
    Check --> Metadata
    Buffer --> Viewport
    Metadata --> Paint
    Viewport --> Paint
    Buffer -->|"共享文本"| Owner
```

`TextBuffer` 提供带版本的文本快照。编辑器在后台调度 Tree-sitter，使用内置或语言插件提供的语法与查询定义。高亮、折叠、括号配对和缩进参考线以字节范围元数据返回。前台只接受代次、文本版本和语言仍然匹配，且编辑器渲染缓存处于启用状态的结果。

语法任务执行期间，编辑器只保留最新的待处理请求，不并行启动多个解析器。隐藏编辑器会使待处理语法任务失效，并释放派生的语法与布局缓存，同时保留文本缓冲区；重新显示时再请求解析。大文件或缺少语法定义时，文本仍可显示，不要求先获得语法元数据。

IDE 与 SFTP 编辑器复用搜索栏和搜索模型，支持大小写选项、正则表达式、多行输入和捕获组替换。终端搜索使用相同匹配能力，默认单行输入。输入视口统一光标、选区和输入法坐标，各输入框独立保留编辑历史。Markdown 预览由项目页面持有，通过原生 Markdown 渲染器绘制。

### 与 SFTP 的关系

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Node["节点项目入口<br/>节点身份与所选访问方式"]
    Shell["终端转换入口<br/>当前用户、容器与目录"]
    Router["NodeRouter<br/>共享 SSH 连接上的 IDE 消费者"]
    BoundShell["绑定 ShellChannel<br/>只允许 Commands 或 Agent"]
    Sftp["NodeSftpIdeFileSystem<br/>节点的 SFTP 子系统"]
    Channel["IDE 持有的独立 SSH 通道<br/>Commands 或 Agent，不依赖终端窗格"]
    Commands["纯 Shell 协议<br/>文件操作与有界搜索"]
    Agent["远端 Agent RPC<br/>文件、搜索与符号服务"]
    Watch["目录监控<br/>节点项目可见，且注册的 Agent 会话已就绪"]
    Results["类型化文件结果与错误<br/>文本格式与文件版本"]
    Tree["IDE 文件树<br/>上传或下载单个文件"]
    Backend["使用项目原有后端<br/>终端绑定失效时不会转用主机节点"]
    Transfer["NodeAgentIdeFileSystem::transfer_file<br/>覆盖策略、进度与取消"]
    TransferSftp["通过节点使用 SFTP<br/>暂存上传或下载文件"]
    TransferRpc["通过已绑定的 Commands 或 Agent 文件 RPC<br/>要求支持 single-file-transfer"]
    FileResult["下载成功后写入最终位置<br/>上传后刷新目标目录与符合条件的未修改标签"]
    TransferError["报告当前传输失败<br/>取消时不显示错误"]

    Node --> Router
    Shell --> BoundShell
    Router -->|"选择 SFTP"| Sftp
    Router -->|"选择 Commands / Agent"| Channel
    Channel --> Commands
    Channel --> Agent
    BoundShell --> Commands
    BoundShell --> Agent
    Sftp --> Results
    Commands --> Results
    Agent --> Results
    Node -->|"后端支持监控时"| Watch
    Tree --> Transfer
    Transfer --> Backend
    Backend -->|"SFTP 项目"| TransferSftp
    Backend -->|"已绑定 RPC 会话"| TransferRpc
    Backend -->|"绑定不可用或缺少所需能力"| TransferError
    TransferSftp -->|"成功"| FileResult
    TransferRpc -->|"成功"| FileResult
    TransferSftp -->|"失败或取消"| TransferError
    TransferRpc -->|"失败或取消"| TransferError
```

图中展示显式选择的文件后端。SFTP 是文件访问的一种实现，项目状态和编辑缓冲区仍由 IDE 管理。核心层定义同步与异步文件系统合同，覆盖读取、目录列举、版本检查和写入。`LocalIdeFileSystem` 也实现了本地磁盘合同，但此处的项目页面通过 `NodeAgentIdeFileSystem` 装配。

从文件树上传与下载时，SFTP、Commands 和 Agent 使用[同一传输入口](../../../crates/editor/oxideterm-ide-fs/src/agent/transfer.rs)。进度和取消操作由 [IDE 页面](../../../crates/editor/oxideterm-gpui-ide/src/surface/transfer.rs)管理；旧版 Agent 需要更新到支持 `single-file-transfer` 的版本后才能传输。

| 访问路径 | 环境与能力 |
|----------|------------|
| 节点 + SFTP | 获取节点的 SFTP 子系统并持有独立 IDE 消费者；关闭无关终端不会释放该消费者。 |
| 节点 + Commands 或 Agent | 通过节点打开 IDE 自己的通道。Commands 提供 Shell 文件操作；Agent 提供 RPC 文件操作与符号服务。 |
| 终端 + Commands 或 Agent | 绑定当前 Shell，保留用户、容器和工作目录，不能替换成节点的 SFTP 或默认 exec 环境。 |

纯 Shell 搜索有执行与结果数量边界，写入保留版本冲突检查和临时文件权限限制。Remote Agent 1.0.1（协议 7）提供 RPC 文件操作、目录监控、单文件传输以及符号定义查找（定位文件并打开返回的行列位置）。在全部 Remote IDE 访问模式（Remote Agent、SSH Commands、Shell-IDE 与 SFTP）中，只读预览共用同一套文件预览插件、图片/字体/压缩包渲染器、超大文件分块流式文本/日志预览，以及内置只读 SQLite 工作台交接（具备私有临时目录权限、仅提取证书并剔除私钥的 PEM 处理，以及经过 WAL 一致性检查的 SQLite 快照）。目录监控还取决于后端能力，终端绑定 IDE 不启用此能力。Tree-sitter 语法元数据和 Agent 符号查找是两条独立路径，不构成通用 LSP 客户端。

### 保存、关闭与恢复

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Trigger["保存请求<br/>手动保存、关闭前保存或切走时自动保存"]
    Snapshot["将编辑器同步到 IdeWorkspace<br/>记录文本、修订、格式与文件版本"]
    Serial["同一文件标签串行保存<br/>合并后续保存请求"]
    Write["携带预期版本交给后端写入<br/>支持时使用原子替换"]
    Completion["校验项目代次、文件标签和文件位置<br/>丢弃过期结果"]
    Success["写入成功<br/>比较当前状态与已提交快照"]
    Conflict["远端版本冲突<br/>取消、重载或显式覆盖"]
    Failure["写入失败<br/>保留未保存文本、停止排队的保存并显示错误"]
    Clean["没有后续修改<br/>标为已保存；必要时完成待处理关闭"]
    Dirty["后续修改保持未保存"]
    Pending["使用最新缓冲区内容与刚写入的文件版本"]
    Reconnect["节点 IDE 重连快照<br/>项目路径、打开的文件、未保存文本和文件格式"]
    Restore["重新绑定所选后端并恢复缓冲区<br/>不覆盖当前有未保存修改的缓冲区"]
    Suppress["跳过快照之后已明确关闭的项目"]

    Trigger --> Snapshot
    Snapshot --> Serial
    Serial --> Write
    Write --> Completion
    Completion -->|"成功"| Success
    Completion -->|"冲突"| Conflict
    Completion -->|"其他错误"| Failure
    Success -->|"一致"| Clean
    Success -->|"已有修改"| Dirty
    Dirty -->|"有待处理的保存请求"| Pending
    Pending --> Write
    Reconnect -->|"仍可恢复"| Restore
    Reconnect -->|"用户已关闭最后一个项目页面"| Suppress
```

文件内容携带编码、BOM、换行格式，以及用于冲突检查的已保存文件版本。仅当后端声明支持时，页面才选择原子替换。写入成功后记录本次提交的文本与修订；写入期间新增的编辑仍保持未保存状态。同一标签的多次保存请求会串行执行并合并，不并发写入。已启用的自动保存目前在切离有修改的编辑器标签时触发。

| 生命周期事件 | 状态与清理规则 |
|--------------|----------------|
| 关闭未保存文件或离开项目 | 由所有者请求保存、丢弃或取消。保存失败或出现更新的编辑时，不能静默完成待处理关闭。 |
| 隐藏 IDE 页面 | 停止页面采样和目录监控，暂停隐藏编辑器的缓存；保留缓冲区与节点消费者。可见性变化不取消用户已请求的文件操作。 |
| 节点连接中断 | 停止采样与监控，使搜索结果失效，标记项目断连并释放旧后端消费者。重连快照包含项目路径、打开文件、未保存文本和文件格式。 |
| 恢复节点 IDE | 重新绑定所选后端，恢复同一项目。不会替换已经打开的其他项目，也不会恢复快照之后由用户关闭的项目。快照中的未保存文本只回填到干净缓冲区，更新的本地编辑优先。 |
| 终端绑定 IDE | 不进入节点 IDE 重连快照。它的绑定属于来源 Shell；返回终端时仍需经过未保存修改决策。 |
| 释放页面 | 取消后端准备及所持有的采样、监控任务，完成监控清理，只释放本所有者的资源；其他 IDE 或 AI 消费者保留各自的租约。 |

重连快照属于运行时恢复状态，不表示未保存文本已经写入磁盘。代次检查阻止过期的项目、搜索和语法结果应用到替换后的所有者或更新的请求。

实现参考：[应用注册与重连](../../../crates/app/oxideterm-gpui-app/src/workspace/ide.rs)、[页面生命周期](../../../crates/editor/oxideterm-gpui-ide/src/surface/lifecycle.rs)、[编辑操作与保存完成](../../../crates/editor/oxideterm-gpui-ide/src/surface/editor_actions.rs)、[语法调度](../../../crates/editor/oxideterm-gpui-editor/src/surface/syntax_task.rs)、[文件系统合同](../../../crates/editor/oxideterm-ide-core/src/filesystem.rs)和[后端绑定](../../../crates/editor/oxideterm-ide-fs/src/agent/binding.rs)。

### 用户规则

关闭 IDE 标签页或重连不稳定主机前，先检查未保存缓冲区。恢复过程可以重建访问能力和内存中的项目状态，保存或丢弃编辑仍是独立决策。

---

## 端口转发架构

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Rule["保存规则或手动请求<br/>节点身份、方向与端点"]
    Tunnel["独立 SSH 隧道配置<br/>无需终端即可获取 SSH 路由"]
    Service["ForwardingRuntimeService<br/>节点路由、消费者绑定与恢复"]
    Route["NodeRouter<br/>无需终端窗格即可解析传输连接"]
    Manager["oxideterm-forwarding 的转发注册表与节点转发管理器"]
    Local["本地监听器<br/>接入套接字到 SSH 直连通道"]
    Remote["远端绑定请求<br/>转发通道到本地端点"]
    Socks["动态监听器<br/>SOCKS 目标到 SSH 直连通道"]
    Bridge["规则持有自己的 SSH 消费者租约与桥接任务"]
    Snapshot["已保存规则与运行状态<br/>从活动规则读取流量统计"]
    View["ForwardingWorkspaceEntity 为 oxideterm-gpui-forwards 提供数据"]
    Stop["停止、删除、节点失联或应用关闭"]
    Cleanup["关闭本地监听或取消远端绑定<br/>停止桥接任务并释放规则租约"]
    Restore["在新连接上恢复符合条件的规则<br/>尊重快照后发出的停止或删除请求"]
    Rejected["拒绝要求独占的单通道连接"]

    Rule --> Service
    Tunnel --> Service
    Service --> Route
    Route -->|"SSH 连接可用"| Manager
    Service -->|"单通道策略"| Rejected
    Manager --> Local
    Manager --> Remote
    Manager --> Socks
    Local --> Bridge
    Remote --> Bridge
    Socks --> Bridge
    Service -->|"离线时仍显示已保存规则"| Snapshot
    Manager -->|"规则运行状态"| Snapshot
    Bridge -->|"活动规则的流量"| Snapshot
    Snapshot --> View
    Stop --> Service
    Service -->|"停止、移除或挂起"| Cleanup
    Cleanup --> Snapshot
    Restore --> Service
```

服务独立于界面挂载持有在线监听器。关闭终端或隐藏转发页面不会停止规则。停止已保存规则不会为了清理而连接主机；重连恢复必须使用新的连接身份。

实现参考：[运行时服务](../../../crates/connection/oxideterm-forwarding/src/service.rs)、[转发管理器](../../../crates/connection/oxideterm-forwarding/src/manager.rs)、[挂载视图](../../../crates/app/oxideterm-gpui-app/src/workspace/forwards/mount.rs)、[重连](../../../crates/connection/oxideterm-forwarding/src/service/reconnect.rs)。

端口转发是连接级能力。

### 转发类型

- **Local**：本地端口连接到远端目标。
- **Remote**：远端端口反连到本地目标。
- **Dynamic**：SOCKS 风格动态转发。

### 运行时职责

- 创建监听器或远端转发请求。
- 跟踪运行、失败、停止或挂起状态。
- 将转发附着到所属节点。
- 重连成功后恢复已保存或挂起的转发。
- 端口冲突或连接失败时显示可操作错误。

### 自动启动规则

只有当转发应随所属连接打开而启动时，才使用自动启动。否则应从转发页面手动启动。

---

## 内置数据库工作台架构

数据库会话是独立于终端和 SFTP 的一等工作区标签页。该架构将引擎无关合同、本地 SQLite 执行、虚拟化网格渲染与插件提供的驱动清晰分离：

- **`oxideterm-db-core`：**定义引擎无关的 `DatabaseBackend` trait、Schema/查询/变更 DTO、能力标记、用于超大文本/BLOB 值的 `Deferred` 单元格句柄（`db.cell.read`），以及结构化数据库错误码。
- **`oxideterm-sqlite`：**纯领域引擎，在独立工作线程中封装 `rusqlite` 并提供中断句柄、Schema 自省、分页浏览、事务化暂存编辑、可视化 DDL、ER 图构建、BI 图表、Mock 数据、代码生成，以及基于 SIMD 加速的 CSV/JSON/XLSX/SQL 导入导出。
- **`oxideterm-gpui-database` 与 `oxideterm-gpui-datagrid`：**原生工作台界面，负责标签级会话、对象树、SQL 编辑器（`TextEditorView`）、单元格检查器、ER 图画布、DBA 面板，以及虚拟化多单元格 DataGrid 渲染与复制。
- **本地与 SFTP SQLite 预览交接：**在本地文件管理器或 SFTP 中预览 `.sqlite`、`.sqlite3` 或经文件头校验的 `.db` / `.db3` 文件时，直接路由至内置只读工作台标签页，复用 SFTP 的安全临时快照目录及传输前后的 WAL/日志一致性检查。
- **开放 `db.*` 插件协议：**插件市场中的数据库插件在清单中声明 `workbench: "database"`（以及可选的 `supportsSshTunnel`），并通过 `oxideterm-gpui-plugins` 中的 `PluginDatabaseBackend` 实现 `db.connect`、`db.schema.list`、`db.table.browse`、`db.cell.read`、`db.query.execute`、`db.query.cancel`、`db.rows.mutate` 与 `db.disconnect`。当请求 SSH 隧道时，宿主通过 `ForwardingRuntimeService` 与 `NodeRouter` 托管临时 SSH 跳板隧道，同时保持数据库凭据清零且不进入明文设置。

---

## 远程桌面与 WSL 图形

应用设置和查看器操作见 [RDP、VNC 与 SPICE](desktop.md#远程桌面)。

远程桌面配置区分显式空密码与尚未提供凭据。查看器将会话剪贴板选项与提供程序实际支持的能力取交集，再交给工作进程。SSH 隧道端点属于当前路由，不是保存的服务器身份。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Profile["保存的 RDP/VNC/SPICE 配置<br/>元数据与凭据引用"]
    Provider["已启用且兼容的市场插件<br/>由受信任的插件注册表选出"]
    Gateway["可选 SSH 跳板隧道<br/>ForwardingRuntimeService 启动回环监听器"]
    Owner["oxideterm-gpui-remote-desktop 的 RemoteDesktopSessionEntity<br/>持有隧道租约、输入和帧缓冲"]
    Worker["oxideterm-remote-desktop / oxideterm-remote-surface<br/>子进程、共享内存帧或标准输入输出回退"]
    Helper["外部 RDP、VNC 或 SPICE 辅助进程"]
    Spice["SPICE 辅助进程内的 OxideSpice<br/>主通道、显示、输入和光标<br/>可选的播放、录音、USB、智能卡和端口通道"]
    Playback["辅助进程播放 PCM<br/>PcmS16LePlayback"]
    Record["辅助进程采集麦克风<br/>SPICE Record 使用 PcmS16LeCapture，RDP 使用 AUDIO_INPUT"]
    Routing["GUI 进程中共享的 macOS HostAudioRoutingArbiter<br/>支持 AirPods 自动切换"]
    Wsl["oxideterm-wsl-graphics<br/>发行版、VNC 服务与子进程"]
    Vnc["WSL VNC 端点"]
    WslViewer["内置 WSL 图形转发查看器"]
    X11["oxideterm-x11-forwarding<br/>DISPLAY、xauth 与通道桥接"]
    XServer["本地 X 服务器"]

    Profile --> Owner
    Profile -->|"已设置 SSH 跳板"| Gateway
    Provider --> Owner
    Gateway -->|"回环端点与当前会话的租约"| Owner
    Owner -->|"StartConnect、输入和会话请求"| Worker
    Worker -->|"启动辅助进程并写入请求"| Helper
    Helper -->|"画面与事件"| Worker
    Worker -->|"投递帧与事件"| Owner
    Helper <-->|"SPICE 适配器交换请求和事件"| Spice
    Helper -->|"播放已启用且受支持时接收远端音频"| Playback
    Record -->|"单独启用且支持采集时发送本机 PCM"| Helper
    Owner -->|"按播放活动获取或释放租约"| Routing
    Routing -->|"回复对应音频代次的 AudioRoutingReady"| Worker
    Wsl -->|"启动并持有 VNC 服务"| Vnc
    WslViewer <-->|"直接使用 RFB，不经过市场辅助进程"| Vnc
    X11 <-->|"双向桥接 X11 通道"| XServer
```

图形会话是视觉运行时页面。即使远端视觉程序由终端或命令启动，它也不属于终端缓冲区。

图形远程功能分为三条相关但独立的路径：

- **WSL 图形**：`oxideterm-wsl-graphics` 拥有 WSL 发行版探测、VNC server 启动、桌面/应用子进程和清理。
- **远程桌面**：`oxideterm-gpui-remote-desktop` 管理查看器状态、后台帧合成与视频解码策略（**自动** / **优先硬解** / **仅用软解**）；`oxideterm-remote-desktop` 管理辅助进程及其二进制协议；`oxideterm-remote-surface` 负责跨 macOS、Windows 与 Linux 由宿主创建的零拷贝共享内存像素映射（对旧版辅助进程透明回退至按帧传输的标准输入输出）；`oxideterm-pixels` 提供面向原生 Metal、Direct3D 11 或 WGPU GPU 表面的 SIMD 加速像素变换。工作任务启动受信任插件注册表选出的 RDP、VNC 或 SPICE 可执行文件，这些文件由插件分别安装。支持音频的辅助进程用 `oxideterm-pcm-audio` 播放或采集；在 macOS 上，由 GUI 进程单独协调播放时的系统音频路由。当隐藏的远程桌面标签页没有活跃的 Public MCP 观察者时，会暂停帧呈现以节省开销，同时保持辅助进程会话存活。
- **SSH X11 转发**：`oxideterm-x11-forwarding` 拥有 DISPLAY、xauth、假 cookie、setup rewrite 和 SSH X11 channel 桥接语义；它不是完整桌面查看器。

### 职责

- 将图形会话与终端标签页分开跟踪。
- 通过图形运行时启动或重连后端图形会话。
- 将 GPUI 查看器连接到后端 framebuffer 来源。
- 把键盘、指针和滚轮输入路由到 viewer worker。
- 将渲染帧保留为查看器状态，而不是终端输出或 scrollback。

### 所有权规则

WSL 图形转发管理自己的 VNC 服务和子进程。内置查看器直连该 VNC 端点，与插件提供的 VNC 连接分开。

RDP、VNC 和 SPICE 的保存配置及凭据引用由 `oxideterm-connections` 管理。配置选择 SSH 跳板时，会话通过对应的 SSH 节点持有隧道租约，工作任务收到的是单独的传输端点，不会改写保存的服务器身份。帧恢复与输入的归属见[远程桌面开发指南](../../development/zh-Hans/remote-desktop.md)。

远端显示器布局和本地画面适配是两回事。有多个活动显示器时，调整窗口只改变本地显示，不覆盖远端布局。只有一个显示器时，查看器可以按可视区域请求远端分辨率。

### 帧投递与辅助进程生命周期

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Session["RemoteDesktopSessionEntity<br/>标签身份与当前工作任务代次"]
    Worker["远程桌面工作任务<br/>辅助进程启动、请求与关闭"]
    Engine["受信任 RDP / VNC / SPICE 辅助进程<br/>协议引擎独立于应用"]
    Frames["后台事件读取器<br/>将像素转换为不透明 BGRA"]
    Queue["有界帧投递队列<br/>基准帧与脏区域"]
    Hidden["查看器隐藏且没有观察者<br/>只保留最新可用画面，工作任务继续运行"]
    Recovery["帧序列缺失或队列超限<br/>请求新的基准帧"]
    Validate["分批处理当前工作任务的帧<br/>丢弃过期图形代次，重置后等待新基准帧"]
    View["GPUI 查看器<br/>帧缓冲与输入坐标"]
    Mcp["Public MCP 画面快照<br/>取自同一会话的帧缓冲"]
    Watch["可见的查看器或活跃的 Public MCP 画面观察者"]
    Input["键盘和指针输入<br/>相对模式下点击捕获指针并发送位移<br/>按 Escape 或失去焦点时释放"]
    Close["关闭或替换工作任务<br/>释放远端输入状态，再停止并回收辅助进程"]

    Session --> Worker
    Worker --> Engine
    Engine --> Frames
    Frames --> Queue
    Watch -->|"启用按批次投递"| Queue
    Queue -->|"不呈现时"| Hidden
    Queue -->|"增量帧序列需要恢复"| Recovery
    Hidden -->|"保留画面不足以恢复增量序列"| Recovery
    Recovery -->|"当前会话发送 RequestFrame"| Worker
    Queue -->|"可呈现"| Validate
    Validate --> View
    Validate --> Mcp
    Input --> Session
    Close --> Session
```

输入派发与帧投递分开处理。查看器等待新图形代次的基准帧，并丢弃已退役任务的事件。即使查看器隐藏，只要有活跃的 Public MCP 画面观察者，仍会投递帧。替换可执行文件前先回收辅助进程。

实现参考：[后台工作任务](../../../crates/desktop/oxideterm-remote-desktop/src/worker.rs)、[帧队列](../../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs)、[会话生命周期](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs)、[查看器帧状态](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs)、[工作区会话桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs)。

### 远端布局与本地适配

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Connect["连接或重连<br/>以初始尺寸和辅助进程支持的布局启动"]
    Change["显示器布局变化<br/>已开启使用所有显示器，且提供方支持多屏"]
    Layout["跳过空布局和未变化的布局<br/>剩一块屏幕时按视口调整布局"]
    Window["测量到视口或窗口大小变化"]
    Follow["跟随窗口大小<br/>去重并合并短时间内的自动调整请求"]
    Manual["适应当前窗口或选择分辨率<br/>固定分辨率会关闭跟随窗口大小"]
    Resize["远端 Resize 请求<br/>已连接、协商支持且未处于活动多屏布局"]
    Remote["辅助进程和服务器协商远端尺寸"]
    FitMode["切换拉伸填充"]
    Fit["本地绘制范围和输入映射<br/>不请求更改远端尺寸"]

    Connect -->|"StartConnect"| Remote
    Change --> Layout
    Layout -->|"UpdateDisplayLayout"| Remote
    Window --> Fit
    FitMode --> Fit
    Window -->|"已开启跟随"| Follow
    Follow --> Resize
    Manual --> Resize
    Resize -->|"Resize"| Remote
```

单屏时，选择固定分辨率会停止自动跟随窗口。多屏时，活动显示器变化会重新计算布局；热插拔暂时读不到显示器时保留上一次布局。

实现参考：[布局与尺寸更新](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs)、[查看器控件](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/panel.rs)、[布局模型](../../../crates/desktop/oxideterm-remote-desktop/src/model.rs)。


---

## 重连与恢复

多个打开请求使用同一条 SSH 路由时，连接链与节点锁会协调有冲突的操作。待处理的重连等活动连接链完成后再继续；仅仅显示某个窗格不会触发第二条传输连接。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Detect["SSH 链路断开且已开启重连<br/>动态发现节点另行处理"]
    Owner["WorkspaceRuntimeEntity<br/>合并根节点请求，按节点管理重连任务"]
    Snapshot["记录受影响的节点子树<br/>旧连接 ID、终端会话、转发与 IDE"]
    Grace["读取未完成的传输记录并探测旧 SSH 连接"]
    Recovered["保留恢复的连接<br/>处理等待的终端请求并恢复转发会话"]
    Connect["先重连根节点，再沿父路径重连失联子节点<br/>限制重试次数"]
    Identity["拒绝过期的任务或连接结果"]
    Terminals["重新绑定 SFTP 和 Public MCP 节点租约<br/>重新挂载终端窗格"]
    Restore["按需恢复转发规则<br/>再续传未完成的文件并恢复 IDE"]
    Report["记录各阶段结果并通知用户"]
    Cancel["用户断开、移除或关闭应用"]
    Stop["取消所属连接尝试与探测<br/>拒绝过期完成结果"]
    Manual["手动重连普通节点的终端"]
    Pane["复用就绪路径或将窗格加入重开队列<br/>按需连接尚未就绪的各跳"]
    Discovery["对动态发现的 SSH 目标手动重连"]
    Resolve["重新向发现提供方解析目标<br/>校验当前请求并比较解析出的访问身份"]
    ExistingNode["在原节点启动替换连接<br/>重连前记录该节点的状态"]
    Separate["访问身份不同或无法确认时可打开独立会话<br/>不重新绑定原节点"]

    Detect --> Owner
    Owner --> Snapshot
    Snapshot --> Grace
    Grace -->|"旧连接仍为当前连接且可用"| Recovered
    Grace -->|"到期或失联"| Connect
    Connect -->|"连接成功"| Identity
    Connect -->|"重试耗尽或失败"| Report
    Identity -->|"仍有效"| Terminals
    Terminals --> Restore
    Recovered --> Report
    Restore --> Report
    Cancel --> Stop
    Manual --> Pane
    Discovery --> Resolve
    Resolve -->|"访问身份未变"| ExistingNode
    ExistingNode --> Identity
    ExistingNode -->|"替换连接失败"| Report
    Resolve -->|"访问身份不同或未确认"| Separate
    Resolve -->|"发现请求过期或失败"| Report
```

运行时负责协调恢复，丢弃取消或更换任务后才返回的结果。动态发现的 SSH 节点通过提供方重新解析目标，不走保存连接的宽限期重试。AI 和插件由各自的运行时重新获取资源。

实现参考：[重连任务管理](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs)、[SSH 恢复阶段](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/nodes.rs)、[动态发现目标重连](../../../crates/app/oxideterm-gpui-app/src/workspace/discovery/open.rs)。

重连是跨多个子系统的工作流，不是单纯终端事件。

### 恢复输入

一次恢复可能需要：

- 节点状态。
- 连接状态。
- 终端面板。
- SFTP 传输。
- 转发规则。
- IDE 工作区。
- 通知和错误。

### 概念管线

```text
检测已失效状态
  -> 快照受影响消费者
  -> 尝试重连
  -> 重建或刷新终端访问
  -> 恢复转发
  -> 恢复或重试传输
  -> 重新打开或刷新 IDE 状态
  -> 更新监控和通知

AI 和插件能力句柄不是直接重连阶段。它们通过运行时边界观察节点或连接
代次变化，并在后续调用中失效、刷新或重新获取资源。
```

### 用户流程

1. 打开连接监控。
2. 找到受影响节点。
3. 重连或等待重连。
4. 刷新 SFTP、IDE、转发或 AI 目标状态。
5. 验证任何写入、传输或命令结果。

---

## 设置与持久化

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Ui["oxideterm-gpui-settings-view<br/>桌面设置草稿与编辑请求"]
    Cli["CLI 设置变更"]
    Model["桌面 SettingsStore<br/>内存中的 PersistedSettings"]
    CliGuard["规范化并检查变更<br/>有校验警告、仅预览或没有变更时不写入"]
    Write["SettingsStore 或 save_settings_to_path<br/>加锁清理并原子替换文件"]
    File["settings.json 设置封装<br/>格式版本、设置和时间戳"]
    Apply["桌面将设置应用到相应运行模块<br/>主题、终端等"]
    Secret["发现源凭据输入"]
    Store["在凭据存储中暂存新凭据<br/>设置只持久化版本引用"]
    Error["存储拒绝无效或不可读取的内容<br/>或返回写入失败"]

    Ui -->|"普通偏好设置修改"| Model
    Model -->|"普通修改立即应用，外部修改重载后应用"| Apply
    Model -->|"保存"| Write
    Cli --> CliGuard
    CliGuard -->|"已批准写入且有变更"| Write
    Write -->|"已保存"| File
    Write -->|"写入失败"| Error
    File -->|"桌面监控并重新加载外部改动"| Model
    Secret --> Store
    Store -->|"保存发现源元数据"| Write
```

共享持久化不表示外部 CLI 变更会立即更新所有挂载视图，桌面仍需加载并应用新状态。凭据值使用独立存储，设置只保留安全元数据或引用。

实现参考：[设置界面](../../../crates/settings/oxideterm-gpui-settings-view/src/lib.rs)、[设置存储](../../../crates/settings/oxideterm-settings/src/store.rs)、[规范化](../../../crates/settings/oxideterm-settings/src/normalize.rs)、[应用到桌面运行时](../../../crates/app/oxideterm-gpui-app/src/workspace/root/runtime_settings.rs)、[CLI 设置命令](../../../crates/app/oxideterm-cli/src/settings.rs)。

设置是持久化应用状态。桌面设置页面是交互式编辑设置的主要入口。

### 设置领域

- 通用应用行为。
- 外观和主题。
- 终端行为。
- 本地终端行为。
- 终端图像、背景图片和传输辅助。
- SSH 行为。
- 提权凭据。
- SFTP 行为。
- IDE 行为。
- AI 供应商和模型设置。
- AI 记忆、工具调用，以及知识库嵌入与检索设置。
- 插件。
- 云同步。
- 便携运行时。
- 快捷键。
- 帮助和更新通道。

### 持久化规则

设置应保存配置，而不是凭据值。凭据字段应写入凭据感知存储。

提权凭据条目需要拆分：标签、提示匹配器、启用状态和保存节点作用域属于配置；密码或等价秘密值只能通过凭据感知边界保存。

### CLI 关系

CLI 伴侣工具是共享持久化模型的脚本和维护入口，覆盖设置、连接、转发、插件、
快捷命令、凭据、便携包、诊断、报告、批处理计划、备份和云同步。CLI 可以请桌面
应用打开终端或连接，运行状态由桌面进程管理。修改型命令通常使用 dry-run
计划和 `--yes` 确认。探索性或视觉配置应使用桌面设置页面。

---

## 云同步、备份与便携包

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Start["手动或按设置自动运行 Cloud Sync v3<br/>使用已配置的同步范围"]
    Recover["由各配置所有者恢复本地待处理日志"]
    Prepare["CloudSyncOperationService<br/>操作许可与 PreparedSync"]
    Replica["Cloud Sync v3<br/>本地副本与按写入者区分的远端加密发布记录"]
    Plan["计划摘要与冲突候选<br/>无远端数据时默认上传，已有远端历史的首次同步默认下载"]
    Review["审阅同步方向与冲突选择"]
    Apply["PreparedSync.apply<br/>从当前配置所有者重新读取并合并范围内字段"]
    Journal["配置有变化时先记日志，再写入配置并提交副本<br/>否则只保存副本"]
    Refresh["安排刷新受影响的运行模块"]
    Finish["AppliedSync.publish<br/>完成下载或处理待发布记录"]
    Publish["持久化待发布的加密 .oxide 记录<br/>上传并确认；上传失败时保留待发布记录"]
    Prune["按条件删除本写入者已被替代的远端发布记录<br/>远端删除失败时报告清理待完成"]
    Outcome["分别记录本地应用、下载、发布、冲突与待完成操作"]
    Error["报告恢复、准备、应用或发布失败"]

    Start --> Recover
    Recover --> Prepare
    Prepare --> Replica
    Replica --> Plan
    Plan -->|"手动、首次同步或有冲突"| Review
    Review -->|"已确认所选内容"| Apply
    Plan -->|"自动同步、非首次且无冲突"| Apply
    Apply --> Journal
    Journal --> Refresh
    Journal --> Finish
    Finish -->|"上传或合并：需要发布且没有待清理的本地操作"| Publish
    Finish -->|"下载或本地清理待完成"| Outcome
    Finish -->|"上传或合并，本地清理已完成，且无需新增发布"| Prune
    Publish -->|"发布已确认"| Prune
    Prune --> Outcome
    Recover -->|"恢复失败"| Error
    Prepare -->|"准备失败"| Error
    Apply -->|"应用失败"| Error
    Publish -->|"发布失败"| Error
```

Cloud Sync v3 分开处理本地应用和远端发布。合并前重新读取各存储，将网络请求期间的编辑纳入合并。每份 v3 发布记录都是使用同步密码加密的副本快照；迁移时可读取旧版结构化备份。下载不会写入远端；若本地应用成功后发布失败，可重试已暂存的发布记录。

实现参考：[准备、应用和发布](../../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs)、[v3 发布格式](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/publication.rs)、[恢复日志](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/recovery.rs)、[桌面因果同步](../../../crates/settings/oxideterm-gpui-cloud-sync/src/runtime/causal.rs)。

云同步、备份和 `.oxide` 包作用于持久化状态，不作用于在线终端字节。

### 云同步

云同步将选定本地状态与配置的远端后端对齐。当前模型支持 WebDAV、HTTP JSON、
Dropbox、OneDrive、Google Drive、GitHub Gist、S3 和 Git，并支持按分区选择同步范围。
自动上传、冲突阻止、同步历史和最多五个本地回滚备份由本地状态机管理。UI 与 CLI
共用结构化同步模型；在线节点和终端缓冲区不是同步对象。执行 push、pull、apply 或
冲突解决这类改变方向的操作前，应能检查状态。

### 备份

备份用于保护高影响变更前的状态：

- 批量导入。
- 同步应用。
- 恢复。
- 插件迁移。
- 设置迁移。
- 便携包导入。

### 便携包

`.oxide` 包是加密便携导出，可以包含连接、转发、设置、插件设置、快捷命令和可选便携凭据。

### 审查规则

每次导入、恢复或同步应用都应可预览。分享支持包前应先检查内容。

### 便携导入与回滚

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Export["按选择导出持久配置<br/>可包含凭据"]
    Bundle["加密 .oxide 包"]
    Preview["便携导入预览<br/>解密后查看冲突和配置分区"]
    Import["导入所选配置和连接凭据<br/>先为连接存储建立检查点"]
    Rollback["核心写入失败时恢复检查点<br/>并回滚本次准备写入的连接凭据"]
    Extras["由各自的存储应用所选转发、快捷命令、应用和插件设置<br/>以及其他凭据"]
    ImportResult["便携导入摘要<br/>包含各存储报告的错误"]
    ImportError["显示预览或核心导入错误"]
    Backup["已有的本地云同步回滚备份"]
    RestorePreview["用同步密码解密<br/>生成旧版格式的导入预览"]
    Restore["通过旧版 .oxide 导入流程应用选中的恢复内容"]
    RestoreResult["恢复摘要或错误"]

    Export --> Bundle
    Bundle --> Preview
    Preview -->|"确认选择和冲突策略"| Import
    Preview -->|"无法预览便携包"| ImportError
    Import -->|"核心导入成功"| Extras
    Import -->|"核心写入失败"| Rollback
    Extras -->|"导入便携包时"| ImportResult
    Rollback -->|"导入便携包时"| ImportError
    Backup --> RestorePreview
    RestorePreview -->|"确认所选内容"| Restore
    RestorePreview -->|"无法预览备份"| RestoreResult
    Restore -->|"核心导入成功"| Extras
    Restore -->|"核心写入失败"| Rollback
    Extras -->|"恢复备份时"| RestoreResult
    Rollback -->|"恢复备份时"| RestoreResult
```

便携导入会先记录连接存储检查点，再应用连接和凭据变更。云同步回滚备份通过单独的预览和应用流程恢复；这种备份与 Cloud Sync v3 的恢复日志是两回事。

实现参考：[便携导入界面与工作任务](../../../crates/connection/oxideterm-gpui-connections/src/session_manager/oxide_transfer.rs)、[连接导入](../../../crates/connection/oxideterm-connections/src/oxide_file/transfer/import.rs)、[桌面导入使用的存储](../../../crates/app/oxideterm-gpui-app/src/workspace/session_manager/oxide_actions.rs)、[云同步恢复](../../../crates/settings/oxideterm-gpui-cloud-sync/src/runtime/operations.rs)。


---

## OxideSens AI 架构

[对话视图](../../../crates/ai/oxideterm-gpui-ai/src/conversation.rs)呈现工具审批、待选项和用量；[工具循环](../../../crates/ai/oxideterm-ai/src/tool_loop/mod.rs)协调供应商轮次与子任务。子任务需要输入时向父任务提问；轮次恢复后仍须遵守工具权限。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Turn["OxideSens 对话与用户请求"]
    Skills["Agent Skills 目录"]
    NativePrompt["模型提示与历史<br/>所选上下文、检索结果和输入预算"]
    AcpPrompt["脱敏后的 ACP 提示<br/>会话交接、所选记忆、当前上下文和请求"]
    Stream["oxideterm-ai 模型循环<br/>对消息文本脱敏，接收流式事件并推进工具轮次"]
    Acp["oxideterm-gpui-ai 中的 AcpWorkspaceEntity<br/>管理代理进程、会话和协议轮次"]
    Bridge["oxideterm-acp-host-tools<br/>每个对话各有一个工具桥，仅授权当前轮次"]
    Tools["共用的应用工具分发<br/>策略、审批与在线目标校验"]
    Delivery["仅向匹配的对话和流代次应用事件"]
    Transcript["助手文本、用量与工具结果"]
    Cancel["停止当前轮次<br/>使该流失效并撤销工具权限"]
    Close["关闭 ACP 会话<br/>释放对应的工具桥与会话资源"]

    Turn --> NativePrompt
    Turn --> AcpPrompt
    Skills --> NativePrompt
    Skills -->|"该对话与代理的技能目录有变更"| AcpPrompt
    NativePrompt --> Stream
    AcpPrompt --> Acp
    Stream --> Tools
    Acp --> Bridge
    Bridge --> Tools
    Tools -->|"将结果交给下一轮模型调用"| Stream
    Tools -->|"响应原 MCP 调用"| Bridge
    Stream --> Delivery
    Acp --> Delivery
    Tools --> Delivery
    Delivery --> Transcript
    Cancel --> Stream
    Cancel -->|"发送协议取消请求"| Acp
    Close --> Acp
```

原生提供方请求与 ACP 会话分别组装提示并使用不同的传输协议。ACP 推理选项属于会话配置。ACP 工具桥接收当前轮次的调用，与原生提供方工具使用同一套应用工具策略。供外部客户端使用的 Public MCP 端点独立于 ACP 工具桥。

实现参考：[原生提供方轮次](../../../crates/ai/oxideterm-gpui-ai/src/conversation/provider.rs)、[ACP 轮次](../../../crates/ai/oxideterm-gpui-ai/src/conversation/acp_turn.rs)、[ACP 工作区](../../../crates/ai/oxideterm-gpui-ai/src/acp.rs)、[ACP 宿主工具](../../../crates/ai/oxideterm-acp-host-tools/src/runtime.rs)。

OxideSens 是理解工作区上下文的助手。它使用已配置供应商和本地应用上下文，不需要 OxideTerm 账号。

Agent Skills 是用于可重复工作流的受限说明层。AI 运行时会发现 `SKILL.md` 目录，只在需要时加载完整说明和资源，并把已加载技能的内容哈希记录到对话元数据中。加载技能不会授予运行时权限；终端、文件、凭据、网络等动作仍必须经过现有能力和批准检查。

聊天界面还会根据当前模型解析服务商适配的推理级别。已知模型会依据能力数据规范化；
已知供应商的未知模型使用该供应商的请求格式，未知供应商才会被视为不支持。

OxideSens 有两条执行后端。原生供应商后端直接流式调用配置的模型协议；ACP 后端通过
独立的 agent 进程、ACP session、模型选择和 session 配置运行。两者共享应用上下文、
策略和界面，但传输、工具注入、推理配置和生命周期不同。ACP 不使用原生供应商的
`reasoning_effort` 字段；相关选项属于 ACP session 配置。

### 上下文来源

- 对话历史。
- 当前终端上下文。
- 保存连接。
- 在线节点。
- 终端会话。
- SFTP 目标。
- IDE 工作区。
- 设置摘要。
- RAG 知识集合。
- MCP 资源和工具。
- 前序工具结果。

### Orchestrator 工具模型

AI 工具层暴露高层应用工具，而不是任意内部 API。例如：

- 目标发现和选择。
- 连接目标。
- 运行命令。
- 观察终端。
- 发送终端输入。
- 读取资源。
- 写入资源。
- 传输资源。
- 打开应用页面。
- 获取状态。
- 读取或记住偏好。

### 审批模型

AI 动作按风险分类：

- 只读。
- 交互式。
- 执行。
- 写入。
- 破坏性。

写入、终端输入、命令执行、文件修改和破坏性操作应明确且可审查。不要把凭据粘贴进提示词。

### 工具授权与结果流

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Proposal["来自原生提供方或 ACP 工具桥的应用工具调用"]
    Preflight["检查可用工具和参数格式<br/>为界面线程工具预检在线目标"]
    Policy["工具策略<br/>操作风险、参数和安全模式"]
    Approval["等待用户审批<br/>展示操作和脱敏后的参数"]
    Resolve["分发界面线程工具前<br/>再次核对轮次权限与在线资源能力"]
    Reject["返回拒绝结果或取消请求<br/>不分发该操作"]
    Owner["派发到真实领域所有者<br/>终端、节点、文件、IDE 或设置"]
    Result["结构化结果与安全错误"]
    Caller["模型工具结果或 ACP 工具桥响应"]
    Record["轮次状态和适用的审计记录"]

    Proposal --> Preflight
    Preflight -->|"通过"| Policy
    Preflight -->|"无效"| Reject
    Policy -->|"拒绝"| Reject
    Policy -->|"需要审批"| Approval
    Policy -->|"允许免提示"| Resolve
    Approval -->|"未获批准"| Reject
    Approval -->|"已批准"| Resolve
    Resolve -->|"无效或过期"| Reject
    Resolve -->|"有效"| Owner
    Owner --> Result
    Result --> Record
    Result --> Caller
    Reject --> Record
    Reject -->|"调用方仍在等待时"| Caller
```

审批与能力校验回答不同问题。允许尝试操作不表示旧目标引用仍然有效。拒绝或过期引用会终止执行分支，但对话仍可记录这一结果。

实现参考：[原生提供方工具轮次](../../../crates/ai/oxideterm-ai/src/tool_loop/round.rs)、[ACP 工具调用](../../../crates/ai/oxideterm-ai/src/tool_loop/acp.rs)、[工具策略](../../../crates/ai/oxideterm-ai/src/policy.rs)、[在线目标权限](../../../crates/ai/oxideterm-ai/src/runtime_context/authority.rs)。


---

## 插件架构

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Package["已安装包与清单"]
    Registry["插件注册表<br/>兼容性、启用状态和权限审核"]
    Gate["符合条件的运行计划"]
    Blocked["暂不激活<br/>不兼容、已禁用或等待权限审核"]
    Metadata["纯清单贡献"]
    Runtime["进程或 Wasm 扩展<br/>限定范围的宿主 API 与界面贡献"]
    Discovery["已启动的进程式动态发现提供方<br/>本机来源目录和打开请求"]
    DiscoveryTerminal["使用提供方所声明终端入口的本地 PTY"]
    DiscoverySsh["桌面端打开原生 SSH<br/>仅由宿主管理且已建立的会话能在提供方故障后保留"]
    Grammar["语言包<br/>语法、查询与编辑器刷新"]
    Helper["解析功能、协议版本和已验证的可执行文件<br/>不经过普通插件运行时管理器"]
    Desktop["远程桌面会话所有者<br/>RDP / VNC / SPICE 二进制协议"]
    Mosh["Mosh 会话所有者<br/>终端传输协议"]
    Acp["ACP 工作区所有者<br/>直接 ACP 标准输入输出会话"]
    Feature["SSH 认证任务<br/>安全密钥辅助进程"]
    Retire["禁用、更新或移除"]
    Cleanup["撤销插件贡献和动态发现注册<br/>停止受影响的运行时及功能模块管理的辅助进程"]

    Package --> Registry
    Registry -->|"不符合条件"| Blocked
    Registry -->|"符合条件"| Gate
    Gate --> Metadata
    Gate --> Runtime
    Gate --> Grammar
    Gate --> Helper
    Runtime -->|"进程已启动且声明了提供方"| Discovery
    Discovery -->|"返回终端启动结果"| DiscoveryTerminal
    Discovery -->|"返回 SSH 启动结果"| DiscoverySsh
    Helper --> Desktop
    Helper --> Mosh
    Helper --> Acp
    Helper --> Feature
    Retire --> Cleanup
```

编辑器加载语言资源，普通扩展由插件宿主运行，专用辅助程序由使用它的功能模块启动和停止。进程式动态发现提供方填充本机目录；从目录打开 SSH 目标时，由桌面端节点运行时管理连接。兼容性检查同时适用于已安装包和市场版本选择。

实现参考：[运行时分类](../../../crates/plugin/oxideterm-plugin-registry/src/validation.rs)、[兼容性检查](../../../crates/plugin/oxideterm-plugin-registry/src/compatibility.rs)、[插件生命周期](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs)、[动态发现运行时](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity/discovery.rs)、[编辑器语言资源](../../../crates/editor/oxideterm-editor-syntax/src/plugin.rs)。

插件通过清单声明能力，并通过宿主提供的页面扩展应用。

### 组成部分

- 插件清单。
- 插件注册表。
- 插件宿主 API。
- 插件设置。
- 插件凭据。
- 插件界面页面。
- 插件生命周期事件。

### 边界规则

- 插件设置不是插件凭据。
- 插件界面应使用宿主提供的 API。
- 插件错误应与主工作区隔离。
- 启用插件前应检查插件权限。
- 插件默认不应拿到无关应用内部状态。

### 宿主调用与激活生命周期

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Instance["活动的插件实例"]
    Call["宿主 API 调用、待执行操作或运行时注册"]
    Gate["检查宿主 API 权限并验证注册"]
    Denied["返回协议错误或拒绝消息"]
    Snapshot["读取限定范围的宿主快照或获取业务结果"]
    Response["将响应返回给插件运行时"]
    Mutation["将应用操作加入队列"]
    Owner["工作区适配层与功能模块<br/>对指定目标执行操作"]
    Confirm["确认请求<br/>返回用户决定"]
    Delivery["应用运行时贡献及订阅<br/>忽略已结束实例的推送"]
    Ui["声明式界面与事件订阅"]
    Storage["普通插件设置和本地存储"]
    Secrets["按插件隔离的凭据存储<br/>读取凭据时返回敏感响应"]

    Instance --> Call
    Call --> Gate
    Gate -->|"拒绝"| Denied
    Gate -->|"读取或同步业务调用"| Snapshot
    Gate -->|"显式请求确认"| Confirm
    Gate -->|"获准的凭据调用"| Secrets
    Gate -->|"排队执行的操作"| Mutation
    Gate -->|"运行时贡献或订阅"| Delivery
    Mutation --> Owner
    Snapshot --> Response
    Confirm --> Response
    Secrets --> Response
    Delivery -->|"当前实例"| Ui
    Owner -->|"普通存储或设置操作"| Storage
```

宿主快照不授予对应用的无限访问。调用受能力范围限制，已退役实例的过期结果会被拒绝，设置与凭据分开存储。可见插件面板不是 SSH 传输所有者。

实现参考：[宿主 API 快照](../../../crates/app/oxideterm-gpui-app/src/workspace/plugin_lifecycle/host_api_snapshot.rs)、[运行时宿主](../../../crates/plugin/oxideterm-plugin-host-api/src/runtime.rs)、[消息分发与清理](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs)。

### 插件动态发现数据流

启用的发现来源由相应的插件提供方列出目标。`oxideterm-discovery` 在内存中为每个来源维护目录快照。工作区将条目提供给连接树和命令面板：连接树按来源及插件指定的子组组织条目，命令面板则在「发现」分类中显示条目及其来源名称。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Provider["发现插件提供方"]
    Catalog["oxideterm-discovery 内存目录"]
    Tree["连接树：按来源分组"]
    Palette["命令面板：发现结果及来源名称"]
    Existing["重连现有的发现会话"]
    Target["核对当前的来源和目标"]
    Open["复用符合条件的 SSH 会话，或按提供方返回的信息启动 PTY 或 SSH 会话"]
    Refresh["请提供方重新解析目标"]
    Pty["在原窗格替换 PTY，保留输入广播关系并重新应用触发器"]
    Ssh["访问身份一致时恢复原 SSH 节点的传输"]

    Provider -->|"列出与刷新"| Catalog
    Catalog --> Tree
    Catalog --> Palette
    Tree -->|"打开目标"| Target
    Palette -->|"打开目标"| Target
    Existing --> Target
    Target -->|"打开时"| Open
    Target -->|"重连时"| Refresh
    Refresh --> Pty
    Refresh --> Ssh
```

两个入口都按来源 ID 和目标 ID 打开目标。工作区可以复用符合条件的活动 SSH 会话，也可以向插件提供方请求新的启动信息。重连时，工作区会请提供方重新解析目标。对于插件终端，工作区在原窗格替换 PTY，保留滚动历史和输入广播关系，并重新应用输出触发器。重连 SSH 传输时，只有提供方返回相同的访问身份，工作区才会恢复原有节点的传输。

发现来源的设置可以保存，但发现目标及其会话来源信息仅驻留内存。刷新或移除来源会更新其目录，与已保存连接的生命周期分离；打开或重连发现目标都不会向持久化连接库写入连接配置。

实现参考：[内存目录](../../../crates/connection/oxideterm-discovery/src/catalog.rs)、[工作区目录发布](../../../crates/app/oxideterm-gpui-app/src/workspace/discovery.rs)、[连接树目录](../../../crates/connection/oxideterm-gpui-connections/src/session_manager/catalog.rs)、[命令面板](../../../crates/app/oxideterm-gpui-app/src/workspace/command_palette.rs)、[打开与重连](../../../crates/app/oxideterm-gpui-app/src/workspace/discovery/open.rs)、[插件启动与 PTY 替换](../../../crates/app/oxideterm-gpui-app/src/workspace/plugin_discovery.rs)。

---

## CLI 伴侣工具边界

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Cli["oxideterm CLI<br/>已解析命令与结构化参数"]
    Manage["持久状态管理"]
    Plan["写入检查<br/>试运行，或在确认后按需备份再写入"]
    Store["共享领域存储<br/>设置、配置、备份与同步"]
    Secrets["凭据输入与解析<br/>仅使用凭据专用存储"]
    Open["terminal、ssh、open 或 connections open<br/>将启动请求交给桌面端"]
    Desktop["桌面会话模块<br/>启动本地终端或建立连接"]
    Bridge["mcp bridge<br/>将标准输入输出客户端接入回环 HTTP 端点"]
    Endpoint["oxideterm-public-mcp<br/>客户端认证与工具组校验"]
    Prepared["标准模式下运行已保存的快捷命令时<br/>先在宿主解析目标和参数"]
    Approval["ApprovalStore 冻结类型化操作<br/>原 MCP 请求等待应用内审批结果"]
    Abandoned["请求关闭时丢弃冻结的操作"]
    Rejected["返回 MCP 错误，不分发操作"]
    Broker["DomainBroker 再次检查客户端授权<br/>oxideterm-public-mcp-host 接收类型化请求"]
    Native["后台业务操作或桌面窗口操作"]
    Node["NodeRouter<br/>共享的在线 SSH 节点"]
    Reply["MCP 工具结果"]
    Result["CLI 输出和退出状态"]

    Cli --> Manage
    Manage -->|"读取或校验"| Store
    Manage -->|"受保护的写入"| Plan
    Plan -->|"已确认写入"| Store
    Plan -->|"试运行、无更改或发生错误"| Result
    Secrets --> Store
    Cli --> Open
    Open --> Desktop
    Open -->|"启动请求已交接"| Result
    Cli --> Bridge
    Bridge --> Endpoint
    Endpoint -->|"标准模式且需要审批"| Approval
    Endpoint -->|"无需审批或采用无人值守模式"| Broker
    Endpoint -->|"范围或模式不允许"| Rejected
    Endpoint -->|"标准模式下运行已保存的快捷命令"| Prepared
    Prepared -->|"需要确认"| Approval
    Prepared -->|"无需确认"| Broker
    Prepared -->|"准备失败"| Rejected
    Approval -->|"已批准，仅消费一次冻结的操作"| Broker
    Approval -->|"被拒绝、过期或已撤销"| Rejected
    Approval -->|"原请求被取消"| Abandoned
    Broker -->|"授权已变化"| Rejected
    Broker --> Native
    Native -->|"涉及 SSH 操作时"| Node
    Native --> Reply
    Rejected --> Reply
    Reply --> Bridge
    Store --> Result
```

管理命令操作持久存储。启动命令把请求交给桌面端，由桌面端管理连接和认证提示。Public MCP 先认证客户端并检查工具权限，再把请求分发给宿主；宿主分别处理后台操作和需要桌面窗口的操作，SSH 操作复用应用的节点路由器。

实现参考：[CLI 命令](../../../crates/app/oxideterm-cli/src/main.rs)、[标准输入输出桥](../../../crates/app/oxideterm-cli/src/mcp.rs)、[Public MCP 服务](../../../crates/ai/oxideterm-public-mcp/src/service.rs)、[宿主分发](../../../crates/ai/oxideterm-public-mcp-host/src/background.rs)、[桌面窗口适配](../../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs)。

`oxideterm` CLI 伴侣工具与桌面应用共享配置和数据路径，但不是主要交互界面。

CLI 适合：

- 无界面诊断。
- CI 校验。
- 脚本化设置变更。
- 连接导出或校验。
- 备份和恢复自动化。
- 云同步自动化。
- 支持包生成。
- 便携包校验。

`connections open` 打开已保存的 SSH 配置，`ssh` 打开临时 SSH 终端，`open` 将连接 URI 交给桌面应用，`terminal` 打开本地终端。`mcp bridge` 将标准输入输出客户端连接到运行中应用的认证回环端点。

### Public MCP 宿主与审批接管流

外部 MCP 客户端通过标准输入输出向 `oxideterm-cli` 提供的 `oxideterm mcp bridge` 发送请求，由桥接命令转发至桌面应用的回环 HTTP 端点。`oxideterm-public-mcp-host` 管理端点与客户端策略，其 `oxideterm-public-mcp` 服务验证 Bearer 凭据，并在分发前检查所需的工具组权限。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Client["外部 MCP 客户端"]
    Bridge["oxideterm mcp bridge"]
    Endpoint["Public MCP 端点：客户端鉴权与工具组策略"]
    Approval["桌面端审批：原请求等待"]
    Stop["结束请求，不执行操作"]
    Broker["DomainBroker：复核权限"]
    Host["oxideterm-public-mcp-host 分发"]
    Window["GPUI 工作区适配层"]
    Terminal["终端会话"]
    Sftp["后台 SFTP 工作"]
    Command["后台 SSH 命令"]
    Operation["operation_ref：查询状态或请求取消"]
    Gesture["远程桌面手势：校验 graphics_epoch"]
    Local["本地键盘或鼠标输入"]
    Release["中断手势，释放按下的键盘按键和鼠标键"]

    Client -->|"标准输入输出"| Bridge
    Bridge -->|"回环 HTTP"| Endpoint
    Endpoint -->|"未获授权"| Stop
    Endpoint -->|"标准模式下需要审批"| Approval
    Endpoint -->|"已获授权，无需逐次审批"| Broker
    Approval -->|"批准后取出冻结操作，仅一次"| Broker
    Approval -->|"拒绝、过期或取消"| Stop
    Broker -->|"权限已变更"| Stop
    Broker --> Host
    Host --> Window
    Host --> Sftp
    Host --> Command
    Window --> Terminal
    Window --> Gesture
    Sftp -->|"传输已启动"| Operation
    Command -->|"命令已启动"| Operation
    Local -->|"在手势执行期间接管"| Release
    Gesture -->|"执行期间取消或失效"| Release
```

标准模式下，需要审批的高风险调用会被 `ApprovalStore` 冻结，原请求等待用户在 OxideTerm 中决定。批准后，冻结的操作只会被取出一次；审批被拒绝、过期或原请求取消时，操作不会分发。无人值守模式跳过逐次审批，但仍受工具组策略约束；`DomainBroker` 在移交类型化请求前会再次核对权限。

宿主通过 GPUI 工作区适配层处理终端和远程桌面操作，在后台处理 SFTP 和 SSH 命令。启动 SSH 命令或 SFTP 传输后，可以返回不透明的 `operation_ref`；查询状态和请求取消都要求同一客户端仍有发起操作的工具组权限。取消运行中的操作不会撤销已经产生的效果。

远程桌面手势在发送输入前、发送每个事件时以及返回匹配画面前都会校验 `graphics_epoch`。用户在该远程桌面使用本地键盘或鼠标时，系统会中断正在执行的手势并释放已按下的键盘按键和鼠标键，再处理本地输入；被中断的任务不能继续发送输入，也不能释放用户之后按下的键。

实现参考：[标准输入输出桥](../../../crates/app/oxideterm-cli/src/mcp.rs)、[端点与客户端策略](../../../crates/ai/oxideterm-public-mcp-host/src/endpoint.rs)、[请求策略与审批](../../../crates/ai/oxideterm-public-mcp/src/service.rs)、[后台分发与操作](../../../crates/ai/oxideterm-public-mcp-host/src/background.rs)、[桌面适配层](../../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp/desktops.rs)、[手势执行](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/gesture.rs)。

---

## 安全设计

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Input["凭据输入<br/>密码、密钥、令牌"]
    SecretBoundary["短生命周期的凭据缓冲区<br/>由持有方在释放时清零"]
    Use["已授权的认证或协议用途"]
    Vault["系统凭据存储或加密便携密钥库"]
    Metadata["普通设置和连接配置<br/>元数据与凭据引用"]
    Sync["云同步 v3 副本<br/>选中的配置字段及凭据记录"]
    Credentials["单独的凭据资源<br/>只在启用的敏感凭据同步范围内收集"]
    Publication["序列化并加密整个发布内容<br/>上传已准备好的密文"]
    Context["选中的终端、文件和工作区上下文"]
    Ai["先限制范围并脱敏，再生成 AI 上下文"]
    Diagnostic["审计字段、支持包和 CLI 状态"]
    Projection["审计字段脱敏；报告使用摘要、提示和修订信息"]
    Plugin["已获授权的插件凭据调用"]
    SensitiveReply["仅向该插件返回敏感响应"]

    Input --> SecretBoundary
    SecretBoundary --> Use
    SecretBoundary -->|"需要保存时"| Vault
    Metadata -->|"按需解析引用"| Vault
    Vault -->|"由凭据模块读取"| SecretBoundary
    Metadata --> Sync
    Vault -->|"开启敏感凭据同步时"| Credentials
    Credentials --> Sync
    Sync --> Publication
    Context --> Ai
    Diagnostic --> Projection
    Plugin -->|"使用该插件专属账户"| Vault
    Vault -->|"插件获准读取时"| SensitiveReply
```

云同步 v3 加密整份发布快照。只有开启敏感凭据同步，才会按范围加入单独的凭据记录。Public MCP 客户端注册表只存储访问凭据的摘要。

[`oxideterm-security-key`](../../../crates/security/oxideterm-security-key/src/lib.rs) 通过签名辅助进程将 SSH 签名交给 FIDO2 硬件密钥：私钥不离开设备，PIN 只在短生命周期的缓冲区内使用，释放时清零，不写入磁盘。[`oxideterm-app-lock`](../../../crates/security/oxideterm-app-lock/src/lib.rs) 保存 Argon2id 校验器而非解锁密码，并在系统支持时通过系统的生物识别提示解锁。

### 三层隐私与遮罩边界

OxideTerm 通过三层相互独立的机制保障界面展示隐私，且不修改持久化的配置、文件或底层终端回滚缓冲：

1. **系统级防截屏保护：**[`oxideterm-gpui-platform::screen_capture`](../../../crates/ui/oxideterm-gpui-platform/src/screen_capture.rs) 按原生窗口外壳应用系统级截屏排除（macOS 使用 `NSWindowSharingType`，Windows 使用 `SetWindowDisplayAffinity`）。
2. **隐私幕布：**`WorkspaceApp` 在活动工作区内容之上叠加悬停窥视磨砂幕布，并通过标题栏常驻的隐私胶囊提供一键切换隐私模式、隐私幕布与防截屏的能力。
3. **实时脱敏与全工作区遮罩：**流式终端显示脱敏与**脱敏复制**在渲染和复制边界打码密钥、令牌、IP 地址与邮箱；隐私模式则在动态 OSC 标题、通知、安全审计视图、主机工具、远程桌面顶栏、Known Hosts、AI Runbook/审批卡片、SQLite 视图以及 SFTP/本地文件管理器路径上施加一致遮罩。会话日志另在日志行入队写入前对敏感模式执行脱敏。

实现参考：[连接凭据存储](../../../crates/connection/oxideterm-connections/src/keychain.rs)、[v3 发布](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/publication.rs)、[Public MCP 客户端认证](../../../crates/ai/oxideterm-public-mcp/src/auth.rs)。

### 凭据类别

- SSH 密码。
- 私钥口令。
- 云同步 token。
- AI 供应商密钥。
- 插件 token。
- 便携包密码。
- 来自环境变量的凭据。

### 存储规则

- 导航元数据不是凭据存储。
- 凭据字段应使用系统钥匙串支持或凭据感知存储。
- CLI 写入凭据时应优先使用 stdin 或环境变量。
- 支持包应包含提示和状态，不包含原始值。
- AI 上下文离开应用边界前应脱敏。

### 输出边界

以下位置都应视为输出边界：

- AI 提示词。
- 工具调用载荷。
- 日志。
- 支持包。
- 插件消息。
- 云同步快照。
- CLI JSON 输出。

---

## 性能设计

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Session["终端会话与模拟器<br/>读取字节并维护终端状态"]
    Snapshot["当前终端快照"]
    Visibility["WorkspaceTabHostEntity<br/>各窗口中显示的标签、工作区锁定和窗格放大"]
    ShellPane["oxideterm-gpui-terminal 窗格"]
    Hidden["清空窗格布局缓存并暂停显示图像"]
    Retained["保留会话、协议图像像素与动画时钟"]
    Layout["oxideterm-gpui-terminal-view<br/>检查帧、行和文本段缓存键"]
    Reuse["复用匹配的帧或行布局及已整形的文本段"]
    Rebuild["重建失效布局或重新整形变更的文本段"]
    Scene["将字形等绘制操作合批，提交到 GPUI 场景"]
    Background["由各功能模块管理的后台工作<br/>I/O、同步、AI 与采样"]
    Budget["由相应功能模块分发事件和刷新界面"]

    Session --> Snapshot
    Snapshot --> ShellPane
    Visibility --> ShellPane
    ShellPane -->|"隐藏"| Hidden
    Hidden --> Retained
    ShellPane -->|"可见"| Layout
    Layout -->|"缓存命中"| Reuse
    Layout -->|"失效"| Rebuild
    Reuse --> Scene
    Rebuild --> Scene
    Background --> Budget
```

这些是不同的耗时环节：解析、快照生成、排版、场景构建与呈现。缓存复用取决于内容、样式与度量；可见性控制显示资源，不控制传输所有权。CPU 微基准不能证明整个窗口的延迟或跨平台收益。

实现参考：[终端窗格](../../../crates/terminal/oxideterm-gpui-terminal/src/app.rs)、[视图绘制](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/frame.rs)、[标签可见性](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs)、[后台消息分发](../../../crates/app/oxideterm-gpui-app/src/workspace/delivery.rs)。

### 终端响应

终端热路径应避免：

- 阻塞磁盘 I/O。
- 云同步工作。
- 备份生成。
- 大型插件扫描。
- 长时间 AI 总结。
- 重型设置序列化。

标签宿主根据当前标签、独立窗口、工作区锁定状态和窗格放大状态决定渲染缓存是否可见。终端隐藏时释放行布局、保留的字形批次和已准备的显示图像；终端会话、协议像素和动画时钟仍由运行时或窗格持有。再次显示时，展示资源根据当前状态重建。隐藏窗格不会断开共享 SSH 节点。

上述渲染路径由各支持平台共用。性能测量区分解析、快照生成、行布局、绘制指令构建和 GPU 呈现；CPU 基准结果不能直接代表输入到显示的延迟，也不能外推到其他平台。成对测试、结果和保留或撤回的实验见[性能与基准测试](../../development/zh-Hans/performance-and-benchmarking.md)。

### 虚拟化视图

文件、传输、连接、插件条目或日志这类大型列表应在适合时使用稳定行高和虚拟化。

### 后台工作

长时间操作应显示进度，并避免阻塞主工作区：

- SFTP 传输。
- X/Y/ZMODEM 传输。
- 主机资源采样。
- 远程桌面与 WSL 图形的帧更新。
- 云同步。
- 备份。
- AI 供应商调用。
- 插件加载。
- 远端文件预览。

---

## 详细模块结构

本节把用户可见架构映射到 Native 模块布局。这里不逐个解释所有文件，而是说明每类行为的归属，避免把界面、运行时和持久化状态混在一起。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    App["oxideterm-gpui-app<br/>组装工作区并适配各功能模块"]
    Layout["WorkspaceTabHostEntity 挂载各视图<br/>oxideterm-gpui-shell 提供外壳界面"]
    Runtime["WorkspaceRuntimeEntity<br/>终端关联、待打开请求、探测与重连任务"]
    Nodes["oxideterm-ssh 的 NodeRouter<br/>通过 NodeRuntimeStore 读取就绪状态和路由节点能力"]
    Registry["SshConnectionRegistry<br/>传输句柄和使用方租约"]
    Remote["由各功能 crate 管理的 GPUI 实体和视图<br/>文件管理器、SFTP、IDE、端口转发和主机工具"]
    Term["oxideterm-gpui-terminal 与 oxideterm-gpui-terminal-view<br/>终端窗格与共用画布"]
    Graphics["oxideterm-gpui-remote-desktop 与 oxideterm-remote-desktop<br/>查看器与外部协议辅助进程"]
    AiTools["oxideterm-gpui-ai、oxideterm-ai 与 oxideterm-acp-host-tools<br/>聊天、提供方与 ACP 轮次"]
    Plugins["PluginWorkspaceEntity<br/>注册表、宿主 API、运行时与动态发现消息"]
    PublicMcp["oxideterm-public-mcp 与 oxideterm-public-mcp-host<br/>外部工具与业务分发"]
    Persist["GPUI 设置与云同步视图<br/>设置与同步操作"]
    Core["领域服务<br/>SFTP、IDE 核心与文件系统、端口转发、连接监控"]
    Stores["设置、连接和云同步存储"]
    Knowledge["oxideterm-gpui-ai 的知识库工作区<br/>文档和索引状态"]

    App --> Layout
    App --> Runtime
    App --> Remote
    App --> AiTools
    App --> Plugins
    App --> PublicMcp
    App --> Persist
    App --> Knowledge
    Layout --> Term
    Layout --> Graphics
    Runtime --> Nodes
    Runtime --> Registry
    Nodes --> Registry
    Remote --> Core
    Core -->|"节点相关操作"| Nodes
    PublicMcp --> Nodes
    Persist --> Stores
```

此图用于定位实现职责。下表列出具体文件，子系统图解释通道获取、变更与清理。指向领域模块组的连线不表示每个界面模块都能直接打开传输。

实现参考：[workspace](../../../crates/app/oxideterm-gpui-app/src/workspace.rs), [WorkspaceRuntimeEntity](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs), [entity](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs).

### GPUI 工作区模块

| 模块 | 职责 | 用户可见结果 |
|---|---|---|
| `workspace.rs` 与 `workspace/root/*` | 组合顶层工作区并构造应用服务；长期节点和重连所有权位于 `oxideterm-gpui-ssh-runtime` 与领域 crate | 应用进入统一桌面工作区，同时不会让根视图成为所有传输的所有者 |
| `workspace/tabs/*` | 创建、选择、渲染和重连绑定到标签页的视图 | 终端、SFTP、IDE 和工具页可以独立打开、关闭和恢复 |
| `workspace/pane_tree.rs` | 持有分屏面板布局状态 | 用户可以调整工作区布局，而不改变节点或会话归属 |
| `workspace/sidebar/*` | 渲染活动导航，挂载会话侧栏和 AI 侧栏 | 活动页面变化时，导航仍保持稳定 |
| `oxideterm-gpui-connections/src/session_manager` · `workspace/session_manager/*` | 管理目录、分组、选择和导入导出弹窗；主包对实际存储和活动会话执行操作 | 用户可以创建、编辑、导入、导出和整理连接记录 |
| `oxideterm-gpui-connections/src` · `workspace/new_connection/*` | 管理草稿、主机密钥与交互式认证弹窗、提交和预检决策；主包启动真实会话并处理窗口焦点 | 首次连接是桌面引导流程，而不是只靠 CLI |
| `oxideterm-gpui-host-tools/src` · `workspace/connection_monitor/*` | 渲染主机工具并保存其状态；工作区提供目标和运行时访问 | 用户可以看到已连接节点、资源状态、主机实体、重连状态和可操作失败 |
| `oxideterm-gpui-sftp/src` · `workspace/sftp/*` | 渲染远程文件浏览与传输；工作区适配代码定位活动文件会话 | SFTP 是节点级文件管理器，不是终端附属功能 |
| `oxideterm-gpui-file-manager/src` · `workspace/file_manager/*` | 负责本地浏览和文件视图；工作区将视图挂载到窗口与标签 | 本地文件工作流与远端文件使用一致的桌面模式 |
| `workspace/graphics.rs` 与 `workspace/graphics_vnc.rs` | 渲染图形会话、连接 VNC viewer，并路由指针/键盘输入 | 远端视觉工作流是独立应用页面，不是终端 scrollback |
| `workspace/remote_desktop/*` | 解析远程桌面目标、打开查看器标签页，并把 provider/helper 生命周期接入工作区 | RDP/VNC/SPICE 会话复用标签页外壳，同时把协议工作留在应用 crate 之外 |
| `oxideterm-gpui-ssh-runtime` | 持有长期节点订阅、重连 worker、运行时关闭和终端消费者登记 | 关闭终端消费者不会意外关闭共享节点或传输 |
| `workspace/ide.rs` 与 IDE crate | 打开文件夹、路由文件操作、管理编辑器状态 | 远端编辑体现为工作区，而不是裸 SFTP 操作 |
| `oxideterm-gpui-forwards/src` · `workspace/forwards/*` | 管理规则视图与编辑；实际监听器由转发服务管理 | 端口转发可见、可恢复、可从桌面应用管理 |
| `oxideterm-gpui-settings-view/src` · `workspace/settings/*` | 渲染设置页并管理局部交互；工作区将配置应用到活动服务 | 配置以应用为主入口，并通过共享设置模型持久化 |
| `oxideterm-gpui-cloud-sync/src` · `workspace/cloud_sync/*` | 管理同步表单、选择、预览和进度；工作区将变更应用到共享存储 | 云同步与备份操作显式展示，尽量可预演和可恢复 |
| `workspace/plugin_entity.rs`、`plugin_manager.rs`、`plugin_lifecycle/*`、`plugin_ui.rs` | 协调插件发现、生命周期、宿主 API 快照、设置、凭据和界面调用 | 插件可以扩展应用页面，但不拥有核心运行时状态 |
| `oxideterm-gpui-ai/src` · `workspace/sidebar/ai/*` | 管理对话记录、模型选择和对话界面；工作区适配代码定位实际目标并处理窗口操作 | OxideSens 是集成在工作区内的助手，并有明确工具边界 |
| `workspace/acp_workspace.rs` 与 `oxideterm-acp-*` 集成 | 协调 ACP agent 配置、session、模型选项和 ACP 主机工具桥接，并与原生供应商路径并列 | ACP session 有独立的 agent/session 生命周期，不应被当作普通供应商流 |
| `workspace/terminal_context_actions.rs` | 构建选择、搜索、传输和命令路由等终端右键动作 | 终端动作使用统一应用菜单风格，同时仍通过明确 session API 分发 |
| `oxideterm-gpui-quick-commands/src`、`workspace/quick_commands.rs`、`workspace/terminal_command_bar/` | 功能视图管理快捷命令列表和编辑；工作区向指定终端发送命令并处理命令行补全 | 重复终端动作可以变成可复用的桌面控件 |
| `oxideterm-gpui-command-sender` · `workspace/terminal_command_bar/sender.rs` · `oxideterm-gpui-web/src/host/sender.rs` | 原生桌面端与独立的 Web/WASM 目标共用发送草稿、展开面板、分次发送、目标快照、取消和进度 | 两端都向已打开的窗格写入；切换标签不会改变正在发送的目标，也不会新建 SSH 连接 |
| `oxideterm-gpui-background`、`workspace/local_terminal_background.rs`、`workspace/root/background.rs` | 功能包显示背景图片、播放背景媒体；工作区选择并挂载背景 | 背景不改变终端缓冲区内容 |
| `oxideterm-gpui-audit`、`workspace/audit.rs` | 审计视图管理操作记录、会话摘要和离线录制回放；主包提供回放窗格与导出文件选择器 | 回放录制不会重新连接会话 |
| `workspace/notification_center.rs` | 收集并渲染可操作的应用通知 | 后台失败和恢复动作不会阻塞终端输入，但仍然可见 |
| `oxideterm-gpui-onboarding/src`、`workspace/onboarding/` | 功能视图显示首次启动向导；工作区应用用户选择的配置 | 用户可以从主应用完成配置，而不是从 CLI 文档开始 |

### SSH 领域模块

| 模块 | 职责 | 架构边界 |
|---|---|---|
| `oxideterm-ssh/src/config.rs` | 定义 SSH 连接配置和面向校验的类型 | 保存元数据与在线传输句柄分离 |
| `connection_registry.rs` | 跟踪可复用 SSH 连接和连接池身份 | 多个消费者可以共享节点，而不是各自持有 socket |
| `router.rs` 与 `router/node_router.rs` | 把工作路由到节点，并强制节点身份 | 用户动作面向节点，而不是偶然存在的终端标签页 |
| `router/runtime_store.rs` | 保存进程内节点状态并导出拓扑快照 | 由 `WorkspaceApp` helper 写入快照；运行时句柄、终端端点和在线身份重新构建，不会被序列化 |
| `router/events.rs` | 发布节点和连接事件 | 界面和工具可以接收状态变化，而不是直接轮询每个领域 |
| `reconnect.rs` | 描述重连策略和重试行为 | 断线尽可能变成可恢复生命周期事件 |
| `monitor.rs` | 把底层状态转换为监控页面使用的健康状态 | 连接监控能展示健康状态，但不暴露传输内部细节 |
| `host_key.rs` | 处理主机密钥校验语义 | 信任决策保持显式且可审计 |
| `transport/auth.rs` | 处理密码、密钥、agent 和键盘交互认证路径 | 凭据收集与普通界面状态隔离 |
| `transport/client.rs`, `connection.rs`, `handler.rs`, `output.rs` | 打开 SSH 客户端、通道、处理器和输出流 | 终端与文件消费者共享传输行为，但各自保留视图状态 |
| `transport/paths.rs`, `signers.rs` | 解析 SSH 路径和签名辅助逻辑 | 密钥材料和路径解析留在传输层 |

### 连接监控与主机工具模块

| 模块 | 职责 | 架构边界 |
|---|---|---|
| `oxideterm-connection-monitor/src/profiler.rs` | 持有采样节奏、shell 初始化、超时限制和 profiler 状态 | 采样是运行时观察，不是保存连接数据 |
| `metrics.rs`, `summary.rs`, `stats.rs` | 解析指标并构建紧凑监控行 | UI 行来自结构化快照，而不是原始命令文本 |
| `process.rs` | 过滤、排序、展示进程，并构建进程动作 | 进程动作是明确主机工具命令，不是终端按键 |
| `docker.rs`, `service.rs`, `tmux.rs` | 建模主机管理器及其动作 | 管理器专属解析留在监控领域 |
| `package.rs`, `log.rs`, `port.rs`, `filesystem.rs`, `scheduled_task.rs` | 采样软件包清单、日志、端口、文件系统和计划任务 | 资源工具可以独立失败，但不改变 SSH 节点归属 |

### SFTP 领域模块

| 模块 | 职责 | 架构边界 |
|---|---|---|
| `oxideterm-sftp/src/session.rs` | 持有高层 SFTP 会话行为 | 文件浏览绑定到节点级会话 |
| `session/basic.rs` | 提供基础会话操作 | 简单操作使用一致的会话入口 |
| `session/file_ops.rs` | 实现读取、写入、重命名、删除和元数据操作 | 会改变远端文件的操作不放在界面渲染代码中 |
| `session/preview.rs` 与 `preview_helpers.rs` | 为文本、媒体和不支持内容构建安全预览 | 预览逻辑与传输逻辑分离 |
| `session/transfers.rs` | 把会话连接到上传下载操作 | 传输复用节点和会话状态，而不是执行终端命令 |
| `transfer_manager.rs` | 跟踪传输队列、状态、进度和取消 | 用户可以查看并取消长时间文件操作 |
| `progress.rs` | 表示进度事件和字节数 | 界面进度来自结构化数据，而不是解析文本 |
| `retry.rs` | 集中处理重试决策 | 可恢复网络失败不需要每个界面临时处理 |
| `tar_transfer.rs` | 在合适时通过归档路径处理目录传输 | 目录上传下载可以保持结构和进度语义 |
| `path_utils.rs` | 规范化并校验远端路径 | SFTP 和 IDE 的远端路径行为保持一致 |
| `types.rs` 与 `error.rs` | 定义通用 SFTP 数据类型和错误 | 界面可以展示准确错误，而不依赖实现细节 |

### AI 领域模块

| 模块 | 职责 | 架构边界 |
|---|---|---|
| `chat.rs` 与 `types.rs` | 定义对话和消息类型 | 界面对话记录基于结构化记录 |
| `context_window.rs` | 决定哪些内容可以进入模型上下文 | token 预算集中处理，而不是散落在侧边栏里 |
| `context_sanitizer.rs` | 在模型或工具边界前脱敏敏感值 | AI 上下文属于输出边界 |
| `key_store.rs` | 通过系统凭据库或便携密钥库保存供应商密钥 | 供应商凭据不进入普通设置文本 |
| `providers/*` 与 `streaming/*` | 发现模型、选择供应商、构造请求、解析流式响应 | 供应商差异隐藏在统一流式语义后面 |
| `reasoning.rs` | 根据供应商和已知模型能力规范化推理级别 | 不输出不支持的供应商格式；ACP 使用 session 选项 |
| `acp/*` | 持有 ACP 传输、agent 生命周期、session 配置和协议状态 | ACP 是独立于原生模型供应商的执行后端 |
| `orchestrator.rs` | 定义 orchestrator 工具名称、schema 和分发契约 | 面向模型的工具定义保持稳定 |
| `policy.rs` | 决定哪些工具动作需要批准或拒绝 | 危险或会改变状态的动作不能只因模型要求就执行 |
| `persistence.rs` | 存储对话和 AI 持久状态 | 在启用时，长对话可跨应用重启保留 |
| `profiles.rs` 与 `settings.rs` | 管理 AI 配置档和设置 | 模型/供应商选择是用户配置，不是硬编码默认值 |
| `rag/*` | 持久化、切分、嵌入、索引和搜索知识文档 | 检索和持久文档状态属于领域服务，不属于工作区渲染逻辑 |
| `mcp/*` | 管理 MCP 注册表、进程启动和协议类型 | 外部工具服务器与核心应用状态隔离 |
| `references.rs`, `slash.rs`, `suggestions.rs` | 提供引用、斜杠命令和建议 | 助手输入辅助与供应商传输分离 |

### 持久化、设置、插件与同步模块

| 区域 | Native 所有者 | 说明 |
|---|---|---|
| 设置 | `oxideterm-settings`, `oxideterm-settings-model`, `oxideterm-gpui-settings-view` | 设置通过共享模型加载和保存，再由 GPUI 页面渲染 |
| 保存连接 | `oxideterm-connections`、`oxideterm-gpui-connections` | 连接记录是持久对象；活跃节点是运行时对象 |
| 转发 | `oxideterm-forwarding`、`oxideterm-gpui-forwards` | 规则是配置；监听器是运行时状态 |
| 提权凭据 | 设置提权页面、终端提权提示、凭据感知存储 | 作用域和提示匹配器是配置；secret 值留在普通设置之外 |
| 终端 modem 传输 | `oxideterm-modem-transfer`, `oxideterm-gpui-terminal` modem worker | 协议状态属于终端运行时；文件选择和进度属于 UI |
| 图形会话 | `oxideterm-wsl-graphics`, `oxideterm-remote-desktop`, `oxideterm-gpui-remote-desktop`, 市场仓库的 `plugins/rdp`、`plugins/vnc`, 应用图形/远程桌面模块 | WSL 生命周期、远程协议 helper、viewer framebuffer 和终端缓冲区各自归属清晰 |
| 插件 | `oxideterm-plugin-*`, 插件管理器和生命周期模块 | manifest、设置、宿主 API 调用和插件凭据有各自边界 |
| 云同步 | `oxideterm-cloud-sync`, `oxideterm-gpui-cloud-sync`, 应用云同步模块 | 同步计划、备份创建和应用步骤都是显式控制平面操作 |
| 便携运行时 | `oxideterm-portable-runtime`, 设置中的便携运行时模块 | 便携元数据和加密载荷处理与普通设置页分离 |
| 通知 | `oxideterm-notification-center`, 应用通知模块 | 后台状态以可操作通知呈现 |
| CLI 伴侣工具 | `oxideterm-cli` | CLI 为自动化读取和修改共享状态，但不替代桌面工作流 |

### 为什么这样拆分

这种模块拆分保护四个用户可见不变量：

1. 关闭视图不会销毁底层持久对象。
2. 运行时对象可以恢复，而不需要重写保存配置。
3. 后台操作可以失败，但不应阻塞终端输入。
4. 凭据可以用于认证或供应商访问，但不能变成普通应用文本。

---

## 数据流详解

### 首次启动与本地终端

```text
应用启动
  -> 加载设置
  -> 初始化工作区状态
  -> 渲染引导页或主工作区
  -> 创建本地终端标签页
  -> 连接本地 PTY
  -> 将输出流送入终端渲染器
```

本地终端路径刻意保持很短。它不应等待云同步、插件扫描、AI 供应商发现或远端连接检查。

### 打开保存的 SSH 连接

```text
连接管理器
  -> 选择保存连接
  -> 加载配置，复用匹配的节点或建立新连接
  -> 新连接需要准备认证信息并校验主机密钥
  -> 等待节点和终端通道就绪
  -> 按需同时打开 SFTP
```

保存的配置与运行时独立。传输就绪前，运行时即可创建节点并将终端排队等待连接；经过跳板时也是如此。

```mermaid
sequenceDiagram
    actor User as 用户
    participant App as 连接流程
    participant Store as 保存配置与凭据存储
    participant Trust as SSH 主机密钥预检
    participant Runtime as 工作区运行时与 SSH 注册表
    participant Surface as 终端与 SFTP 界面
    User->>App: 打开已保存的 SSH 配置
    App->>Store: 读取已保存的配置并解析可用凭据
    Store-->>App: 返回已保存的路由和认证信息，或报告配置缺失
    alt 配置不存在
        App-->>User: 提示配置不存在
    else 缺少凭据但能聚焦同一保存路由的就绪终端
        App->>Runtime: 核对保存路由身份和节点就绪状态
        App->>Surface: 聚焦已有终端，不重新登录
    else 继续准备 SSH 配置
        opt 需要输入凭据
            App->>User: 请求凭据
            User-->>App: 提交认证信息或取消
        end
        opt 配置有效且用户继续
            alt 有显式跳板链
                App->>Runtime: 创建路由所需的各个节点
                loop 按路由顺序处理所需的各跳
                    opt 需要预检主机密钥
                        App->>Trust: 检查主机密钥，子节点通过就绪的父节点检查
                        Trust-->>App: 返回信任检查结果或要求确认
                        opt 需要确认主机密钥
                            App->>User: 显示主机密钥确认提示
                            User-->>App: 确认或取消
                        end
                    end
                    opt 信任检查允许当前跳
                        App->>Runtime: 跳过已就绪的连接，或建立该跳并保留其父连接
                        Runtime-->>App: 报告就绪或失败
                    end
                end
            else 无显式跳板链
                App->>Trust: 检查目标的主机密钥
                Trust-->>App: 返回信任检查结果或要求确认
                opt 需要确认主机密钥
                    App->>User: 显示目标主机的密钥确认提示
                    User-->>App: 确认或取消
                end
                opt 信任检查允许连接
                    App->>Runtime: 复用兼容节点或发起目标连接
                end
            end
            alt 目标节点就绪
                Runtime-->>App: 交付或解析就绪节点
                App->>Surface: 聚焦符合条件的终端或启动 Shell 使用方
            else 信任检查拒绝或连接失败
                App-->>User: 不打开终端，有错误时显示错误
            end
        end
    end
    opt 终端已聚焦或打开，且配置或本次操作要求打开 SFTP
        App->>Surface: 打开同一节点的 SFTP
    end
```

认证失败和 Shell 通道打开失败是两类问题。终端报错时，注册表管理的连接仍可能供其他消费者使用。

### 终端输入与输出

本地终端：

```text
键盘输入 -> 终端面板 -> 本地 PTY -> 输出流 -> 渲染器
```

SSH 终端：

```text
键盘输入 -> 终端面板 -> 节点 shell 通道 -> SSH 传输 -> 输出流 -> 渲染器
```

两条路径都经过协议与 ANSI 解析、网格和历史更新、行快照、缓存布局和 GPUI 绘制，生成显示状态。本地 PTY 事件循环将协议回复加入优先于普通输入的写入队列，因此终端查询无需等待界面重绘便可得到响应。Shell 集成向工作区控件和语义着色提供命令标记，搜索则读取终端文本快照。

终端文本不是可靠的结构化 API。需要文件元数据、传输进度、转发状态或工具结果的功能，应使用领域 API，而不是抓取终端输出。

### SFTP 列表与预览

```text
SFTP 页面
  -> 选择节点
  -> 获取该节点的 SFTP 会话
  -> 列出远端路径
  -> 规范化条目
  -> 渲染文件列表
  -> 通过预览逻辑打开选中文件
  -> 展示权限/网络/不支持内容错误
```

预览与下载分离。预览可以限制文件大小、选择渲染器，或拒绝不支持内容，而普通传输仍可使用。

### SFTP 与 SCP 上传下载

```text
用户开始传输
  -> 构造传输请求
  -> 加入传输管理器队列
  -> 重试沿用记录的协议；新传输选择 SFTP 或 SCP
  -> 使用端点的 SFTP 会话或 SSH 执行通道传输数据
  -> 发出进度事件
  -> 处理冲突/重试/取消
  -> 更新传输列表和通知中心
```

单文件传输可以直接流式传输。SFTP 目录传输可在能够保持结构和进度语义时使用归档辅助路径；SCP 目录传输使用有大小边界的传统 `C`/`D`/`E` 控制记录，不提供按偏移重启。

```mermaid
sequenceDiagram
    actor User as 用户
    participant UI as SFTP 传输队列与工作区适配层
    participant Manager as SftpTransferManager
    participant Progress as 传输进度存储
    participant Endpoint as 节点端点或独立 SSH 端点
    participant Worker as 后台 SSH 传输任务
    User->>UI: 上传或下载文件、目录
    UI->>Endpoint: 解析后端，必要时为独立连接获取租约
    alt 端点不可用
        UI-->>User: 显示端点错误
    else 传输后端可用
        UI->>Manager: 启动任务前登记传输控制
        Worker->>Manager: 等待传输名额并检查排队期间的取消请求
        opt 可以开始传输
            Worker->>Endpoint: 解析当前连接句柄
            Worker->>Worker: 依次使用已记录协议、本次覆盖值或配置偏好
            opt 偏好 SCP，或偏好自动且 SFTP 子系统不可用
                Worker->>Manager: 查询缓存或探测当前连接的 SCP 能力
            end
            alt 已确定使用的协议
                Worker-->>UI: 发送实际使用的协议
                alt SFTP
                    Worker->>Endpoint: 打开或复用传输用 SFTP 会话
                else SCP
                    Worker->>Endpoint: 通过 SSH 执行通道运行 SCP
                end
                Worker-->>UI: 发送进度事件
                opt 该传输支持保存进度
                    Worker->>Progress: 保存协议、策略与可恢复的进度
                end
                opt 传输中收到停止请求
                    alt 用户取消
                        UI->>Manager: 发送取消信号
                    else 节点中断
                        UI->>Manager: 中断该节点的传输，保留已存进度
                    end
                    Manager-->>Worker: 任务观察到取消或中断信号
                end
            else 无法解析连接或选择协议
                Worker->>Worker: 返回准备阶段错误
            end
        end
        Worker-->>UI: 发送最终结果并刷新当前端点的未完成传输
        opt 恢复或重试符合条件的中断传输
            UI->>Progress: 读取未完成记录
            UI->>Worker: 使用记录中的协议和策略重新排队
            Worker->>Worker: 继续可恢复的 SFTP 任务，或从头重试 SCP
        end
    end
```

自动模式下，新传输遇到不提供 SFTP 子系统的端点时，可在端点支持的前提下改用 SCP；其他 SFTP 通道准备错误会直接报告。重试沿用原协议：SCP 从零开始，符合条件的 SFTP 传输可以从已验证的进度继续。

### IDE 打开与保存

```text
打开 IDE 工作区
  -> 选择节点和根路径
  -> 通过远端文件 API 加载文件树
  -> 将文件打开到编辑器缓冲区
  -> 在工作区状态中本地编辑
  -> 通过远端写入路径保存
  -> 核对已保存修订；保留后续编辑或报告失败
```

编辑器缓冲区是视图/工作区对象。远端文件是节点上的持久状态。保存动作是两者之间的显式桥梁。

### 创建端口转发

```text
转发表单
  -> 校验本地/远端端口和方向
  -> 将规则绑定到节点或保存连接
  -> 通过转发运行时启动监听器
  -> 发布运行/挂起/失败状态
  -> 在节点健康变化时恢复或挂起
```

转发规则可以持久化，但在线监听器依赖节点健康和本地端口可用性。

### AI 工具调用

```text
用户消息
  -> 构建已脱敏上下文
  -> 选择模型/供应商
  -> 流式接收模型响应
  -> 解析工具请求
  -> 检查工具是否可用、校验参数并评估策略
  -> 必要时请求用户批准
  -> 派发时再次校验在线资源句柄，由资源所有者执行
  -> 将结构化结果追加到对话记录
```

AI 工具不会隐式拥有 shell。命令、文件读取、文件写入或设置动作必须解析到允许的目标，并通过策略检查。

```mermaid
sequenceDiagram
    actor User as 用户
    participant AI as 原生 AI 工具循环
    participant Policy as 工具策略
    participant Targets as 工作区工具派发
    participant Domain as 资源所有者
    AI->>AI: 检查工具名称是否可用并解析参数
    alt 工具不可用或参数无效
        AI->>AI: 返回执行前拒绝
    else 工作区工具请求有效
        AI->>Targets: 预检当前工具会话及适用的在线句柄
        Targets-->>AI: 通过或拒绝
        alt 预检通过
            AI->>Policy: 评估操作
            Policy-->>AI: 允许、拒绝或要求批准
            opt 需要批准
                AI->>User: 请求批准具体操作
                User-->>AI: 批准、拒绝或取消
            end
            alt 策略允许或用户批准
                AI->>Targets: 接收执行请求，重新校验适用的在线授权
                alt 允许派发
                    Targets->>Domain: 通过资源所有者执行
                    Domain-->>AI: 返回结构化结果或执行错误
                else 会话或授权已失效
                    Targets-->>AI: 拒绝请求，不执行操作
                end
            else 策略拒绝或未获批准
                AI->>AI: 记录拒绝或取消
            end
        end
    end
    AI-->>User: 当前轮次仍在进行时显示结果
```

### 云同步应用与备份

Cloud Sync v3 先恢复未完成的本地日志，再准备限定范围的因果同步计划。自动同步只应用符合条件且无冲突的计划。导入便携文件和恢复备份使用独立的预览与安全备份流程。

```mermaid
sequenceDiagram
    actor User as 用户
    participant UI as 云同步运行时
    participant Service as 云同步 v3 同步计划
    participant Stores as 当前配置所有者
    participant Remote as 远端后端
    UI->>Stores: 恢复未完成的本地日志
    Stores-->>UI: 恢复成功或失败
    alt 恢复失败
        UI-->>User: 报告恢复错误并停止
    else 恢复成功
        UI->>Service: 从本地快照准备选定范围的计划
        opt 已有远端位置
            Service->>Remote: 列出发布记录并获取选中的加密副本
            Remote-->>Service: 返回副本对象或获取错误
        end
        Service-->>UI: 返回准备好的计划或准备错误
        alt 准备失败
            UI-->>User: 报告错误，不应用变更
        else 已有计划
            UI->>UI: 设置默认同步方向并汇总冲突
            opt 需要手动审阅
                UI->>User: 显示同步方向与冲突候选
                User-->>UI: 确认选择或取消审阅
            end
            alt 已取消审阅
                UI->>UI: 丢弃已准备的计划
            else 已确认或符合自动应用条件
                UI->>Service: 在配置所有者处应用已准备的计划
                Service->>Stores: 重新读取当前值，必要时记录变更日志
                Service-->>UI: 返回已应用计划或应用错误
                alt 本地应用失败
                    UI-->>User: 报告应用错误及尚未完成的恢复
                else 本地应用成功
                    UI->>UI: 安排刷新受影响的运行模块
                    UI->>Service: 在界面线程之外完成计划
                    alt 仅下载或本地仍需清理
                        Service-->>UI: 完成操作，不写入远端
                    else 上传或合并
                        loop 仍需发布且未出错
                            Service->>Service: 在本地暂存加密副本
                            Service->>Remote: 发布暂存的副本
                            Remote-->>Service: 确认收到或报告上传错误
                        end
                        opt 无需发布或所有发布都已确认
                            Service->>Remote: 删除符合清理条件的旧发布记录
                            Remote-->>Service: 确认删除或返回错误
                        end
                        Service-->>UI: 分别报告远端操作结果、待清理状态和本地应用结果
                    end
                end
            end
        end
    end
```

仅下载的同步不会发布。如果本地应用成功后发布失败，暂存的副本仍可重试发布，本地应用的结果独立保留。

### 启用插件

启用插件时校验宿主兼容性，并记录用户对当前版本所请求能力的授权。进程和 Wasm 运行时取得限定范围的宿主 API，语言资源和会话辅助进程则使用各自的激活路径。

```mermaid
sequenceDiagram
    actor User as 用户
    participant UI as 插件管理器与工作区桥接
    participant Owner as 工作区插件实体
    participant Registry as 插件注册表
    participant Runtime as 进程或 Wasm 运行时管理器
    participant Session as 远程桌面工作区
    User->>UI: 启用已安装插件
    UI->>Owner: 请求启用
    Owner->>Registry: 校验宿主兼容性并保存版本授权
    alt 无法启用
        Registry-->>Owner: 返回原因
        Owner-->>UI: 报告启用错误
    else 启用成功
        Registry-->>Owner: 重新加载插件状态与贡献项
        opt 语言包已就绪
            Owner->>Owner: 刷新编辑器语法资源
        end
        Owner-->>UI: 返回启用成功
        opt 远程桌面提供方有变化
            UI->>Session: 同步可用的提供方描述
        end
        UI->>Owner: 为符合条件的进程或 Wasm 插件准备运行时
        opt 运行时符合条件，立即或按需启动
            Owner->>Runtime: 使用限定范围的宿主 API 激活
            Runtime-->>Owner: 单独返回激活结果
        end
    end
    opt 之后有查看器需要可用的提供方
        Session->>Session: 启动并管理会话的辅助进程
    end
    opt 替换或移除远程桌面提供方
        User->>UI: 请求变更安装包
        UI->>Session: 停止受影响的辅助进程
        Session-->>UI: 返回工作任务句柄
        UI->>Owner: 携带任务句柄发起安装包操作
        Owner->>Owner: 暂停通过该提供方启动新会话并等待任务退出
        Owner->>Registry: 替换或移除安装包文件
    end
```

RDP、VNC 和 SPICE 使用会话辅助进程路径，由各自的协议会话管理进程。

---

## 状态机与生命周期

### 保存连接生命周期

| 状态 | 含义 | 常见后续动作 |
|---|---|---|
| 草稿 | 表单数据存在，但尚未持久化 | 保存、测试、丢弃 |
| 已保存 | 持久连接记录存在 | 连接、编辑、导出、删除 |
| 已编辑 | 用户修改了字段，但尚未提交 | 保存变更或还原 |
| 已导入 | 记录来自导入流程 | 检查、保存、连接 |
| 已导出 | 记录被包含在导出操作中 | 本地继续使用或共享导出结果 |
| 已删除 | 持久记录已移除 | 已存在的在线节点可以继续到关闭为止 |

### SSH 节点生命周期

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Saved["已保存配置"]
    Connecting["连接中"]
    Connected["节点 Ready / 传输 Active"]
    Failed["节点 Error<br/>连接尝试失败"]
    Idle["传输 Idle<br/>可保留路由绑定"]
    Stale["传输 LinkDown<br/>影响根节点及相关后代"]
    Probe["宽限期内探测原有传输"]
    Reconnect["重连任务<br/>尝试与任务 ID 绑定"]
    Restore["在替换传输上恢复消费者"]
    Exhausted["节点 Error<br/>不再自动重试"]
    Disconnect["显式断开节点<br/>取消子树任务并释放绑定"]
    Closed["节点 Disconnected<br/>保留保存配置"]

    Saved -->|"打开节点"| Connecting
    Connecting -->|"传输就绪"| Connected
    Connecting -->|"认证、信任或网络错误"| Failed
    Failed -->|"节点仍存在时可显式重试"| Connecting
    Connected -->|"只剩允许空闲的所有者"| Idle
    Idle -->|"活动消费者挂接"| Connected
    Idle -->|"空闲期限已到且仍仅有空闲所有者，未设保活"| Closed
    Connected -->|"传输中断"| Stale
    Idle -->|"传输中断"| Stale
    Stale -->|"普通节点已启用自动重连"| Probe
    Stale -->|"显式重连；动态发现节点按需重新解析目标"| Reconnect
    Probe -->|"原有绑定和传输仍有效"| Connected
    Probe -->|"宽限期结束或传输已不存在"| Reconnect
    Reconnect -->|"重建传输，先连接祖先节点"| Restore
    Restore -->|"分别报告各项恢复结果"| Connected
    Reconnect -->|"本次尝试失败且可重试"| Reconnect
    Reconnect -->|"不能继续重试"| Exhausted
    Exhausted -->|"显式重试"| Reconnect
    Connecting --> Disconnect
    Connected --> Disconnect
    Idle --> Disconnect
    Stale --> Disconnect
    Probe --> Disconnect
    Reconnect --> Disconnect
    Disconnect --> Closed
    Closed -->|"重新打开节点"| Connecting
```

空闲是连接池中的传输状态：节点仍可指向空闲连接；只要下游跳板节点或其他活动消费者仍在使用，连接就不会因空闲被回收。宽限期探测可恢复原有连接，重建则在新连接上恢复消费者。动态发现的会话可以重新解析目标，不走普通的宽限期探测路径。

实现参考：[连接注册表](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs)、[工作区运行时](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs)、[重连策略](../../../crates/app/oxideterm-gpui-app/src/workspace/tabs/nodes.rs)。

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 仅保存 | 配置存在，没有在线连接 | 稍后可以连接 |
| 连接中 | 正在打开传输 | 依赖视图等待或显示进度 |
| 已连接 | 节点在线且可用 | 终端、SFTP、IDE、转发和 AI 工具都可选择它 |
| 空闲 | 连接没有活动消费者，但可保留节点路由绑定 | 连接监控仍可展示它 |
| 已失效 | 最近连接状态已经不能信任 | 消费者应暂停或刷新 |
| 重连中 | 重试策略正在尝试恢复 | 视图不应做破坏性假设 |
| 失败 | 连接尝试或恢复失败 | 需要用户处理 |
| 已断开 | 运行时对象已关闭 | 视图必须分离或要求重连 |

### 终端生命周期

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 已创建 | 面板/标签页存在 | 启动可能仍在进行 |
| 启动中 | PTY 或 SSH 通道正在打开 | 输入可能延迟 |
| 就绪 | 终端可以接受输入 | 正常交互 |
| 忙碌 | 命令正在产生输出 | 终端保持响应，但输出量可能很大 |
| 等待输入 | 进程正在提示输入 | AI 观察和用户控件可以报告该状态 |
| 已关闭 | 通道或 PTY 已结束 | 视图可显示退出状态或关闭 |

### 文件传输生命周期

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Pending["Pending<br/>已注册本次传输或恢复在线传输"]
    Active["Active<br/>工作任务正在传输数据"]
    Completed["Completed<br/>工作任务报告成功"]
    Paused["Paused<br/>保留在线传输控制"]
    Error["Error<br/>本次尝试结束"]
    Resume["新的 SFTP 尝试<br/>使用符合条件的已保存进度，校验部分数据"]
    Restart["新建复制请求<br/>中断后的 SCP 传输从头开始"]
    Cancelled["Cancelled<br/>工作任务报告取消或会话关闭"]

    Pending -->|"工作任务开始"| Active
    Pending -->|"暂停"| Paused
    Active -->|"暂停"| Paused
    Paused -->|"恢复原有控制"| Pending
    Active -->|"传输成功"| Completed
    Pending -->|"准备失败或中断"| Error
    Active -->|"I/O 失败或中断"| Error
    Paused -->|"中断"| Error
    Error -->|"手动恢复或节点恢复"| Resume
    Error -->|"发起新的 SCP 复制"| Restart
    Resume --> Pending
    Restart --> Pending
    Pending -->|"取消"| Cancelled
    Active -->|"取消"| Cancelled
    Paused -->|"取消"| Cancelled
```

暂停与恢复使用原有的传输控制。连接中断可结束本次尝试，即使当时处于暂停状态；重连后只会为支持重新打开后续传的进度发起新尝试。用户取消对应独立的终态。

实现参考：[transfer_manager](../../../crates/transfer/oxideterm-sftp/src/transfer_manager.rs).

| 状态 | 含义 | 恢复或后续操作 |
|---|---|---|
| `Pending` | 已注册或已恢复，等待工作任务资源 | 工作任务具备条件后开始 |
| `Active` | 工作任务正在传输数据 | 暂停、取消、完成或报告错误 |
| `Paused` | 在线控制已暂停工作任务 | 恢复使快照转为 `Pending`，工作任务随后可重新进入活动状态 |
| `Completed` | 工作任务报告成功 | 检查结果文件或历史 |
| `Error` | 准备、I/O 或节点中断终止了本次尝试 | 按记录的协议与策略重试或重连 |
| `Cancelled` | 取消已完成 | 检查部分输出与清理结果 |

SFTP 在支持时可从已保存偏移重新开始。SCP 可以恢复仍在线的暂停通道，但通道丢失后必须从零字节发起新尝试。重连编排不属于此工作任务状态枚举。


### Modem 传输生命周期

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 已检测 | 终端输出匹配保守协议触发条件 | 用户可能需要选择文件或目录 |
| 等待选择 | UI 正在等待本地路径选择 | 必要时协议字节由传输消费者暂存 |
| 运行中 | worker 正在与 PTY/通道交换协议帧 | 应展示进度、取消和错误 |
| 已完成 | 传输结束，终端状态释放 | 文件结果出现在所选路径 |
| 已取消 | 用户取消或终端关闭 | 协议消费者必须释放终端输出 |
| 失败 | 协议或 I/O 出错 | 用户可以用更明确的命令/路径重试 |

### 转发生命周期

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 已配置 | 规则存在，但没有在线监听器 | 可以启动 |
| 启动中 | 正在打开监听器或远端通道 | 端口可能尚不可用 |
| 运行中 | 转发已激活 | 流量可以通过 |
| 已挂起 | 所属节点不可用或策略暂停 | 规则仍然可见 |
| 已停止 | 监听器被用户或应用关闭 | 可以重新启动 |
| 失败 | 绑定、权限或连接错误 | 用户需要修改规则或恢复节点 |

### WSL 图形转发生命周期

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 可用 | 图形支持可以启动 | 用户可以启动视觉会话 |
| 启动中 | 正在准备 server/session 进程和 VNC 查看器 | 查看器可以显示进度 |
| 活跃 | VNC 帧和输入正在流动 | 用户可以与视觉页面交互 |
| 已断开 | 查看器或后端会话停止 | 用户可以重连或重新启动 |
| 失败 | 依赖、服务端启动或 viewer 连接失败 | 用户应检查依赖或停止会话 |

### IDE 缓冲区生命周期

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 干净 | 缓冲区与最近加载或保存内容一致 | 可以安全关闭 |
| 未保存 | 用户有未保存编辑 | 关闭或切换时可能提示 |
| 保存中 | 写入正在进行 | 界面应避免重复保存 |
| 保存失败 | 写入失败 | 缓冲区保持未保存状态 |
| 冲突 | 远端状态出现非预期变化 | 用户需要选择比较、覆盖或重新加载 |
| 已关闭 | 缓冲区不再可见 | 除非已保存，否则远端文件不变 |

### AI 工具生命周期

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Proposed["原生工作区工具已提出<br/>检查是否可用并解析参数"]
    Preflight["预检<br/>检查工具会话与适用的在线目标"]
    Policy["评估工具策略"]
    Approval["需要时等待审批"]
    Target["校验执行请求<br/>重新核对适用的在线所有者、代次与能力"]
    Running["派发给资源所有者"]
    Result["结构化成功结果"]
    Failure["执行错误"]
    Rejected["已拒绝或取消<br/>不执行操作"]
    Transcript["向当前仍有效的 AI 轮次返回结果"]

    Proposed -->|"工具可用且格式正确"| Preflight
    Proposed -->|"工具不可用或参数无效"| Rejected
    Preflight -->|"通过"| Policy
    Preflight -->|"失败或取消"| Rejected
    Policy -->|"需要批准"| Approval
    Policy -->|"允许且无需提示"| Target
    Policy -->|"策略拒绝"| Rejected
    Approval -->|"已批准"| Target
    Approval -->|"拒绝或取消"| Rejected
    Target -->|"通过校验且授权有效"| Running
    Target -->|"会话失效或授权被拒绝"| Rejected
    Running -->|"成功"| Result
    Running -->|"错误"| Failure
    Result --> Transcript
    Failure --> Transcript
    Rejected --> Transcript
```

工具循环先检查可用性和参数，再评估策略。工作区在派发时校验在线资源句柄；需要用户批准的操作在获批后才进行这一步。

实现参考：[工具循环](../../../crates/ai/oxideterm-ai/src/tool_loop/round.rs)、[运行时授权](../../../crates/ai/oxideterm-ai/src/runtime_context/authority.rs)、[工作区派发](../../../crates/app/oxideterm-gpui-app/src/workspace/sidebar/ai/actions/tools/snapshot.rs)。

| 状态 | 含义 | 用户影响 |
|---|---|---|
| 已提出 | 模型请求工具 | 尚无副作用 |
| 已检查策略 | 工具已与策略和目标状态比较 | 可以继续、拒绝或要求批准 |
| 校验目标 | 解析当前所有者、代次与所需能力 | 执行前拒绝过期或撤销的引用 |
| 等待批准 | 需要用户决定 | 执行暂停 |
| 运行中 | 工具正在执行 | 结果应流式展示或汇总 |
| 已返回结果 | 工具完成 | 对话记录保存结构化输出 |
| 已拒绝 | 策略或用户拒绝 | 对话记录保存拒绝原因 |
| 失败 | 执行失败 | 显示错误但不泄漏凭据 |

### 同步与插件生命周期

| 区域 | 状态 | 含义 |
|---|---|---|
| 云同步 | 未配置、准备中、审阅或冲突、应用中、发布中、待清理或待发布、完成、失败 | 准备、本地应用与远端发布具有独立结果；满足条件的自动执行使用同一领域校验 |
| 插件 | 已发现、已安装、已启用、失败、已禁用、已更新、已移除 | 插件可用性与插件运行健康状态分离 |

---

## 所有权与持久化矩阵

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Concept["工作区对象"]
    Config["持久配置"]
    Live["在线运行时状态<br/>节点传输、监听器、查看器、动态发现结果"]
    Secret["凭据值"]
    Buffer["未保存的编辑器缓冲区"]
    Connections["ConnectionStore<br/>保存的连接配置"]
    Settings["SettingsStore<br/>动态发现来源配置"]
    Forwards["SavedForwardStore<br/>持久化转发规则"]
    Restore["由运行时所有者重连、重新打开或刷新"]
    Vault["系统凭据存储或加密便携密钥库"]
    Snapshot["内存中的 IDE 重连快照<br/>符合条件的节点缓冲区"]
    Recovery["重连后恢复编辑器状态"]
    Decision["将修改写入项目文件"]

    Concept --> Config
    Concept --> Live
    Concept --> Secret
    Concept --> Buffer
    Config --> Connections
    Config --> Settings
    Config --> Forwards
    Live --> Restore
    Secret -->|"选择保存时"| Vault
    Buffer -->|"为节点恢复捕获快照"| Snapshot
    Snapshot -->|"符合条件时恢复"| Recovery
    Buffer -->|"保存成功时"| Decision
```

| 用户概念 | 运行时所有者 | 持久化所有者 | 凭据所有者 | 应用关闭后保留 | 重连后保留 | 用户恢复方式 |
|---|---|---|---|---|---|---|
| 保存连接 | 连接管理器 / 连接存储 | 连接记录 | Keychain 或凭据感知存储 | 是 | 是 | 编辑、删除、导入、导出 |
| SSH 节点 | SSH 路由器 / 注册表 | 在线句柄不持久化 | SSH 认证层 | 否 | 不保留同一个 socket | 重连或重新打开 |
| 终端会话 | 终端面板 / 运行时 | 通常只保留历史或设置 | 默认无 | 通常否 | 只有后端节点恢复并重建通道时才可能恢复 | 重新打开终端 |
| 终端图像放置 | 终端图像状态 | 无 | 无 | 否 | 取决于会话重置；放置记录遵循所属屏幕和网格的生命周期 | 由应用输出重新渲染 |
| 提权凭据 | 设置提权页面 / 终端辅助 | 只保存作用域元数据 | 凭据存储 | 保存时是 | 通过本地或保存节点作用域保留 | 修改作用域、重新输入 secret、禁用辅助 |
| Modem 传输 | 终端运行时 / modem worker | 只落地目标文件 | 默认无 | 否 | 通常取消后重试 | 重试传输或选择其他路径 |
| SFTP 会话 | SFTP 运行时 | 在线句柄不持久化 | SSH 认证层 | 否 | 重连后重新获取 | 刷新或重连 |
| 传输 | 传输管理器 | 按配置保留传输历史 | 默认无 | 只保留部分状态或历史 | 操作支持时可重试 | 重试、取消、清理部分文件 |
| 转发规则 | 转发页面 / 运行时 | 转发配置 | 远端侧使用 SSH 认证层 | 规则保留 | 监听器必须重启 | 重启或修改端口 |
| 主机工具快照 | `oxideterm-gpui-host-tools` 的 `HostToolsEntity` | 在线采样不持久化 | 节点工具使用 SSH 认证；Redis 另有自身认证 | 否 | 针对当前目标刷新 | 刷新、重新执行操作或重连节点 |
| 动态发现目标 | `DiscoveryService` 和插件提供方 | 设置存储保存来源配置；发现结果由服务保留在内存中 | 动态发现来源的凭据绑定 | 仅来源配置 | 根据当前发现目录重新打开 | 刷新动态发现来源或重新打开目标 |
| 桌面会话 | RDP/VNC/SPICE 辅助进程或 WSL 图形转发运行时 | 可保存配置；不保存在线查看器 | 协议凭据、RDP/VNC/SPICE 可选的 SSH 跳板或 WSL 发行版 | 不恢复在线查看器 | 跳板可独立于查看器重连 | 重连查看器或重新启动 WSL 图形转发 |
| 数据库会话 | `SqliteWorkbenchEntity` / `PluginDatabaseBackend` | 保存的 SQLite 或插件数据库配置元数据 | 已清零的插件数据库凭据及可选临时 SSH 隧道 | 已保存连接保留；在线标签页不保留 | 重新打开本地文件或重连插件数据库 | 重新打开连接或重跑查询 |
| IDE 工作区 | IDE 页面 / 运行时 | 最近工作区和设置 | 远端侧使用 SSH 认证层 | 最近记录保留 | 重连后重新打开或刷新 | 保存、重新加载、解决冲突 |
| 编辑器缓冲区 | IDE / 编辑器状态 | 只有保存后才写入项目文件 | 默认无 | 未保存内容取决于恢复策略 | 节点 IDE 恢复可还原编辑器状态，不写入项目文件 | 保存、重新加载、丢弃 |
| AI 对话 | AI 侧边栏 / 运行时 | AI 持久化 | 供应商密钥存储 | 启用时保留 | 除非工具目标是节点，否则不依赖连接 | 继续、压缩、删除 |
| AI 供应商密钥 | AI 密钥存储 | 凭据存储 | 凭据存储 | 是 | 是 | 重新输入或解锁 |
| 插件设置 | 插件设置存储 | 插件设置文件/存储 | 插件凭据另行存储 | 是 | 通常是 | 重置、禁用插件 |
| 插件凭据 | 插件生命周期凭据边界 | 凭据存储 | 凭据存储 | 是 | 是 | 重新输入、撤销、禁用 |
| 云同步配置 | 同步运行时 / 设置 | 设置和云同步状态 | 凭据存储 | 是 | 取决于网络 | 重新认证或禁用 |
| 便携运行时 | 便携运行时 crate | 便携元数据/载荷 | 便携密钥材料 | 是 | 与连接无关 | 解锁、恢复、重建 |
| 支持包 | 备份/支持流程 | 生成的文件 | 必须排除原始凭据 | 文件保留到删除为止 | 不适用 | 按正确范围重新生成 |

---

## 事件与通知模型

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Node["SSH 注册表与 NodeRouter 事件"]
    Reconnect["重连任务结果"]
    Runtime["WorkspaceRuntimeEntity<br/>节点事件与工作任务各有队列"]
    RuntimeUi["工作区运行时操作与连接监控"]
    Sampler["主机工具 GPU 采样更新"]
    Resource["主机工具可靠结果<br/>包括容器操作、Redis 快照或操作"]
    Host["HostToolsEntity<br/>独立的采样与可靠结果队列"]
    HostUi["主机工具页面与操作结果"]
    Discovery["DiscoveryService 变更通知"]
    DiscoveryBridge["工作区读取当前发现目录和状态"]
    DiscoveryUi["动态发现设置、连接树和已打开的命令面板"]
    Mcp["PublicMcpBackground 消息投递"]
    McpUi["工作区桥接"]
    McpRequest["处理需要窗口的请求"]
    McpNotice["有待审批请求时通知用户"]

    Node --> Runtime
    Reconnect --> Runtime
    Runtime --> RuntimeUi
    Sampler --> Host
    Resource --> Host
    Host --> HostUi
    Discovery --> DiscoveryBridge
    DiscoveryBridge --> DiscoveryUi
    Mcp --> McpUi
    McpUi -->|"窗口请求"| McpRequest
    McpUi -->|"状态变更"| McpNotice
```

每条路径分别管理消息投递与清理。事件由实际处理它的组件发出通知，例如工作区桥接代码收到 Public MCP 待审批状态时发送通知。

实现参考：[节点运行时实体](../../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs)、[主机工具投递](../../../crates/connection/oxideterm-gpui-host-tools/src/delivery.rs)、[动态发现工作区桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/discovery.rs)和 [Public MCP 工作区桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs)。

### 事件来源

应用会收到以下事件：

- SSH 节点状态变化。
- 终端就绪和进程状态。
- 终端提权提示状态和 modem 传输进度。
- 远程桌面与 WSL 图形的连接、画面和断开事件。
- 主机工具采样状态、资源快照和动作结果。
- SFTP 传输进度和冲突。
- 转发启动、停止、挂起和失败。
- IDE 保存、冲突和重新加载结果。
- 插件安装、启用、禁用、设置和宿主 API 失败。
- 动态发现目录刷新与可用性变更。
- 云同步预览、应用、冲突和备份结果。
- AI 工具提出、批准、执行结果和策略拒绝。
- Public MCP 请求和审批状态变更。

### 通知规则

通知应可操作且范围明确：

- 通知应指向能解决问题的页面。
- 通知不应包含原始凭据、请求头、token 或终端缓冲区转储。
- 重复事件如果描述同一底层条件，应合并展示。
- 与终端无关的后台通知不应阻塞终端输入。
- 建议生成支持包时，应说明会包含什么、会排除什么。

### 刷新与事件

事件是保持活跃页面更新的主要方式。以下情况仍需要显式刷新：

- 页面在大量状态变化期间处于非活跃状态。
- 应用从睡眠或网络变化中恢复。
- 插件或外部工具改变了持久状态。
- 某个领域报告缓存视图可能已失效。

界面不应成为连接健康、传输状态或持久设置的事实来源。界面只渲染相应领域持有的状态。

### 失效规则

“已失效”表示应用无法证明这个状态仍然是当前状态；它不等于数据被删除或损坏。

- 已失效节点在刷新或重连前，不应接受新的高风险操作。
- 已失效文件列表在破坏性动作前应提供刷新。
- 已失效转发应显示挂起或失败状态，而不是假装流量仍在通过。
- 已失效 AI 目标应要求重新选择目标，或拒绝工具调用。

### 唤醒、预算与过期结果

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Producer["后台生产者"]
    Queue["ActiveDeliverySender<br/>先入队，再标记唤醒"]
    Wake["ActiveDeliveryWake<br/>合并唤醒通知，保留队列结果"]
    Receiver["前台消费者<br/>取出待处理标记并检查停止信号"]
    Drain["drain_channel<br/>达到数量或耗时上限、队列为空或断开时停止"]
    Validate["由消费者核对结果身份"]
    Apply["应用仍有效的结果<br/>按需通知对应界面"]
    Discard["丢弃过期结果"]
    Backlog["可能还有积压<br/>继续投递时再次标记唤醒"]
    Stop["所有者销毁<br/>停止所属任务并通知投递循环"]
    Exit["按所属投递循环的规则退出"]

    Producer --> Queue
    Queue --> Wake
    Wake --> Receiver
    Receiver -->|"有待处理工作"| Drain
    Receiver -->|"已停止且无待处理工作"| Exit
    Drain -->|"逐条处理队列结果"| Validate
    Validate -->|"有效"| Apply
    Validate -->|"过期"| Discard
    Drain -->|"达到处理上限"| Backlog
    Drain -->|"已请求停止且本批处理结束"| Exit
    Backlog --> Wake
    Stop -->|"设置停止标记并唤醒消费者"| Wake
```

每次唤醒时，界面从队列取出的结果有数量和耗时上限。合并唤醒时会保留队列内容，由消费者判断结果是否仍属于当前请求或目标。例如，主机工具每批只保留所选连接的最新 GPU 快照，并通过单独的队列处理操作结果。

实现参考：[共用投递机制](../../../crates/foundation/oxideterm-workspace/src/delivery.rs)和[主机工具投递](../../../crates/connection/oxideterm-gpui-host-tools/src/delivery.rs)。


---

## 故障模型

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    Symptom["观察到的症状"]
    Locate["检查对应界面与出错阶段"]
    Config["SSH 信任或认证错误"]
    Provider["缺少桌面提供方或能力不可用"]
    Node["SSH 传输中断"]
    Data["IDE 保存冲突或有未保存修改"]
    View["文件列表已过期"]
    Sync["云同步应用本地变更后，副本上传失败"]
    Review["核实指纹或检查认证设置"]
    EnableProvider["检查提供方是否可用，或改用受支持的选项"]
    Reconnect["重连节点，分别检查各项恢复结果"]
    Resolve["解决冲突后再保存；明确保留或丢弃编辑"]
    Refresh["刷新当前端点和目录"]
    Retry["使用暂存的副本重试发布"]
    Verify["核对操作的实际结果"]

    Symptom --> Locate
    Locate --> Config
    Locate --> Provider
    Locate --> Node
    Locate --> Data
    Locate --> View
    Locate --> Sync
    Config --> Review
    Provider --> EnableProvider
    Node --> Reconnect
    Data --> Resolve
    View --> Refresh
    Sync --> Retry
    Review --> Verify
    EnableProvider --> Verify
    Reconnect --> Verify
    Resolve --> Verify
    Refresh --> Verify
    Retry --> Verify
```

| 现象 | 优先检查页面 | 子系统 | 可能原因 | 恢复动作 |
|---|---|---|---|---|
| 终端标签页关闭，但主机仍显示在线 | 连接监控 | 标签页和节点运行时 | 标签页是视图；节点可以比标签页活得更久 | 如果不再需要，从连接监控关闭节点 |
| 终端打开但不能输入 | 终端标签页 | 终端运行时 | PTY 或通道仍在启动，或就绪失败 | 等待就绪、重新打开终端，或重连节点 |
| 大型操作期间终端输出变慢 | 终端标签页和通知中心 | 数据平面竞争 | 重型后台任务可能正在竞争资源 | 暂停传输/同步，或等待任务完成 |
| TUI 预览退出后留下旧黑块 | 终端标签页 | 终端图形/图片占位 | 全屏应用没有完整清理图片占位或备用屏状态 | 清屏、重新打开终端，或带命令样本提交终端渲染问题 |
| 已保存的终端背景不显示 | 终端或运行时页面 | 终端背景渲染 | 背景未对该页面启用，或图片库选择已失效 | 重新选择图片、检查启用标签页类型，或重新加载页面 |
| 提权密码辅助没有触发 | 终端标签页和提权设置 | 终端辅助 | 未检测到提示，或活跃 session 没有匹配凭据作用域 | 检查活跃终端作用域、提示匹配器和保存凭据 owner |
| 提交了错误的提权密码 | 终端标签页和提权设置 | 凭据作用域解析 | 凭据被绑定到错误的本地或 SSH owner | 停止命令、修改凭据作用域，并在提示重新出现后重试 |
| Modem 传输意外弹出 | 终端标签页 | Modem 协议检测器 | 输出片段像协议前导，但上下文不足 | 取消辅助、继续终端输出，并报告触发样本 |
| Modem 传输卡住 | 传输提示或通知 | Modem 传输引擎 | 对端停止响应、路径选择被取消，或协议协商失败 | 取消或用明确的 `rz`/`sz` 命令和稳定本地路径重试 |
| SSH 连接在密码提示前失败 | 新建连接或连接管理器 | SSH 传输 | 主机、端口、代理或 DNS 配置错误 | 修改连接设置并重新测试 |
| 主机密钥提示异常出现 | 主机密钥对话框 | SSH 信任边界 | 远端主机密钥变化，或首次连接尚未信任 | 接受前先校验指纹 |
| 键盘交互认证反复出现 | 新建连接对话框 | SSH 认证 | 服务端请求更多答案，或凭据被拒绝 | 重新输入答案、更新保存凭据，或检查服务端认证策略 |
| 节点长时间显示重连中 | 连接监控 | 重连编排器 | 网络不可用，或重试策略仍在运行 | 等待、取消重连，或修改连接详情 |
| 主机工具页面为空或数据显示已过期 | 主机工具面板 | `HostToolsEntity` 和主机探测 | 选错目标、工具不可用，或 SSH 节点已失效 | 选中目标主机并刷新；SSH 节点失效时重连 |
| 容器或 Redis 操作失败 | 主机工具操作对话框 | 容器引擎或 Redis 端点 | 引擎或端点发生变化、认证或权限不足，或操作被拒绝 | 检查所选引擎或端点并刷新，阅读操作报错后重试 |
| 节点已连接但 SFTP 打不开 | SFTP 页面 | SFTP 会话 | 服务端不支持 SFTP，或会话获取失败 | 重连、检查服务端 subsystem，或改用终端 |
| 远端文件列表为空或过期 | SFTP 页面 | SFTP 列表/缓存 | 路径变化、权限不足，或缓存视图已失效 | 刷新路径、返回上级目录，或检查权限 |
| SFTP 上传卡住 | 传输列表 | 传输管理器 | 网络中断、远端磁盘压力，或节点已挂起 | 恢复/重试、重连节点，或取消部分传输 |
| 目录传输很慢 | 传输列表 | SFTP 传输策略 | 小文件很多，或归档辅助路径回退 | 等待完成，或拆分目录 |
| 文件预览被拒绝 | 预览对话框 | SFTP 预览 | 文件过大、二进制、不支持，或权限不足 | 下载/外部打开，或使用终端工具 |
| 转发处于挂起状态 | 转发页面和连接监控 | 转发运行时 | 所属节点已失效或断开 | 重连节点或停止转发 |
| 转发启动失败 | 转发页面 | 转发运行时 | 本地端口被占用、权限不足，或远端绑定失败 | 修改端口、关闭冲突进程，或修改方向 |
| 运行中的转发没有流量 | 转发页面和终端/网络工具 | 转发运行时 | 远端端点不可用，或规则指向错误主机/端口 | 从远端主机测试端点并修改规则 |
| 远程桌面查看器空白或断开 | 远程桌面查看器 | 远程桌面会话或 WSL 图形运行时 | 端点无法到达，或后端会话停止 | 检查路由和服务后重连；WSL 图形还需检查发行版和后端会话 |
| RDP、VNC 或 SPICE 无法用所选选项打开 | 连接表单或远程桌面查看器 | 插件市场提供的协议辅助进程 | 插件未安装、未启用，或辅助进程不支持所选功能 | 启用或更新对应插件，或改用该提供方支持的连接选项 |
| IDE 工作区打开但文件树缺失 | IDE 工作区 | IDE 文件系统 | 根路径错误、权限阻止列表，或缓存已失效 | 刷新文件树，或打开其他根路径 |
| IDE 保存失败 | IDE 工作区和连接监控 | IDE 写入路径 | 节点断开、权限不足、冲突，或远端文件已变化 | 重连、解决冲突，或另存为其他路径 |
| 重连后仍有未保存编辑 | IDE 工作区 | 编辑器缓冲区 | 重连只恢复节点访问，不会自动写入文件 | 重连后显式保存 |
| AI 想在保存主机上运行命令 | AI 审批和活动会话 | AI 目标选择 | 保存配置不是在线 shell 目标 | 先连接主机，或选择其他活跃目标 |
| AI 工具被拒绝 | AI 侧边栏 | AI 策略 | 工具危险、缺少批准，或目标不允许 | 按提示批准、缩小目标，或提出更安全请求 |
| AI 上下文缺少最近终端输出 | AI 侧边栏 | 上下文窗口 | token 预算或脱敏移除了内容 | 显式附加所需上下文，或缩小任务 |
| AI 供应商调用失败 | AI 设置和 AI 侧边栏 | 供应商传输 | 密钥缺失、模型无效、额度不足或网络失败 | 更新供应商设置并重试 |
| 插件设置变更后界面未更新 | 插件管理器和受影响页面 | 插件生命周期 | 页面需要刷新，或插件事件未触发重新渲染 | 刷新页面、禁用/启用插件，或重启应用 |
| 插件启用失败 | 插件管理器 | 插件注册表/生命周期 | manifest 无效、权限不足、依赖缺失，或凭据不可用 | 查看插件详情、更新设置，或移除插件 |
| 出现云同步冲突 | 云同步 | 同步计划器 | 本地和远端持久状态各自发生变化 | 查看预览，选择本地/远端解决方式，再应用 |
| 备份生成失败 | 云同步或备份对话框 | 备份运行时 | 目标位置不可用、权限不足，或凭据脱敏失败 | 选择其他位置，或缩小所选数据 |
| 便携运行时无法解锁 | 便携设置 | 便携运行时 | 口令错误、密钥材料缺失，或载荷损坏 | 重新输入口令、从备份恢复，或重建便携数据 |
| CLI 报告与应用视图不同 | CLI 和应用页面 | 共享状态边界 | CLI 读取持久状态，而应用还持有在线运行时状态 | 刷新应用状态，或与连接监控对照 |
| 支持包缺少预期数据 | 支持包对话框 | 输出边界 | 凭据脱敏或选择范围排除了该数据 | 使用正确范围重新生成，同时仍排除原始凭据 |

---

## Native Crate 对照

此图按职责归类，展示原生桌面端如何衔接各功能。crate 简写省略 `oxideterm-` 前缀；协议辅助进程由插件市场单独分发，不随原生应用内置。

```mermaid
%%{init: {"layout": "dagre", "flowchart": {"nodeSpacing": 45, "rankSpacing": 75, "curve": "basis"}}}%%
flowchart TB
    App["oxideterm-gpui-app<br/>工作区装配与桥接"]
    SharedUI["gpui-shell / gpui-ui / gpui-platform<br/>workspace / theme"]
    FeatureViews["gpui-connections / gpui-settings-view / gpui-cloud-sync"]
    TerminalUI["gpui-terminal / gpui-terminal-view"]
    Terminal["terminal / terminal-emulator / terminal-model<br/>terminal-engine / terminal-engine-core / terminal-lens"]
    Remote["ssh / topology / session-adapter<br/>sftp / ftp / forwarding"]
    FileViews["gpui-sftp / gpui-file-manager / gpui-forwards"]
    HostTools["gpui-host-tools / connection-monitor<br/>容器和 Redis"]
    Discovery["discovery<br/>插件提供的目标目录"]
    Editor["gpui-ide / gpui-editor / gpui-markdown<br/>ide-core / ide-fs / editor-*"]
    Graphics["gpui-remote-desktop<br/>查看器、相对指针捕获与工作任务所有权"]
    DesktopProtocol["remote-desktop<br/>辅助进程协议与进程适配"]
    Helpers["插件市场的 RDP / VNC / SPICE 辅助进程"]
    Audio["pcm-audio<br/>本机播放、采集与 macOS 音频路由"]
    Wsl["wsl-graphics"]
    AI["gpui-ai / ai / ai-tasks / skills<br/>acp-host-tools"]
    Mcp["public-mcp / public-mcp-host<br/>对外协议与宿主桥接"]
    Plugin["plugin-manifest / plugin-registry / plugin-protocol<br/>plugin-host-api / plugin-wasm-runtime"]
    Durable["connections / settings / secret-store<br/>cloud-sync / portable-runtime"]
    CLI["oxideterm-cli"]

    App --> SharedUI
    App --> FeatureViews
    FeatureViews --> Durable
    App --> TerminalUI
    TerminalUI --> Terminal
    App --> Remote
    App --> FileViews
    FileViews --> Remote
    App --> HostTools
    App --> Discovery
    App --> Editor
    Editor -->|"基于节点的 IDE 文件访问"| Remote
    App --> Graphics
    Graphics --> DesktopProtocol
    DesktopProtocol <-->|"二进制标准输入输出：请求、帧和事件"| Helpers
    Graphics --> Audio
    App --> Wsl
    App --> AI
    App --> Mcp
    App --> Plugin
    App --> Durable
    CLI --> Durable
    CLI -->|"本机回环 MCP 桥接"| Mcp
```

| 区域 | Crates |
|---|---|
| 桌面外壳和工作区衔接 | `oxideterm-gpui-app`、`oxideterm-gpui-shell`、`oxideterm-workspace`（含 `workspaces/last_layout.json` 持久化） |
| 共享 GPUI 组件、本地化与平台辅助 | `oxideterm-gpui-ui`、`oxideterm-gpui-datagrid`、`oxideterm-gpui-platform`（含系统级防截屏保护）、`oxideterm-theme`、`oxideterm-i18n`（16 种语言 + CLDR 复数）、`oxideterm-user-regex` |
| 终端渲染和终端领域 | `oxideterm-gpui-terminal`、`oxideterm-gpui-terminal-view`、`oxideterm-terminal`、`oxideterm-terminal-lens`、`oxideterm-terminal-*` |
| 命令发送与快捷命令 | `oxideterm-gpui-command-sender`、`oxideterm-gpui-quick-commands`、`oxideterm-quick-commands` |
| 终端解析、网格与历史 | `oxideterm-terminal-engine` 按序分派图文，`oxideterm-terminal-engine-core` 负责 OxideTerm 自研批量字节解析器、ANSI 状态、网格与历史；`oxideterm-terminal-emulator` 使用 `oxideterm-terminal-model` 的行和单元格生成快照 |
| 内置数据库工作台与开放 `db.*` 协议 | `oxideterm-db-core`、`oxideterm-sqlite`、`oxideterm-gpui-database`、`oxideterm-gpui-datagrid`，以及 `oxideterm-gpui-plugins` 中的 `PluginDatabaseBackend` |
| BLE 终端传输 | `oxideterm-ble`、`oxideterm-terminal/src/session/ble.rs` |
| 终端 modem 传输 | `oxideterm-modem-transfer`, 终端 modem worker 集成 |
| SSH、节点路由、重连 | `oxideterm-ssh`, `oxideterm-topology`, `oxideterm-session-adapter`, `oxideterm-gpui-ssh-runtime` |
| 主机工具和连接监控 | `oxideterm-gpui-host-tools` 管理面板及操作结果；`oxideterm-connection-monitor` 探测 Docker、Podman、WSL、nerdctl 和 Redis 资源并定义数据模型 |
| 文件视图与传输 | `oxideterm-gpui-file-manager`、`oxideterm-gpui-sftp`、`oxideterm-local-files`、`oxideterm-sftp`、`oxideterm-ftp` |
| 保存连接 | `oxideterm-connections`、`oxideterm-gpui-connections` |
| 动态发现 | `oxideterm-discovery` 管理提供方目录；桌面端将结果传给 `oxideterm-gpui-connections`、`oxideterm-gpui-settings-view` 和命令面板 |
| 转发 | `oxideterm-forwarding`, `oxideterm-gpui-forwards` |
| 图形和远程桌面会话 | `oxideterm-gpui-remote-desktop` 提供查看器，`oxideterm-remote-desktop` 管理协议任务和插件市场的辅助进程，`oxideterm-remote-surface` 管理零拷贝共享内存像素传输，`oxideterm-pixels` 提供 SIMD 像素变换，`oxideterm-pcm-audio` 负责本机 PCM 播放和采集，`oxideterm-wsl-graphics` 管理 WSL 图形 |
| IDE 和编辑器 | `oxideterm-gpui-ide` 管理界面和文件传输控件，`oxideterm-ide-fs` 提供文件操作；编辑相关 crate 包括 `oxideterm-gpui-editor`、`oxideterm-ide-core` 和 `oxideterm-editor-*` |
| 知识库工作区与 Markdown | `oxideterm-ai`（知识库存储与检索）、`oxideterm-gpui-ai/src/knowledge`（工作区视图）、`oxideterm-gpui-markdown`、`oxideterm-gpui-editor` |
| 设置和提权凭据 | `oxideterm-settings`, `oxideterm-settings-model`, `oxideterm-gpui-settings-view`, 应用凭据感知边界 |
| AI、RAG、MCP 客户端、推理和工具策略 | `oxideterm-ai`、`oxideterm-ai-tasks`、`oxideterm-skills` 和 `oxideterm-gpui-ai` 侧栏 |
| ACP 智能体会话和主机工具 | `oxideterm-acp-host-tools`、`workspace/acp_workspace.rs`、`workspace/acp_plugins.rs`；Codex 和 Claude Code 适配器在插件仓库中独立打包 |
| 面向外部客户端的 Public MCP | `oxideterm-public-mcp` 提供传输、客户端授权和审批策略；`oxideterm-public-mcp-host` 分发领域操作，并将窗口请求交给桌面端桥接；`oxideterm-gpui-public-mcp` 渲染客户端管理与审批视图 |
| 插件 | `oxideterm-plugin-manifest`、`oxideterm-plugin-registry`、`oxideterm-plugin-protocol`、`oxideterm-plugin-host-api`、`oxideterm-plugin-wasm-runtime` 和桌面端插件实体 |
| 云同步 v3 和便携运行时 | `oxideterm-cloud-sync/src/sync_v3/`、`oxideterm-gpui-cloud-sync`、`oxideterm-portable-runtime` |
| 审计、通知与更新 | `oxideterm-audit`、`oxideterm-gpui-audit`、`oxideterm-notification-center`、`oxideterm-update` |
| CLI 伴侣工具 | `oxideterm-cli` |
