# 终端控制序列支持表

按程序能观察到的行为列出。**支持**表示执行所列操作，**受限**表示仅实现列出的子集或依赖宿主授权，**不执行**表示不会发生对应操作。下表中 CSI、OSC、DCS、APC 分别以 ESC 加 `[`、`]`、`P`、`_` 开始；ST 为 ESC 加反斜杠。OSC 也接受 BEL 结束。

## SSH 终端类型与本地模拟

在「编辑连接 → 终端行为 → 终端类型 (TERM)」选择预设或输入自定义名称。留空时 SSH 交互通道仍请求 `xterm-256color`。新建、复用、重连和 X11 回退按本次 PTY 请求传值，不修改共享 SSH 连接，也不改变采样和文件传输通道。TERM 告诉远端如何选择 terminfo；改变本地解释模式需要发送相应控制序列。

可选的 [oxideterm.terminfo](terminfo/oxideterm.terminfo) 不继承其他终端条目。把文件复制到**运行命令的主机**，在该主机上执行以下命令，确认条目可读后再选 `oxideterm` 并新开终端：

```sh
tic -x -o "$HOME/.terminfo" oxideterm.terminfo
infocmp -x oxideterm
```

## VT52 至 VT420 与 xterm 扩展

| 指令 | 状态 | 行为 |
| --- | --- | --- |
| CSI ?2 l、ESC < | 支持 | 进入 VT52、返回 ANSI。VT52 的 ESC A/B/C/D、H、I、J/K、Y、Z、F/G、=、> 分别处理移动、归位、反向换行、擦除、直接寻址、识别、绘图字符集和键盘。Y 的行列跨包保留，越界轴不改变。方向键、PF1–4 和应用数字键盘使用 VT52 序列 |
| CSI 0/1 x、?5 h/l | 支持 | DECREQTPARM 返回模拟串口参数；DECSCNM 反转屏幕前背景 |
| ESC ( ) * +、ESC - . /、SI/SO、ESC n/o、N/O | 受限 | 指定 G0–G3，调用左侧字符集，单次调用 G2/G3。支持 ASCII、DEC 绘图、DEC 补充、Latin-1 和 VT220 国家置换字符集，另含葡萄牙语等扩展 |
| ESC % @、ESC % G/8、ESC ~ / } / 竖线、CSI ?42 h/l | 受限 | 在引擎的单字节和 UTF-8 解码间切换。单字节模式下可把 G1/G2/G3 调用到 GR，DECNRCM 选择七位图形字符。不改连接的传输编码或系统语言 |
| CSI 61–65 ; Pc " p、ESC SP F/G | 受限 | DECSCL 选择级别。VT200 以上接收独立 C1 字节，包括 CSI、DCS、OSC、APC、ST；UTF-8 续字节不作为控制。S7C1T/S8C1T 只切换设备应答的发送形式，含 CSI 14/16/18 t |
| CSI Ps " q、CSI ? J/K、ESC V/W | 支持 | DECSCA 设置保护；DECSED、DECSEL 跳过受保护字符，普通 ED/EL 仍擦除。SGR 0 不解除保护 |
| CSI … $ v/z/x/{/r/t、CSI Ps * x | 受限 | DECCRA 支持重叠和跨页复制，源页、目标页默认均为 1；不复制 OSC 66 多行块。DECERA、DECFRA、DECSERA 处理宽字符与保护；DECSACE 指定流式或矩形范围，DECCARA、DECRARA 按参数顺序处理粗体、下划线、闪烁和反显 |
| ESC # 3/4/5/6 | 支持 | 双高上半、下半、普通和双宽。行属性随滚动进入历史。双宽行横向拉伸；启用左右边距时恢复单宽 |
| DCS … { | 受限 | [DECDLD](https://vt100.net/docs/vt510-rm/DECDLD.html) 下载软字符。两个会话内字形槽，支持 94/96 字符集、分带位图和局部替换。位图最大 16×16，不修改系统字体 |
| DCS … 竖线、CSI ?25 n | 受限 | [DECUDK](https://vt100.net/docs/vt510-rm/DECUDK.html) 定义 F1–F20 及 Shift、Alt 组合，解码后合计最多 804 字节。锁定后拒绝重新定义。桌面前台按键逐次确认，只发给原会话；定义不写入录制，不广播。Kitty 和 Win32 输入模式优先 |
| CSI Ps $ ~、CSI Ps $ } | 受限 | [DECSSDT](https://vt100.net/docs/vt510-rm/DECSSDT.html) 选择隐藏、页码及光标指示或主机可写状态行，使用最后一行。DECSASD 在主区和状态行之间切换；两区分别保存光标 |
| CSI Pn SP P/Q/R、CSI Pn U/V、CSI ?64 h/l | 受限 | PPA/PPR/PPB 切换页并保留光标位置，NP/PP 切页后归位。DECPCCM 控制显示是否跟随编辑页。主副屏独立，按需分配，每屏最多 6 页，辅助页合计上限 262144 格，只有主屏第一页保留滚回历史 |
| ESC 6/9、CSI Ps SP @/A、CSI Ps ' }/~ | 支持 | 后退/前进索引、区域左右滚动、插列/删列 |
| CSI ?9、?45、?67 h/l；CSI ? Pm s/r | 受限 | X10 按下事件、反向折返退格、退格键发送 BS、保存与恢复常用显示和输入模式；不保存权限或剪贴板状态 |

## 文本、光标和滚动

| 指令 | 状态 | 行为 |
| --- | --- | --- |
| BEL、BS、HT、CR | 支持 | 响铃遵循通知偏好；退格、制表、回车遵循光标位置和边距 |
| LF、VT、FF；CSI 20 h/l | 支持 | LNM 开启时换行并回车，普通 Enter 发送 CR LF；关闭时保留列，Enter 发送 CR。应用数字键盘、协商键盘协议和连接明确指定的换行策略各自生效 |
| ESC D/E/M | 支持 | IND 保持列，NEL 换行回车，RI 在上边距反向滚动 |
| SI/SO、ESC ( / ) / * / + 后接 B 或 0 | 受限 | 指定 ASCII 或 DEC 绘图字符集，SI/SO 切换 G0/G1 |
| CAN、SUB | 支持 | 取消未完成序列；SUB 产生替换字符 |
| ESC H、CSI g、I、Z、?5W | 支持 | 设置、清除、前后跳转制表位，恢复八列制表间隔 |
| CSI A/B/C/D/E/F、a/e | 支持 | 相对移动、上下行首；不会重复叠加原点偏移 |
| CSI H/f、G、反引号、d、?6 h/l | 支持 | 行列定位、单轴定位、原点模式；CPR 使用相同坐标系 |
| ESC 7/8、CSI s/u、?1048 h/l | 支持 | 保存与恢复光标；开启左右边距模式时 CSI s 改为设置边距 |
| CSI ?7、?12、?25 h/l；CSI Ps SP q | 支持 | 自动折行、光标闪烁、显示和形状，仍遵循本地光标偏好 |
| CSI @、P、X、L、M、4 h/l | 支持 | 插入、删除、擦除字符，插入和删除行，插入模式 |
| CSI J/K、ESC # 8、CSI b | 支持 | 擦屏、擦行、对齐测试、重复前一字符 |
| CSI S/T、r | 支持 | 上下滚动和上下边距 |
| CSI ?69 h/l、CSI Pl ; Pr s | 支持 | DECLRMM 和 DECSLRM；矩形滚动不移动左右两侧的文本，不生成整行历史。跨边界的宽字按整字修复 |
| CSI ?47、?1047、?1049 h/l | 支持 | 分别保留两屏、退出清副屏、保存光标并在进入时清副屏 |
| CSI ! p、ESC c | 支持 | 软复位恢复边距、键盘、字符集、属性和光标默认状态，保留当前位置和已有文字；RIS 重置两屏 |
| CSI ?3 h/l | 受限 | 清屏、复位边距，不改变宿主窗口到 80/132 列 |
| CSI Ps ; Ps SP k | 不执行 | 识别 SCP；不改变现有双向文本布局 |

## 字符属性和颜色

| 指令 | 状态 | 行为 |
| --- | --- | --- |
| SGR 0、1/2/3、21/22/23、7/27、8/28、9/29 | 支持 | 复位、粗体、暗淡、斜体、反显、隐藏、删除线。21 沿用取消粗体语义 |
| SGR 4、4:0–5、24、58/59 | 支持 | 普通、双线、波浪、点线、虚线下划线，独立颜色与复位 |
| SGR 5/6/25 | 支持 | 慢闪、快闪、关闭；切换间隔 500/250 ms，背景不闪。只在可见行有对应文字时保留该时钟 |
| SGR 51/54、53/55 | 支持 | 文字段边框和上划线，可与闪烁组合 |
| SGR 52、替代字体 | 不执行 | 不绘制圆框，不更换字体族 |
| SGR 30–37、40–47、90–97、100–107、38/48、39/49 | 支持 | 普通色、亮色、索引色、真彩色、前背景复位 |
| OSC 4/104、10–12/110–112 | 支持 | 设置、查询、复位调色板及动态前景、背景和光标颜色。批量请求按先后顺序生效，回复沿用 BEL 或 ST |
| OSC 5/105、6/106 | 受限 | 粗体、下划线、闪烁、反显、斜体的特殊颜色及独立开关。也可通过 OSC 4/104 的 256–260 号槽访问 |
| OSC 17/19、117/119 | 支持 | 设置、查询、复位选区背景和文字颜色；不修改主题设置 |
| OSC 21 | 受限 | Kitty 调色板 0–255、前景、背景、光标、光标文字和选区两色。支持混合查询、赋值和复位，未知查询返回编码后的键名。不含透明色列表和视觉响铃色。非颜色形式保留标题用途 |
| OSC 50 | 受限 | CursorShape，非通用字体设置 |

## 输入与设备报告

| 指令 | 状态 | 行为 |
| --- | --- | --- |
| CSI ?1 h/l | 支持 | 普通和应用光标键 |
| ESC = / ESC >、CSI ?66 h/l | 受限 | 应用数字键盘使用 SS3；接受明确的小键盘键名和 macOS 当前键盘事件。宿主丢失小键盘身份时保留原输入，不猜测主键区数字 |
| CSI >4;Ps m、>4 n、?4 m | 支持 | modifyOtherKeys 0/1/2、关闭和查询 |
| CSI ?u、=u、>u、<u；?9001 h/l | 受限 | Kitty 键盘协商、模式栈及 Win32 输入按宿主提供的键盘信息编码，优先于传统编码 |
| CSI ?1000/1002/1003/1005/1006/1007 h/l | 支持 | 鼠标点击、拖拽、移动、UTF-8/SGR 坐标、备用屏幕滚轮 |
| CSI ?1016 h/l | 支持 | SGR 像素坐标，起点为文本区左上角，首像素为 (1, 1)。需另行开启鼠标跟踪 |
| CSI ?2048 h/l | 支持 | 启用和重复启用时立即报告。行列、字符格或文本区像素尺寸改变后，发送 CSI 48;行;列;高;宽 t。按分数格宽乘列数后取整，与像素鼠标使用相同的文本区；不替代 PTY 和 SSH 的窗口调整 |
| CSI ?1004、?2004 h/l | 支持 | 焦点报告、括号粘贴 |
| OSC 22 | 受限 | 设置、压栈、弹栈、查询；主副屏各 16 层，RIS 清空。仅报告可映射的形状；链接悬停优先 |
| CSI ?2026、?2027、?2031 h/l | 支持 | 同步刷新、字素簇和配色变化报告；同步沿用 150 ms 和 2 MiB 上限 |
| ESC Z、CSI c、>c、=c、>q | 支持 | DA1–3、XTVERSION，应用版本由交互宿主提供 |
| CSI 5n、6n、?6n、?996n | 支持 | 状态、普通和私有光标位置、配色查询 |
| CSI ?15/25/26/53/55/56/62/63/75/85 n | 受限 | 返回模拟设备状态；宏空间与校验只报告空宏存储 |
| CSI Ps $ p、CSI ? Ps $ p | 支持 | DECRQM 查询；未知模式不报告为已启用 |
| CSI 14/16/18/22/23 t | 受限 | 文本区像素、单元格像素、行列尺寸和标题栈；不允许远端任意移动窗口 |
| DCS $ q | 受限 | DECRQSS：m、r、s、SP q、>4m、"q、"p、*x、$~、$}；未知选择器返回失败 |
| DCS + q | 受限 | XTGETTCAP 仅内置白名单：名称、颜色、光标、下划线、导航、编辑和 F1–F20。最多 64 个名称，遇未知项停止 |

DCS 查询只在收到 ST 后应答，超过 1024 字节或被取消的请求丢弃。能力查询不读取宿主的环境变量、屏幕或 terminfo。
XTGETTCAP 的 TN 使用当前 PTY 声明的终端名称；kbs、kdch1、kent 反映传统按键设置、DECBKM、应用数字键盘和换行模式。

## 宿主集成

| 指令 | 状态 | 行为 |
| --- | --- | --- |
| OSC 0/2、8 | 支持 | 保留标题和 URI 内的分号。显式链接按 URI 和 id 区分，同组可跨行悬停；打开链接仍须用户操作 |
| OSC 7、9;9 | 受限 | file URI、Kitty 原样路径、Windows Terminal 带引号或未加引号的绝对路径；目录报告不改变连接身份 |
| OSC 133 | 受限 | A/B/C/D、N、P、L、续行和右提示符；按 aid 区分来源，解析 cmdline_url 和 Shell 转义的 cmdline，保留引号内或转义的分号，仅作命令标记 |
| OSC 633 | 受限 | A–D 命令边界，E 命令文本，F/G 续行和 H/I 右提示符，P 工作目录与部分提示符属性。支持反斜杠与十六进制转义；携带未验证 nonce 的命令标为中等置信度，nonce 不作为授权依据 |
| OSC 1337 | 受限 | CurrentDir、RemoteHost、SetMark、ReportCellSize、ShellIntegrationVersion、SetUserVar。书签不算执行命令。桌面窗格只在本会话保留最多 64 个 Shell 属性，不写入设置 |
| OSC 7719 | 受限 | 由宿主按会话能力处理私有元数据，不作为普通输出或录制内容 |
| OSC 52 | 受限 | 写入、读取分别授权。空目标或 c 使用剪贴板；p/s 仅在 Linux、FreeBSD 桌面使用主选区，不回退到剪贴板。多目标只处理首个目标 |
| OSC 7501 | 支持 | 按任务 ID 替换状态，子任务继承应用名，清除时包含后代。每个终端最多 256 条；不因切屏或软复位丢失 |
| OSC 9;4 | 支持 | 隐藏、进度、错误、不确定进度、警告。收到有效 7501 后，直到 RIS 才重新接受旧进度 |
| OSC 3008 | 受限 | 维护最多 32 层上下文，重复 start 更新并返回已有层。只用于显示，不决定身份、凭据或连接路由 |
| OSC 66 | 受限 | 指定列宽、整数与分数缩放、水平和垂直对齐。只在扩展单元格保存块信息；每帧最多 4096 字节文本 |
| OSC 5522、CSI ?5522 h/l | 受限 | 桌面前台终端支持文本、MIME 查询及主动粘贴。文本沿用 OSC 52 授权，PNG 读写单独开启。Linux 拒绝写入 PNG，macOS 仅支持单独写入 PNG，Windows 可同时写入文本与 PNG。写入最多 64 MiB，连续 60 秒未接收数据即终止。不支持主选区、任意格式或 tmux 控制模式下跨窗格传输 |
| OSC 7577 | 受限 | 手动新建的本地终端可选开启；只保留最近一次验证过的请求。重启后首次新建本地终端时确认，直接启动程序，不拼接 Shell 脚本 |
| OSC 9、777;notify、99 | 受限 | 桌面提醒默认关闭，设置中搜索“桌面提醒”。只显示本地固定提示；不显示远端内容，不执行按钮、链接、回执或图标请求 |
| DCS q、CSI ?S、?80/1070/8452 h/l | 受限 | Sixel 图像、图形属性、滚动、调色板和光标位置，受图像资源上限约束 |
| APC G | 受限 | Kitty 支持独立的 `a=q,e=…` 功能探测，不占用上传通道。允许旧客户端拆分 Base64 四元组。显式指定或按比例推算的放置行列数上限为 65535 |
| OSC 1337 File / MultipartFile | 受限 | iTerm2 仅显示 inline=1，支持单帧或 FilePart 分片至 FileEnd，尺寸可用单元格、px、百分比或 auto，默认保持比例。图片随网格滚动和裁剪，不写入占位空格，不自动下载文件 |

Kitty 和 iTerm2 的分片上传各自空闲 60 秒后释放未完成数据。图片按主副屏及 DEC 页面定位。超出滚动区域时，单次图像光标推进最多滚动 64 个区域高度。宿主手动清空终端同时释放图片资源；程序发出的清屏指令保留可重新放置的 Kitty 数据。

调色板输入支持 `#RGB` 至每通道四位的十六进制表示、`rgb:`、`rgbi:`、常见颜色名及 gray/grey 0–100，不依赖系统 X11 颜色库。完整协议范围和分片上限见[解析器约定](PARSER_CONTRACT.md)。

OSC 99 只处理标题、正文和完成标志，最多暂存 16 个分片标识，不保存正文。按请求检查焦点和可见性；OSC 9;4 只更新进度，不触发提醒。每个终端五秒内最多转交一次提醒请求。锁定、隐私模式、勿扰、插件发现终端、录制回放和浏览器宿主不发系统通知。

程序状态与上下文由远端自行报告。提示“等待授权”不代表宿主收到授权请求，也不能批准操作。OSC 7577 在本地 PTY 创建时分配独立令牌，验证签名、时间和参数后使用系统钥匙串；远程终端和录制回放不得登记恢复请求。主动关闭窗格会撤销对应记录，退出应用时保留。恢复时按本地终端启动环境的 PATH 解析命令名，确认后使用绝对路径和原始参数启动。

协议参考：[程序状态](https://www.superlogical.com/rex/docs/build/program-status) · [进度条](https://learn.microsoft.com/en-us/windows/terminal/tutorials/progress-bar-sequences) · [上下文](https://uapi-group.org/specifications/specs/osc_context/) · [尺寸通知](https://gist.github.com/rockorager/e695fb2924d36b2bcf1fff4a3704bd83) · [文字尺寸](https://sw.kovidgoyal.net/kitty/text-sizing-protocol/) · [剪贴板](https://sw.kovidgoyal.net/kitty/clipboard/) · [程序恢复](https://www.superlogical.com/rex/docs/build/program-resume)。

实现入口：[解释器](core/src/ansi/) · [屏幕处理](core/src/screen/handler.rs) · [DEC 控制](core/src/screen/dec.rs) · [矩形操作](core/src/screen/dec/area.rs) · [设备报告](core/src/screen/reports.rs) · [按键编码](../oxideterm-gpui-terminal-view/src/input.rs) · [图形处理](../oxideterm-terminal-graphics/src/graphics/)。

### 实测范围

[vttest](https://invisible-island.net/vttest/) 2.7 (20251205)，80×24 本地 PTY，输出送入生产 TerminalParser，设备应答写回 PTY。菜单 6 的设备状态、光标位置、设备属性与终端参数，菜单 7 的 VT52 方框和识别，11 → 1 的 7/8 位切换和保护区，以及 11 → 3 → 6 的矩形填充、重叠复制和边框选择擦除，均对照了应答或网格。菜单 4 和 8 抽查双宽/双高行布局和插入模式。这里验证的是字节、网格与应答，不含字体像素、物理键盘或全部菜单。

补测 11 → 2 → 6 → 2 的三个状态行用例：第 24 行显示主机文字、带 SGR 的样本文字，反向写入后按列读出 `First Second Third Fourth Last word`。11 → 1 → 1 → 1 → 4 收到 `CSI ?20n`，vttest 识别为 UDK 未锁定。该结果仅表示允许定义按键，发送仍需本地确认。11 → 3 → 6 中的 DECCARA、DECRARA 已回放；属性值由网格断言检查。此版 vttest 的页移动菜单尚未实现，跨页复制、显示解耦、缩放及切页归位用原始序列回归测试覆盖。

语义参考：[DEC VT510 编程手册](https://vt100.net/docs/vt510-rm/chapter4.html)、[xterm 控制序列](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html)、[Kitty 键盘协议](https://sw.kovidgoyal.net/kitty/keyboard-protocol/)、[Kitty 指针形状](https://sw.kovidgoyal.net/kitty/pointer-shapes/)、[Kitty 桌面通知](https://sw.kovidgoyal.net/kitty/desktop-notifications/)。
