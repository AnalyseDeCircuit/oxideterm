# 字节解析器兼容合同（P0–P8）

基线：`b372a5302`，含 E39–E46 和窄字符、混排历史优化。解析器由 Engine Core 维护。每个输入流只运行一个扫描器；差分只在开发验证时做。

## 谁持有状态

- [图形入口](../oxideterm-terminal-graphics/src/graphics/ingress.rs)先按协议取出二进制载荷，保持图形和文本顺序。APC / Kitty 不经过文本解码；不能让 ANSI 再发一次图形事件。图形帧与 ANSI 同步缓冲仍分别负责各自路径。
- [TerminalParser](core/src/parser.rs)依据同一段输入的 UTF-8 和完整帧证明选择入口。切片、转码、换行替换或同步回放不能继承不对应的证明。[ShellState](core/src/parser/state.rs)在空闲、待定 ESC、捕获 OSC 之间切换。完整帧直接借用，跨片捕获用零化缓冲。
- [ByteParser](core/src/parser/backend.rs)每条流独享。[Ground](core/src/parser/backend/ground.rs)暂存不完整的 UTF-8，[控制序列](core/src/parser/backend/control.rs)保存未完成的参数，[字符串](core/src/parser/backend/strings.rs)按各自的终止条件恢复；只有 Ground 且无残留字符时才允许拼接新流。显示、日志过滤、Mosh 边界观察和基准计数共享接口，不共享可变状态。
- [事件接收端](core/src/parser/events.rs)同步消费借用数据，不保存输入引用或构造逐片事件数组。ANSI 解释器持有 REP、模式解释和同步计时；屏幕负责宽度、字素、折行、历史和损伤。观察器不得把不认识的控制载荷当作可打印文本。

## 不可改变的边界

| 输入 | 判定标准 |
| --- | --- |
| 普通文本 | 保留单字符、已分类 ASCII、已验证 UTF-8 和 CRLF 批量入口。每批至多 256 个行尾，偏移相对于当前切片且包含 CRLF。仅纯 ASCII 提供最大行宽。跨片残留、非法 UTF-8、C1 与随后的 ESC 按原顺序消费，不吞下一条控制。 |
| CSI / DCS | [参数](core/src/parser/params.rs)最多 32 个数值槽，冒号子参数也占槽，空字段为零，十进制饱和到 65535。用一个 32 位掩码标记冒号连接，末槽溢出时仍保留整组。溢出保持忽略标志；至多两个中间字节。保留内嵌 C0、CAN、SUB 的执行顺序和 DCS 开始、数据、结束事件。 |
| SGR 批写 | 短字段扫描与普通 CSI 共用数字识别，参数存储在批内复用。每行至多预读 16 条 SGR，只提交完整且可写的记录。首条拒绝的记录由普通解析继续；不提前应用样式或更新 REP。空行不覆盖最后一个可打印字符。 |
| OSC | 区分 BEL 和 ST，保留空字段及 16 字段上限。字节解析器按去掉无效 C0 后的负载计量（含字段分隔符）：普通元数据 1 MiB，OSC 52 为 128 MiB。超限立即清空缓冲，跳过余下内容，遇 BEL、CAN、SUB 或 ESC 恢复，不提交前缀。64 KiB 是分派后保留容量的阈值。只有空闲且没有待提交同步帧才能走完整帧捷径。Shell 按原位置交付事件，已处理帧不再送 ANSI。普通长帧回放时必须移交所有已消费字节，包括跨片 ST 的 ESC。7719 私有帧及其超长尾部不录制、不透传；77190 是普通帧。OSC 52 仍走原授权路径。 |
| APC | 图形入口先消费受支持的 Kitty 指令。其余 APC 用 `Begin → Data（零或多段借用切片）→ End / Cancel` 分派。只有 ST 提交；CAN、SUB 或新 ESC 取消，ESC 后的新指令照常执行。SOS、PM 不触发 APC 事件。 |
| 同步刷新 | 只有启动同步的 CSI 能要求提前停止，返回值为本次切片中已消费字节数，后缀归同步缓冲。普通回放消费整个切片。保持 DEC 2026 的 150 ms、2 MiB 约束、重复开始、结束、超时及溢出恢复，不改变 DEC 2027 的字素行为。 |

## 分层差分

**原解析器的已知偏差**：把 `é 🚀` 切在 `é` 的两个字节之间时，旧实现从下一片预取三个字节，遇到不完整的火箭字符，按整个有效前缀推进，却只输出首字符，丢掉空格。新实现只取补全首字符所需的字节。这个边界以手写原文为准，不能沿用旧扫描器的输出。

1. **字节事件**：[边界用例](core/src/parser/tests.rs)用手写期望检查同步停止偏移和未消费后缀。差分用例将合成输入逐字节或在任意位置切成两段，含首尾空片。另在 20 种起始条件下逐一输入 0–255，再接相同的恢复后缀。原始字节入口和能验证时走 UTF-8 的入口分别对照 VTE 留存的事件：仅展开批量打印，逐片比较字符、控制顺序、参数分组、忽略标志、终止方式和可拼接状态。APC 的独立事件及超限 OSC 的丢弃行为以手写期望为准。
2. **屏幕**：[45 组录制](core/tests/fixtures/alacritty/)共 956,209 字节。[参考测试](core/tests/alacritty_ref.rs)使用原始配置、尺寸和预期网格。按原始引导字节统计，45 组含 CSI，16 组含 OSC，仅 1 组含 OSC 8。全部是合法 UTF-8，未出现 ESC P、ESC _、OSC 52/7719 或 ?2026/2027。不能用网格相同替代这些协议的独立验收。
3. **副作用**：复用[解析器边界用例](core/src/parser/tests.rs)、[同步与 REP](core/src/ansi/tests.rs)、[批写与标量对照](core/src/screen/tests.rs)和[跨片录制及超链接](../oxideterm-terminal/src/local/tests.rs)。图形替换时还要检查图片与文本顺序、回复字节、取消及权限。只用合成或公开录制，差异诊断不输出真实会话载荷。
4. **性能**：[history](core/benches/history.rs)同机、同构建配置比较 plain、ANSI、Unicode、long CSI 和批写计数、留存字节。四项吞吐用约 16 MiB、16 KiB 分片，丢弃第 0 轮后取 5 轮中位数。它只测引擎，不等于进程至 PTY 吞吐或渲染延迟。

## P5–P6：只观察已提交的文本

ANSI 在普通分派、同步结束、超限回放和超时或 EOF 刷新时走同一条观察路径。缓存期间不发匹配事件；回放时不再次录制。SGR 预读只交付成功提交的行，拒绝的后缀由正常路径处理。REP、光标应答等屏幕副作用不伪装成新的传输文本。

[会话观察器](../oxideterm-terminal/src/output.rs)借用已分类的文本、CRLF 索引和控制字符。触发器在原输入分段结束或逻辑换行时检查匹配，提权提示只额外查找冒号。普通日志使用可打印文本和 CR、LF、Tab。录制和保留控制序列的日志使用排除私有帧的原字节，可以同时启用。单独调用触发器或日志的原始字节接口时才需要独立解析状态。

启用输出触发器时，观察器只在本轮分派期间暂存已提交的文本、控制位置和时间。释放网格锁后，原解析线程按分段执行匹配，随后交付该段的提示和日志。CRLF 只扫描一次，LF 仍释放延迟动作；整词匹配可以等到下一片的换行才确定。仅配置鼠标交互规则时不暂存文本。

## P7：录制回放和运行依赖

全部 45 组录制按单字节和 4,093 字节两种粒度做事件差分。前者检查每个可见边界，后者覆盖批处理和跨片恢复。屏幕测试独立执行整段回放和 31 字节分片回放，后者仅在当前片合法时使用 UTF-8 入口。两者都对照原始 `grid.json`，不从解析器输出生成期望。

在仓库根目录可分别复查事件与屏幕。匿名 OSC 8 链接使用进程全局编号，因此两种屏幕回放复用同一测试二进制，分别启动进程，保留原始 ID 断言。

```sh
cargo test --locked -p oxideterm-terminal-engine-core --lib -- parser:: ansi::tests:: batch_
cargo test --locked -p oxideterm-terminal-engine-core --test alacritty_ref
OXIDETERM_REF_FRAGMENTED=1 cargo test --locked -p oxideterm-terminal-engine-core --test alacritty_ref
```

## P8：独立参考数据与 Fernomade

[事件参考文件](core/tests/fixtures/vte-0.15-events.gz)来自 P7（`90491f00a`）的独立 VTE 0.15.0 分支。导出时只执行旧版 `vte::Parser::advance`，没有执行待测解析器。输入顺序与[差分用例](core/src/parser/tests.rs)一致：合成输入的所有两段切分及逐字节分片、20 组前缀与后继字节、按目录名排序的录制。每种分片方式都从全新解析器开始。

解压后每片一行，首字节是 `at_boundary()` 的 0 或 1，随后是 P7 的 `Seen` 事件数组（Rust Debug 表示，Print 使用十进制 Unicode 码点），包括空片。先以原始字节入口逐片比对，再验证 UTF-8 入口的事件与边界完全一致，末尾要求参考文件恰好读完。增加独立语料时保留原有顺序和原始期望，不用当前引擎重建基线。

[Fernomade](../../fernomade/state/UPSTREAM.md) 每个分支各自持有一个扫描器，直接读取其边界，不再合并、重扫历史来判断是否允许屏幕差分。SSP 屏幕保留自己的差异编码和模式语义，不产生本地终端副作用。

主工作区的运行、开发与构建依赖都不应再包含 `vte` 或 `vt100`。检查完整锁文件不需要构建任何平台：

```sh
python3 -c 'import tomllib; assert not {p["name"] for p in tomllib.load(open("Cargo.lock", "rb"))["package"]} & {"vte", "vt100"}'
```
