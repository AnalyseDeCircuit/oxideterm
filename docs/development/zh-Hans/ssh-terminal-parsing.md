# SSH 终端后台解析

[English](../ssh-terminal-parsing.md)

桌面端的每个 SSH 终端都在一条专用解析线程上处理字节流。GPUI 提交控制请求、取出事件并读取一致的快照，不解析 SSH 输出。浏览器中的便携终端有自己的模拟器和传输交付机制，不使用这个桌面端后台任务。

## 追踪字节与控制请求

| 边界 | 所有者 |
| --- | --- |
| 实际传输与终端租约 | [SSH 连接注册表与路由](runtime-ownership.md)；[SSH 传输](../../../crates/connection/oxideterm-ssh/src/transport.rs)按序发布原始数据块。 |
| 启动、控制与取消 | [`SshPtySession` 后台任务](../../../crates/terminal/oxideterm-terminal/src/session/ssh_worker.rs)负责把操作按序执行；[`SshPtyCore`](../../../crates/terminal/oxideterm-terminal/src/session/ssh_pty.rs)持有启动状态、消费者、接收器和消费了一部分的输出。 |
| 字节流协议与显示 | [`SshParser`](../../../crates/terminal/oxideterm-terminal/src/session/ssh_parser.rs)驱动解码、modem/trzsz、OxideTerm 自研批量字节解析器（经由 [`oxideterm-terminal-engine`](../../../crates/terminal/oxideterm-terminal-engine/src/lib.rs) 调用 [`TerminalParser` / `ByteParser`](../../../crates/terminal/oxideterm-terminal-engine/core/src/parser.rs)）、私有 OSC 过滤、图形、触发器、提示和 tmux。 |
| 录制交付 | [录制输出路径](../../../crates/terminal/oxideterm-terminal/src/recording_output.rs)独立于绘制处理录制压力。 |
| 快照与显示 | [后台任务的快照接口](../../../crates/terminal/oxideterm-terminal/src/session/ssh_worker.rs)同时采集网格、图形、模式与选区；[终端前端](../../../crates/terminal/oxideterm-gpui-terminal/src/app.rs)负责交互、提示和绘制决策。 |

传输可以批量交付，但会保留原始字节。modem 与 trzsz 在文本转换前收到这些字节；只有文本路径会缓存不完整的 UTF-8。若传输 CRC 的末尾看起来像未完成的 UTF-8 序列，它仍须立即到达传输消费者，不能等下一包。录制会过滤私有 OSC 内容，并且只在消费者请求时发布输出事件。

工作区已停用外部 `vte` 和 `vt100` crate，统一改用 [`oxideterm-terminal-engine-core`](../../../crates/terminal/oxideterm-terminal-engine/core/src/parser.rs) 中的自研批量字节解析器（契约见 [`PARSER_CONTRACT.md`](../../../crates/terminal/oxideterm-terminal-engine/PARSER_CONTRACT.md)，并与 Mosh 共享）。连续的普通字符与 SGR 区间按批处理，避免逐字节开销，空闲的同步输出缓冲区也可在突发输出间隙释放。

- **惰性行、ASCII 回滚历史与写入时间戳：** [`grid/row.rs`](../../../crates/terminal/oxideterm-terminal-engine/core/src/grid/row.rs) 与 [`history/text.rs`](../../../crates/terminal/oxideterm-terminal-engine/core/src/history/text.rs) 保持屏幕行与压缩历史行的紧凑表示，只读访问时不物化空白行，为未变更的纯 ASCII 回滚历史走快速路径（`plain_ascii` / `ascii_prefix`），并通过同步的线程局部 `OutputBatch` 时钟为行打上本地毫秒级写入时间戳，使空闲或仅含控制序列的批次无需读取系统挂钟。
- **命令大纲与无 Shell 集成的边界推断：** [`oxideterm-terminal-lens`](../../../crates/terminal/oxideterm-terminal-lens/src/lib.rs) 负责命令族解析与可切换的[命令大纲](../../../crates/terminal/oxideterm-gpui-terminal/src/app/command_outline.rs)。当缺少 Shell 集成（`OSC 133`/`633`）时，[`shell_integration/inference.rs`](../../../crates/terminal/oxideterm-terminal/src/shell_integration/inference.rs) 通过匹配经核验的网格回显（`LiteralEcho`）提供可选的命令边界推断与折叠，不保留原始按键记录。
- **OSC 界面能力：** 按 [`CONTROL_SEQUENCES.md`](../../../crates/terminal/oxideterm-terminal-engine/CONTROL_SEQUENCES.md) 规范，解析器与前端支持 `OSC 7501` 和 `OSC 9;4` 任务/进度活动胶囊（程序未发送 `7501` 时回退到 `OSC 133`/`633` 的 C/D 标记）、仅限手动打开的本地 PTY 使用的 `OSC 7577` 令牌核验程序恢复（[`resume.rs`](../../../crates/terminal/oxideterm-terminal/src/resume.rs)）、`OSC 8` 超链接悬停预览、`OSC 3008` 纯展示上下文胶囊（上限 32 层），以及带限流的 `OSC 9` / `99` / `777` 后台标签页高亮与通知。
- **统一键盘协议与 tmux 隔离：** Kitty 键盘协议、CSI-u 与 Win32 输入模式在 [`app/interactions.rs`](../../../crates/terminal/oxideterm-gpui-terminal/src/app/interactions.rs) 中共用统一的按键路由与编码路径，并以 DEC 备用屏焦点交接替代手动维护的 TUI 白名单。tmux 控制模式按窗格隔离状态、延迟隐藏窗格的捕获、恢复外层焦点，并通过 [`tmux/recording.rs`](../../../crates/terminal/oxideterm-terminal/src/tmux/recording.rs) 将合成后的增量屏幕行与图形放置记录为常规 cast 录制输出，而非原始 tmux 控制流量。

调整尺寸、切换编码、录制或清屏等影响解析的控制请求，在获准入队时记录输出发布序号。后台任务必须先消费到该序号为止的有限前缀，再应用变更；如果一个数据块已读取一部分，也要处理其余所有分片。字节流持续到来不会改变已经记录的边界。启动前的控制请求在解析启动输出之前应用。延迟启动 Shell 和连接后输入仍须满足各自的布局和 Shell 启动前置条件。

调整尺寸会对本地网格更新和远端 PTY 调整请求排序；SSH 字节流没有标记说明远端进程何时实际采用了新尺寸。切换编码时，先用旧解码器完成待处理的解码。用户输入、终端应答和传输或 tmux 写入共用一个有序写入器；遇到写入器暂时不接收的请求，应保留到可写为止。tmux 鼠标操作需要异步选择窗格时，等选择完成，再按顺序重放暂存的鼠标事件。

## 区分输入积压与界面停滞

| 压力所在 | 检查项 |
| --- | --- |
| SSH 输出 | 每个数据块都会占用 1 MiB 队列容量中的对应额度，直到其所有 4 KiB 解析分片被消费或整个数据块被丢弃；仅从队列接收数据块不会释放许可。 |
| 提交控制请求 | 队列最多接收 256 个控制请求与 1 MiB 普通载荷。若队列中没有载荷，可以接收一项超大输入；后续输入会收到明确的队列已满错误。 |
| 事件或录制 | 有序 UI 事件的高水位是 1 MiB；有限的一轮解析可以跨过该阈值。事件或录制停滞时，符合条件的即时输入仍可在当前显示状态下执行，避免 Ctrl-C 堵在解析控制请求之后。 |
| Trzsz 与传输写入器 | 传输高水位为 `MAX_TRANSFER_CHUNK_SIZE` 的两倍（2 MiB），最多可超出一个解析分片。读取或取消会唤醒解析器。保留的可写通知任务会唤醒受阻的传输写入器。 |
| 最后一帧 | UI 取出事件时不做解析。允许延后时，快照先尝试获取共享核心锁；达到延后上限后，改用公平加锁。保证最后一次活动唤醒足以触发末帧绘制，即使后面没有数据包。Tmux 使用其多网格合成器。 |

后台任务休眠至有活动或待处理的协议期限到达，不定期轮询空闲会话。末帧未绘制与最后一个数据包未消费，属于不同的故障边界。

## 停止后台任务而不关闭节点

关闭操作有独立的原子信号和唤醒路径。即使数据块仅解析了一部分，取消接收器也会唤醒所有等待字节容量和消息槽位的任务。清理会清除暂存的输出与事件、中断传输和录制，并停止写入器。清理逻辑先释放渲染锁，再取消或等待启动任务，并发送通道关闭请求，期限为五秒。终端租约保留至清理完成；注册表中的其他消费者仍保持连接。

应用内终端借用持续运行的运行时；独立调用方共享进程所有的运行时。等待完成的任务收到解析完成信号后，才安排回收解析线程。GPUI 不等待解析线程退出，也不阻塞等待运行时关闭。失败时发出本地化的处理错误，不会改为在 UI 线程上解析。替代会话使用独立标识，因此旧任务不能向接替它的会话发布结果，也不能释放该会话。

## 选择覆盖实际边界的回归用例

[回环 SSH 后台任务测试夹具](../../../crates/terminal/oxideterm-terminal/src/session/ssh_worker_tests.rs)覆盖不依赖 UI 取出事件的解析与应答、跨包的网格和图形状态、背压与取消、传输写入器唤醒、最终快照就绪，以及解析器关闭后转发仍可用。选择确实覆盖相关所有权或顺序风险的夹具。遇到图形问题时，参考 [Sixel 指南](sixel-graphics-compatibility.md)，分开检查解析或放置行为与实际绘制几何。按包检查的方法见[验证指南](verification.md)。

## 性能比较

[2026 年 9 月基准](../benchmarks/ssh-background-2026-09-11.md)使用相同的真实回环 SSH 传输、终端配置和负载，对比后台任务与同步解析核心。这里是历史测量数据，不代表当前检出的版本。基准保留同步路径实际使用的自适应处理预算，并单独以 120 Hz 发出快照请求。若把前台取出数据的频率固定为 120 Hz，会夸大比较差异。

改变解析或队列性能时，依次运行两种手动模式：

```sh
OXIDETERM_SSH_BENCH_MODE=sync cargo test --release -p oxideterm-terminal --lib ssh_background_performance -- --ignored --nocapture
OXIDETERM_SSH_BENCH_MODE=worker cargo test --release -p oxideterm-terminal --lib ssh_background_performance -- --ignored --nocapture
```

分别记录生产端完成（提交至 russh 服务端 API）、解析器完成和最后快照就绪的时间。UI 回调 P95 包括回调里的取出数据、输入探针与快照操作，不是端到端帧耗时。探针延迟在服务端收到输入时截止。CPU 和 RSS 是整个进程的测量值，包含服务端和测试夹具缓冲区；回环结果不测量广域网或实体显示器的延迟。
