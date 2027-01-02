# 远程桌面宿主与辅助程序

[English](../remote-desktop.md)

桌面宿主负责保存的连接配置、凭据、证书决策、SSH 网关租约和交互式查看器。RDP、VNC 和 SPICE 协议引擎是由插件市场分发、在本仓库之外维护的辅助程序。将协议分帧与连接配置行为放在 `oxideterm-remote-desktop`，将跨平台共享内存与原生 GPU 画面句柄放在 `oxideterm-remote-surface`，将共享 SIMD 像素转换放在 `oxideterm-pixels`，将会话和查看器行为放在 `oxideterm-gpui-remote-desktop`，将可复用的原生 PCM 采集或播放放在 `oxideterm-pcm-audio`。主应用挂载该功能，并对接窗口、设置和插件生命周期。

## 找到负责的模块

| 要改什么 | 从这里入手 |
| --- | --- |
| 连接选项或外部配置导入 | [远程桌面模型](../../../crates/desktop/oxideterm-remote-desktop/src/model.rs)、[RDP 导入](../../../crates/desktop/oxideterm-remote-desktop/src/rdp_file.rs)、[SPICE `.vv` 导入](../../../crates/desktop/oxideterm-remote-desktop/src/spice_vv.rs) |
| 插件发现与能力 | [注册表视图](../../../crates/plugin/oxideterm-plugin-registry/src/registry.rs)、[工作区启用条件](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs)、[提供方模型](../../../crates/desktop/oxideterm-remote-desktop/src/provider.rs) |
| 辅助程序的启动、停止与协议分帧 | [后台任务](../../../crates/desktop/oxideterm-remote-desktop/src/worker.rs)、[子进程](../../../crates/desktop/oxideterm-remote-desktop/src/helper_process.rs)、[请求与事件](../../../crates/desktop/oxideterm-remote-desktop/src/helper_protocol.rs)、[编解码](../../../crates/desktop/oxideterm-remote-desktop/src/codec.rs) |
| 共享表面与 SIMD 像素 | [共享内存与原生 GPU 画面](../../../crates/desktop/oxideterm-remote-surface/src/lib.rs)、[SIMD BGRA/RGBA 转换](../../../crates/media/oxideterm-pixels/src/lib.rs) |
| 会话状态、视口、解码与输入 | [功能会话和工作区注册表](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session.rs)、[会话生命周期](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs)、[视频解码策略](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/decode.rs)、[交互](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/interaction.rs)、[面板](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/panel.rs) |
| 剪贴板、传输与设备 | [剪贴板](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/clipboard.rs)、[VNC 厂商扩展文件传输](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/vendor_files.rs)、[SPICE 控制](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/spice.rs) |
| 桌面挂载与窗口请求 | [主应用集成](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop.rs)、[窗口与会话桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs) |

## 启动会话前确定提供方

[插件市场](https://github.com/AnalyseDeCircuit/oxideterm-plugins)负责辅助引擎和软件包。SPICE 适配独立维护的 [OxideSpice](https://github.com/AnalyseDeCircuit/OxideSpice) 辅助程序。宿主为请求的协议解析出已安装、可信、已启用且兼容的提供方。已发布的 `remote-desktop` 清单和 `helper` 清单会解析为同一类辅助程序启动计划；新清单使用功能 `remote-desktop`、协议 `oxideterm-remote-desktop` 及版本 1。宿主也会校验插件声明的 `remoteDesktop.protocolVersion`。通用辅助程序清单要求宿主版本至少为 2.2.2。修改这条路径前，请阅读[插件兼容约定](../../../.agents/skills/oxideterm-plugin-compatibility/SKILL.md)。

桌面会话不经过常规插件监督进程，而是通过辅助程序的二进制标准输入输出协议启动并与之通信。内置的预览提供方注册表不能当作生产协议引擎。提供方声明可用能力，会话选项决定启用哪些能力，服务端或来宾代理还可能需要协商。若控件缺失，分别检查这三个边界。

替换或移除插件时，先停止并回收对应的辅助进程，再修改其可执行文件。`RemoteDesktopWorkspaceEntity::stop_plugins` 为此返回后台任务句柄。会话清理会取消重试、串行化辅助进程停用（在替换当前活动后台任务世代前等待 `retired.await`）、释放音频路由、回收已停用的 GPU 帧纹理与图像（`take_retired_textures` / `take_retired_images`），并释放网关租约。过期任务事件不能更新替代会话。查看器隐藏或移到独立窗口时会保持原有辅助程序存活，同时暂停界面帧投递（`frame_slot.set_visible(effective_visible)`），并在重新可见且期间跳过更新时请求一张新基准帧；挂载位置和画面可见性不决定会话生命周期。

## 区分凭据与连接端点

`StartConnect` 告诉后台任务是否有可用凭据；密码会在收到质询后单独发送。[证书处理路径](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/certificate.rs)将校验和用户决策留在宿主内。经过 SSH 网关时，实际连接的端点可能是回环地址，但验证的服务端身份仍是原始主机。SPICE `.vv` 可能包含会过期的票据，以及 TLS 或代理设置；将这些内容视为敏感信息，导入时保留指定的路由与验证设置。见[密钥与敏感数据](secrets-and-sensitive-data.md)。

## 按尺寸、画面与输入的顺序诊断

1. **检查协商。** 每个连接都可持久化启动分辨率（[`model.rs`](../../../crates/desktop/oxideterm-remote-desktop/src/model.rs) 中的 `default_resolution` / `effective_default_resolution`：适应窗口或 1280×720 至 3840×2160 的 5 档预设）。在受支持时，“适应当前窗口”会请求辅助程序调整远端显示尺寸，并对 RDP 缩放请求做规范化。“跟随窗口大小”对布局变化触发的请求做防抖处理。固定分辨率会关闭跟随；启用多显示器配置时，显示布局由该配置负责。“拉伸填充窗口”只改变本地绘制范围。
2. **检查下一张基准帧。** [帧队列](../../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs)跟踪帧的世代以及完整帧和增量帧。重置或增量链断裂后，保留最后一张完整画面，直到新的基准帧到达。隐藏的查看器不能无限累积增量链；可见的查看器或活动的 Public MCP 观察者可以消费当前帧。如果来宾报告了新分辨率但画面冻结，先检查辅助程序的协议重新激活过程及下一张基准帧，再调试 GPUI。RDP 辅助程序可能在收到 xrdp 最后一条 Font Map 消息前就收到新尺寸的图形数据。
3. **检查绘制与输入定位。** [状态逻辑](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs)将增量应用到 CPU 缓冲区，[绘制逻辑](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs)把变化区域上传到可复用的动态纹理。帧缓冲区尺寸变化时，重新创建对应纹理；渲染器重置时需要完整上传。常规帧更新只使面板失效，不刷新整个工作区。绝对坐标输入应按实际绘制范围映射，拉伸时也一样。相对指针捕获遵循报告的模式；按 Escape、失焦或销毁时，解除捕获并释放仍按住的按钮。

## 共享内存传输（P1）

[图形通道](../../../crates/desktop/oxideterm-remote-desktop/src/graphics/stream.rs)由本机宿主和辅助程序协商，与远端服务器无关，解码仍在辅助程序内完成。保留 `protocolVersion: 1` 和 `binaryFrames: true`。只有声明 `sharedFrames: true` 的插件才会收到宿主通过 `StartConnect.frameChannel` 传入的私有回传通道。任一端为旧版时不等待协商，沿用 L0 二进制传输。

1. 首张完整画面产生后，辅助程序按实际尺寸、格式和画面代际申请新池。宿主校验后创建映射，不打开插件提供的任意路径。分配失败、布局不支持或映射超时均使用 L0。输入线程不等待槽位归还。
2. [系统资源层](../../../crates/desktop/oxideterm-remote-surface/src/lib.rs)：Linux 使用禁止变更大小的 memfd，macOS 使用创建后立即移除名称的 POSIX 共享内存，二者通过私有 Unix 套接字传递文件描述符。Windows 将匿名映射句柄复制到子进程，通过私有管道传递。单池像素预算 256 MiB，宿主跨会话合计 512 MiB。通常使用双缓冲，大画面使用单槽，另有 64 字节原子同步头。
3. 协商后仍由原写线程按顺序发送画面描述、重置和控制事件。扩展记录以 0x1e 开头，JSON 含换行最多 64 KiB。每次最多 256 个紧密排列的 BGRA8 或 RGBA8 矩形。宿主自行推导偏移。写线程出队时才分配帧序号，取消未发布的预留不产生断号。槽位用完时在同一有序流中发送普通二进制帧。重置、尺寸或格式变化时停用旧池。
4. 辅助程序以 Release 发布序号。宿主校验整批矩形，以 Acquire 确认可读，在复制到自有回收缓冲区时同步转换为不透明 BGRA，入队前就归还槽位。GPU 上传、隐藏窗口及 MCP 截图不持有插件可写的内存。增量断链时请求一次新基准帧，非法控制消息按传输错误处理。

## 有序绘图（P2）

继续使用协议版本 1。只有同时声明共享帧和 `graphicsCommands` 的插件才会收到
`frameChannel.commands: true`，否则继续发送像素帧。绘图批次包含连接内序号、画面代际、尺寸和标有执行位置的复制、纯色填充命令。混合批次后紧接一个共享内存或二进制像素包，按顺序填入其余位置。不能用最终画面的像素替换中途曾被复制的内容。

宿主校验整批数据后再交付。Metal、D3D11 和 WGPU 通过独立的可复用临时纹理处理重叠复制，纯色填充则先清除临时纹理再复制指定区域。CPU 副本用于同步 MCP 截图、渲染器重建及部分提交失败后的整帧恢复，无需每帧从 GPU 回读。绘制诊断分别统计 GPU 绘图次数和实际像素上传量。

## 后台合成与窗口刷新（P2.5）

每次启动辅助程序时，会话都会创建一个[常驻合成任务](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/compositor.rs)。工作线程收到画面就直接唤醒合成器，增量断链时直接请求完整帧。后台按顺序更新 CPU 画面、整理脏区域并发布结果，继续处理积压时无需等待 UI。没有新帧或窗口隐藏且无人观察时，合成器休眠。

窗口在 GPUI 下一帧回调中非阻塞地读取单个输出槽。通常后台会替换未读结果，保留后续操作依赖的绘图命令；积压超限时改用完整画面恢复。如果可见窗口收到通知却恰逢后台取走画面做合并，后台会把下一份结果留给窗口，后续更新继续合并为一个有大小限制的批次。窗口取走结果、隐藏或切换后，即使没有新输入，后台也会发布积累的更新。渲染器重置时，绘制线程也不等待后台写入。

MCP 在完整批次之间按需请求截图。隐藏窗口仍可接受 MCP 观察，无需为每次增量唤醒窗口。关闭或重连时取消旧任务和待处理的截图请求，新辅助程序使用独立的画面缓冲区。

## 跨进程共享原生画面（P3）

沿用协议版本 1。只有同时声明 `binaryFrames`、`sharedFrames` 和 `nativeSurfaces` 的插件才会收到 `frameChannel.nativeSurfaces`。首帧仍走原通道。再次提交至少 1 MiB 的独立 BGRA 完整画面后，写线程可以为当前双槽池申请两张宿主创建的原生画面，全部打开并确认后才启用。局部更新、混合绘图和 SPICE 多屏拼接仍走 P1/P2。P3 传输已解码的像素，不改变远端编码协商。

- macOS 向临时 Mach 端口发送 IOSurface 权限。GPUI 保留场景及每次 Metal 提交持有的槽位，直到最后一次读取结束。
- Windows 复制 DXGI NT 句柄到子进程。渲染器在实际设备上打开纹理，通过键控互斥锁保护场景重绘。P1 槽里的上传源也用于按需截图。
- Linux 通过私有套接字传递线性 DMA-BUF。只有格式、行跨度、尺寸及导入能力均匹配时才直接采样，其他兼容设备复用背景视频的 GPU 内部复制路径。

原生画面沿用 P1 槽位序号，读完才归还。槽位耗尽时按原顺序发送二进制帧。渲染器导入失败时停用当前池的原生写入并唤醒合成器，即使不再来帧也能恢复。第一条依赖原生画面的增量在后台取得一次完整像素，再依序执行绘图。MCP 仅在需要截图时读取像素。旧池重置后，未完成的读取继续持有原资源。

运行 `cargo test -p oxideterm-gpui-remote-desktop --test native_desktop` 验证双进程传输；macOS 还会用 Metal 离屏绘制共享画面并检查像素。

### 后续各阶段启用条件

| 阶段 | 必须验证的行为 |
| --- | --- |
| L1 共享像素 | 在 macOS 和 Windows 的 x64、ARM64，以及 Linux 的 x64、ARM64、LoongArch64、RISC-V64 上与 L0 对照。覆盖新旧版本双向兼容、辅助程序退出、隐藏、尺寸变化和消费端停滞。 |
| GPU 绘图命令 | 将 VNC 双向重叠 CopyRect、填充和有序脏矩形与 CPU 结果逐像素对照。重叠复制使用临时存储。MCP 截图按需读取已完成帧，避免每帧回读。 |
| L2 解码平面 | 各视频流独立协商编解码器、格式、平面偏移、行跨度和色彩信息。比较 GPU 回读成本与软件解码成本。 |
| L3 原生表面 | 验证显卡身份、实际导入和同步：IOSurface/Metal、DXGI/D3D11、格式修饰符匹配的 DMA-BUF/WGPU。运行时探测，不按架构或解码器名称推断。覆盖设备重置、休眠和回退。 |

### 对比 L0 与 L1

```sh
cargo test --locked -p oxideterm-remote-desktop --lib -- graphics::
cargo bench --locked -p oxideterm-remote-desktop --bench frame_ipc
cargo bench --locked -p oxideterm-remote-desktop --bench frame_ipc -- --verify-helper vnc /path/to/oxideterm-vnc-helper
```

[基准工具](../../../crates/desktop/oxideterm-remote-desktop/benches/frame_ipc.rs)通过正式工作线程启动独立子进程。每次只发送一条 `RequestFrame`，计时包含标准输入输出、BGRA 规范化、帧队列和 CPU 画面应用。预热 5 次后采样 40 次，输出等价的 L0 响应字节数（含帧头）、每帧实际共享像素字节数和 p50、p95 耗时。协议名用于标识合成的解码后负载，不代表真实服务器。比较不同传输方式时必须使用同一负载。启动、网络、解码、GPUI 刷新节奏、GPU 上传和屏幕显示不在计时范围内。

计时之外还检查尺寸变化、槽位耗尽时的回退、脏区域定位和多显示器间隙。使用 `--verify-helper` 指定 `rdp`、`vnc` 或 `spice` 及对应可执行文件，分别关闭和启用共享传输，在预览模式下逐像素核对首帧及两次尺寸变化。

首轮 L0 参考值（Apple M5，macOS 26.6.2，Rust 1.100.1，优化构建）：

| 负载 | 响应字节数 | p50 | p95 |
| --- | ---: | ---: | ---: |
| RDP · 1920×1080 RGBA 全帧 | 8,294,536 | 1,482 µs | 1,583 µs |
| VNC · 3840×2160，8 个 128×64 BGRA 矩形 | 263,509 | 61 µs | 71 µs |
| SPICE · 3840×2160 BGRA 全帧 | 33,177,737 | 5,327 µs | 5,595 µs |

## 视频解码策略与诊断

[`session/decode.rs`](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/decode.rs) 在全局默认值、单连接 RDP/VNC/SPICE 表单和实时显示菜单之间协调 `VideoDecodePreference`（`Automatic`、`Prefer hardware` 与 `Software only`）。切换策略会更新当前活动的辅助程序请求 ID，以忽略来自旧偏好的过期 `VideoDecodeStatus` 事件。实时诊断会呈现当前实际生效的后端（`VideoToolbox`、`D3D11`、`VA-API`、`NVDEC`、`V4L2`、`CPU` 或 `Mixed`）、协商后的编解码器（`H.264`、`H.265`、`VP8`、`VP9`、`MJPEG`）、硬件与软件解码帧计数、回退次数，以及需要注意的状态（`Unavailable`、`ResourceLimit`、`Failed`、`ReconnectRequired`）。

## 分开处理播放、采集与路由

[PCM crate](../../../crates/media/oxideterm-pcm-audio/src/lib.rs)提供原生[播放](../../../crates/media/oxideterm-pcm-audio/src/playback.rs)、[有界整帧队列](../../../crates/media/oxideterm-pcm-audio/src/queue.rs)与[采集](../../../crates/media/oxideterm-pcm-audio/src/capture.rs)。播放路径在协议读取线程之外打开输出设备，并将完整的交错 PCM 帧推入 `BoundedPcmQueue`，过载时丢弃旧帧而非阻塞协议读取。桌面协议通道及其各自的启用选项与宿主输出路由彼此独立。在 macOS 上，辅助程序请求时，会话从共享的[路由仲裁器](../../../crates/media/oxideterm-pcm-audio/src/host_routing.rs)取得租约，并在关闭或重置时释放。路由应答须匹配当前活动世代。开启音频不意味着开放剪贴板、文件或设备操作；播放也不依赖麦克风权限。

## 通过远程桌面功能执行已批准的 MCP 操作

[Public MCP 宿主](../../../crates/ai/oxideterm-public-mcp-host/src/desktops.rs)为已保存的配置注册限定于客户端的桌面引用，并限制可观察的帧和剪贴板内容。[会话操作处理](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/gesture.rs)校验帧的来源关系和边界，在本地接管时停止操作，并释放仍按住的输入。审批、能力撤销和操作归属由编解码上层负责。返回的 PNG 只显示观察到的桌面状态，不能据此断定交互已达到目的。

## 验证实际改动的边界

使用[验证矩阵](verification.md)。分帧、基准帧恢复和提供方选项行为由协议 crate 验证。会话清理、迟到结果、绘制几何和输入接管由 GPUI 功能 crate 验证。验证实际尺寸调整时，检查服务端协商的分辨率、下一张基准帧的尺寸，以及鼠标与键盘输入是否恢复。在[插件仓库](https://github.com/AnalyseDeCircuit/oxideterm-plugins)中验证辅助程序；它的发布独立于[主应用发布](release-process.md)。
