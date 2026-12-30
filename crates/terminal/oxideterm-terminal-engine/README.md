# OxideTerm 终端引擎

每条独立显示流有一个 `TerminalEngine`。它接收已经分离传输协议的字节，按到达顺序分派文本和图形，持有 ANSI、OSC、跨包转义和同步刷新状态。它借用宿主的网格，不创建第二个屏幕或第二套历史。

## 依赖与所有权（E0）

```text
oxideterm-terminal (会话)       oxideterm-terminal-emulator (快照 / Web)
               ↘                       ↙
                  oxideterm-terminal-engine
                    ↓                 ↓
                    ↓       oxideterm-terminal-graphics
                    ↓                 ↓
                  oxideterm-terminal-engine-core → 内置字节解析器
                    ↑
        oxideterm-pty（仅原生进程与 PTY）
```

| 所有者 | 负责 | 边界 |
| --- | --- | --- |
| 会话或 tmux 窗格 | 每条显示流独占引擎、网格锁和输入次序 | 传输、连接租约、流量许可、录制背压、编码、Shell 语义和权限留在宿主。传输层先截取独占数据，不能把原始文件传输送给引擎。 |
| 引擎 | 连续字节批、跨片状态、图形光标、同步提交、Shell 记录边界 | 同步借用网格和输入；不持有锁、运行时、线程、定时器或 GPUI。只依赖网格、图形协议与基础工具库。 |
| 网格和快照 | 列宽、屏幕、历史、选区、损伤及快照复用 | 屏幕记录损伤，发布者取走更新，模拟器生成快照。只读历史查询不消费损伤。 |

## 输入与分派（E1）

- 在持有对应网格时调用 `TerminalEngine::dispatch`。本地 PTY 和 `SessionDisplay` 在锁外调用 `prepare_input`，只将预检结果交给同一引擎一次。确认能直接通过的 `Prepared` 文本可以提前解码；`Ordered` 仍按图文顺序在回调中解码，不重复预检。
- 具有 Shell 集成的流通过 `TerminalParser::advance_shell_observed` 处理元数据、历史坐标与录制，宿主只持久化过滤后的输出。Web 与已分离的内部 ANSI 序列使用 `TerminalParser::advance`。回复由原通道按序发回。
- 宿主用 `sync_deadline` 安排唤醒。到期用 `Input::Flush` 处理到期任务，流结束用 `Input::Finish` 提交最后一帧；两者都不重复执行传输过滤。短读、失焦、隐藏或线程交接均不重建解析器。SSH 重连重置流，回放重置重建引擎，tmux 每个窗格独立。

## 从接收活动到画面更新

Modem 和 trzsz 的 `filter_output` 返回 `None` 表示可以原样转交当前借用切片；空事件列表则表示数据已被消费。跨包前缀、协议回复和传输仍由各自的消费者负责。桌面端不订阅额外的标记通知，这不影响文件传输识别。

SSH 工作任务在发布前按原顺序合并触发器结果。正则匹配期间允许读取已提交的画面，但受保护写入仍须等待提示状态发布。登录动作仍在原会话内按序推进。桌面端对串口、BLE、Telnet、Mosh、ET、容器及 SFTP 控制台串行等待每次有预算的后台处理，返回后核对会话身份和后端代次。

接收字节不等于可见状态变化。`display_revision` 反映引擎显示状态，搜索另用网格内容修订判断。快照共享行数组，窄范围修改只重新转换受影响的列及宽字符边界；更新后的行仍是连续的完整单元格数组。跨屏逻辑行复用已验证的历史前缀，历史编辑、清除、淘汰、重排或切屏后重新核对。绘制复用规则见 [GPUI 补丁记录](../../gpui/gpui/OXIDETERM_PATCHES.md#paint-segment-replay)。

## 新增输入源时接在哪里

| 输入 | 现有入口 | 必须保留的差异 |
| --- | --- | --- |
| SSH、ET、进程内会话 | [SSH 流适配](../oxideterm-terminal/src/session/ssh_parser.rs) → [SessionDisplay](../oxideterm-terminal/src/session/display.rs) | SSH 的录制队列、提权提示与传输许可都在引擎外；整片处理完才能推进传输序号。 |
| Serial、BLE、Telnet、Mosh、容器 | [SessionDisplay](../oxideterm-terminal/src/session/display.rs) | 串口本地回显不录制；Telnet 分离图形后再转换换行；Mosh 显示文本不重复解码。 |
| 本地 PTY | [事件循环](../oxideterm-terminal/src/local_graphics_event_loop.rs) | 只对已确认的纯文本提前解码。输入与图形交错时，必须在下一个图形命令前更新光标。 |
| tmux、回放、Web | [tmux](../oxideterm-terminal/src/tmux.rs)、[回放](../oxideterm-terminal/src/session/playback.rs)、[模拟器](../oxideterm-terminal-emulator/src/emulator.rs) | 按窗格路由回复；回放不回写远端；模拟器把回复交给调用方。 |

[解析器](core/src/parser.rs)只向宿主借出 OSC 负载。宿主处理后标记 `handled`；普通未处理的 OSC 按原字节送入 ANSI。私有 OSC 7719 无论能否识别或是否跨片，都不进入录制或 ANSI。图形和文本按[分派器](src/dispatch.rs)的同步回调顺序消费，禁止保存借用片段或在回调中等待传输。

验收时核对显示链中只有引擎构造 ANSI 处理器，测试分片、同步末帧、图文光标顺序、私有 OSC 过滤与快照等价。单独接收原始字节的日志接口和基准中的底层参照不属于显示流。

## 屏幕和历史（E2）

[核心包](core/src/lib.rs)是引擎与图形协议共用的下层实现。它不依赖会话、图像解码器、GPUI 或平台 PTY。拆出这个编译单元是为了让协议实现直接使用网格锚点，而不反向依赖协调协议的上层引擎。同一会话只维护一个活动网格及其备用屏幕。

- [Unicode](core/src/unicode/mod.rs) 同时服务于批写和历史编码。测宽结果由[写屏](core/src/screen/batch.rs)和[历史](core/src/history/text.rs)复用；SIMD 只处理满足前置条件的完整区间，保留标量尾部和不支持架构的原路径。双向排版仍由显示层负责。
- [屏幕](core/src/screen/mod.rs)拥有模式、光标、选区和[网格](core/src/grid/mod.rs)。[历史存储](core/src/history/mod.rs)提供密集行、紧凑行和只读迭代；[分页与重排](core/src/grid/archive.rs)必须与网格的环形存储一起操作。
- 来源和许可见 [NOTICE](core/NOTICE) 及 [上游来源与修改记录](UPSTREAM.md)。为便于核对上游，ANSI 的单个 `Handler` 实现保留在一个文件内；拆出的输入、批写、损伤和测试独立维护。核心包版本不改变终端的 DA2 兼容标识。

## 图形与增量更新（E3）

[图形状态](src/graphics/state.rs)拥有像素引用、图像版本和放置关系。直接会话和 tmux 使用 `GraphicsTarget::Direct`；本地读取线程使用 `Deferred`，协议回复当场交给有序写队列，画面变化整批送往显示端。尺寸变化也要提交网格锚点变更。图形文件权限和解码上限由原协议包执行。

[损伤计划](src/damage.rs)在网格锁内对同一份损伤检查选区和行复用条件。全帧基线使用 `capture_full`；增量更新按 `FrameBasis`、滚动距离和写入范围选择全量、局部行、输出上卷或手动滚动。滚动前后的损伤都必须保留。模拟器只组装快照、处理调色板和可见区元数据；回看用行身份与修订核对复用，不确认实时帧的损伤。

## 传输与回放（E4）

- [SessionDisplay](../oxideterm-terminal/src/session/display.rs) 处理图形分离后的文本。串口、BLE、容器的本地显示用 `Input::Local`，共享图像与网格，但不与设备拼接半个转义、字符或同步帧，也不写入录制。主机状态信息和光标修复不消费对端的解析状态。
- 按最早的协议截止时间唤醒现有读取循环。tmux 逐窗格检查，只提交到期窗格，回复仍按原窗格路由。结束时先排空传输探测尾部和待显示的同步帧，再处理录制背压和关闭。重连、捕获替换和回放跳转各自丢弃旧流的残片。
- [回放](../oxideterm-terminal/src/session/playback.rs) 按顺序读取输出和尺寸变化，不重放用户输入，不继承在线连接的本地文件许可，不读写剪贴板或回复对端。录制结束时调用 `finish_recording_output`，不能把每个录制片段当作完整帧。

## 外部依赖（E5）

屏幕、历史、事件、选区和锁来自引擎；[显示属性](attributes/src/lib.rs)由解析器、图形和快照共同引用，不在单元格热路径做转换。[流观察器](core/src/stream.rs)将 ANSI 已提交的文本和行尾索引借给触发器、提权提示和纯文本日志，向 Mosh 状态同步提供控制序列与 UTF-8 边界。解析器对象和回调协议留在引擎内部。

[原生 PTY](../oxideterm-pty/src/lib.rs)保留 Unix、ConPTY、子进程退出和轮询令牌。桌面会话负责调度它，Web 不依赖它。Engine Core 和 [Fernomade](../../fernomade/state/UPSTREAM.md) 共用字节解析器，屏幕模型各自独立。来源与变更见[清单](UPSTREAM.md)。

## ANSI 控制语义（E6–E10）

`TerminalParser` 持有 [ANSI Processor](core/src/ansi/processor.rs)。[字节解析器](core/src/parser/backend.rs)负责流式扫描、跨片恢复与批量分派，通过引擎的借用式事件和参数接口分派。Processor 将事件解释为 [Handler](core/src/ansi/handler.rs) 操作，由[屏幕](core/src/screen/handler.rs)执行。本地终端、参考用例和历史基准使用同一套控制语义。修改控制语义时从 [ansi](core/src/ansi/mod.rs) 入手。

[字节解析器兼容合同](PARSER_CONTRACT.md)列出 P0–P8 的状态归属、快路径、录制差分与工作区依赖检查方法。

| 控制序列 | 处理范围 |
| --- | --- |
| [C0](core/src/ansi/control.rs)、[ESC](core/src/ansi/esc.rs) | 退格、制表、换行、回车、响铃、字符集、索引、光标保存与恢复、键盘模式和重置 |
| [CSI](core/src/ansi/csi.rs)、[SGR](core/src/ansi/sgr.rs) | 定位、滚动、编辑、清除、设备报告、REP、字符属性、索引色和真彩色（含子参数） |
| [模式](core/src/ansi/modes.rs) | 插入、换行、鼠标、焦点、备用屏幕、括号粘贴、DEC 2026/2027/2031/9001、Kitty 键盘模式和模式栈 |
| [OSC](core/src/ansi/osc.rs) | 标题、调色板与特殊颜色、Kitty 颜色查询、超链接、光标、选区和剪贴板。各指令的宿主限制见[兼容矩阵](CONTROL_SEQUENCES.md) |
| 专用协议 | 图形入口按顺序处理 DCS、APC 和 iTerm2 单帧或分片图片。Shell 在通用 OSC 解释前处理目录、命令边界与私有 7719 帧。 |

xterm `modifyOtherKeys` 支持设置（`CSI > 4 ; Ps m`，级别 0、1、2）、查询（`CSI ? 4 m`）和关闭（`CSI > 4 m` 或 `CSI > 4 n`）。终端视图按会话模式编码，Win32 输入和 Kitty 键盘协议优先。未协商时保留传统按键序列。

- 原点模式下，绝对定位和光标报告都相对滚动区域，水平移动不改变行号。LNM 控制 LF、VT、FF 是否同时回车；IND 保持原列。SUB 显示替换字符，`CSI ? 5 W` 恢复每八列一个制表位。
- `?47` 保留两屏内容，`?1047` 在退出时清空副屏，`?1048` 仅保存或恢复光标，`?1049` 在进入时清空副屏并在返回时恢复主屏光标。Kitty 和 Sixel 图像遵循对应屏幕的清理时机。
- [设备报告](core/src/screen/reports.rs)支持 DA1–3、CPR/DECXCPR、模式查询和 XTVERSION。交互会话使用宿主版本号；宿主未提供有效版本号时，仅报告引擎名称。DECMSR 和 DECCKSR 仅报告空宏存储，不读取屏幕或主机内存。
- DCS 查询只在 ST 后回应。DECRQSS 可读取 SGR、滚动区域、光标样式和 modifyOtherKeys。XTGETTCAP 仅查询内置的颜色、名称、样式和按键能力，不访问宿主 terminfo；一条请求最多处理 64 个名称，遇未知名称即停止。查询载荷上限为 1024 字节，取消或超限时丢弃。

详见[终端控制序列支持表](CONTROL_SEQUENCES.md)，包括左右边距、软复位、鼠标指针、应用数字键盘、文字装饰和桌面提醒的宿主限制。`CSI Ps ; Ps SP k`（字符显示方向）仍只识别，不改变排版方向。

- 已验证的输入通过 `advance_utf8_until_terminated` 直接消费原切片。遇到同步开始序列时按精确字节数停下；跨字符边界或重放自有缓冲时用字节路径。短 SGR 仍走同一 CSI 解释器。
- 行尾偏移从解析器借给 Handler，屏幕按偏移取行；REP 从同一组偏移反向跳过空行，保留最后一个可打印字符。只有未提供行索引的直接调用需要重新定位行尾。
- [ANSI 同步](core/src/ansi/synchronized.rs)和[图文同步](../oxideterm-terminal-graphics/src/graphics/ingress.rs)共用 DEC 2026 起止标记、150 ms 超时和 2 MiB 上限，各自拥有缓冲和截止时间。引擎按较早的截止时间唤醒；ANSI 结束同步后最多保留 64 KiB 缓冲容量。

## 控制序列与图文混排（E11–E16）

- **E11 · 同步帧**：[图形入口](../oxideterm-terminal-graphics/src/graphics/ingress.rs)按 ESC 候选批量追加数据，只检查旧缓冲末尾最多 7 字节是否跨包。再次开启同步只延长截止时间。标记恰在 2 MiB 边界结束时先处理标记；结束后的字节仍在本轮按原顺序消费。
- **E12 · CSI 前缀**：普通 CSI 留在原文中。跨包同步候选只保存匹配长度，失败时用起始常量和不匹配的字节还原输入。
- **E13 · OSC**：完整帧借用原文，图形入口先识别 iTerm2 图片。普通帧经解码后仍是同一切片时，[Shell](core/src/parser.rs) 和显示宿主复用帧边界；跨包才暂存，编码转换后重新识别。Shell 保留 7719 隔离和录制过滤，未消费的帧交给 ANSI。图形入口和 Shell 均保留原始 BEL 或 ST，即使 ST 跨包也不改写终止符。含 C0、未完成的字节状态或待提交的 ANSI 帧仍走流式解析。
- **E14 · 复合 SGR**：短数字参数与冒号子参数直接填入原参数表。分片、长数字、溢出与其他控制指令从未消费的位置继续；颜色和属性仍只由 [SGR 解释器](core/src/ansi/sgr.rs) 决定。
- **E15 · 回调生命周期**：普通文本、完整的七位 DCS/APC 和同步回放可以直接借用。回调返回前先应用光标和图形事件；跨包重组、改写终止符和需要延长临时缓冲生命周期的收集接口仍保留必要的复制。
- **E16 · 缓冲回收**：解析器在完成 OSC 分派后释放容量超过 64 KiB 的动态缓冲，这是回收阈值。P4 对普通 OSC 元数据设 1 MiB 输入上限，OSC 52 为 128 MiB，超限整帧丢弃。

## 批次内复用（R0–R6）

- **清除历史**：命令标记只跟随屏幕实际执行的 `ClearMode::Saved`，包括空历史和超时提交。不能从原始字节猜测 CSI；例如 `牛3J` 的 UTF-8 字节恰好以 `9B 33 4A` 结束。
- **输入**：图形预检同时排除 OSC 和残缺的 ESC。编码检测只借出完整有效的 UTF-8，供提示、触发器及 ANSI 处理共用。`ShellInput` 要求切片地址和长度都相同。转换编码、换行或缓冲区后不沿用原切片的结论；未由图形入口组帧的跨包 OSC 由 Shell 扫描器处理。
- **行与列**：解析器借出至多 256 个 CRLF 结束偏移，屏幕依据偏移读原文，延迟滚入历史不再保存另一份行队列。写屏、短行和文本历史共用测宽结果；含四字节宽字符的区间仍校验 SIMD 分组。行索引和测宽信息只在同步调用中存活。
- **历史与快照**：从首个样式变化处继续判断 ASCII 分段和直接颜色布局。快照在同一迭代器中去掉默认尾部并读取内容，非默认的重复尾格、软折行和宽字符占位保留。

## 混合文本批写（E17）

- 在单行内按字节推进，连续 ASCII 每次最多检查 8 字节。双宽区间保存在批次的行描述符内。E43 起，255 字节以内的行采用单字节偏移（64 位最多 6 段，32 位最多 4 段）；更长的行使用双字节偏移，段数减半。超过容量时仍复用已记录的区间，只有剩余部分需要重新分类。超出 16 位偏移范围的混排行使用逐字符路径。
- 遇到折行、组合字符或图形占位符，先提交前面的完整行。空白光标行可直接写入已测前缀，保留右边界待折行状态与字素锚点；其余字符继续由常规输入处理。已有内容、活动 Sixel 或跨段字素状态仍走原有修复路径。
- 行滚入历史时，ASCII 编码未能覆盖整行就把已复制的同样式前缀交给 UTF-8 编码器。宽字符配对检查同时计算剩余字节数与样式边界。短双宽段直接复制原 UTF-8 字节并写入占位符。
- 连续的拉丁、希腊和西里尔单宽字母可按双字节区间推进。未确认独立的字符、组合标记和跨片字素仍由原来的边界检查处理。
- 默认样式的 UTF-8 历史只保留文本和列数，双宽占位编码为 NUL。直接批写和屏幕滚出使用同一布局。字面 NUL、独立样式、链接、组合字符和不完整的宽字符对不能使用这个布局。若缩窄窗口正好切掉宽字符的占位格，仅将该行转为显式样式，保留剩余字符的双宽标记。

## 带样式的行批处理（E39–E46）

- 屏幕底部从第零列开始的 ASCII 日志可以跨 SGR 批写。字节解析器只提供完整参数、文本和 CRLF，属性由同一套 ANSI 解释器处理。每批最多借用 256 段文本，每行预读至多 16 条 SGR。换行时清屏背景色变化、折行、超链接、独立下划线颜色或其他控制序列会结束批次，未提交的行交回普通解析。
- 首行沿用光标覆盖和宽字符修复；后续行复用批量滚动、损伤与选区处理。屏外行可直接编码为带前景色、背景色的 ASCII 或分段历史，末尾默认空格不会继承正文颜色。复杂样式保留原有的按成本选择存储格式的路径。
- 用历史基准的 `--batch-lines` 比较 4 KiB 和 16 KiB 分片的批滚、直写、堆占用和吞吐；`--plain`、`--ansi`、`--unicode`、`--long-csi` 测量内核而非应用 PTY。应用侧仍用 `benchmark/benchmark.sh` 做独立对比。

## 上游兼容性与历史基准（E19）

OxideTerm 独立维护从 Alacritty 演化而来的终端引擎，不再依赖 `alacritty_terminal`。本地 PTY 使用 [LocalGraphicsEventLoop](../oxideterm-terminal/src/local_graphics_event_loop.rs)。[参考测试](core/tests/alacritty_ref.rs)直接使用 Engine Core，将 45 组原始录制的回放结果与保存的网格逐格比较。迁移时不得改写录制内容或重新生成预期网格。

```sh
cargo test --locked -p oxideterm-terminal-engine-core --test alacritty_ref
cargo bench --locked -p oxideterm-terminal-engine-core --features bench --bench history
```

[历史基准](core/benches/history.rs)的输入、计量方式和采样次数不变。迁移后基准驱动本身的优化等级从 `s` 变为 `3`，内核原本就是 `3`。跨迁移版本比较时，应统一驱动和优化等级，或重新建立基线。

## 文本扫描与图形负载（E20–E25）

- **E20 / E23**：原始输入先找可打印 ASCII 和 CRLF 行边界，遇到 ESC 直接分派。非 ASCII 或其他控制字符只在未分类的余段寻找 ESC，非法字节不会触发对整个余段的重复搜索。已验证文本沿用直接分派入口。向量路径和回退条件见 [扫描实现](core/src/parser/backend/scan.rs)。
- **E21 / E22**：跨片 APC、DCS 和 OSC 各自按协议边界批量追加。APC 和 DCS 在 CAN、SUB 或 ESC 处停止，DCS 还处理 C1 ST，图形入口的 OSC 遇 BEL 或 ESC 停止。字节解析器解释 OSC 时另行处理 C0 和参数分隔符。容量边界、取消、光标与图文事件顺序仍由原状态机处理。
- **E24**：编码探测和原始输入使用能报告错误位置的 UTF-8 校验。测宽时在混排行的双宽区间起点也尝试向量测量，沿用行描述符中的区间，不分配 UTF-32 整行缓冲。
- **E25**：OSC 52、Kitty、iTerm2 共用严格填充的标准 Base64 引擎。Kitty 多包传输按完整四元组增量解码，保留不足四字节的尾部。只在最终包发布图像或报告编码错误。重置、关闭和删除将释放会话内的解码缓冲；本地文件读取仍须先授权。单个跨 PTY 读取的 APC 仍由图形入口组帧。

## 光标与文本分离（E26–E31）

- **E26–E27**：光标定位、相对移动、换行与位置查询仍在输入流中按顺序执行。选区检查读取原始损伤；增量快照在尺寸、视口、历史和调色板匹配时，按行身份及修订号筛掉仅由光标移动标记的行。位置、形状属于快照，不写入单元格。跨行移动可单独更新活动输入行的语义签名。
- **E28–E29**：文本布局缓存与光标的列、形状和闪烁相位无关。方块光标在文本上覆盖背景，再按单元格裁剪并反色绘制同一字形串。竖线、下划线和空心框独立绘制。活动输入范围、命令标记范围或选区发生变化时，相关布局仍会更新。
- **E30–E31**：光标、输入法定位、拖尾和响铃使用相同的双向文本列映射和宽字符跨度。闪烁复用原有定时器，通过 [GPUI 可见性分组](../../gpui/gpui/OXIDETERM_PATCHES.md#window-local-paint-visibility) 请求一次呈现。光标移动仍会发布快照并更新绘制位置，单纯闪烁无需重建视图。

`cargo bench -p oxideterm-terminal-emulator --bench cursor` 测量从 CSI 定位到增量快照的耗时和单元格缓冲替换次数，不包含 GPU 呈现。

## 终端绘制与交互更新（E32–E38）

- **E32–E33**：基础帧缓存文本、字形与固定装饰。选区不再改变文本缓存键。普通拖选只替换列范围变化的行；块选、宽字符、双向文本和长行切片仍按实际显示列着色。
- **E34–E35**：搜索结果与选中文本匹配分别缓存。切换当前结果只更新旧、新匹配的可见矩形和滚动条标记。长行保留裁剪前的结果索引，折叠映射随折叠范围和历史变化失效。悬停在已有字形上按列裁剪绘制，不拆开缓存文本；持续可见的链接仍随内容排版。
- **E36**：窗格只缓存当前光标行的列映射，光标、输入法、拖尾、响铃与锚点共用。光标闪烁仍由原时钟驱动。
- **E37–E38**：每个窗格独立记录[上一帧的绘制区间](../../gpui/gpui/OXIDETERM_PATCHES.md#paint-segment-replay)。未变行复用 GPUI 场景指令；受影响的行、动态图片和光标按原层次绘制。隐藏时释放可重建资源。此处减少 CPU 排版和准备绘制指令的工作，不增加离屏纹理，也不假定 GPU 只提交局部像素。

启用性能计量时，`TerminalLayoutPerformance` 分开统计基础帧复用、重建次数和文本行重放、绘制次数。现有 `terminal_render` 语义历史基准同时输出这四项；纯呈现不计入文本行计数。
