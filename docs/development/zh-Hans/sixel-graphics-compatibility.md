# Sixel 图形兼容性

[English](../sixel-graphics-compatibility.md)

Sixel 解析、VT 光标行为和 GPU 绘制分属不同模块。排查图像异常时，先确认入口是否解出了正确的源像素，再查看网格是否保留了正确的可见片段，最后确认渲染器是否按原生设备像素尺寸绘制了这些片段。

## 跟踪一条 Sixel 命令在终端中的处理过程

| 边界 | 实现与契约 |
| --- | --- |
| DCS 分帧与取消 | [图形入口](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/ingress.rs)识别 Sixel，其余 DCS 查询交给 ANSI 处理。CAN/SUB 和原始 C1 DCS/ST 可跨输入分块识别；字节值落在 C1 范围内的 UTF-8 续字节仍按文本处理。 |
| 前置检查、像素与调色板 | [Sixel 解码路径](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/sixel.rs)在分配像素前校验画布、重复次数和光栅尺寸。它保留原生尺寸和宏定义或光栅属性给出的宽高比，支持 RGB/HLS 和私有或共享颜色寄存器，并区分透明像素与通过调色板取色的不透明背景。共享调色板按需创建，最多 256 项。 |
| 模式查询与光标 | [VT 模式和网格操作](../../../crates/terminal/oxideterm-terminal-engine/core/src/screen/handler.rs)与[图形状态](../../../crates/terminal/oxideterm-terminal-engine/core/src/screen/graphics.rs)处理主设备属性查询（DA）、DECRQM 和 XTSMGRAPHICS，仅在 Sixel 启用时报告支持，并通过网格操作移动光标，不额外插入文本。 |
| 滚动、编辑与历史 | [Sixel 网格放置](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/sixel_grid.rs)随全域或局部滚动、裁切、备用屏幕、重排、裁减、清屏和重置更新。文本覆盖和擦除会从可见区域切去矩形；ICH/DCH 与插入模式移动剩余片段，但不改变源坐标。 |
| 合成与绘制 | [Tmux 合成](../../../crates/terminal/oxideterm-terminal/src/tmux.rs)把每个片段裁切到各自的窗格内，[Tmux cast 录制](../../../crates/terminal/oxideterm-terminal/src/tmux/recording.rs)将合成后的布局与图形变化增量捕获为普通 cast 输出，而非原始 tmux 控制协议流量。[GPUI 终端绘制](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint.rs)通过 `ContentMask` 对 Sixel 与 Kitty 图像裁切不完整的单元格和分屏窗格视口，并仅做一次从协议设备像素到 GPUI 逻辑坐标的转换。 |

基础格式遵循 [DEC VT330/VT340 图形手册](https://vt100.net/docs/vt3xx-gp/chapter14.html)，能力查询和扩展遵循 [XTerm 控制序列](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)。模式 80 有意沿用 XTerm 的语义：置位表示固定显示，复位表示随内容滚动。模式 1070 控制私有颜色寄存器，模式 8452 将光标移到图像右侧。

按流中的顺序处理查询、网格变化和上传。如果一个包先重置终端再上传图像，就必须在本次上传前清除旧锚点。只要存在固定的 Sixel 图像，即使模式 80 已复位，也不能走先滚动后写入或直接将行写入历史的快速路径，否则会在错误的行擦除图像。UTF-8 逐行处理也会遵守当前启用的图形受损区域跟踪。

各片段共享原始 RGBA 像素；裁减、擦除和裁切均不得另行分配裁切后的像素缓冲区或源纹理。只有并集恰好构成一个矩形时，才合并擦除矩形。完全位于屏幕外的历史图像保留锚点，但不启用可见文本受损区域跟踪。最后一个放置项移除时，对应资源退役；快照或渲染对象若仍持有像素，也继续占用相应预算。普通文本单元格和紧凑历史行不含 Sixel 字段。

## 分别验证像素、光标、应答和可见片段

- [图形协议用例](../../../crates/terminal/oxideterm-terminal-graphics/src/graphics/tests.rs)覆盖前置检查拒绝、分块输入和取消、非 Sixel 的 DCS、调色板的精确像素以及网格放置。改动入口时，使用覆盖分块边界的输入记录。
- [本地终端用例](../../../crates/terminal/oxideterm-terminal/src/local/tests.rs)核对精确的能力和模式应答；[真实环回 SSH 用例](../../../crates/terminal/oxideterm-terminal/src/session/ssh_worker_tests.rs)检查数据包拆分后的屏幕、像素、录制和应答。如果客户端退出原始模式后，颜色或尺寸应答变成了 shell 输入，先排查 PTY 读取器或 SSH 解析器是否及时投递了应答，再看 UI 的事件处理。
- [绘制几何用例](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint/tests.rs)覆盖不完整单元格的裁切。在 2× 显示器上，一幅 40×40 设备像素的图像应占 20×20 逻辑像素，且源裁切区域不应被拉伸。验证原生渲染改动时，要覆盖不透明和透明图像、反复滚动以及窗格边界。

改动批处理时，让输入超过进入快速路径的门槛，同时确保模式 80 复位后仍有固定图像可见。改动文本编辑时，同时断言最终文本和精确的片段矩形：过大的 DCH 必须限制在从光标到行尾的范围内，第二行的向上擦除（ED-above）必须包含第一行。

2026-11-01 在 macOS 上用 Chafa 验收时，发现并验证了设备像素与逻辑像素的尺寸换算、底部边界附近的 Kitty 光标移动，以及 PTY 及时应答的修复。该次未验证 Windows 和 Linux 的原生显示。Kitty 专用命令参阅 [Kitty 图形兼容性](kitty-graphics-compatibility.md)。

## 历史性能基线

以下数据于 2026-11-01 在 Apple Silicon 上测得（基线 `a1499807e`），衡量 Sixel 初次实现的变化。800×600 负载使用 100 个 `!800~-` 条带、单色且不指定光栅尺寸，用于暴露画布扩展时的重复分配。Criterion 测得入口和解码的平均耗时**从 2.331 ms 降至 0.103 ms**（约 95.6%）。计算得出的画布与共享像素累计分配从 98,880,004 降为 3,840,004 字节；最终 RGBA 占 1,920,000 字节，同时存在的最大一对分配仍约为 3.66 MiB。这些数值衡量内存分配量，不是进程 RSS。

完整模型负载把 1 MiB 数据拆为 32 KiB 的包，依次经过图形入口、ANSI 和含 1,000 行历史的 120×40 网格，不经过渲染器或传输层：

| 负载 | 改动前 | 改动后 | 耗时变化 |
| --- | ---: | ---: | ---: |
| 纯文本 | 3.750 ms | 3.834 ms | +2.23% |
| ANSI 颜色 | 4.401 ms | 4.398 ms | −0.06% |
| Unicode | 4.491 ms | 4.626 ms | +3.01% |
| 长 CSI | 3.962 ms | 3.923 ms | −1.00% |

纯文本最初的对比波动较大，随后用 30 个样本复测（95% 变化区间为 +1.19% 至 +3.18%）；Unicode 的变化区间为 +2.20% 至 +3.79%。仅运行扫描器、不解析网格时，纯文本耗时从约 10.5 µs 增至 18.3 µs，ANSI 从 55.5 µs 增至 70.0 µs。讨论端到端的解析开销时，应使用完整模型数据，而不是仅看扫描器。

后续的文本擦除对比以首个集成 Sixel 的候选版本为基线，平均耗时分别为 4.001→3.532 ms（纯文本）、4.830→4.227 ms（ANSI）、5.146→4.779 ms（Unicode）和 4.414→4.027 ms（长 CSI）。两次运行的机器状态并不固定，因此较低的耗时不能说明文本擦除带来了加速。定向用例验证了一幅 16×6 图像的四个片段共享原始的 384 字节 RGBA 缓冲区。

验证新的性能改动时，在同一环境中使用 [`graphics_ingress`](../../../crates/terminal/oxideterm-terminal-graphics/benches/graphics_ingress.rs)成对测量改动前后的表现，选择能覆盖改动路径的负载：

```sh
cargo bench -p oxideterm-terminal-graphics --bench graphics_ingress -- \
  --sample-size 20 --measurement-time 2 --warm-up-time 1
```

Criterion 输出保存在本地 `target/criterion`，历史基线存档名是 `sixel-before`、`sixel-model-before` 和 `sixel-erasure-before`。基线约定见[性能与基准测试](performance-and-benchmarking.md)。
