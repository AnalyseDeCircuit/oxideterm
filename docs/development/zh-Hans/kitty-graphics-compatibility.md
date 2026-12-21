# Kitty 图形兼容性

[English](../kitty-graphics-compatibility.md)

Kitty 图形支持由 `oxideterm-terminal-graphics` 实现。终端模型负责单元格、屏幕和光标语义；视图负责绘制几何和动画播放。本页只讨论图形。兼容性以 2026-10-30 固定的 [kitty v0.49.2 图形规范](https://github.com/kovidgoyal/kitty/blob/b2cb871254fbdac19a085188813c8dfb258b95cd/docs/graphics-protocol.rst)为基准，不含当时尚未发布的索引色和功能查询扩展。

## 跟踪命令从输入到绘制的过程

| 改动 | 所属模块与可观察行为 |
| --- | --- |
| APC 分帧、分块与应答 | [图形入口](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/ingress.rs)和 [Kitty 命令处理](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/kitty.rs)按顺序处理 `t/T/q/p/d/f/a/c`。仅传输时不放置图像；查询会校验但不保留像素。续块中断或格式错误时，不能发布不完整的图像。`q=1` 抑制成功应答；`q=2` 同时抑制成功和错误应答。 |
| 像素解码 | [Kitty 与通用图像解码](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/decode.rs)限制原始 RGB/RGBA、PNG 和 zlib 解压所得的数据量。图像编号解析到最新的有效资源；具名放置项和图像数据有各自的生命周期。 |
| 锚点、删除与光标 | [Kitty 放置与删除](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/kitty.rs)和[网格更新](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/grid.rs)保证屏幕切换、滚动裁切、历史裁减和重排的行为一致。软删除可以移除选定的放置项而保留上传的像素。相对放置和虚拟放置不移动文本光标；普通光标前移使用网格的换行操作，不额外写入文本。 |
| Unicode 与相对放置 | [终端模型](../../../crates/terminal/oxideterm-terminal-engine/core/src/screen/graphics/placeholder.rs)解释占位单元格，[图形索引](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/placeholders.rs)跟踪其移动和擦除。[相对放置](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/relative.rs)在替换具名放置项时更新依赖，并拒绝父项缺失、循环依赖和层级过深的情况。 |
| 裁切、图层与绘制尺寸 | [终端视图绘制](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint.rs)保留源裁切区域和图层层叠顺序，把原生尺寸和偏移从设备像素转换为逻辑像素；显式指定单元格包围框时，按宽高比缩放至框内。 |
| 动画 | [帧上传与合成](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/ingress.rs)执行有界更新；[动画时钟](../../../crates/terminal/oxideterm-gpui-terminal/src/app/image_animation.rs)和[图像缓存](../../../crates/terminal/oxideterm-gpui-terminal/src/app/image_cache.rs)复用已解码帧，只为实际变化安排更新。 |

## 将宿主本地读取权限绑定到终端会话

直接传输（`t=d`）通过终端流传送字节。文件、临时文件和共享内存模式（`t=f/t/s`）访问的是 **OxideTerm 所运行的本地主机**，即使命令来自 SSH 对端也是如此。每个会话的[授权状态](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/types.rs)初始为不受信任。未经授权的读取返回协议错误并请求用户决定；用户之后授权也不会重放该次读取，客户端必须重试。拒绝后，该会话不会反复弹出自动提示；用户仍可通过终端控件更改决定。

[终端门面](../../../crates/terminal/oxideterm-terminal/src/session/facade.rs)管理会话生命周期，[GPUI 终端](../../../crates/terminal/oxideterm-gpui-terminal/src/app.rs)处理当前确认。应把提示标识和授权代次绑定到对应会话；关闭、启动失败和重连都不能让旧提示授权替代会话。路径和映射名称只是临时解码数据，不应写入诊断信息或偏好设置。

[文件和映射访问](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/decode.rs)按偏移和长度读取切片前检查边界。文件路径须解析为普通文件，并符合平台限制。临时文件清理只涉及允许的临时根目录中带标记的文件。POSIX 共享内存在读取成功后解除链接；Windows 使用自己的映射路径。报告原生端覆盖范围前，先在目标宿主验证对应平台的行为。

## 内存归属随像素所有权转移

[图形配置](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/types.rs)与[共享图像预算](../../../crates/media/oxideterm-image-decoder/src/budget.rs)中的各项限制独立生效：

| 预算项 | 默认值或上限 | 作用范围 |
| --- | ---: | --- |
| 协议保留的像素 | 默认 256 MiB | 每个终端独立缓存，可以淘汰旧图像。显式指定的较低限制仍生效。 |
| 传输载荷 | 64 MiB | 不计入保留像素缓存。 |
| 编码数据组装 | 128 MiB | 尚未组装完的序列或分块。 |
| 解码后的 RGBA 帧 | 64 MiB | 默认 16,777,216 像素的限制也适用。 |
| 解码工作区 | 256 MiB | 限制编解码器可临时使用的内存。 |
| 图形元数据 | 16 MiB | 独立于像素缓存。 |
| 进程级 CPU 图像预算 | 512 MiB | 上传副本、背景图像和解码工作区共享；不含编码后的输入缓冲区和 GPU 分配。 |

保留像素跟随帧所有者计入预算，包括快照和已退役的渲染图像。共享放置项和未变化的动画帧必须复用像素，不能重新分配同等的缓冲区。放置和图像数据的生命周期允许时即可释放图形资源，等到最后一个像素所有者释放后才归还对应内存。普通文本单元格和紧凑历史行沿用现有表示，占位跟踪不进入普通标量的热路径。

## 按改动范围选择验收方式

- 运行相应的 [Kitty 命令用例](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/kitty.rs)或[图形入口用例](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/tests.rs)，核对精确应答和像素。传输层改动使用[环回 SSH 记录](../../../crates/terminal/oxideterm-terminal/src/session/ssh_worker_tests.rs)，它会拆分输出，并一起检查网格、模式、图形和录制。
- 改动放置或缩放时，先读清显式指定的源矩形和最终网格位置，再检查[绘制几何](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint/tests.rs)。原生 40×40 图像在 2× 显示器上占用 20×20 逻辑像素；显式指定的单元格框有单独的等比缩放路径。2026-11-01 在 macOS 上用 Chafa 验收得出的共通光标和尺寸结论，见 [Sixel 兼容性](sixel-graphics-compatibility.md)。
- 只验证受本次改动影响的客户端或功能：用 icat 检查直接传输和已授权的本地资源，用 Yazi 检查预览替换和清理，用 Chafa 检查重复透明图像，用 tmux 检查透传、占位和重排。会话权限要检查拒绝、授权、重试和重连；上一会话的提示不能影响新会话。动画要检查隐藏时暂停、重新可见时恢复，以及图像不变时不会持续重绘。

2026 年 10 月的自动化与交叉编译记录覆盖 macOS 的终端、核心和 GPUI 用例，以及 Windows 和 Linux 的共享图形代码编译。11 月的 macOS Chafa 结果验证了原生显示；该次验收未覆盖 Windows/Linux 运行时、全部客户端或动画功耗。

## 历史测量与基准入口

10 月比较以应用版本 `5c186c012` 为基线。四个 1 MiB 扫描器负载耗时从 10.792/55.546/10.508/55.447 µs 变为 10.515/55.512/10.535/55.563 µs（纯文本/ANSI/Unicode/长 CSI）。这些数据测量的是入口扫描耗时，不能用作完整终端的吞吐量。

| 完整终端管线负载 | 改动前 | 改动后 |
| --- | ---: | ---: |
| 纯文本输出，256 KiB | 865.98 µs | 866.58 µs |
| ANSI 输出，256 KiB | 1.2414 ms | 1.2534 ms |
| Unicode 输出，256 KiB | 1.5684 ms | 1.5998 ms |
| 调整大小，20,000 行 | 477.02 µs | 472.39 µs |

连续上传 100 张 1024×1024 图像的保留负载，在旧的 16 MiB 上限下留下 16,777,216 字节（每个样本 1.483–1.486 s）；上限调至 256 MiB 后，保留 268,435,456 字节（1.516–1.553 s）。4K PNG 用例保留了 8 张 3840×2160 的图像（253.125 MiB），上传第 9 张时淘汰了最早的图像。这些数值只计保留像素，不是 RSS。

512×256 图像缓存用例在上传前保留 2,432 字节的单帧元数据；48 帧动画则保留 25,176,832 字节（转换后的像素和元数据）。首次准备动画耗时 3.54–5.50 ms。稳定运行时，读取动画缓存和时钟 1,000 次的记录耗时为 0.240–0.328 ms；相对于已保留的缓存，临时堆内存峰值增加 248 字节，没有新的准备请求。这个扩展缓存负载没有与之配对的改动前样本，所列数据也不含 GPU 内存。

选择能测量本次改动的入口，并在同一环境重新采集基线，不要拿存档数字直接作比较。参阅[性能与基准测试](performance-and-benchmarking.md)，或查看[图形入口](../../../crates/terminal/oxideterm-terminal-graphics/benches/graphics_ingress.rs)、[完整终端管线](../../../crates/terminal/oxideterm-terminal/benches/terminal_pipeline.rs)或[图像缓存](../../../crates/terminal/oxideterm-gpui-terminal/benches/image_cache.rs)的基准源码。
