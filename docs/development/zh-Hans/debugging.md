# 调试与复现

[English](../debugging.md)

先重新复现问题，找到最早偏离预期的一层。解析错误、过期的会话绑定和 GPU 呈现故障可能有相同的屏幕表现；修改代码前，先收集足以区分它们的输入和现象。

## 记录复现过程

记录版本或提交、二进制是安装的还是从源码构建的、操作系统和架构、当前生效的配置、最小复现步骤，以及预期结果和实际结果。原生窗口问题还要记录渲染配置、显示缩放、窗口模式和准确的焦点与输入顺序。连接问题还要记录协议、服务端类型、身份验证方式，以及走的是直连、代理还是跳板机。使用合成输入，分享证据时去掉真实主机名、用户名、命令历史和凭据。

遇到配置问题，先用配套 CLI（`oxideterm`，不是桌面程序 `oxideterm-native`）：

```sh
oxideterm paths --json
oxideterm diagnose --json
oxideterm --config-dir ./fixture-config doctor --strict
```

[`paths`](../../../crates/app/oxideterm-cli/src/paths.rs)显示 CLI 实际使用的文件。[`diagnose`](../../../crates/app/oxideterm-cli/src/diagnose.rs)检查文件是否存在且可读、设置／连接／云同步数据能否加载，以及 SSH 能力。[`doctor`](../../../crates/app/oxideterm-cli/src/doctor.rs)按结果分类报告健康检查；使用 `--strict` 时，警告也算失败。用测试夹具目录隔离这些检查。转交给 GUI 的命令使用应用当前启用的配置，区别见[本地开发](local-development.md)。

## 收集相关日志

打开**设置 → 帮助与关于 → 诊断 → 日志目录**，找到桌面应用正在写入的日志。[日志代码](../../../crates/app/oxideterm-gpui-app/src/logging.rs)会在送入有界异步写入器之前对日志行、span 字段和飞行记录器条目脱敏（超长行直接安全丢弃，避免在机密中间截断拆分），再把 `logs/oxideterm-native.log` 写到当前 `settings.json` 所在目录下，文件上限为 10 MiB，空间不足时清理较旧的日志行。Rust 发生 panic 时还会单独生成 `oxideterm-native-crash.log`，包含脱敏后的 panic 内容和回溯，上限为 2 MiB。

用同一页面中的**调试日志**做最小复现，结束后将其关闭。[运行时设置](../../../crates/app/oxideterm-gpui-app/src/workspace/root/runtime_settings.rs)会在原生应用运行期间重新加载过滤器。如果启动时已用有效的 `RUST_LOG` 指定过滤器，则优先于界面开关。对于从源码构建的二进制，只打开所需目标的日志，各次对比使用同一可执行文件：

```sh
RUST_LOG=warn,oxideterm_gpui_app=debug,oxideterm_ssh=debug target/debug/oxideterm-native
```

需要共享检查摘要而非整个数据目录时，使用 [CLI 报告包](../../../crates/app/oxideterm-cli/src/report.rs)：

```sh
oxideterm report --bundle ./oxideterm-report.json --json
```

报告包包含设置、连接、云同步和 doctor 摘要，不含桌面日志，也不会复制设置目录。共享前检查其中的路径、标签、同步提示和错误文本。只单独附上相关的脱敏日志片段或截图，两者都遵守[敏感数据指引](secrets-and-sensitive-data.md)。

## 从现象定位负责模块

| 现象 | 优先对照的信息和源码入口 |
| --- | --- |
| 关闭标签页后 SSH 节点离线，或重连后转发停止 | 将连接监控事件与逻辑节点、传输代次以及仍在使用连接的消费者对照。按[运行时所有权指南](runtime-ownership.md)和[连接注册表](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs)排查，不要把终端仍然存在当成在线证据。 |
| IDE 列出文件、保存或传输到了错误目标 | 记录所选根目录、后端（本地、SFTP 或 Agent），以及操作交付前根目录或标签页是否改变。从 [IDE 文件任务](../../../crates/editor/oxideterm-gpui-ide/src/surface/file_jobs.rs)和[文件系统实现](../../../crates/editor/oxideterm-ide-fs/src/)查起。 |
| 容器或 Redis 操作落到了错误主机 | 先记录所选本机或 SSH 节点，再记录容器引擎以及守护进程的连接路径，或 Redis 端点。`wslc` 是引擎选项，不能用来任意切换 WSL 发行版。见[主机工具](host-tools.md)。 |
| 插件找不到、已安装但未加载，或不兼容 | 区分从源目录发现插件或判断兼容性的问题，以及已安装插件包启动或宿主能力的问题。先看[插件发现](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity/discovery.rs)和[插件生命周期](../../../crates/app/oxideterm-gpui-app/src/workspace/plugin_lifecycle/mod.rs)。 |
| Public MCP 配对、引用或权限失败 | 对照已配对的客户端、请求的工具、目标引用和审批状态。检查 [Public MCP 宿主端点状态](../../../crates/ai/oxideterm-public-mcp-host/src/endpoint.rs)和 [AI 与 Public MCP 的边界](ai-agents.md)；不要附上未经处理的会话秘密或终端输出。 |
| AI MCP 服务超时或 stdio 进程中断 | 检查 [MCP 服务配置](../../../crates/ai/oxideterm-ai/src/mcp/model.rs)中按服务配置的 `request_timeout_secs`（`5–300s`，默认 `30s`）、[协议处理](../../../crates/ai/oxideterm-ai/src/mcp/registry_protocol.rs)中的请求派发，以及 [stdio 进程生命周期](../../../crates/ai/oxideterm-ai/src/mcp/process.rs)中的进程监管。单次请求超时后，健康的 stdio 服务应继续存活；若发生销毁，通常指向管道 EOF、分帧不匹配或进程退出，而不是普通的请求超时。 |
| 隐私模式、防截屏保护或脱敏行为不符 | 将操作系统窗口排除（[`screen_capture.rs`](../../../crates/ui/oxideterm-gpui-platform/src/screen_capture.rs)，按平台返回 `Supported` 或 `Unsupported`）、隐私幕布遮罩状态（[`workspace/root/render.rs`](../../../crates/app/oxideterm-gpui-app/src/workspace/root/render.rs)）以及渲染层脱敏与遮罩（[`privacy.rs`](../../../crates/ui/oxideterm-gpui-ui/src/privacy.rs) 与[终端行](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/rows.rs)）区分排查。验证时使用合成机密，不要使用真实凭据。 |
| 高级正则搜索或登录匹配中止、截断 | 检查 [`oxideterm-user-regex` 预算配置](../../../crates/foundation/oxideterm-user-regex/src/budget.rs)（`RegexProfile::{LoginPrevious, TerminalSearch, EditorSearch}`）。环视与反向引用模式采用线性优先策略，受严格的模式字节数、捕获数、回溯次数、待匹配文本字节数、命中数、求值次数和软截止时间限制（登录前序输出匹配 `250ms`，终端/编辑器搜索 `1000ms`），耗尽时触发熔断。实时触发器、提示识别、TOTP、高亮和语义着色保持严格线性匹配。 |
| 启动工作区布局恢复丢失标签页或出现意外占位符 | 检查 `settings.json` 同级的 `workspaces/last_layout.json` 与 [`layout_persistence.rs`](../../../crates/foundation/oxideterm-workspace/src/layout_persistence.rs)（schema v1，上限 512 KiB、64 个标签页、8 层分屏深度）。核对**启动时恢复上次工作区**策略（关闭 / 恢复标签页布局 / 恢复并重连）：本地标签页立即重新打开，远端标签页在不满足无交互自动重连条件时恢复为无凭据占位符。 |
| 终端单元格、图像或光标异常 | 先将原始合成字节序列与解析器和网格的输出对照，再看视口快照。记录终端尺寸、备用屏幕、主题和字体。见 [SSH 终端解析](ssh-terminal-parsing.md)、[Kitty 图形](kitty-graphics-compatibility.md)和 [Sixel](sixel-graphics-compatibility.md)。 |
| 窗口、输入法、指针捕获或渲染器故障 | 对于渲染问题，用同一构建设置 `OXIDETERM_RENDER_PROFILE=compatibility` 做对照。对于指针或输入法问题，记录焦点和事件顺序；在 Linux 上同时记录 Wayland 或 X11，以及 GPU 和驱动。找到问题所在层后，查阅 [GPUI 平台归属一览](gpui.md#平台归属一览)。 |

## 追踪远程桌面卡住的问题

设置 `OXIDETERM_REMOTE_DESKTOP_DIAGNOSTICS=1` 启动原生程序，采集独立于桌面日志的 stderr。将[会话交付](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs)的 `remote-desktop-render` 日志行与[查看器](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs)的 `remote-desktop-paint` 日志行对应起来。发出了恢复请求但没有新的基准帧，应检查队列和传输交付；更新已应用但纹理上传停滞，应检查呈现。归因于渲染器前，先对比两侧的帧代次和尺寸。

排查黑屏、CPU 偏高或回退抖动时，将帧传输与视频解码策略区分开来：

- **零拷贝共享内存与 stdio 回退：**当前辅助程序会协商宿主创建的共享内存 BGRA 映射（[`oxideterm-remote-surface`](../../../crates/desktop/oxideterm-remote-surface/src/lib.rs) 中最多 4 个槽位）并对接原生 Metal/D3D11/WGPU 表面，较旧的辅助程序则回退到 stdio 帧传输。记录辅助程序协商到了共享内存还是回退到了 stdio。
- **GPU 解码策略与回退诊断：**检查生效的 `VideoDecodePreference`（`Auto`、`PreferHardware`、`SoftwareOnly`）以及 [`session/decode.rs`](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/decode.rs) 处理的 `RemoteDesktopHelperEvent::VideoDecodeStatus`。先记下上报的后端、编解码器、回退次数和告警状态（`Unavailable`、`ResourceLimit`、`Failed` 或 `ReconnectRequired`），再判断是否归因于查看器合成。

记录 RDP/VNC/SPICE 插件版本和服务端、活动显示器、缩放和笔记本合盖状态、远端尺寸，以及请求涉及本地拉伸、远端视口调整，还是多显示器拓扑变更。对比远端和本地截图，区分捕获内容被裁切与查看器几何尺寸有误。协商产生的输入、音频和剪贴板限制见[远程桌面所有权与能力](remote-desktop.md)。

## 在发生问题的层测量性能

记录基线提交、主机、命令、尺寸、渲染配置和采样时长。改动后重复相同负载。[终端基准测试 README](../../../benchmark/README.md)描述各项负载；[性能与基准测试](performance-and-benchmarking.md)说明如何对比结果。先确定开销来自模型或解析、GPUI 的失效标记／布局／绘制，还是原生渲染器，再修改相应层。
