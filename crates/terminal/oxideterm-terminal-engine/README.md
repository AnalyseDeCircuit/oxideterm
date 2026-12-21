# OxideTerm 终端引擎

每条独立显示流有一个 `TerminalEngine`。它接收已经分离传输协议的字节，按到达顺序分派文本和图形，持有 ANSI、OSC、跨包转义和同步刷新状态。它借用宿主的网格，不创建第二个屏幕或第二套历史。

## 依赖与所有权（E0）

```text
PTY / SSH / Serial / Telnet / Mosh / BLE / ET / 容器 / 回放 / tmux
      oxideterm-terminal                 oxideterm-terminal-emulator (Web)
                        ↘               ↙
                    oxideterm-terminal-engine
                        ↙               ↘
           alacritty_terminal → VTE     oxideterm-terminal-graphics
```

| 所有者 | 负责 | 边界 |
| --- | --- | --- |
| 会话或 tmux 窗格 | 每条显示流独占引擎、网格锁和输入次序 | 传输、连接租约、流量许可、录制背压、编码、Shell 语义和权限留在宿主。传输层先截取独占数据，不能把原始文件传输送给引擎。 |
| 引擎 | 连续字节批、跨片状态、图形光标、同步提交、Shell 记录边界 | 同步借用网格和输入；不持有锁、运行时、线程、定时器或 GPUI。只依赖网格、图形协议与基础工具库。 |
| 网格和快照 | 列宽、屏幕、历史、选区、损伤及快照复用 | E1 沿用当前 Alacritty 分支、VTE 批处理和增量快照。只有读者消费损伤；引擎不分配逐字符事件列表。 |

## 输入与分派（E1）

- 在持有对应网格时调用 `TerminalEngine::dispatch`。普通输入使用 `Input::Bytes`；本地 PTY 可在锁外调用 `prepare_plain`，成功后必须把返回值交给同一引擎一次，不可重送原片。图形事件先更新网格光标，再交给宿主处理图片和回复。
- 文本段在回调内完成字符集转换和触发器观察。具有 Shell 集成的流通过 `TerminalParser::advance_shell` 处理元数据、历史坐标与录制，宿主只持久化过滤后的输出。Web 与已分离的内部 ANSI 序列使用 `TerminalParser::advance`。回复由原通道按序发回。
- 宿主用 `sync_deadline` 安排唤醒。正常输入、空唤醒和明确的同步提交不同；到期或 EOF 用 `Input::Flush`，不再次执行传输过滤。短读、失焦、隐藏或线程交接均不重建解析器。SSH 重连重置流，回放重置重建引擎，tmux 每个窗格独立。

## 新增输入源时接在哪里

| 输入 | 现有入口 | 必须保留的差异 |
| --- | --- | --- |
| SSH、ET、进程内会话 | [SSH 流适配](../oxideterm-terminal/src/session/ssh_parser.rs) → [SessionDisplay](../oxideterm-terminal/src/session/display.rs) | SSH 的录制队列、提权提示与传输许可都在引擎外；处理完已消费的后缀才能推进传输序号。 |
| Serial、BLE、Telnet、Mosh、容器 | [SessionDisplay](../oxideterm-terminal/src/session/display.rs) | 串口本地回显不录制；Telnet 分离图形后再转换换行；Mosh 显示文本不重复解码。 |
| 本地 PTY | [事件循环](../oxideterm-terminal/src/local_graphics_event_loop.rs) | 只对已确认的纯文本提前解码。输入与图形交错时，必须在下一个图形命令前更新光标。 |
| tmux、回放、Web | [tmux](../oxideterm-terminal/src/tmux.rs)、[回放](../oxideterm-terminal/src/session/playback.rs)、[模拟器](../oxideterm-terminal-emulator/src/emulator.rs) | 按窗格路由回复；回放不回写远端；模拟器把回复交给调用方。 |

[解析器](src/parser.rs)只向宿主借出 OSC 负载。宿主处理后标记 `handled`；普通未处理的 OSC 按原字节送入 ANSI。私有 OSC 7719 无论能否识别或是否跨片，都不进入录制或 ANSI。图形和文本按[分派器](src/dispatch.rs)的同步回调顺序消费，禁止保存借用片段或在回调中等待传输。

验收时核对显示链中只有引擎构造 ANSI 处理器，测试分片、同步末帧、图文光标顺序、私有 OSC 过滤与快照等价。日志文本提取器和基准中的底层参照不属于显示流。
