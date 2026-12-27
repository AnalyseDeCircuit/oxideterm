# 远程桌面宿主与辅助程序

[English](../remote-desktop.md)

桌面宿主负责保存的连接配置、凭据、证书决策、SSH 网关租约和交互式查看器。RDP、VNC 和 SPICE 协议引擎是由插件市场分发、在本仓库之外维护的辅助程序。将协议分帧与连接配置行为放在 `oxideterm-remote-desktop`，将会话和查看器行为放在 `oxideterm-gpui-remote-desktop`，将可复用的原生 PCM 采集或播放放在 `oxideterm-pcm-audio`。主应用挂载该功能，并对接窗口、设置和插件生命周期。

## 找到负责的模块

| 要改什么 | 从这里入手 |
| --- | --- |
| 连接选项或外部配置导入 | [远程桌面模型](../../../crates/desktop/oxideterm-remote-desktop/src/model.rs)、[RDP 导入](../../../crates/desktop/oxideterm-remote-desktop/src/rdp_file.rs)、[SPICE `.vv` 导入](../../../crates/desktop/oxideterm-remote-desktop/src/spice_vv.rs) |
| 插件发现与能力 | [注册表视图](../../../crates/plugin/oxideterm-plugin-registry/src/registry.rs)、[工作区启用条件](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs)、[提供方模型](../../../crates/desktop/oxideterm-remote-desktop/src/provider.rs) |
| 辅助程序的启动、停止与协议分帧 | [后台任务](../../../crates/desktop/oxideterm-remote-desktop/src/worker.rs)、[子进程](../../../crates/desktop/oxideterm-remote-desktop/src/helper_process.rs)、[请求与事件](../../../crates/desktop/oxideterm-remote-desktop/src/helper_protocol.rs)、[编解码](../../../crates/desktop/oxideterm-remote-desktop/src/codec.rs) |
| 会话状态、视口与输入 | [功能会话和工作区注册表](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session.rs)、[会话生命周期](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs)、[交互](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/interaction.rs)、[面板](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/panel.rs) |
| 剪贴板、传输与设备 | [剪贴板](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/clipboard.rs)、[VNC 厂商扩展文件传输](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/vendor_files.rs)、[SPICE 控制](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/spice.rs) |
| 桌面挂载与窗口请求 | [主应用集成](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop.rs)、[窗口与会话桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs) |

## 启动会话前确定提供方

[插件市场](https://github.com/AnalyseDeCircuit/oxideterm-plugins)负责辅助引擎和软件包。SPICE 适配独立维护的 [OxideSpice](https://github.com/AnalyseDeCircuit/OxideSpice) 辅助程序。宿主为请求的协议解析出已安装、可信、已启用且兼容的提供方。已发布的 `remote-desktop` 清单和 `helper` 清单会解析为同一类辅助程序启动计划；新清单使用功能 `remote-desktop`、协议 `oxideterm-remote-desktop` 及版本 1。宿主也会校验插件声明的 `remoteDesktop.protocolVersion`。通用辅助程序清单要求宿主版本至少为 2.2.2。修改这条路径前，请阅读[插件兼容约定](../../../.agents/skills/oxideterm-plugin-compatibility/SKILL.md)。

桌面会话不经过常规插件监督进程，而是通过辅助程序的二进制标准输入输出协议启动并与之通信。内置的预览提供方注册表不能当作生产协议引擎。提供方声明可用能力，会话选项决定启用哪些能力，服务端或来宾代理还可能需要协商。若控件缺失，分别检查这三个边界。

替换或移除插件时，先停止并回收对应的辅助进程，再修改其可执行文件。`RemoteDesktopWorkspaceEntity::stop_plugins` 为此返回后台任务句柄。会话清理会取消重试、使旧的任务世代失效、释放音频路由并释放网关租约。过期任务事件不能更新替代会话。查看器隐藏或移到独立窗口时可以继续使用原有辅助程序；挂载位置和画面可见性不决定会话生命周期。

## 区分凭据与连接端点

`StartConnect` 告诉后台任务是否有可用凭据；密码会在收到质询后单独发送。[证书处理路径](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/certificate.rs)将校验和用户决策留在宿主内。经过 SSH 网关时，实际连接的端点可能是回环地址，但验证的服务端身份仍是原始主机。SPICE `.vv` 可能包含会过期的票据，以及 TLS 或代理设置；将这些内容视为敏感信息，导入时保留指定的路由与验证设置。见[密钥与敏感数据](secrets-and-sensitive-data.md)。

## 按尺寸、画面与输入的顺序诊断

1. **检查协商。** 在受支持时，“适应当前窗口”会请求辅助程序调整远端显示尺寸。“跟随窗口大小”对布局变化触发的请求做防抖处理。固定分辨率会关闭跟随；启用多显示器配置时，显示布局由该配置负责。“拉伸填充窗口”只改变本地绘制范围。
2. **检查下一张基准帧。** [帧队列](../../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs)跟踪帧的世代以及完整帧和增量帧。重置或增量链断裂后，保留最后一张完整画面，直到新的基准帧到达。隐藏的查看器不能无限累积增量链；可见的查看器或活动的 Public MCP 观察者可以消费当前帧。如果来宾报告了新分辨率但画面冻结，先检查辅助程序的协议重新激活过程及下一张基准帧，再调试 GPUI。RDP 辅助程序可能在收到 xrdp 最后一条 Font Map 消息前就收到新尺寸的图形数据。
3. **检查绘制与输入定位。** [状态逻辑](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs)将增量应用到 CPU 缓冲区，[绘制逻辑](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs)把变化区域上传到可复用的动态纹理。帧缓冲区尺寸变化时，重新创建对应纹理；渲染器重置时需要完整上传。常规帧更新只使面板失效，不刷新整个工作区。绝对坐标输入应按实际绘制范围映射，拉伸时也一样。相对指针捕获遵循报告的模式；按 Escape、失焦或销毁时，解除捕获并释放仍按住的按钮。

## 远程桌面图形加速：协议基础

**当前仍使用 L0。** 三个辅助程序都通过标准输入输出传输二进制画面。[graphics 模块](../../../crates/desktop/oxideterm-remote-desktop/src/graphics.rs)定义了共享内存的协商和缓冲区使用规则，尚未启用共享内存传输。图形通道独立版本化，不改变插件协议版本。宿主与辅助程序在本机协商传输能力，不把它混入远端服务器的 `NegotiatedCapabilities`。

### 接入 L1，保留 v1 兼容性

1. 保留现有 `StartConnect` 和事件流。仅在双方明确支持时，为当前工作进程建立私有资源通道。不向旧版发送未知消息，也不等待旧版确认。反序列化前限制控制消息长度，不能直接把对方传入的路径或进程内句柄当成映射。元数据和追踪记录都不包含原生句柄、凭据或画面内容。
2. 宿主为本代画面提供唯一的 `poolId`、一种像素格式和 1–4 个槽位。双方在分配前通过 `PoolOffer::negotiate` 检查各自支持的格式和**总字节预算**。拒绝越界尺寸，不自动修正。辅助程序根据系统实际映射长度核对 `mapping_bytes()` 后才能确认。宿主只有收到匹配的 `PoolAccepted` 才能切换。缺少能力、预算不足或未确认时继续用 L0。
3. 每个槽位能容纳一张完整画面。最多 256 个 BGRA8 或 RGBA8 矩形按指令顺序紧密排列，行尾不填充。接收端自行计算偏移，读像素前先校验整批。只有单个覆盖完整画面的矩形才是基准帧。切换时先结束 L0 增量流，等首张共享基准帧到达后再替换原画面，禁止交叉应用两条流的增量。
4. 辅助程序调用 `begin`，写入指定范围并完成同步后再发布。槽位耗尽时保留待更新区域或重新生成基准帧，不阻塞输入和音频。按帧序应用更新。序号跳跃或增量被丢弃时，只请求一次新基准帧；未读取的丢弃帧立即归还。只有最后一次 CPU 读取或 GPU 栅栏完成后才能调用 `complete`，再把完整票据交给 `release`。允许乱序归还。票据只控制槽位复用，不能替代内存同步或保证对端不改写数据。
5. 缩放导致远端尺寸变化、重连、设备丢失或协议违规时，停用原池。尚有读取任务的旧映射须保留并计入预算。拒绝迟到通知，在新池或 L0 上用完整画面恢复。原生传输层负责同步、映射生命周期和清理。

### 后续各阶段启用条件

| 阶段 | 必须验证的行为 |
| --- | --- |
| L1 共享像素 | 在 macOS 和 Windows 的 x64、ARM64，以及 Linux 的 x64、ARM64、LoongArch64、RISC-V64 上与 L0 对照。覆盖新旧版本双向兼容、辅助程序退出、隐藏、尺寸变化和消费端停滞。 |
| GPU 绘图命令 | 将 VNC 双向重叠 CopyRect、填充和有序脏矩形与 CPU 结果逐像素对照。重叠复制使用临时存储。MCP 截图按需读取已完成帧，避免每帧回读。 |
| L2 解码平面 | 各视频流独立协商编解码器、格式、平面偏移、行跨度和色彩信息。比较 GPU 回读成本与软件解码成本。 |
| L3 原生表面 | 验证显卡身份、实际导入和同步：IOSurface/Metal、DXGI/D3D11、格式修饰符匹配的 DMA-BUF/WGPU。运行时探测，不按架构或解码器名称推断。覆盖设备重置、休眠和回退。 |

### 复测 L0 基线

```sh
cargo test --locked -p oxideterm-remote-desktop --lib -- graphics::
cargo bench --locked -p oxideterm-remote-desktop --bench frame_ipc
```

[基准工具](../../../crates/desktop/oxideterm-remote-desktop/benches/frame_ipc.rs)通过正式工作线程启动独立子进程。每次只发送一条 `RequestFrame`，计时包含标准输入输出、BGRA 规范化、帧队列和 CPU 画面应用。预热 5 次后采样 40 次，输出含帧头的响应字节数和 p50、p95 耗时。协议名用于标识合成的解码后负载，不代表真实服务器。比较不同传输方式时必须使用同一负载。启动、网络、解码、GPUI 刷新节奏、GPU 上传和屏幕显示不在计时范围内。

首轮 L0 参考值（Apple M5，macOS 26.6.2，Rust 1.100.1，优化构建）：

| 负载 | 响应字节数 | p50 | p95 |
| --- | ---: | ---: | ---: |
| RDP · 1920×1080 RGBA 全帧 | 8,294,536 | 1,482 µs | 1,583 µs |
| VNC · 3840×2160，8 个 128×64 BGRA 矩形 | 263,509 | 61 µs | 71 µs |
| SPICE · 3840×2160 BGRA 全帧 | 33,177,737 | 5,327 µs | 5,595 µs |

## 分开处理播放、采集与路由

[PCM crate](../../../crates/media/oxideterm-pcm-audio/src/lib.rs)提供原生[播放](../../../crates/media/oxideterm-pcm-audio/src/playback.rs)与[采集](../../../crates/media/oxideterm-pcm-audio/src/capture.rs)。桌面协议通道及其各自的启用选项与宿主输出路由彼此独立。在 macOS 上，辅助程序请求时，会话从共享的[路由仲裁器](../../../crates/media/oxideterm-pcm-audio/src/host_routing.rs)取得租约，并在关闭或重置时释放。路由应答须匹配当前活动世代。开启音频不意味着开放剪贴板、文件或设备操作；播放也不依赖麦克风权限。

## 通过远程桌面功能执行已批准的 MCP 操作

[Public MCP 宿主](../../../crates/ai/oxideterm-public-mcp-host/src/desktops.rs)为已保存的配置注册限定于客户端的桌面引用，并限制可观察的帧和剪贴板内容。[会话操作处理](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/gesture.rs)校验帧的来源关系和边界，在本地接管时停止操作，并释放仍按住的输入。审批、能力撤销和操作归属由编解码上层负责。返回的 PNG 只显示观察到的桌面状态，不能据此断定交互已达到目的。

## 验证实际改动的边界

使用[验证矩阵](verification.md)。分帧、基准帧恢复和提供方选项行为由协议 crate 验证。会话清理、迟到结果、绘制几何和输入接管由 GPUI 功能 crate 验证。验证实际尺寸调整时，检查服务端协商的分辨率、下一张基准帧的尺寸，以及鼠标与键盘输入是否恢复。在[插件仓库](https://github.com/AnalyseDeCircuit/oxideterm-plugins)中验证辅助程序；它的发布独立于[主应用发布](release-process.md)。
