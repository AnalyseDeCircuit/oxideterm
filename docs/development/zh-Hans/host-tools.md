# 主机工具：监控、复用器、容器与 Redis

[English](../host-tools.md)

主机工具在所选本地主机或活动 SSH 连接上执行操作。从该主机解析容器守护进程地址；Redis 的回环地址也指那台主机。排查功能可用性或执行修改前，先核对所选主机。右侧主机工具导航栏（[`rail.rs`](../../../crates/connection/oxideterm-gpui-host-tools/src/rail.rs)）将 12 项工具划分为监控 / 运维 / 工具分组，支持悬停固定、真正隐藏与自定义分组，不改变工具所有权或后端订阅。

## 所有权与采集

| 层 | 源码 | 职责 |
| --- | --- | --- |
| 领域 | [`oxideterm-connection-monitor`](../../../crates/connection/oxideterm-connection-monitor/src/lib.rs) | 构造命令、适配操作系统、解析、处理探测结果和特定能力的数据 |
| 功能 | [`HostToolsEntity`](../../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs)、[生命周期](../../../crates/connection/oxideterm-gpui-host-tools/src/lifecycle.rs)、[投递](../../../crates/connection/oxideterm-gpui-host-tools/src/delivery.rs) | 主机选择、面板状态、对话框、有界的请求和投递、取消与局部刷新 |
| 运行时桥接 | [采集约定](../../../crates/connection/oxideterm-gpui-host-tools/src/bridge.rs)、[桌面命令目标](../../../crates/connection/oxideterm-gpui-host-tools/src/exec.rs)、[工作区挂载](../../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs) | 通过本地子进程或指定 SSH 连接采集命令输出；共享连接与窗口集成仍由工作区负责 |

采集应绑定主机，并限制时间和输出量。生成的命令在本地进程或独立的 [SSH 命令通道](ssh-command-channels.md)中运行，不依赖用户的交互式 Shell。容器、日志、软件包、端口与服务等大规模探测使用[有界流式运行器](../../../crates/connection/oxideterm-connection-monitor/src/bounded.rs)，让标准输出直接流式进入记录读取器，同时限制诊断输出与退出状态上限。所有者结束时取消采集，不要断开共享节点。直接打开容器终端是另一项明确操作。请求应携带主机标识，主机、实例或端点已经切换时，拒绝旧结果。例如切换主机会清空原有容器清单及操作对话框，并取消旧主机上的发现探测。

## 主机监控、快捷监控与共享采样

- **主机监控与 SSH 快捷监控：** 重新设计的[主机监控面板](../../../crates/connection/oxideterm-gpui-host-tools/src/health/monitor.rs)使用齐平细线分区呈现架构/RTT 徽章、CPU/内存迷你折线图、每核心网格、双序列网络图、存储/GPU 卡片以及比例进程条。终端栏中嵌入了按主机作用域划分的[快捷监控](../../../crates/connection/oxideterm-gpui-host-tools/src/entity/quick_monitor.rs)，通过 [`host_tools_bridge.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/connection_monitor/host_tools_bridge.rs) 桥接，共用同一套连接级采样器与采样间隔配置。
- **共享采样与虚拟化面板：** `profiler_registry` 在各主机工具面板与[拓扑图](../../../crates/connection/oxideterm-gpui-host-tools/src/topology/graph.rs)之间共享实时系统采样（拓扑图会缓存画布布局并剔除视口外的卡片与连线）。服务清单在 [`health/services.rs`](../../../crates/connection/oxideterm-gpui-host-tools/src/health/services.rs) 与 [`health/logs.rs`](../../../crates/connection/oxideterm-gpui-host-tools/src/health/logs.rs) 中按 ID 合并 systemd/service 单元，并使用虚拟化快照与日志视图。

## 按用户 `sudo` 切换复用器（Tmux、Zellij、Herdr）

[复用器面板](../../../crates/connection/oxideterm-gpui-host-tools/src/multiplexer.rs)与[用户切换控制器](../../../crates/connection/oxideterm-gpui-host-tools/src/entity/mux_user.rs)基于 [`mux_user.rs`](../../../crates/connection/oxideterm-connection-monitor/src/mux_user.rs) 支持通过 `sudo` 查看并附加其他用户的 Tmux、Zellij 与 Herdr 会话：

- 用户名先经 `validate_mux_sudo_user`（与 SFTP 的 `validate_sudo_user` 边界一致）校验，再由 `wrap_mux_sudo_command` 包装为 `env LC_ALL=C sudo -n -H -u <user>` 或 `sudo -S`。
- 非交互式采集优先尝试免密或已缓存的 `sudo -n`，并在回退到独立的按用户 [sudo 密码对话框](../../../crates/connection/oxideterm-gpui-host-tools/src/dialogs/sudo.rs)前重新校验已保存凭据。密码仅作为 `Zeroizing` 标准输入载荷（`mux_sudo_stdin_payload`）经由 `capture_host_input` 传递，绝不经过命令行参数或 PTY；交互式终端附加使用 `wrap_mux_sudo_terminal_command`，由 `sudo` 直接在用户的 PTY 上提示认证。
- 按用户 `sudo` 切换的作用域严格限定在主机工具的复用器面板内；OxideSens / AI 终端与主机工具始终绑定 SSH 登录账号，绝不继承面板所选的提权用户。

## 容器引擎、实例与操作

[`connection-monitor/src/container`](../../../crates/connection/oxideterm-connection-monitor/src/container/mod.rs)区分 CLI 类型（`ContainerEngine`）、守护进程路由（`ContainerTransport`）与所选 `ContainerInstance`。[发现逻辑](../../../crates/connection/oxideterm-connection-monitor/src/container/discovery.rs)在所选主机上实际探测 CLI 和守护进程的可达性，并保留各引擎的具体失败信息。[面板](../../../crates/connection/oxideterm-gpui-host-tools/src/health/container.rs)用这些结果选择实例、显示清单和统计信息，以及决定哪些操作可用。

| CLI | 发现方式与能力 |
| --- | --- |
| Docker | 探测受支持的套接字、TCP 和 CLI 路径；提供 Docker 清单及受支持的操作。 |
| Podman | 探测自己的套接字、TCP 和 CLI 路径。Pod 和手动健康检查是 Podman 的能力。 |
| `nerdctl` | 实际列出容器以确认 containerd 可达；发现不带额外配置的 CLI，并探测查看清单、磁盘用量、导入和导出等可选子命令。不要仅凭类似 Docker 的语法或输出的客户端版本推断支持情况。 |
| WSL 容器 CLI（`wslc`） | 作为 CLI 实例发现。使用自己的输出格式和命令动词；没有守护进程套接字与 TCP 切换、Pod、镜像仓库认证标签页或暂停与恢复。 |

根据[引擎能力](../../../crates/connection/oxideterm-connection-monitor/src/container/engine.rs)与所选实例的发现结果启用操作。引号处理、参数标志和平台适配保留在[命令构建器](../../../crates/connection/oxideterm-connection-monitor/src/container/command.rs)，清单规范化放在[快照解析](../../../crates/connection/oxideterm-connection-monitor/src/container/parse.rs)，交互式执行、日志和传输的启动放在[终端命令构建器](../../../crates/connection/oxideterm-connection-monitor/src/container/terminal.rs)。容器清单通过共享虚拟列表（`tauri_virtual_list`）渲染，[`oxideterm-docker/src/list.rs`](../../../crates/connection/oxideterm-docker/src/list.rs) 中的 Kubernetes Pod/命名空间列表采用分页 API 响应（`limit(256)` 配合 `continue_` 游标），避免拉取无界集群全量数据。确认破坏性操作时，绑定发起操作的主机与实例，保留请求的确切范围，例如仅清理悬空镜像，还是清理全部未使用镜像。不要复用对另一个实例的确认。

如果某个引擎未出现，分别检查所选主机上的 CLI 是否可用、守护进程是否可达、上下文和权限是否正确，以及是否只有某项可选操作缺失。一个引擎能成功取回清单，不代表另一个引擎受到支持。

### 后台采样

容器列表还会读取 profiler 的容器采样器生成的连接级 `ContainerSamplingSnapshot`。它与面板使用相同的探测发现引擎，只抓取各引擎的容器清单，并按引擎保留失败信息。面板优先使用采样实例；关闭采样时回退到手动发现。刷新间隔为 5/15/30/60 秒，持久化为 `host_tools.container_sampling_interval_secs`；修改间隔或切换 Container 电源状态时，通过 `ResourceSamplingConfig` 重启采样。发现阶段没有任何引擎时，采样器记录一次不可用状态并关闭 shell，五分钟后或面板打开/刷新时再重探；后台窗口按三倍间隔降频。只有采样的 `(engine, instance.id())` 与当前选中实例完全一致时才应用该结果。镜像、卷、网络和 Pod 仍以手动发现和快照为准。

## Redis 端点与数据边界

[Redis 领域模块](../../../crates/connection/oxideterm-connection-monitor/src/redis.rs)发现主机回环地址上的 Redis，以及 Docker 或 Podman 中运行的 Redis 系容器；发现 Redis 时不使用 `nerdctl` 或 `wslc`。如果容器已发布 Redis 默认端口，则不再显示重复的回环条目。容器端点的请求在容器内运行 `redis-cli`，无须发布端口。Windows 主机脚本使用 [Bash 桥接](../../../crates/connection/oxideterm-connection-monitor/src/windows.rs)。分别检查 CLI 或执行器的可用性，以及端点的认证状态。

[Redis 面板](../../../crates/connection/oxideterm-gpui-host-tools/src/health/redis.rs)负责端点选择、每个数据库的树形列表、搜索、预览和经确认的修改。搜索遍历有上限的 `SCAN` 结果，不是完整的服务端清单。键值解析与 UI 列表项保持分离，集合读取须保留上限，创建值、替换、设置 TTL 或删除都只能在所选端点和数据库上执行。切换端点时使缓存键列表失效，并重置内存中的密码。

密码和键参数通过采集接口中会自动清零的标准输入载荷传递，不进入命令行标志、渲染后的命令文本、审计详情或 Shell 历史。使用现有的敏感值采集路径并遵守按行分帧规则：行字段不允许换行和 NUL；操作允许多行值时，使用独立的正文帧。展示解析后的状态和安全错误，不显示原始采集输出。新增凭据或结果字段时，按[密钥与敏感数据](secrets-and-sensitive-data.md)处理。

## 验证实际改动的边界

探测或传输有变化时，使用[容器发现测试夹具](../../../crates/connection/oxideterm-connection-monitor/src/container/discovery.rs)；修改命令分帧、扫描结果或凭据被拒的行为时，使用 [`redis.rs`](../../../crates/connection/oxideterm-connection-monitor/src/redis.rs) 中的 Redis 测试。改动面板时，复现快照请求尚未返回就切换主机或实例的场景，确认新面板不会收到旧结果。修改特定平台的采集时，在受影响平台上分别验证一个本地目标和一个 SSH 目标。按[验证指南](verification.md)选择唯一负责的 crate 和聚焦过滤条件。

Public MCP 有自己的[主机工具适配器](../../../crates/ai/oxideterm-public-mcp-host/src/host_tools.rs)，处理受支持的采集和操作。面板中提供的命令不会自动纳入 [Public MCP 的工具目录或权限模型](ai-agents.md#public-mcp从请求入口追踪到实际所有者)。
