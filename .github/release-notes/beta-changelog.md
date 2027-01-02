# OxideTerm Native Beta Changelog

Keep the newest beta release entry first. The native package workflow extracts
the section whose heading matches the release version, so older beta entries can
remain in this file.

## 2.7.0-beta.7

### 中文

2.7.0 的第七个 Beta 在 `v2.7.0-beta.6` 的基础上，补齐现代模式工作台顶部 `1px` 边线与活跃标签精准开口、清除停靠侧栏模糊溢出阴影并打通原生毛玻璃下的跨页面通透度，重做外观主题实时预览与主题切换过渡动画，升级展开态命令发送器的行号、每发送器语法高亮、正常编辑器行高及底部弹簧分段动画，并将通知中心筛选、Markdown 预览、编辑光标、AI 对话管理与 Windows 监控探针一并收口，面向 `v2.7.0` 正式版做最后验证。

#### ✨ 本版必看亮点

- **现代模式顶边衔接与全页面毛玻璃通透**：为现代模式工作台补齐 `1px` 顶部边线并在活跃标题栏标签正下方精准开口，移除停靠侧栏与工具栏的模糊溢出黑影，同时让仪表盘、数据库与开始页在原生毛玻璃下保持通透。
- **命令发送器体验升级**：恢复展开态行号栏并支持为每个发送器单独选择语法高亮，修复首发送器行高被压扁及新建发送器外观割裂问题，底部三组分段控件接入弹簧滑动动画，最小展开高度下调至 `180px`。
- **主题实时预览重做与平滑切换动效**：将设置中的主题预览升级为按现代/经典壳层联动的微缩 OxideTerm 窗口，并在主题画廊、选择器与系统外观同步切换时加入平滑过渡动画。
- **通知筛选、Markdown 预览与全局交互收口**：通知中心级别/类型筛选改为下拉菜单，Markdown 代码块与表格滚动条自动避开圆角区域并重塑普通引用/提示框样式，活动会话与连接管理器空态改按黄金分割比排布，同时修复 Windows 监控探针超 `cmd.exe` 命令行长度限制的问题。

#### 🎨 现代外壳、毛玻璃与外观设置

- **工作台顶边 `1px` 边框与活跃标签开口**：为现代模式工作台补齐等宽顶边与圆角描边，在无标签（开始页）和非活跃标签下方保持完整 `1px` 分隔线，在活跃合并标签正下方通过精确 `ContentMask` 留白衔接，半透明毛玻璃下无叠加发暗；同步消除圆角交界细缝并修复引导页外观预览圆角裁切。
- **消除停靠模糊黑影与跨页面毛玻璃通透**：移除停靠侧栏、活动栏、主机工具栏与分屏顶栏上多余的 `backdrop_blur` 溢出黑影；在启用 macOS 原生毛玻璃（无壁纸）时让仪表盘、数据库与开始页保持透明基底，并修复壁纸不透明度为 `0` 时实色页卡片底色异常透明的问题。
- **外观主题预览与切换动效**：重做「设置 → 主题」顶部预览卡片，完整呈现现代合并标签/经典双行顶栏、活动栏、侧边栏与终端/连接/SFTP/新建连接样张；从主题画廊、选择器与系统深浅色同步切换主题时统一接入过渡动画；增强毛玻璃下设置左侧导航分隔线与选中态对比度。
- **通知中心下拉筛选与空态黄金分割**：通知中心的「级别」与「类别」筛选由点击轮换胶囊改为支持键盘导航的下拉选择器；精简活动会话与连接管理器空态（无会话时隐藏底栏零计数条），并按 `1 : 1.618` 上黄金分割比排布垂直留白。

#### ⌨️ 命令发送器、编辑器与 Markdown 预览

- **展开态命令发送器全面升级**：恢复展开态行号栏与当前行高亮，支持为每个发送器单独选择语法高亮语言（默认 `Bash`）；修复首发送器误用终端自然行高倍率（`0.9`）导致文字压扁、以及新建发送器未继承已同步外观的问题；底部的「文本 / Hex」「按行 / 按字符」「当前 / 全部 / 已选 / 分组」分段控件接入弹簧滑动胶囊动效，步进器 `+` / `−` 改为同心圆角避免大圆角悬停露角，展开最小高度由 `260px` 下调至 `180px`。
- **代码编辑器与 IDE 文件树打磨**：文本编辑器输入光标由行高 `78%` 改为 `100%` 撑满整行，与选区及当前行高亮上下齐平；调整 Remote IDE 文件树拖拽热区跨接分隔线并校准滚动条右缘对齐；对齐内置 `JetBrainsMono NF (Subset)` 字体显示名称。
- **Markdown 预览与圆角滚动条**：统一圆角容器内滚动条自动按圆角半径缩进至直边区间（覆盖 Markdown 代码块与表格），修复限宽预览下内容与滚动条重叠、代码块嵌套圆角裁切与页内锚点跳转失效问题；将表格一键复制按钮移至表格外右上角，并将普通引用重做为轻量圆角竖线、提示框（Callout）去硬切竖条。

#### 🤖 OxideSens AI 对话管理与交互细节

- **单条对话删除确认与行内重命名优化**：删除单条 AI 对话前弹出确认框防误删；将对话工作台行内重命名收拢为单行撑满输入框与确认/取消按钮，编辑期间隐藏下方次要操作并防止误触切会话。
- **消息工具栏与免审提示精简**：将用户消息的分支切换器（如 `2/2`）与编辑/删除按钮并入同一行右对齐，去掉免审模式指示器的外框以降低底栏视觉噪音。

#### 🛠️ 弹窗、会话树与 Windows 稳定性修复

- **会话树与设置弹窗修复**：恢复活动会话树悬停快捷操作图标；修复 MCP 与高亮规则编辑弹窗的布局错位及滚动条失效问题。
- **Windows 监控探针与子进程超时修复**：精简 Windows 主机监控 PowerShell 采样脚本的编码体积以保持在 `cmd.exe` 的 8191 字符命令行上限内，并在 Windows 本地命令超时终止时通过 Job Object 清理子进程树避免管道读取挂起。

#### 稳定版前的验证重点

本版本为 `v2.7.0` 正式版前的最终候选 Beta，请重点验证：现代模式工作台顶边与活跃标签在首位/中间/横向滚动/开始页及浅深色毛玻璃下的衔接效果、仪表盘/数据库/开始页在原生毛玻璃下的通透表现、展开态命令发送器的行高/语法高亮切换/分段动画与 `180px` 最小高度、通知中心下拉筛选、Markdown 预览滚动条与锚点跳转，以及 Windows 下的主机监控采样。

### English

The seventh 2.7.0 beta builds on `v2.7.0-beta.6` with a uniform `1px` top rim and active-tab opening on the Modern workbench sheet, docked blur-bleed fixes and native-vibrancy translucency across workspace pages, a redesigned appearance theme preview with animated theme transitions, an upgraded expanded Command Sender with line numbers, per-sender syntax highlighting, proper editor line height, and spring-animated segmented controls, plus notification dropdown filters, Markdown preview and caret polish, AI conversation safeguards, and Windows monitor probe reliability fixes ahead of `v2.7.0` stable.

#### ✨ Key Highlights

- **Modern Sheet Top Rim & Page-Wide Vibrancy**: Added a uniform `1px` top border to the Modern workbench sheet with a precise active-tab opening, removed docked sidebar and rail blur-bleed shadows, and kept Dashboard, Database, and Welcome pages translucent under native vibrancy.
- **Upgraded Command Sender**: Restored line numbers and added per-sender syntax highlighting, fixed the cramped initial editor line height and inconsistent appearance on added sender tabs, animated all three bottom segmented controls with spring-gliding pills, and lowered the minimum expanded height to `180px`.
- **Redesigned Theme Preview & Smooth Transitions**: Replaced the Appearance theme preview with a miniature OxideTerm window tracking Modern/Classic shell chrome, and animated theme switches across the gallery, picker, and system sync.
- **Notification Filters, Markdown Polish & Windows Reliability**: Replaced click-to-cycle notification filter pills with keyboard-navigable dropdowns, inset scrollbars along rounded container edges, refined Markdown quotes/callouts and golden-ratio empty states, and kept Windows monitor probes within the `cmd.exe` command-length limit.

#### 🎨 Modern Shell, Vibrancy & Appearance Settings

- **Modern workbench top rim & active-tab opening**: Painted a uniform `1px` top and navigation-edge border on the Modern sheet so empty start pages and inactive tabs sit cleanly below a crisp hairline while merged active titlebar tabs open cleanly into the sheet via exact `ContentMask` regions without translucent double-darkening; eliminated sub-pixel rounded corner seams and fixed rounded clipping in the onboarding appearance preview.
- **Docked blur-bleed removal & native-vibrancy pages**: Removed redundant `backdrop_blur` passes on docked sidebars, activity rails, Host Tools, and split headers that bled dark shadow bands across adjacent panels; enabled translucent page surfaces for Dashboard, Database, and Welcome views under macOS native vibrancy without wallpaper, and kept card surfaces opaque on solid pages when wallpaper opacity is zero.
- **Theme preview & animated transitions**: Redesigned the Settings → Theme preview as a live miniature OxideTerm window with Modern merged tabs or Classic dual rows, activity rail, sidebar, and Terminal/Connections/SFTP/New Connection samples; animated theme transitions from the gallery, picker, and system appearance sync; strengthened Settings nav dividers and active pill borders on light glass themes.
- **Notification dropdowns & golden-ratio empty states**: Replaced cycling Severity and Kind filter pills in the Notification Center with dropdown selectors supporting keyboard navigation; simplified Active Sessions and Connection Manager empty states, hid the zero-count footer when no sessions exist, and positioned empty states at the upper `1 : 1.618` golden ratio.

#### ⌨️ Command Sender, Editor & Markdown Preview

- **Expanded Command Sender overhaul**: Restored gutter line numbers and current-line highlighting, and added a per-sender syntax language selector (defaulting to `Bash`) mounted at the select overlay priority layer; fixed the first sender inheriting raw terminal line height (`0.9`) and added sender tabs diverging in font, line height, and translucency; wired the Mode, Pacing, and Target Scope segmented controls to OxideTerm's spring-gliding indicator, rounded stepper `+` / `−` end caps concentrically so hover fills stay inside pill borders at any clip depth, and lowered `TERMINAL_SENDER_MIN_HEIGHT` from `260px` to `180px`.
- **Editor caret & Remote IDE tree polish**: Extended the text editor caret from `78%` to full `100%` line height to align flush with selection and current-line highlights; straddled the Remote IDE tree resize hotzone across the seam and aligned the file-tree scrollbar; aligned the bundled `JetBrainsMono NF (Subset)` display label.
- **Markdown preview & rounded scrollbar insets**: Automatically inset horizontal and vertical scrollbar tracks past rounded container corners (including Markdown code blocks and tables), fixed scrollbar overlap inside max-width previews, nested rounded clipping on code blocks, and broken in-document anchor jumps; moved the table copy button outside the top-right corner of the table, and redesigned plain blockquotes as lightweight rounded accent bars alongside cleaner callout cards.

#### 🤖 OxideSens AI Conversation Management & Controls

- **Single-conversation delete confirmation & inline rename**: Added a confirmation dialog before deleting an individual AI conversation; refined inline conversation renaming in the workbench into a single full-width input row with confirm/cancel controls while hiding secondary row actions and preventing accidental conversation switches.
- **Compact message actions & quieter bypass indicator**: Moved the user message branch switcher (e.g. `2/2`) onto the same row as Edit/Delete on the right, and removed the boxed frame from the Bypass safety mode indicator.

#### 🛠️ Modals, Session Tree & Windows Reliability Fixes

- **Session tree & settings modal fixes**: Restored hover quick-action icons in the Active Sessions tree, and fixed layout clipping and missing scrolling in MCP and highlight rule modals.
- **Windows monitor probe & subprocess timeout**: Trimmed the encoded Windows Host Monitor PowerShell probe to stay under `cmd.exe`'s 8,191-character command limit, and terminated timed-out Windows local-shell subprocess trees via Job Objects without blocking on inherited pipe handles.

#### What to test before stable

As a final candidate beta before `v2.7.0` stable, please verify the Modern workbench top rim and active-tab junction (leading, middle, scrolled tabs, Start page, and light/dark glass), Dashboard/Database/Welcome translucency under native vibrancy, expanded Command Sender line height, per-sender syntax highlighting, segmented animations, and `180px` minimum height, Notification Center dropdown filters, Markdown preview scrollbars and anchor jumps, and Windows Host Monitor sampling.

## 2.7.0-beta.6

### 中文

2.7.0 的第六个 Beta 在 `v2.7.0-beta.5` 的基础上，上线启动工作区布局恢复与「全部重连」、WindTerm 加密配置导入、可开关的终端命令大纲与 AI 对话工作台/大纲、OxideSens 多轮思考行动统一过程折叠条、插件声明式 UI 2.0、多路复用器按远端用户 sudo 切换、跨平台透明工作区与毛玻璃门控，以及 Host Tools 核心探针有界流式采集与全界面排版/字体/弹窗打磨，面向最终稳定版收口。

#### ✨ 本版必看亮点

- **工作区启动恢复与 WindTerm 凭据迁移**：退出与布局变更时自动持久化非敏感标签与分屏布局并支持启动按需/自动重连及活动会话栏「全部重连」（[#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)）；WindTerm 导入器支持 PBKDF2-HMAC-SHA3-512 + AES-256-CBC 解密已保存的 SSH 凭据。
- **AI 对话工作台、多轮过程折叠条与双大纲**：新增完整 AI 对话管理工作台与可开关的对话/终端命令大纲导轨，将多轮 Agent 思考、过渡说明与工具调用统一收拢进单个可折叠过程条，并为流式输入新增低功耗空心游走流光边框。
- **插件声明式 UI 2.0 与多路复用器 sudo 切换**：为插件开放复杂排版、菜单、浮层与原生图表能力；Tmux / Zellij / Herdr 支持按远端用户通过 sudo 切换会话（PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)）。
- **Host Tools P0 有界流式采集**：重构端口、服务、日志、Docker 与 RPM 软件包远端探针为纯 POSIX 流式采集并暴露 `truncated` 状态，避免大表主机触发输出上限导致面板加载失败。
- **跨平台毛玻璃、74 套内置主题与全局 UI 收口**：将透明工作区与毛玻璃门控扩展到 Windows / Linux 与 macOS 连接弹窗（PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)），内置主题扩充至 74 套，并统一 UI 字体、IDE 透明度、确认弹窗、监控侧栏与 Markdown 预览交互（PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)）。

#### 🤖 OxideSens AI 工作台、大纲与多轮过程折叠

- **AI 对话工作台与对话大纲**：新增对话管理工作台，支持标题与消息正文全文检索、按当前主机 / 进行中 / 已归档筛选以及批量归档与删除，行悬停操作收拢至右下角；新增可在设置中开关的对话大纲导轨与悬停浮层。
- **多轮 Agent 思考与行动统一收拢**：将最终回复前的多轮思考、工具调用与中间过渡说明合并进同一个可折叠工作过程条；运行中单行实时显示当前动作与步数（仅审批、选择或报错时自动展开），完成后默认折叠并展示工具汇总与耗时，展开后以发丝线时间轴弱化呈现过程与过渡注记。
- **对话流与流式输入框打磨**：轻量化窄侧栏 Markdown 发丝线表格与单行吸顶问题条，为输入框设置 `180px` 最大高度与内部滚动条，并为生成中/待审批状态新增低功耗空心路径流光描边（壁纸与毛玻璃下无底色溢出，空闲与失焦零帧重绘）。

#### 🖥️ 终端、搜索、会话与工作区恢复

- **终端命令大纲（`oxideterm-terminal-lens`）**：新增命令解析与结构化大纲模块，在终端右上角提供可开关的命令大纲导轨与悬停跳转浮层；同步修复命令折叠与长行视图下的真实物理行号保留问题。
- **启动工作区布局恢复与「全部重连」**：原子保存标签顺序、分屏树比例、活跃标签、环境色、本地 CWD 与连接引用（不含凭据）至 `workspaces/last_layout.json`，在「设置 → 通用 → 启动」支持关闭 / 仅恢复布局（默认） / 恢复并自动重连（跳过需交互认证主机），并在活动会话栏新增「全部重连」按钮（[#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)）；精简退出、重启与关闭 SSH 确认文案。
- **受限高级正则（`fancy-regex`）**：为 SSH 登录前文匹配、桌面端终端搜索与共享编辑器查找替换按线性优先策略接入有界环视断言与反向引用（带回溯、输入与时间预算熔断），同时保持触发器、实时提示符与高亮为纯线性引擎（[#1061](https://github.com/AnalyseDeCircuit/oxideterm/issues/1061)）。
- **WindTerm 加密凭据导入**：支持直接选择 WindTerm 配置目录或 `user.sessions` + `user.config`，解密主密码或无主密码保护的 SSH 用户名、密码与私钥口令，未填主密码时可跳过凭据仅导入主机。

#### 🔧 主机工具、多路复用器与插件生态

- **多路复用器按远端用户 sudo 切换**：Tmux、Zellij 与 Herdr 面板支持在顶栏按远端用户切换并安全缓存/解锁 sudo 凭据，保持 AI 访问范围仍限定于登录用户，并统一三标签页的连续滑动切换动效（PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)）。
- **P0 远端探针有界流式采集**：Ports（监听与已建立连接分预算隔离）、Services（`systemctl show` 按 64 个分批并按完整记录落盘）、Logs（按完整 JSON 行边界截断并跳过单条超大对象）、Docker（保留 `sudo -n` 重试并按 50 个分批 `inspect`）与 Packages（RPM `check-update` 流式读取并保留退出码与脱敏错误分类）全部改用纯 POSIX 流式采集与 `truncated` 标记，不再把大输出先缓存进 shell 变量，始终闭合节尾标记。
- **插件声明式 UI 2.0 与本地安装修复**：插件声明式 UI 升级支持复杂布局、菜单、浮层与原生图表控件；修复本地 ZIP 插件安装自我阻塞的问题。

#### 🎨 跨平台毛玻璃、主题与全局界面收口

- **跨平台透明工作区与毛玻璃门控**：让 macOS 连接弹窗正确遵循毛玻璃材质并按各平台渲染能力门控玻璃偏好（PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)），同步为 Windows 与 Linux 启用透明工作区并确保壁纸优先级与恢复标签分隔线配色一致；全量补齐 Modern 浮层与卡片的 `.clip_rounded()` 裁切。
- **主题库扩充至 74 套**：新增 7 款东方小数点格斗作主题并精修内置主题命名；均匀柔和化深色、OLED 与浅色主题下的非活动分屏降亮效果。
- **字体、Markdown、IDE 与面板细节精修**：
  - 移除主题默认与 IDE、菜单、弹窗及表单中硬编码的 `"SF Pro Text"`，统一改用 `.SystemUIFont` 并继承用户 UI 字体设置；统一 IDE 壁纸不透明度层级并修复文件树长文件名截断与滚动条压字。
  - 知识库、Remote IDE 与 SFTP 的 Markdown 预览统一启用 `1120px` 居中阅读限宽，修复 SFTP 渲染预览视口无法收缩滚动的问题（PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)），并为渲染后的 Markdown 表格新增悬停一键复制（GFM 格式）。
  - 统一剩余 AI 提供商与 SFTP 确认弹窗到现代弹窗体系，移除 AI 提供商设置嵌套双滚动条并精修展开卡片内区；将主机监控侧栏改为通栏发丝线分段与去套娃图表框以融入磨砂侧栏；补齐会话树悬浮快捷按钮 tooltip；修复经典模式标签范围选择器居中、Modern Zen 模式顶栏对齐、连接弹窗插件状态入口移至底栏，以及本地/SFTP 面包屑末尾目录名不再被 `120px` 截断。
  - 修复 Loong64 平台发布构建的 PLT 分支溢出问题。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @rarnu：使 macOS 连接弹窗及跨平台毛玻璃偏好遵循渲染器支持（PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)），实现主机多路复用器按远端用户通过 sudo 切换会话（PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)），以及修复 SFTP 渲染 Markdown 预览无法滚动的问题（PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)）。

#### 稳定版前的验证重点

本版本为 `v2.7.0` 正式版前的最终候选 Beta，请重点验证：启动布局恢复与「全部重连」、大连接数/多服务主机下的 Ports / Services / Logs / Docker / RPM 面板加载、OxideSens 多轮工具调用的统一折叠与流式输入边框、通栏发丝线主机监控侧栏、多路复用器 sudo 切换、SFTP/知识库/IDE Markdown 预览滚动与表格复制，以及 Windows / Linux / macOS 下的字体与透明工作区表现。

### English

The sixth 2.7.0 beta builds on `v2.7.0-beta.5` with startup workspace layout restore and Reconnect All, encrypted WindTerm profile import, toggleable terminal command and AI conversation outlines, a unified collapsible worklog for multi-round OxideSens agent turns, Plugin Declarative UI 2.0, remote-user sudo switching in host multiplexers, cross-platform translucent workspaces, bounded streaming capture across P0 Host Tools probes, and final UI/typography polish ahead of stable.

#### ✨ Key Highlights

- **Startup Layout Restore & WindTerm Credential Import**: Persists non-sensitive tab and split layouts on exit with on-demand or automatic reconnect plus a Reconnect All action in Active Sessions ([#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)), and decrypts WindTerm SSH credentials with PBKDF2-HMAC-SHA3-512 + AES-256-CBC.
- **AI Conversation Workbench, Unified Turn Worklog & Dual Outlines**: Adds a searchable AI conversation manager, toggleable conversation and terminal command outlines, a single collapsible worklog for multi-round agent thinking and tool calls, and a low-power hollow streaming composer rim.
- **Plugin Declarative UI 2.0 & Multiplexer Sudo Switching**: Expands plugin UI with rich layouts, menus, overlays, and native charts, and lets Tmux, Zellij, and Herdr switch sessions by remote user via sudo (PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)).
- **Bounded Streaming Capture for P0 Host Tools**: Streams Ports, Services, Logs, Docker, and RPM Package probes in POSIX `/bin/sh` + `awk` without unbounded shell-variable buffering and reports explicit `truncated` status so large hosts no longer fail with output-limit errors.
- **Cross-Platform Glass, 74 Built-In Themes & Final UI Polish**: Extends translucent workspaces and renderer-gated glass support to Windows, Linux, and macOS connection dialogs (PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)), brings built-in themes to 74, and polishes system UI typography, IDE translucency, modals, Host Monitor, and Markdown previews (PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)).

#### 🤖 OxideSens AI Workbench, Outlines & Unified Worklog

- **Conversation workbench & outline**: Added a full conversation manager with title and message search, Current Host / Active / Archived filters, bulk archive and delete, bottom-right row hover actions, and a toggleable conversation outline rail and hover popover.
- **Unified multi-round agent worklog**: Coalesced multi-round thinking, tool calls, and interim agent narration before the final answer into a single collapsible worklog tray; while streaming, the header shows the live tool name and step count (auto-expanding only for approvals, questions, or errors), settles into a collapsed summary with cumulative duration on completion, and renders expanded steps along a hairline timeline with muted interim notes.
- **Transcript & composer refinements**: Lightened narrow-sidebar Markdown tables with hairline borders, tightened the sticky prompt bar, bounded the composer height to `180px` with internal scrolling, and added a hollow path-stroked streaming border that stays wallpaper-safe and zero-frame idle.

#### 🖥️ Terminal, Search, Sessions & Workspace Restore

- **Terminal command outline (`oxideterm-terminal-lens`)**: Added a structured command parser and toggleable top-right command outline rail with hover jump popover; preserved physical line numbers across command folding and Long-Line View.
- **Startup workspace layout restore & Reconnect All**: Atomically saves non-sensitive tab order, split ratios, active tab, environment colors, local working directories, and connection references to `workspaces/last_layout.json` with configurable startup modes (Off / Restore layout only [default] / Restore and reconnect, skipping interactive-auth hosts), plus a Reconnect All button in Active Sessions ([#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)); tightened quit, restart, and SSH close confirmation copy.
- **Bounded advanced regex (`fancy-regex`)**: Enabled linear-first lookarounds and backreferences with backtracking, input, and time budgets for SSH login history matching, desktop terminal search, and shared editor find/replace while keeping triggers, live prompts, and highlights strictly linear ([#1061](https://github.com/AnalyseDeCircuit/oxideterm/issues/1061)).
- **WindTerm profile decryption**: Imported WindTerm directories or `user.sessions` + `user.config` with master-password or passwordless decryption of saved SSH usernames, passwords, and key passphrases (with optional host-only import when skipping the master password).

#### 🔧 Host Tools, Multiplexers & Plugin Ecosystem

- **Remote-user multiplexer switching with sudo**: Enabled switching Tmux, Zellij, and Herdr inventories by remote user with cached/unlockable sudo credentials while keeping AI scoped to the login user, and unified smooth tab sliding across all three multiplexer tabs (PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)).
- **P0 bounded streaming remote probes**: Replaced unbounded shell-variable buffering across Ports (separate listening and established budgets), Services (64-unit `systemctl show` batches with complete-record flushing), Logs (complete JSON-line boundaries skipping oversized objects), Docker (50-ID `inspect` batches preserving `sudo -n` retry), and Packages (streaming RPM `check-update` preserving exit codes and sanitized failure categories), ensuring closing section markers always survive and exposing `truncated: bool` on snapshots.
- **Plugin Declarative UI 2.0 & local install fix**: Added multi-pane layouts, menus, overlays, and native charts to plugin declarative UI, and fixed local ZIP plugin installs blocking themselves.

#### 🎨 Cross-Platform Glass, Themes & Workspace Polish

- **Cross-platform translucent workspaces & glass gating**: Made macOS connection dialogs respect frosted-glass material and gated glass preferences by platform renderer support (PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)), enabled translucent workspaces on Windows and Linux with proper wallpaper precedence and restored-tab divider resolution, and applied `.clip_rounded()` consistently across Modern overlays and cards.
- **74 built-in themes & split dimming**: Added 7 Touhou decimal-entry themes and refined curated theme names (74 built-in palettes total), and smoothed inactive split-pane dimming evenly across dark, OLED, and light themes.
- **Typography, Markdown, IDE & panel polish**:
  - Replaced hardcoded `"SF Pro Text"` across themes, IDE, menus, dialogs, and forms with `.SystemUIFont` inheriting workspace UI font settings; unified IDE wallpaper translucency and fixed file-tree truncation and scrollbar clearance.
  - Applied a centered `1120px` reading width across Knowledge, Remote IDE, and SFTP Markdown previews, restored scrolling in SFTP rendered Markdown previews (PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)), and added a hover one-click GFM copy button on rendered Markdown tables.
  - Unified remaining AI provider and SFTP confirm dialogs to the modern dialog shell, removed double scrollbars in AI Provider settings, refined Host Monitor to flush hairline sections without card-in-card chart boxes, restored tooltips on session tree hover actions, centered the Classic tab scope picker, aligned Modern Zen top bar chrome, moved ready plugin badges to the connection modal footer, and uncapped active breadcrumb segment width in File Manager and SFTP.
  - Fixed Loong64 release build PLT branch overflow.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @rarnu: Made macOS connection dialogs and cross-platform glass preferences follow renderer support (PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)), added remote-user sudo session switching for Host Tools multiplexers (PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)), and restored scrolling in SFTP rendered Markdown previews (PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)).

#### What to test before stable

As the final candidate beta before `v2.7.0` stable, please verify startup layout restore and Reconnect All, Ports / Services / Logs / Docker / RPM panels on large hosts, the unified collapsible worklog and streaming rim in OxideSens AI, the flush hairline Host Monitor sidebar, multiplexer sudo switching, SFTP/Knowledge/IDE Markdown preview scrolling and table copy, and UI typography and translucent workspaces on Windows, Linux, and macOS.

## 2.7.0-beta.5

### 中文

2.7.0 的第五个 Beta 在 `v2.7.0-beta.4` 的基础上，将完整原生数据库工作台开放给插件并内置本地与 SFTP 的 SQLite 只读预览，在终端内联建议弹层和底部命令栏接入快捷命令，重塑 macOS 原生窗口模糊与跨页面毛玻璃透明度预算，新增 35 款内置配色主题并重调 `Spring Rice` 等主题，同时补齐右侧主机工具自由分组与隐藏、行号/时间戳视口自适应、端口转发界面打磨与多项 SFTP/列表性能优化。

#### ✨ 本版必看亮点

- **数据库工作台全面开放给插件**：抽离通用数据库引擎抽象与插件 `db.*` 工作台协议（含宿主 SSH 隧道桥接），本地与 SFTP 的 SQLite 预览直接走内置只读工作台。
- **终端建议栏接入快捷命令与视口自适应边栏**：终端光标下建议弹层与底部命令栏均可检索快捷命令且统一只填入不执行，开启行号/时间戳自动在视口内扣减列宽不再溢出。
- **macOS 原生毛玻璃重塑**：改用透明窗口与系统级窗口模糊半径，并将模糊强度与不透明度预算统一覆盖终端、设置、文件管理、首页、云同步与知识库等主界面（PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)、PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)）。
- **主题库大幅扩充与界面精修**：新增 35 款内置配色主题（内置总数增至 68 款）与图库分类筛选，支持右侧主机工具完全隐藏与自由分组，全面美化端口转发与远程监听端口表格。

#### 🗄️ 数据库工作台与插件协议

- **通用数据库工作台架构与插件协议**：提取无引擎依赖的 `oxideterm-db-core` 并演进出通用的 `oxideterm-gpui-database` 工作台，支持声明 `workbench: "database"` 的原生插件通过标准 `db.*` 协议直接复用对象树、虚拟化 DataGrid、SQL 编辑器、单元格检查器与图表等原生界面，并由宿主接管 SSH 跳板隧道生命周期。
- **内置 SQLite 只读文件预览**：本地文件管理器与 SFTP 预览 `.sqlite` / `.db` 文件时直接打开内置只读数据库工作台，SFTP 路径保留安全临时快照与 WAL 一致性校验，不再提示单独安装 SQLite Preview 插件。

#### 🖥️ 终端、快捷命令与会话

- **快捷命令接入双建议栏**：终端光标下的内联建议弹层与底部命令栏自动建议菜单均支持按名称和正文匹配当前窗格可用的快捷命令；单行快捷命令无论点击或回车均仅填入不自动执行（防止误触），带参数/模板占位符或多行快捷命令分别拉起参数填写弹窗或填入底部命令栏编辑。
- **行号/时间戳视口自适应与编辑器风格高亮**：开启终端行号或时间戳时自动在当前视口内扣减边栏宽度并重排终端列数，横向滚动严格保留给长行视图；选中终端文本或移动光标时行号高亮与文本编辑器保持一致。
- **全屏 TUI 焦点交接与清屏修复**：全屏 TUI 的终端焦点交接改为基于 DEC 私有备用屏模式（`?1049h` / `?47h` / `?1047h`）自动判断，不再依赖硬编码命令列表；修复清空缓冲区后复用提示符行遗留幽灵命令标记的问题，并在重排后保留完整历史命令恢复（PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)）。
- **本地终端与快捷命令增强**：本地终端配置支持自定义可执行文件路径与启动参数；快捷命令面板搜索支持跨全部分类匹配并优先展示当前分类结果；所有类型活跃会话的右键菜单统一新增「断开并移除会话」。

#### 🎨 主题、macOS 毛玻璃与动效

- **macOS 原生窗口模糊与跨页透明度预算**：macOS 窗口模糊背景改为透明 `NSWindow` 配合 `CGSSetWindowBackgroundBlurRadius`，使模糊强度滑块实时映射到真实模糊半径并修正中文字段「不透明度」文案（PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)）；主界面各页面与终端共享统一的毛玻璃透明度预算，避免多层叠底发黑或额外全屏模糊开销（PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)）。
- **35 款新内置主题与图库升级**：新增 8 套配套浅色主题、5 套矿物/瓷器浅色主题、21 套氛围明暗主题以及 `Baka`（琪露诺），内置主题总数达到 68 款；主题图库新增「经典 / 矿物 / 意境」分类筛选并优化深浅色双方案切换体验；重新设计 `Spring Rice`（明日方舟·黍）与 `Lunar Sea` 配色，提升亮底对比度与光标辨识度。
- **Markdown 排版、锁屏与动效精调**：Markdown 渲染改用系统 UI 字体并保留回退字体字重样式，解决 Windows 下局部字符粘连问题；Modern UI 锁屏新增光学玻璃徽章锁具外观；动效系统拆分透明度与空间物理弹簧轨迹、优化分段胶囊滑行并收紧默认时长以兼顾利落手感。

#### 🧭 工作区、主机工具与端口转发

- **主机工具自由分组与完全隐藏**：设置中支持完全隐藏右侧任意主机工具并自由创建、编排自定义分组（解决 [#1074](https://github.com/AnalyseDeCircuit/oxideterm/issues/1074)）。
- **端口转发与界面细节打磨**：重构「端口转发」与「远程监听端口」表格排版，修复类型徽章拉满整列、卡片底部多余空白与圆角裁切问题，优化列宽、等宽数字、状态流量胶囊与窄画布折行；命令面板展示已保存连接的类型徽章与协议图标，连接弹窗协议分页切换器移至右上角标题栏；知识库设置并入 AI 设置页，移除旧版 2.0 迁移提示弹窗；同步优化高亮弹窗、法律说明弹窗、非活动窗格暗化、括号匹配与 SQLite 视图滚动裁切。

#### 📁 文件管理、SFTP、修复与性能

- **可配置预览大小上限与本地文件栏增强**：SFTP 与本地文件管理器的预览体积上限均改为用户可配置（1–512 MB，默认 10 MB），同步增强本地文件管理器内部侧边栏并修复压缩包预览排版错位。
- **后台化与渲染性能优化**：SFTP 文件操作与差异计算移至后台线程并精简选择与传输队列；复用快捷命令、命令面板与主机工具的列表检索数据，优化 i18n 词条借用与插值性能。
- **连接与系统监控修复**：修复 SSH 验证凭据在绑定对应传输前未能持久化的问题；修复 Linux 软件包监控遗漏已安装包并强制 `LC_ALL=C` 以规避 `apt` 本地化输出解析异常。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：修复终端清空缓冲区后复用的提示符行遗留幽灵命令标记的问题，并补齐历史命令恢复与回归测试（PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)）。
- @rarnu：实现 macOS 原生窗口模糊半径与模糊强度控制，并将统一的毛玻璃不透明度预算覆盖至终端及各主功能页面（PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)、PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)）。

#### 稳定版前的验证重点

请重点验证 macOS 窗口模糊与各页面毛玻璃质感、终端快捷命令建议填入与行号/时间戳视口重排、主机工具自定义分组与隐藏、本地/SFTP SQLite 内置预览与自定义预览上限，以及端口转发新表格与新内置主题在不同主题/缩放下的表现。

### English

The fifth 2.7.0 beta builds on `v2.7.0-beta.4` by opening the full native database workbench to plugins and routing local/SFTP SQLite previews through the built-in read-only workbench, surfacing quick commands in both terminal autosuggest and command-bar menus, reworking macOS native window vibrancy and cross-page frosted glass budgets, expanding built-in themes by 35 palettes including a redesigned `Spring Rice`, and adding customizable Host Tool groups, viewport-fit terminal gutters, polished Port Forwarding tables, and SFTP/UI performance improvements.

#### ✨ Key Highlights

- **Open Database Workbench for Plugins**: Extracted the engine-agnostic database core and `db.*` plugin workbench protocol (with host-managed SSH tunneling), and routed local and SFTP SQLite previews straight to the built-in read-only workbench.
- **Quick Commands in Suggestions & Viewport-Fit Gutters**: Surfaced quick commands in both the inline terminal autosuggest popup and bottom command bar (always filling without auto-running), and fitted line-number and timestamp gutters inside the viewport width without horizontal overflow.
- **Native macOS Vibrancy & Frosted Glass**: Switched macOS window blur to a transparent `NSWindow` with native blur radius control and unified the frosted-glass opacity budget across terminal, settings, file manager, welcome, cloud sync, and knowledge pages (PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076), PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)).
- **35 New Built-In Themes & Workspace Polish**: Expanded the theme library to 68 built-in palettes with new collection filters, added free Host Tool grouping and full hiding, and redesigned the Port Forwarding and Remote Listening Ports tables.

#### 🗄️ Database Workbench & Plugin Protocol

- **Generic database workbench & `db.*` plugin protocol**: Extracted `oxideterm-db-core` and evolved `oxideterm-gpui-sqlite` into `oxideterm-gpui-database`, allowing native plugins declaring `workbench: "database"` to reuse the native object tree, virtualized DataGrid, SQL editor, cell inspector, and charts while the host manages SSH jump-host tunnels.
- **Built-in read-only SQLite previews**: Local file manager and SFTP `.sqlite` / `.db` previews now open directly in the built-in read-only database workbench (preserving SFTP safe snapshots and WAL consistency checks) without prompting to install the SQLite Preview plugin.

#### 🖥️ Terminal, Quick Commands & Sessions

- **Quick commands in both suggestion menus**: Inline terminal autosuggest and bottom command-bar automatic suggestions now match available quick commands by name and body; plain single-line items fill without executing on click or Enter to avoid accidental runs, while parameterized/templated or multi-line items open the parameter dialog or expanded command sender.
- **Viewport-fit gutters & editor-style line numbers**: Enabling terminal line numbers or timestamps deducts gutter width from the viewport and reflows columns so horizontal scrolling stays reserved for Long-Line View; active-row and selection line-number highlights now match the text editor.
- **DEC alternate-screen focus handoff & clear-buffer fix**: Full-screen TUI focus handoff now follows DEC private alternate-screen modes instead of a hardcoded command list; fixed ghost command marks left behind when a shell reuses a retained prompt after clearing the buffer (PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)).
- **Local terminal profiles, quick-command search & session actions**: Local terminal profiles now accept custom executables and startup arguments; quick-command search spans all categories while prioritizing the active category; added Disconnect & Remove across all live session types.

#### 🎨 Themes, macOS Frosted Glass & Motion

- **macOS native blur & cross-page glass budget**: Replaced fixed `NSVisualEffectView` materials on macOS with a transparent `NSWindow` and `CGSSetWindowBackgroundBlurRadius` scaled by the blur strength slider while fixing Chinese opacity labels (PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)), and extended a single shared frosted-glass opacity budget across terminal panes and main workspace pages (PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)).
- **35 new built-in themes & gallery upgrades**: Added 8 paired light themes, 5 mineral/ceramic light themes, 21 atmospheric themes, and `Baka` (68 built-in themes total) with Classic, Mineral, and Poetic gallery filters and improved dual light/dark slot cards; redesigned `Spring Rice` (Shu / Arknights) and `Lunar Sea` for stronger contrast and cursor legibility.
- **Markdown typography, lock screen & motion tuning**: Switched Markdown prose to the system UI font while preserving fallback weight styles to fix Windows glyph spacing issues; added an optical glass medallion padlock style for Modern UI lock screens; split opacity and spatial spring tracks with snappier default durations.

#### 🧭 Workspace, Host Tools & Port Forwarding

- **Custom Host Tool groups & full hiding**: Users can now hide any right-rail Host Tool completely and organize tools into custom groups (resolves [#1074](https://github.com/AnalyseDeCircuit/oxideterm/issues/1074)).
- **Port Forwarding table & workspace polish**: Redesigned the Port Forwarding and Remote Listening Ports tables to fix stretched type badges, bottom card gaps, and rounded clipping while improving column balance, tabular metrics, status pills, and narrow-width wrapping; added connection type badges and protocol icons to Command Palette; moved the connection studio protocol pager to the top-right header; merged Knowledge settings into AI and removed the legacy 2.0 migration dialog; polished highlight and legal modals, inactive pane dimming, bracket matching, and SQLite scroll clipping.

#### 📁 File Manager, SFTP, Fixes & Performance

- **Configurable preview limits & local sidebar**: Made SFTP and local file preview size limits user-configurable (1–512 MB, default 10 MB), enhanced the local file manager sidebar, and fixed archive preview layout alignment.
- **Background offloading & UI list reuse**: Offloaded SFTP file and diff work while streamlining selection and transfer queues; reused list and search state across Quick Commands, Command Palette, and Host Tools, and reduced i18n lookup and interpolation overhead.
- **Connection & monitor fixes**: Persisted verified SSH credentials after binding the matching transport attempt; included installed Linux packages in package monitoring and forced `LC_ALL=C` for `apt` parsing.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: Prevented ghost command marks after clearing the terminal buffer and preserved wrapped-command history recovery with regression tests (PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)).
- @rarnu: Implemented native macOS window vibrancy and blur strength scaling, and extended the shared frosted-glass opacity budget across terminal and main workspace pages (PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076), PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)).

#### What to test before stable

Please verify macOS window blur and cross-page frosted glass rendering, quick-command suggestions and viewport-fit line-number/timestamp gutters in the terminal, custom Host Tool grouping and hiding, built-in local/SFTP SQLite previews with configurable size limits, and the refreshed Port Forwarding tables and new built-in themes across display scales.

## 2.7.0-beta.4

### 中文

#### ✨ 本版必看亮点

- **主题图库** 可以分别预览应用与终端的配色，直接点色块调整颜色。
- **命令折叠** 在未配置 Shell 集成的本地和 SSH 终端也可选用命令边界推断（PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)）。
- **SQLite 数据查看器** 可以预览图片、格式化 JSON，并查看原始字节。
- **远程桌面** 可以为每个连接保存启动分辨率。

#### 主题与字体

- 设置新增「主题」页，可按浅色、深色或自定义筛选缩略图。终端可以跟随应用主题，也可以单独选择配色。创建、导入和导出主题的入口集中在图库中。
- 主题编辑器、高亮规则和快速命令分类图标支持可视化选色，可拖动调整色相、饱和度和明度，也可选择预设色。
- 字体菜单分组显示内置字体与系统字体，支持按名称搜索和自定义字体栈。内置 JetBrains Mono 从 `JetBrainsMono NFM` 换为 `JetBrainsMono NF`。Meslo 不再随包提供，使用该字体的用户请在系统中安装并重新选择。

#### 终端与会话

- 命令边界推断默认关闭。开启后，本地和 SSH 终端会根据输入、回显与提示符估计命令范围，可点击左侧引导线折叠或展开输出。复杂提示符可能导致误判，内置 tmux 会话不启用推断（PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)）。
- 修复了多字节字符和控制序列跨多次读取时的解析问题。切换编码时会先处理旧编码的剩余数据，终端退出时也会处理末尾输出。
- 修复了 tmux 透传中断时可能误读后续内容的问题，避免将控制字符串内的标记当作新的握手。

#### SQLite 与工作区

- 单元格详情支持格式化 JSON、十六进制与 ASCII 对照、常见图片预览，并将可识别的秒级或毫秒级 Unix 时间戳显示为 UTC 时间。
- ER 图新增小地图，支持触控板双指平移和捏合缩放。柱状图将横轴标签移到独立行，窄列下更易读。
- 远程桌面可选择自动适应窗口，或从 1280×720 到 3840×2160 的五档预设中选择启动分辨率。使用所有本地显示器时会忽略该预设。
- 重启应用和退出安装更新时，确认框会明确说明操作及其对活动会话的影响。文本框获得焦点时，复制、剪切和粘贴快捷键优先作用于文本框。

#### 👥 贡献者

- 感谢 @BilityLeu 为未配置 Shell 集成的终端加入命令边界推断，并完善命令范围显示与折叠交互（PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)）。

#### 稳定版前的验证重点

请重点试用自定义提示符下的命令折叠、切换字体后的图标对齐，以及远程桌面重连时的分辨率。反馈推断错误时，请注明 Shell 类型和提示符样式。

### English

#### ✨ Key Highlights

- **Themes gallery** added separate app and terminal previews with clickable color swatches.
- **Command folding** gained optional boundary detection in local and SSH terminals without shell integration (PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)).
- **SQLite’s cell inspector** gained image previews, formatted JSON and a raw byte view.
- **Remote desktop** added a startup resolution setting for each connection.

#### Themes and fonts

- The new Themes page groups previews by light, dark and custom themes. The terminal can follow the app theme or use its own palette. The gallery also brings together theme creation, import and export.
- The theme editor, highlight rules and quick command category icons gained a visual picker with hue, saturation and brightness controls and preset colors.
- Font menus now group built-in and system fonts, support searching by name and accept custom font stacks. The bundled JetBrains Mono family changed from `JetBrainsMono NFM` to `JetBrainsMono NF`. Meslo is no longer bundled. To keep using it, install it on your system and select it again.

#### Terminal and sessions

- Command boundary inference is off by default. When enabled, local and SSH terminals use input, echo and prompts to estimate command ranges. Click a guide on the left to fold or expand output. Complex prompts can produce incorrect matches. Built-in tmux sessions skip inference (PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)).
- Fixed parsing of multibyte characters and control sequences split across reads. The terminal now processes pending bytes before switching encodings and flushes final output when a session ends.
- Fixed handling of interrupted tmux passthrough sequences so markers inside control strings no longer start a new handshake.

#### SQLite and workspace

- The cell inspector now formats JSON, shows hexadecimal bytes alongside ASCII, previews common image formats and displays recognized Unix timestamps in seconds or milliseconds as UTC dates.
- ER diagrams gained a minimap, two-finger trackpad panning and pinch zoom. Bar charts now place horizontal axis labels on a separate row to keep them readable in narrow columns.
- Remote desktop connections can fit the window automatically or start at one of five presets from 1280×720 to 3840×2160. Using all local displays overrides the preset.
- Restart and update confirmations now explain what will happen to active sessions. Focused text fields take priority for copy, cut and paste shortcuts.

#### 👥 Contributors

- Thanks to @BilityLeu for adding command boundary inference without shell integration and improving command guides and output folding (PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)).

#### What to test before stable

Please try folding commands with custom prompts, check icon alignment after switching fonts and verify the resolution when reconnecting to a remote desktop. When reporting an incorrect command range, include the shell and prompt style.

## 2.7.0-beta.3

### 中文

2.7.0 的第三个 Beta 在 `v2.7.0-beta.2` 的基础上，新增内置 SQLite 工作台与高性能虚拟化 DataGrid，将右侧主机工具栏收敛为三大类分组与按需固定入口，全面扩展三层隐私模式并覆盖数据库与文件管理，升级插件声明式工作台、连接批量编辑与数据库/服务品牌图标，同时补齐终端时间戳与行号、全套 OSC 协议界面、MCP 客户端管理以及多项 SSH、SFTP、本地文件、WGPU 与 Windows PTY 修复。

#### ✨ 本版必看亮点

- **内置 SQLite 工作台与虚拟化 DataGrid**：新增一等 SQLite 连接类型与完整数据库工作台，覆盖对象树、高密度虚拟化数据网格（行内编辑、Undo/Redo、自定义每页行数与跳页）、可视化 DDL 设计、交互式 ER 图、库概览、结构/数据对比、跨库传输、Mock 数据、代码生成与 BI 图表。
- **右侧主机工具栏三大类收敛与三层隐私模式**：12 个主机工具默认收拢为「监控 / 运维 / 工具」3 个分组并支持悬停固定；隐私模式新增系统级防截屏、悬停窥视毛玻璃幕布、终端渲染层实时打码与脱敏复制，并延伸至数据库表格与文件管理器路径遮罩。
- **插件工作台升级、连接批量编辑与图标扩展**：新增声明式 `dataGrid` 与全高插件工作台、`sshStream` 宿主能力与批量编辑已保存连接（PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)），同时扩展 26 个 Lucide 图标与 17 个主流数据库及基础设施品牌图标。
- **终端体验与关键跨平台修复**：新增终端时间戳精度与行号槽、SSH 登录/触发器历史输出捕获复用（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）、WGPU 非 Quad 批次深度排序修复（PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)）以及 Windows PTY 批量读取就绪重挂修复（PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)）。

#### 🗄️ 内置 SQLite 工作台与 DataGrid

- **一等 SQLite 连接与完整工作台**：支持本地与远端只读快照打开 SQLite 数据库并校验文件头，工作台内置对象树（表 / 视图 / 索引 / 触发器）、可拖拽分栏、多标签管理、5 大区域右键菜单、快捷键、SQL 语法高亮/补全/格式化/片段库/参数占位符以及高危 SQL 二次确认。
- **高性能虚拟化 DataGrid**：新增独立 `oxideterm-gpui-datagrid` 组件，支持虚拟化大数据源、行内单元格编辑与多步 Undo/Redo、可视化 `WHERE` 组合筛选、列显示/隐藏选择器、PK/FK 徽章与外键一键跳转、整列/整行/全选点击切换、与文本编辑器对齐的焦点行号高亮、紧凑高密度行列间距，以及底栏自定义每页行数（1–5000）与直接跳页/首末页跳转。
- **DBA 工具箱与数据流转**：提供可视化表/索引/视图/触发器 DDL 设计器、交互式 ER 关系图（Sugiyama 横向分层自动排布、通道连线错位、孤立表归拢、一键「自动整理」、拖拽缩放与 SVG 导出）、响应式「库概览（Overview）」与 PRAGMA 维护浮层（完整性检查、`VACUUM`、`ANALYZE` 含只读写保护）、全局搜索、Schema Diff 与数据对比、跨连接导表、Mock 数据生成、多语言 Model/数据字典导出、CSV/JSON/XLSX/SQL 导入恢复与 5 格式聚合导出，以及查询结果一键切 BI 图表。
- **性能与内存优化**：SQLite 与 DataGrid 路径引入虚拟化列表与元信息缓存，并用 SIMD 加速 UTF-8、十六进制与分隔符解析处理。

#### 🧭 主机工具、连接管理与图标扩展

- **右侧栏分组与按需固定**：12 个主机工具默认按「监控（系统监控 / 进程 / GPU / 容器）」「运维（服务 / 日志 / 端口 / Tmux）」「工具（文件系统 / 计划任务 / 软件包 / Redis）」收敛为 3 个大类入口，每组记住上次使用的工具，标题栏内嵌零增高下拉切换器并支持悬停固定高频工具；右键右侧栏随时切换经典 12 图标平铺模式。
- **底栏快捷监控打磨**：将 SSH 延迟收拢至快捷监控读数最前端，并补齐弹簧展开/收起动画与右键菜单缩放淡入效果。
- **连接管理与协议导轨升级**：新增批量编辑已保存连接功能（PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)）；连接弹窗左侧协议栏升级为带弹簧动效的 1/2 分页导轨并新增插件分类；远程桌面视频解码策略同步透出至 RDP、VNC 与 SPICE 连接表单；修复会话树展开分组与活跃子项的高亮混淆并优化暗色主题主机图标对比度。
- **图标体系扩容**：内置 Lucide 图标库扩充 26 个高频图标（含图表、筛选、列选择、缩放与方向成对图标），连接表单新增 17 个数据库与基础设施品牌图标（PostgreSQL、MySQL、MariaDB、SQLite、Redis、MongoDB、ClickHouse、DuckDB、Elasticsearch、InfluxDB、Cassandra、Neo4j、CockroachDB、Supabase、Docker、Kubernetes、Nginx）并修复 `database` / `docker` / `kubernetes` 映射。

#### 🔒 隐私模式与安全保护

- **三层隐私保护**：新增系统级防截屏/录屏保护（macOS `NSWindowSharingType` 与 Windows `SetWindowDisplayAffinity`）、当前工作台悬停窥视毛玻璃幕布，以及终端渲染层常见密钥/令牌与 IP 实时打码和右键「脱敏复制」。
- **全工作区遮罩覆盖**：补齐动态 OSC 标题、Toast/通知与审计、主机工具、远程桌面、Known Hosts、AI Runbook/悬浮审批卡片，以及 SQLite 数据网格敏感列/路径/检查器/搜索片段与 SFTP/本地文件管理器文件名和路径的隐私遮罩，并在标题栏提供可点击的隐私模式常驻胶囊。
- **OxideSens 安全模式实时生效**：切换会话安全模式时立即作用于当前进行中与排队中的对话轮次，在工具分派前重新核验权限。

#### 🧩 插件平台、预览与 MCP 管理

- **声明式插件 UI 与宿主能力**：新增声明式 `dataGrid` 控件与全高自适应工作台布局、受控 `sshStream` API 与 `sshConnections` 选项源、插件活跃会话与统一 Studio 表单；缓存本地化 Schema 并优化运行时 IPC 与进程输出帧上限。
- **内置文件预览与 MCP 管理升级**：重设计 PDF、二进制、证书与 SQLite 预览界面；MCP 客户端管理新增重命名、权限复制、凭据轮换与编辑器 IME 支持。
- **Remote Agent 与文案统一**：Remote Agent 升级至 1.0.1（兼容协议 7）并接入主题化应用内更新提示；IDE 远程 Agent 在简体/繁体中文中统一改为「Agent」；插件市场生效状态徽章同步 16 种语言统一为「已启用 / Enabled」。

#### 🖥️ 终端、OSC 协议与工作区打磨

- **终端时间戳与行号槽**：优化时间戳样式并支持自定义显示精度与行号显示，时间戳改为在网格写入时记录而非视口刷新时回填；选项齿轮状态点不再因开启行号或时间戳误亮。
- **命令/Agent 状态与 OSC 协议界面**：新增 OSC 133/633 边界命令状态推导（并与活动徽章解耦）、重绘 OSC 7501 / 9;4 语义胶囊与内嵌 2px 进度条，新增面向 Gemini CLI、OpenCode 1 与旧版 Copilot CLI 的可选本地适配器（`scripts/agent-status/`）；补齐 OSC 7577 应用内恢复弹窗、OSC 8 链接悬停预览、OSC 3008 底栏上下文胶囊与 OSC 9/99/777 后台标签高亮。
- **视觉渲染与交互细节**：修复 WGPU 非 Quad 批次深度排序导致的阴影压暗与底层文字穿透（PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)）；消除分数 DPI 下的控件像素漂移与圆角裁切问题；优化 OxideSens 空态卡片、选择驱动器弹窗、SFTP 删除确认框与 IDE 空编辑/报错页；支持一键隐藏/恢复终端底栏；新配置默认启用 Modern UI（老配置保持 Classic）。

#### ⚙️ SSH、文件管理、远程桌面与平台修复

- **SSH 登录动作与终端触发器**：支持匹配此前终端输出并在后续登录动作与触发器中复用正则捕获值，同时将登录捕获限定到新提示符并加固替换边界（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）。
- **SSH、SFTP 与终端稳定性**：修复外层 tmux 焦点恢复顺序以确保准确上报 Shell 目录（PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048)）；修复含方括号 IPv6 与成对括号的终端 URL 识别范围（PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)）；恢复命令块复制与边栏折叠交互（PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)）；完善 fish 动态时间戳提示符识别与待处理 AI 命令恢复（PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)）；改善动态提示符识别、AI 命令与 Shell 事件配对、光标着色局部刷新与 SSH 粘贴就绪同步；SFTP 侧栏新增排序控制与不区分大小写排序，并修复关闭 SSH 会话后侧栏焦点跟随问题。
- **本地文件管理与 IDE 修复**：仅对受支持的 ZIP 文件展示解压入口（PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049)），允许在同一目录重试损坏的 ZIP 条目（PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050)），压缩失败时保留原有 ZIP 文件（PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)）；修复 IDE 项目搜索打开匹配项时未携带原搜索模式的问题（PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)）；修复文本绘制错误导致的编辑器崩溃。
- **远程桌面、BLE 与平台修复**：补齐 VNC 会话指标与 Fence RTT 本地化并复用 SSH 转发缓冲；修复 BLE 写入期间通知保持在线、链路所有权协调及 Web 端输入边界；修复 Windows PTY 批量读取后未重新挂载读就绪导致输出停滞的问题（PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)）；修复 macOS 外部唤起窗口未置前与本地 PowerShell 的 OSC 7 路径格式；新增面向正式版的紧急撤版工作流与防重放校验。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：为 SSH 登录动作与终端触发器新增历史输出匹配与正则捕获复用（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）、实现已保存连接的批量编辑功能（PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)），并修复终端命令块复制与边栏折叠（PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)）。
- @borisxxz：修复外层 tmux 焦点与目录上报（PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048)）、本地 ZIP 解压入口与异常保留（PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049)、PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050)、PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)）、IDE 项目搜索跳转模式（PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)）以及终端 IPv6/括号 URL 识别范围（PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)）。
- @allegrox：修复 WGPU 非 Quad 批次深度排序导致的阴影压暗与底层文字穿透（PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)）。
- @DirType：修复 Windows PTY 批量读取后未重新挂载读就绪的问题（PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)）。
- @AnityaLab：修复 fish 动态时间戳提示符识别与待处理 AI 命令恢复（PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)）。

#### 升级与验证

此 Beta 会替换已有的 OxideTerm 安装；macOS 安装包已完成 Developer ID 签名与 Apple 公证，更新清单已同步发布到 GitHub 与 AtomGit。升级后建议重点验证内置 SQLite 工作台与 DataGrid（编辑、筛选、DDL、ER 图、概览、自定义翻页与隐私遮罩）、右侧主机工具分组与固定、连接批量编辑与数据库品牌图标、三层隐私模式、终端时间戳/行号与 OSC 状态呈现，以及 Windows PTY 与 WGPU 渲染修复。

### English

The third 2.7.0 beta builds on `v2.7.0-beta.2` with a built-in SQLite workbench and virtualized DataGrid, grouped right-rail Host Tools with hover pinning, expanded three-layer Privacy Mode covering databases and file managers, declarative plugin workbenches, batch connection editing, expanded Lucide and database brand icons, terminal timestamps and line numbers, full OSC protocol UI surfaces, MCP client management, and key SSH, SFTP, local files, WGPU, and Windows PTY fixes.

#### ✨ Key Highlights

- **Built-in SQLite Workbench & Virtualized DataGrid**: Added a first-class SQLite connection type and full database workbench featuring an object tree, high-density virtualized DataGrid (inline editing, Undo/Redo, custom page size and jump-to-page), visual DDL designer, interactive ER diagram, Database Overview, Schema/Data Diff, Transfer, Mock data, Codegen, and BI charts.
- **Grouped Host Tools & Three-Layer Privacy Mode**: Consolidated 12 right-rail Host Tools into three default groups (Monitor, Operations, Tools) with hover-to-pin shortcuts, and expanded Privacy Mode with OS capture protection, hover-to-peek blur curtains, render-layer terminal redaction with Copy Redacted, plus database and file-manager masking.
- **Plugin Workbench, Batch Connection Editing & Icon Expansion**: Added declarative `dataGrid` and full-height plugin layouts, controlled `sshStream` / `sshConnections` host APIs, batch editing for saved connections (PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)), 26 new Lucide icons, and 17 database and infrastructure brand icons.
- **Terminal Polish & Cross-Platform Fixes**: Added configurable terminal timestamp precision and line numbers, previous-output capture reuse in SSH login actions and triggers (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)), WGPU non-quad batch depth ordering fixes (PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)), and Windows PTY read-readiness rearming (PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)).

#### 🗄️ Built-in SQLite Workbench & DataGrid

- **First-class SQLite connection & workbench**: Open local SQLite databases or remote read-only snapshots with header validation, featuring an object tree (tables, views, indexes, triggers), resizable panes, multi-tab management, context menus across all five zones, keyboard shortcuts, SQL highlighting, caret completion, formatting, persistent snippets, parameter prompts, and destructive-SQL confirmation dialogs.
- **High-density virtualized DataGrid**: Added the `oxideterm-gpui-datagrid` crate with virtualized data sources, inline cell editing with multi-step Undo/Redo, visual `WHERE` filter builder, column visibility picker, PK/FK badges with one-click foreign-key navigation, toggleable column/row/select-all selection, editor-aligned active row-gutter highlights, compact row/column density, and custom page-size input (1–5000) plus jump-to-page and first/last navigation.
- **DBA suite & data transfer**: Added visual table/index/view/trigger DDL designers, an interactive ER diagram (Sugiyama left-to-right layered auto-layout, staggered edge channels, isolated table grouping, one-click Auto Layout, pan/zoom, and SVG export), a responsive Database Overview and PRAGMA maintenance popover (`Integrity`, `VACUUM`, `ANALYZE` with read-only write guards), global search, Schema Diff and Data Compare, cross-connection transfer, mock data generator, model/dictionary codegen, CSV/JSON/XLSX/SQL import & restore, unified 5-format export, and one-click BI charts from query results.
- **Performance optimizations**: Virtualized Overview, ER, and DataGrid views, cached database metadata, and accelerated UTF-8, hex, and delimiter processing with SIMD.

#### 🧭 Host Tools, Connections & Icon Expansion

- **Three-group rail & hover pinning**: Consolidated the 12 Host Tools into Monitor (Monitor, Processes, GPU, Container), Operations (Services, Logs, Ports, Tmux), and Tools (Filesystems, Schedules, Packages, Redis) with per-group last-used memory, a zero-height titlebar dropdown switcher, hover-to-pin shortcuts, and a right-click toggle back to the classic 12-icon flat layout.
- **Quick Monitor polish**: Folded SSH latency into the front of Quick Monitor readings and added spring expand/collapse motion plus zoom-fade context menu animations.
- **Connection management & protocol rail**: Added batch editing for saved connections (PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)); upgraded the connection dialog protocol rail to a spring-animated 1/2 pager with a dedicated Plugins category; exposed remote desktop video decode mode across RDP, VNC, and SPICE forms; separated active child highlights from expanded parent groups; and improved dark-theme host icon contrast.
- **Expanded icon catalog**: Added 26 Lucide icons (charts, filter, columns, zoom, and missing directional pairs) across the UI and SQLite workbench, and added 17 database and infrastructure brand icons (PostgreSQL, MySQL, MariaDB, SQLite, Redis, MongoDB, ClickHouse, DuckDB, Elasticsearch, InfluxDB, Cassandra, Neo4j, CockroachDB, Supabase, Docker, Kubernetes, Nginx) to the connection form with dark-surface contrast tints and updated `database`, `docker`, and `kubernetes` mappings.

#### 🔒 Privacy Mode & Security

- **Three-layer privacy protection**: Added OS screen-capture protection (macOS `NSWindowSharingType` and Windows `SetWindowDisplayAffinity`), a hover-to-peek workbench blur curtain, and non-destructive render-layer secret/endpoint redaction in the terminal with right-click **Copy Redacted**.
- **Workspace-wide masking**: Extended masking across dynamic OSC titles, Toasts, Notifications & Audit, Host Tools, Remote Desktop, Known Hosts, AI Runbooks/floating approvals, SQLite DataGrid sensitive columns/paths/inspector/search snippets, and optional masking for Dashboard, SFTP, and Local File Manager names and paths, plus a clickable active Privacy Mode pill in the titlebar.
- **Live OxideSens safety modes**: Safety mode changes now take effect immediately across active and queued turns, rechecking tool permissions before dispatch.

#### 🧩 Plugin Platform, Previews & MCP Management

- **Declarative plugin UI & host APIs**: Added the declarative `dataGrid` control and full-height workbench layouts, controlled `sshStream` and `sshConnections` APIs, plugin active sessions, unified Studio forms, localized schema caching, and runtime IPC/process-frame limits.
- **Previews & MCP management**: Redesigned PDF, binary, certificate, and SQLite preview UIs; added MCP client rename, permission copy, credential rotation, and IME support in the MCP client editor.
- **Remote Agent & copy alignment**: Updated Remote Agent to 1.0.1 (compatibility protocol 7) with themed in-app update prompts; standardized IDE remote agent copy to "Agent" in `zh-CN` and `zh-TW`; and aligned the marketplace badge to "Enabled" across all 16 locales.

#### 🖥️ Terminal, OSC Protocols & Workspace

- **Timestamps & line numbers**: Refined the terminal timestamp gutter with configurable precision and line numbers, recording timestamps on grid writes rather than viewport refreshes, and prevented line numbers or timestamps from lighting the options gear badge.
- **Command/Agent status & OSC UI**: Derived command status from OSC 133/633 markers (decoupled from activity badges), redesigned OSC 7501 / 9;4 semantic pills and recessed 2px tab progress tracks, added opt-in local OSC 7501 adapters for Gemini CLI, OpenCode 1, and legacy Copilot CLI (`scripts/agent-status/`), and completed in-app OSC 7577 resume prompts, OSC 8 hyperlink hover previews, OSC 3008 bottom-bar chips, and OSC 9/99/777 background tab attention.
- **Rendering & UI polish**: Fixed WGPU non-quad batch depth ordering that caused darkened shadows and text bleed-through (PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)); eliminated fractional-DPI alignment drift and container corner clipping issues; refined OxideSens empty states, Select Drive, SFTP delete dialogs, and IDE empty/error views; added terminal bottom-bar hide/restore toggles; and defaulted new profiles to Modern UI while keeping existing profiles on Classic.

#### ⚙️ SSH, Files, Remote Desktop & Platform Fixes

- **SSH login actions & triggers**: Added previous-output matching and regex capture reuse for SSH login actions and terminal triggers, scoped login captures to fresh prompts, and hardened terminal substitutions (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)).
- **SSH, SFTP & terminal reliability**: Restored outer tmux focus before reporting the shell directory (PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048)); preserved bracketed IPv6 and balanced delimiters in terminal URL ranges (PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)); restored command block copying and gutter folding (PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)); handled dynamic fish timestamp prompts and recovered pending AI commands (PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)); improved dynamic prompt detection, AI command/shell event pairing, cursor color invalidation, and SSH paste readiness; added SFTP sidebar sort controls with case-insensitive sorting; and kept SFTP focus tracking after an SSH session closes.
- **Local files & IDE fixes**: Offered Extract only for supported ZIP files (PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049)), allowed retrying damaged ZIP entries in the same folder (PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050)), preserved existing ZIPs when compression fails (PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)), used the original project search pattern when opening a match in the IDE (PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)), and avoided panicking on editor text painting errors.
- **Remote desktop, BLE & platform fixes**: Reported VNC session metrics with localized Fence RTT and recycled SSH forwarding buffers; kept BLE notifications live during writes with coordinated link ownership and bounded web input; rearmed Windows PTY read readiness after bounded read batches (PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)); fixed external macOS launches not bringing OxideTerm to the foreground and local PowerShell OSC 7 absolute `file://` URIs; and added an Emergency Withdraw Release workflow with replay protection.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: Added previous-output matching and regex capture reuse for SSH login actions and terminal triggers (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)), implemented batch editing for saved connections (PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)), and restored command block copying and gutter folding (PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)).
- @borisxxz: Fixed outer tmux focus and directory reporting (PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048)), local ZIP extraction and error preservation (PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049), PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050), PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)), IDE project search pattern preservation (PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)), and bracketed IPv6/balanced-delimiter terminal URL ranges (PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)).
- @allegrox: Fixed WGPU non-quad batch depth ordering causing darkened shadows and text bleed-through (PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)).
- @DirType: Fixed Windows PTY read readiness rearming after bounded read batches (PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)).
- @AnityaLab: Fixed dynamic fish timestamp prompt handling and pending AI command recovery (PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)).

#### Upgrade & Verification

This beta replaces an existing OxideTerm installation. macOS packages are Developer ID signed and Apple notarized, and beta updater manifests are published to both GitHub and AtomGit. After upgrading, please verify the built-in SQLite workbench and DataGrid (inline editing, filtering, DDL, ER diagram, Overview, custom pagination, and privacy masking), grouped right-rail Host Tools and pinning, batch connection editing and database brand icons, three-layer Privacy Mode, terminal timestamps/line numbers and OSC status surfaces, and the Windows PTY and WGPU rendering fixes.

## 2.7.0-beta.2

### 中文

2.7.0 的第二个 Beta 在 `v2.7.0-beta.1` 的基础上，新增 SSH 终端底栏快捷监控、远程桌面原生 GPU 表面与软硬件视频解码策略切换，全面加固终端引擎（输入法/按键协议、Unicode、终端图形与 tmux 集成），并对云同步、通知与审计、知识库 Runbook、锁定页与便携启动页做了系统性界面打磨。

#### ✨ 本版必看亮点

- **SSH 底栏快捷监控**：无需打开侧栏即可在终端底栏实时查看当前 SSH 主机的 CPU、内存、磁盘与网络速率，点击直达完整监控面板（PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)）。
- **远程桌面 GPU 原生表面与软/硬解策略**：支持跨 helper 进程协商原生 GPU 帧缓冲与视频解码模式（自动 / 优先硬解 / 仅用软解），可在全局、单连接和实时会话中灵活切换。
- **终端引擎与 tmux 深度加固**：重构 Kitty / CSI-u / Win32 键盘路由、Unicode 宽字符与双向文本映射、终端内联图片裁切与 tmux 控制模式分屏/录屏体验。
- **核心界面体系统一升级**：重设计云同步、通知与审计以及知识库代码块内联 Runbook，修复锁屏与便携启动页的圆角裁切和长路径截断问题，并打通 Beta 通道 GitHub 与 AtomGit 双源更新清单。

#### 📊 终端底栏快捷监控与主机工具

- 在 SSH 终端底栏延迟图标旁新增默认关闭的**快捷监控（Quick Monitor）**入口，按主机记住开关状态与采集间隔；与侧栏系统监控同连接时共享采集结果与重试上限，并收紧共享 SSH 传输下多配置的主机工具鉴权隔离（PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)）。
- 同步优化快捷监控的 Modern 模式浮层材质、菜单分组分隔与 AI 进程控制同步失败时的错误回传。
- 修复主机工具监控面板在探测失败时错误信息与重试按钮可能被挤出可视区域的问题。

#### 🎞️ 远程桌面硬件解码与原生 GPU 呈现

- 支持与远程桌面 helper 进程协商原生 GPU 表面及无镜像 BGRA 帧槽位，降低高分辨率远程桌面画面传输与合成开销。
- 新增视频解码策略配置（自动 / 优先硬解 / 仅用软解），覆盖全局默认设置、单连接覆盖与会话底部显示菜单的动态切换，并在显示菜单内展示带状态的当前解码后端与帧数/回退诊断。
- 序列化远程桌面 helper 恢复流程并规范化 RDP 视口尺寸请求，提升断连重建和窗口缩放时的稳定性。

#### 🖥️ 终端引擎、输入与 tmux

- 使用原生 GPUI 按键身份统一路由 Kitty 键盘协议、CSI-u 与 Win32 键盘事件，改善组合键与修饰键兼容性。
- 扩展 DEC 字符集、REP、呈现与查询序列支持，保持 OSC 帧边界、调色板状态、超链接和 Shell 集成元数据准确不串扰。
- 优化 Unicode 选区、链接、搜索、双向文本与宽字符在编辑、折行和回滚重排时的对齐表现，输入法自由键入直接跟随回显列宽并复用测量结果。
- 修正终端图形（Kitty / Sixel）跨分屏的贴图位置、裁切边界与上传生命周期；保持折叠输出、命令标记与复制范围一致。
- 增强 tmux 控制模式：隔离各窗格 Shell 上下文与命令生命周期，支持嵌套客户端路由、copy mode 恢复、隐藏窗格延迟抓取、passthrough 封包保护，以及终端录屏中增量记录 tmux 窗格布局与图形。
- 修复 Unix 本地 PTY 子进程退出前可能截断尾部输出，以及 Windows ConPTY 视口放大时丢失提示行的问题。

#### 🎨 界面与工作区打磨

- **知识库内联 Runbook**：移除横跨编辑与预览底部的全局抽屉，改为直接在点击的代码块底部展开紧凑执行栏、目标主机选择与可折叠输出卡片。
- **云同步与通知/审计重设计**：按 Classic 与 Modern 双风格重构云同步配置/历史/差异视图；统一通知工具栏筛选与审计页右侧详情面板、合并导出菜单并对齐 Modern 页面标题加粗样式。
- **锁定与便携启动页修复**：修复 GPUI 圆角卡片内子面板直角溢出的裁切问题与 Modern 模式表单控件比例，锁定页「解锁」与「生物识别」合并单行排布，便携启动页放宽卡片并支持完整换行显示数据目录与密钥库路径。
- **细节与一致性清理**：修复标签页选中加粗时尾部文字被裁断的问题；精简设置页冗余二级提示文案；统一快捷键优先级与远程桌面按键映射的分段控件；优化 AI 审批提示卡片、空 IDE 标签页滚动条以及知识库源码编辑器切换主题后的即时刷新。

#### ⚡ 性能、可靠性与更新分发

- 优化共享 SIMD 像素变换、音频播放分批与活跃检测、以及远程桌面与文件传输路径上的冗余快照拷贝。
- Beta 通道发布流程现已同步生成并发布更新清单至 GitHub 与 AtomGit，方便国内用户直接获取 Beta 增量更新。
- 修复 GitHub 仓库 Contributing 标签页中的文档链接（PR [#1038](https://github.com/AnalyseDeCircuit/oxideterm/pull/1038)）。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @jim139129：为 SSH 终端底栏新增按主机记录偏好的快捷监控功能（PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)），并修复 Contributing 页面文档链接（PR [#1038](https://github.com/AnalyseDeCircuit/oxideterm/pull/1038)）。

#### 升级与验证

此 Beta 会替换已有的 OxideTerm 安装；macOS 安装包已完成 Developer ID 签名与 Apple 公证，更新清单已同步发布到 GitHub 与 AtomGit。升级后建议重点验证 SSH 底栏快捷监控与右键间隔设置、远程桌面硬解/软解切换与断线恢复、tmux 多窗格与终端图片/IME 输入、知识库代码块内联 Runbook、云同步/通知审计页面以及锁屏和便携启动页表现。

### English

The second 2.7.0 beta builds on `v2.7.0-beta.1` with an opt-in SSH toolbar Quick Monitor, negotiated native GPU surfaces and hardware/software video decoding controls for remote desktop, major terminal engine and tmux hardening, and cohesive UI refinements across Cloud Sync, Notifications & Audit, Knowledge Runbook, Lock Screen, and Portable Bootstrap.

#### ✨ Key Highlights

- **SSH toolbar Quick Monitor**: Watch live CPU, memory, disk, and network rates for the active SSH host directly in the terminal bar without keeping Host Tools open, and click readings to jump straight to System Monitor (PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)).
- **Remote desktop native GPU surfaces & decode policy**: Negotiate native GPU frame surfaces across helper processes and choose Automatic, Prefer hardware, or Software only decoding globally, per connection, or live inside a session.
- **Terminal engine & tmux hardening**: Upgraded Kitty/CSI-u/Win32 keyboard routing, Unicode wide-cell and bidi mapping, inline image clipping, and tmux control-mode pane isolation and recording.
- **Workspace UI polish & dual-mirror beta updates**: Redesigned Cloud Sync, Notifications & Audit, and inline code-block Runbooks; fixed rounded corner clipping on Lock and Portable Bootstrap screens; and published beta updater manifests to both GitHub and AtomGit.

#### 📊 SSH Toolbar Quick Monitor & Host Tools

- Added an opt-in **Quick Monitor** entry beside SSH latency in the terminal bar with per-host enablement and sampling interval overrides, sharing samples and retry limits with the sidebar System Monitor on the same transport while isolating pooled-profile host-tool authorization per node (PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)).
- Polished Quick Monitor Modern popup chrome, menu grouping, and error reporting when AI process actions are synchronously rejected.
- Kept Host Tools failure details and retry controls visible instead of clipping them out of view.

#### 🎞️ Remote Desktop Hardware Decoding & Native GPU Presentation

- Negotiated native GPU surfaces and mirrorless BGRA frame slots across remote desktop helper processes to reduce high-resolution frame transfer and composition overhead.
- Added video decoding preferences (Automatic / Prefer hardware / Software only) across global defaults, per-connection overrides, and the in-session Display menu, complete with a structured backend/codec/frame-counter diagnostic block.
- Serialized helper recovery and normalized RDP viewport resize requests for steadier reconnection and window resizing.

#### 🖥️ Terminal Engine, Input & tmux

- Routed Kitty keyboard protocol, CSI-u, and Win32 keyboard events with native GPUI key identity for more accurate modifier and shortcut handling.
- Expanded DEC charset, REP, presentation, and query support while preserving OSC framing, palette state, hyperlinks, and shell integration metadata boundaries.
- Improved Unicode selection, links, search, bidi alignment, grapheme preservation across edits/wraps, and IME width tracking during free typing.
- Preserved Kitty/Sixel graphics placement, clipping, and upload lifetimes across panes, and kept folded output, command marks, and copy ranges consistent.
- Hardened tmux integration with per-pane shell context isolation, nested client routing, copy-mode recovery, deferred hidden-pane captures, passthrough framing guards, and incremental tmux layout/graphics recording in terminal casts.
- Fixed truncated trailing output on Unix PTY exit and preserved Windows ConPTY prompt rows when growing the viewport.

#### 🎨 UI & Workspace Polish

- **Inline Knowledge Runbooks**: Replaced the full-width bottom drawer with a compact action bar, inline host picker, and collapsible output card directly inside the selected Markdown code block.
- **Cloud Sync & Notifications/Audit redesign**: Refined Cloud Sync configuration, history, and diff panels in both Classic and Modern styles; unified Notifications filtering and Audit export/detail inspector layouts with matching Modern headings.
- **Lock Screen & Portable Bootstrap fixes**: Fixed unclipped rectangular child corners on rounded cards, tightened Modern form radii, placed Unlock and Biometric actions on a single row, and widened Portable Bootstrap with full wrapping path displays.
- **Consistency polish**: Measured active tab widths with their bold font weight to stop trailing label clipping, trimmed redundant Settings descriptions, unified Keybinding segmented controls, refined AI approval cards and empty IDE tab scrollbars, and refreshed Knowledge source editor colors immediately on theme change.

#### ⚡ Performance, Reliability & Distribution

- Shared SIMD pixel transforms, batched PCM audio playback with fused activity detection, and removed redundant snapshots/copies on desktop and transfer hot paths.
- Published beta updater manifests to both GitHub and AtomGit so beta channel users can receive updates through either mirror.
- Fixed broken document links in GitHub's Contributing tab (PR [#1038](https://github.com/AnalyseDeCircuit/oxideterm/pull/1038)).

#### 👥 Contributors

Thank you to the external contributors to this release:

- @jim139129: Added per-host Quick Monitor to the SSH terminal toolbar (PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)) and fixed document links in the Contributing tab (PR [#1038](https://github.com/AnalyseDeCircuit/oxideterm/pull/1038)).

#### Upgrade & Validation

This beta replaces an existing OxideTerm installation; macOS packages are Developer ID signed and Apple notarized, and beta updater manifests are published to both GitHub and AtomGit. After upgrading, verify SSH toolbar Quick Monitor and interval switching, remote desktop hardware/software decoding and helper recovery, tmux multi-pane workflows and terminal graphics/IME input, inline Knowledge Runbooks, Cloud Sync/Notifications & Audit views, and Lock/Portable Bootstrap screens.

## 2.7.0-beta.1

### 中文

2.7.0 的首个 Beta 以稳定版 `v2.6.0` 为基线，带来全新 Modern 界面风格与全局同心圆角体系、16 种语言支持与 CLDR 复数规则、后台合成的远程桌面图形管线、终端会话日志浏览器、重设计的主机监控面板，以及覆盖渲染、终端内存和连接恢复的大规模性能优化。

#### ✨ 本版必看亮点

- **全新 Modern 界面风格**：新增与 Classic 并列的 Modern 外观风格，覆盖工作区外壳、同心圆角弹层、浮动终端底部命令栏、顶部停靠的远程桌面控制条与一次性升级引导。
- **16 种界面语言与 CLDR 复数**：新增印尼语、土耳其语、波兰语、乌克兰语与俄语（PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)），并在 151 组计数文案中启用 CLDR 基数复数规则。
- **远程桌面后台合成与共享帧传输**：将 RDP/VNC/SPICE 帧合成移出绘制路径，并在三平台协商共享内存帧传输与有序 GPU 复制/填充批处理。
- **终端效率与主机监控焕新**：新增只读终端会话日志浏览器、分屏比例 HUD、通用窗格缩放、标签环境色以及重设计的主机监控面板。
- **全链路性能、内存与恢复加固**：回迁 GPUI 有界文本缓存与按需帧渲染，降低终端回滚常驻内存，并统一加固休眠唤醒、网络切换与会话生命周期回收。

#### 🎨 Modern 界面风格与工作区体验

- 外观设置新增 Classic 与 Modern 两套外壳风格；已有配置升级后提供一次性 Modern 切换引导弹窗，并可通过命令面板随时重新打开。
- 统一 Modern 同心圆角缩放（`0–16px`），全面覆盖弹窗、确认框、右键菜单、轻提示、命令面板、表单及浮动圆角终端底部命令栏，并统一弹层进场动效、按钮按压反馈与分段控件弹性过渡。
- 优化 Modern 工作台衔接：首个标签页与左侧停靠栏平齐并吸收工作台圆角缝隙，右侧工具栏收拢进工作台卡片，RDP/VNC/SPICE 控制条在 Modern 模式下改为顶部停靠，同时为终端和远程桌面视口增加边缘感知的圆角避让。
- 增强分屏与标签页操作：拖动分屏时显示实时比例 HUD，支持全类型窗格缩放、可选的非活动窗格柔化降亮以及标签环境色标识。
- 重设计 Classic 与 Modern 双模式下的主机工具监控面板，提供主机架构与 RTT 标识、双栏 CPU/内存核心卡片（含迷你曲线与可展开每核网格）、双序列网络曲线、存储/GPU 卡片及按比例渲染的进程条；移除会话管理器底部常驻连接状态栏。
- 整理本地文件管理器工具栏，拆分独立刷新与书签按钮并清理内联筛选/路径输入框样式；插件市场改为响应式双栏卡片网格并优化已安装插件详情排版。

#### 🖥️ 终端、远程桌面与工具

- 新增只读终端会话日志浏览器与查看器，可在应用内直接浏览和检索已记录的终端会话日志。
- `oxideterm ssh` 新增可选 `--name` 参数，可为临时 SSH 连接设置自定义侧栏与 CLI 显示名称；省略或包含无效字符时回退为 `用户名@主机`（PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)）。
- 重构远程桌面图形管线：将帧合成移至后台合成器以减轻 UI 绘制阻塞，在 macOS、Windows 与 Linux 上协商共享内存帧传输（对旧版对端保留二进制 stdio 兼容），并在 Metal、D3D11 与 WGPU 上支持有序复制与填充批处理。
- 插件市场升级改为后台预备并校验新包后再平滑替换活动辅助进程，支持并发下载上限、取消与中断恢复，同时加固插件激活、权限边界与 WASM 执行缓存。

#### 🌍 多语言与国际化

- 新增俄语（`ru`）界面本地化与俄语 README（PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)），同步接入语言选择器与三态复数规则。
- 新增印尼语（`id`）、土耳其语（`tr`）、波兰语（`pl`）与乌克兰语（`uk`）完整界面本地化及对应 README，应用支持语言由 11 种扩展至 16 种，并同步全仓 16 种语言互链。
- 引入零依赖 CLDR 基数复数引擎（`one` / `few` / `many` / `other`），迁移 151 组复数文案家族，补全 8 种现有语言约 205 条漏翻，并修正繁体中文、韩语与日语中的少量文案问题。

#### ⚡ 性能与内存优化

- 为 GPUI 回迁有界文本缓存、图层回放、按需帧驱动与共享动态纹理上传，并将工作区初始化和本地交互终端启动移出 UI 主线程。
- 通过惰性分配空白行、有界回滚存储、纯 ASCII 滚动快路径、压缩命令元数据以及释放空闲 SSH 解码/录制/同步输出缓冲区，显著降低多会话与大输出场景的内存占用。
- 全面优化 AI 对话与知识库索引、Markdown 长代码块窗口化、SFTP 与本地大目录索引、会话管理器列表缓存、设置滑块实时预览、端口转发统计、容器/Kubernetes/主机工具轮询及音频/录像流式处理。

#### 🛠️ 连接可靠性、安全与修复

- 升级 SSH 核心依赖至 `russh 0.67.1` 与 `ssh-key 0.7.0`；在 OpenSSH 配置导入、跳板链与连接池中严格遵循身份文件限制和 SSH Agent 策略。
- 按传输身份与节点所有权统一协调休眠唤醒、网络路由变更及断线重连，覆盖 SSH、SFTP 中断续传、端口转发、远程 IDE、Mosh 恢复以及 Telnet、串口、容器与 BLE 的卡死超时保护。
- 协调终端关闭、断开连接、配置删除、优雅退出、锁定态启动与便携保险库原子持久化，确保共享 SSH 消费者和后台 PTY 清理一致。
- 修复本地文件管理器粘贴与拖拽时可将目录递归复制到自身子目录的问题（PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)）。
- 修复 macOS 保险库窗口销毁时的 AccessKit Touch Bar 崩溃、macOS 锁屏与 SSH 密码输入即时重绘、下拉列表滚轮滚动、终端搜索框文字与光标垂直居中、增量快照重放滚动脏区、Windows 托盘图标恢复，以及 X11/FTP/SCP/Kermit/trzsz 传输边界问题。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @qud0：提供俄语（`ru`）界面本地化与俄语 README（PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)）。
- @Chabuduo66：为 `oxideterm ssh` 临时连接新增 `--name` 自定义显示名称支持（PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)）。
- @borisxxz：修复本地文件管理器目录递归复制到自身的问题（PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)）。

#### 升级与验证

此 Beta 会替换已有的 OxideTerm 安装；macOS 安装包已完成 Developer ID 签名与 Apple 公证。试用前建议备份设置，升级后建议重点验证 Modern 与 Classic 风格切换及圆角缩放、16 种语言与复数显示、终端会话日志浏览器与主机监控面板、RDP/VNC/SPICE 远程桌面渲染、OpenSSH 身份与休眠重连恢复，以及插件市场原地升级流程。

### English

The first 2.7.0 beta builds on stable `v2.6.0`, introducing the new Modern UI shell style with concentric corner geometry, 16 UI languages with CLDR cardinal pluralization, a background-composited remote desktop graphics pipeline, a terminal session log browser, a redesigned host monitor, and broad performance, memory, and reconnection improvements.

#### ✨ Key Highlights

- **Modern UI shell style**: Added a Modern visual style alongside Classic across workspace chrome, concentric overlays, a floating terminal command dock, top-docked remote desktop controls, and a one-time upgrade prompt.
- **16 UI languages & CLDR plurals**: Added Indonesian, Turkish, Polish, Ukrainian, and Russian (PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)), powered by CLDR cardinal plural rules across 151 plural families.
- **Background-composited remote desktop**: Moved RDP/VNC/SPICE frame composition off the UI paint path with negotiated shared-memory frame transport and ordered GPU copy/fill batches across Metal, D3D11, and WGPU.
- **Terminal productivity & host monitor**: Added a read-only terminal session log browser, split-ratio HUD, universal pane zoom, tab environment colors, and a redesigned host monitor panel.
- **Performance, memory & reconnect hardening**: Backported bounded GPUI text caches and demand-driven frames, cut terminal scrollback memory footprint, and coordinated sleep/wake, route-change, and session-lifecycle recovery.

#### 🎨 Modern UI Style & Workspace Experience

- Added Classic and Modern shell styles in Appearance settings, with a one-time Modern upgrade prompt for existing profiles that can also be reopened from the Command Palette.
- Unified Modern concentric corner radius scaling (`0–16px`) across dialogs, confirmations, context menus, toasts, the Command Palette, forms, and the floating terminal command bar, paired with consistent overlay entrance motion, button press feedback, and spring-animated segmented/radio controls.
- Refined Modern workbench geometry: aligned the leading tab flush with the docked sidebar edge, folded the right tool rail into the workbench sheet, docked RDP/VNC/SPICE controls at the top in Modern mode, and added edge-aware rounded corner clearance for terminal and remote desktop viewports.
- Added split-pane ergonomics including a live split-ratio HUD during drags, universal pane zoom, optional inactive-pane dimming, and tab environment color indicators.
- Redesigned the Host Tools Monitor panel for both Classic and Modern modes with architecture/RTT pills, dual-column CPU and memory hero cards (sparklines and expandable per-core grids), dual-series network telemetry, storage/GPU cards, and proportional process bars; removed the persistent status footer in Session Manager.
- Streamlined the local file manager toolbar with distinct refresh and bookmark controls and cleaner inline filter/path inputs, and redesigned the Plugin Marketplace into a responsive two-column card grid with refined installed-plugin details.

#### 🖥️ Terminal, Remote Desktop & Tools

- Added a read-only terminal session log browser and viewer to inspect recorded terminal output directly inside OxideTerm.
- Added an optional `--name` flag to `oxideterm ssh` for custom sidebar and CLI display titles on temporary connections, falling back to `username@host` when omitted or invalid (PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)).
- Upgraded the remote desktop graphics pipeline by moving frame composition into a background compositor, negotiating shared-memory frame transport on macOS, Windows, and Linux (retaining binary stdio for legacy peers), and batching ordered copy/fill operations on Metal, D3D11, and WGPU.
- Staged Plugin Marketplace upgrades in the background with bounded downloads, incremental verification, cancellation, and atomic swaps before retiring active helpers, alongside hardened plugin activation, permission checks, and WASM execution caching.

#### 🌍 Localization & Internationalization

- Added Russian (`ru`) UI localization and Russian README (PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)), wired into the language selector with three-form CLDR plurals.
- Added complete Bahasa Indonesia (`id`), Turkish (`tr`), Polish (`pl`), and Ukrainian (`uk`) UI localizations and READMEs, expanding supported languages from 11 to 16 and syncing cross-language README links across all 16 languages.
- Introduced zero-dependency CLDR cardinal pluralization (`one` / `few` / `many` / `other`) across 151 plural families, backfilled ~205 missing translations across 8 existing locales, and cleaned up Traditional Chinese, Korean, and Japanese copy issues.

#### ⚡ Performance & Memory

- Backported bounded GPUI text caches, layer replay, demand-driven frame scheduling, and shared dynamic texture uploads, and moved workspace preparation and interactive local terminal launches off the UI thread.
- Reduced terminal resident memory and scrollback overhead with lazy blank-row allocation, bounded scrollback storage, an unchanged-ASCII scrollback fast path, compacted command metadata, and idle buffer release for SSH decoders, recordings, and synchronized output.
- Streamlined hot paths across AI chat/knowledge/markdown, SFTP and local file directory indexing, Session Manager caching, settings slider previews, port forwarding stats, container/Kubernetes/host-tool polling, and audio/cast streaming.

#### 🛠️ Connections, Reliability, Security & Fixes

- Upgraded the SSH stack to `russh 0.67.1` and `ssh-key 0.7.0`, honored OpenSSH identity restrictions and agent policy across imports, jump chains, and connection pools.
- Coordinated sleep/wake transitions, network route changes, and node-owned reconnect recovery across SSH, interrupted SFTP transfers, port forwarding, Remote IDE, Mosh resumption, and bounded Telnet, Serial, container, and BLE operations.
- Coordinated terminal close, disconnect, profile deletion, graceful exit, locked launches, and atomic portable vault persistence so shared SSH consumers and detached PTYs clean up predictably.
- Prevented local file manager paste and drag-and-drop operations from recursively copying a directory into itself (PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)).
- Fixed the macOS AccessKit Touch Bar crash during vault window teardown, immediate macOS lock-screen and SSH challenge password repainting, dropdown wheel scrolling, vertical centering of terminal search text and caret, incremental scroll-damage replay, Windows tray recovery, and X11/FTP/SCP/Kermit/trzsz transfer edge cases.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @qud0: Russian (`ru`) UI localization and Russian README (PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)).
- @Chabuduo66: custom `--name` display name support for temporary `oxideterm ssh` CLI connections (PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)).
- @borisxxz: preventing recursive local directory copies into the source directory (PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)).

#### Upgrading and testing

This beta replaces your existing OxideTerm installation. macOS installers are signed with Developer ID and notarized by Apple. Back up your settings before trying it, and prioritize testing Modern vs. Classic switching and corner radius scaling, the 16-language UI and plural formatting, the terminal session log viewer and redesigned host monitor, RDP/VNC/SPICE remote desktop rendering, OpenSSH identity and sleep/reconnect recovery, and in-place Plugin Marketplace upgrades.

## 2.4.0-beta.1

### 中文

2.4.0 的首个 Beta 新增连接前命令，恢复底部命令栏的命令补全，并修复终端焦点、BLE 和 Windows 插件启动问题。

#### 连接与终端

- 保存连接时，可以设置在本机执行的连接前命令，例如先启动 VPN 或唤醒主机。命令失败或超时会停止本次连接；在已连接的节点上再开终端不会重复执行（PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)）。
- 底部命令栏恢复内置和自定义命令补全。没有历史记录时，输入 `docker ` 也能看到候选；保存自定义补全规范后立即生效，历史补全照常工作。
- 终端右键有三档：打开菜单、仅普通终端粘贴、始终粘贴。选择「仅普通终端粘贴」后，开启鼠标跟踪的终端应用仍能收到右键；Shift+右键始终打开 OxideTerm 菜单。
- 修复从主机工具搜索框切回终端或底部命令栏时，Delete 仍被搜索框接收的问题；切换焦点会保留搜索词。
- 修复软换行的输出在滚动时语义颜色变化的问题，并减少大量终端输出时的网格锁竞争（语义着色修复：PR [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)）。
- 修复多适配器环境下已保存 BLE 连接偶尔打不开的问题，并防止对同一设备发起重复连接（PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807)）。

#### 工作区、插件与安装

- 更新应用锁界面及锁定、解锁动画；命令面板跳过不可用条目，并更清楚地标出当前会话和最近使用项。
- 修复部分 AI 提供方在多轮工具调用中丢失上下文的问题，并改进请求失败时的错误提示。
- 修复 Windows 上使用 `.cmd` 或 `.bat` 启动器的进程型插件无法启用的问题；普通 `.exe` 入口保持原有启动方式（PR [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)）。
- macOS 安装包采用 Developer ID 签名和 Apple 公证。
- 重新划分了设置、连接、SFTP、文件管理、云同步和公开 MCP 等模块的内部职责。

#### 👥 贡献者

- 感谢 @alkaid-ops 实现连接前命令（PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)）。
- 感谢 @BilityLeu 修复终端软换行和滚动时的语义着色（PR [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)）。
- 感谢 @allegrox 修复多适配器 BLE 连接和 Windows 进程型插件启动（PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807)、[#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)）。

#### 升级与验证

此 Beta 会替换已有的 OxideTerm 安装。试用前建议备份设置；升级后优先检查常用连接、SFTP 传输、云同步和已安装插件。

### English

The first 2.4.0 beta adds pre-connect commands, restores command completion in the bottom command bar, and fixes terminal focus, BLE connections, and Windows plugin startup.

#### Connections and terminal

- Configure a local command to run before a saved connection, for example to start a VPN or wake a host. A failure or timeout stops the connection attempt. Opening another terminal on an already connected node does not run the command again (PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)).
- Restored built-in and custom completions in the bottom command bar. Typing `docker ` shows suggestions even without command history, custom specs take effect on save, and history suggestions work as before.
- Choose one of three right-click actions: Open Menu, Paste in Shell, or Always Paste. Paste in Shell passes right-clicks through to apps that track the mouse; Shift+right-click always opens the OxideTerm menu.
- Fixed Delete still going to the host-tools search field after focus moves to the terminal or bottom command bar. Switching focus keeps the search query.
- Fixed semantic colors changing as soft-wrapped output scrolls, and reduced terminal grid lock contention under heavy output (semantic coloring fix: PR [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)).
- Fixed intermittent failures when opening saved BLE connections on systems with multiple adapters, and prevented duplicate connections to the same device (PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807)).

#### Workspace, plugins, and installation

- Updated the app lock screen and lock/unlock transitions. The command palette skips unavailable entries and makes the current session and recent items easier to identify.
- Fixed tool-call context loss across turns for some AI providers and improved error messages when requests fail.
- Fixed Windows process plugins using `.cmd` or `.bat` launchers failing to activate. Ordinary `.exe` entries still launch as before (PR [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)).
- macOS installers are signed with Developer ID and notarized by Apple.
- Reorganized the internals of settings, connections, SFTP, file management, cloud sync, and Public MCP.

#### 👥 Contributors

- Thanks to @alkaid-ops for pre-connect commands (PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)).
- Thanks to @BilityLeu for fixing terminal semantic colors through soft wrapping and scrolling (PR [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)).
- Thanks to @allegrox for fixing multi-adapter BLE connections and Windows process plugin startup (PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807), [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)).

#### Upgrading and testing

This beta replaces your existing OxideTerm installation. Back up your settings before trying it, then check your regular connections, SFTP transfers, cloud sync, and installed plugins.

## 2.3.4-beta.1

### 中文

这是 2.3.4 的首个 Beta，以稳定版 `v2.3.3` 为基线，新增 XTerminal 的 SSH 连接导入，简化首次启动引导，并改进终端排版、滚动和配色。

#### 连接与首次启动

- 可从 XTerminal 导入 SSH 连接。导出文件中的密码和私钥口令写入受保护的凭据存储，不会出现在预览中。XTerminal 的导出不含私钥正文；要复制私钥，请同时选择原私钥文件。跳板链路和非 SSH 连接不会迁移。
- 缩短首次启动引导，精简功能介绍，把主题预览和字体等常用设置放在同一步。新配置默认使用浅色 Code Light 和深色 GitHub Dark。

#### 终端与工作区

- 终端新增字距设置，行高改为基于所选字体的原生度量计算，设置预览随之更新。升级时会换算已保存的行高，尽量保持原来的行距。
- 对齐中英文和提示符图标的基线，改善 Powerline 分隔符、盲文点阵、下划线和空心光标的像素对齐。在 macOS 上，浅色不透明背景上的深色文字边缘更清晰，选区不应用这项调整。
- SSH 首屏直接使用所选配色，打开 SSH 终端不再自动展开侧栏。macOS 切换全屏或更改显示缩放时，不再用旧尺寸画面绘制新窗口（PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801)）。
- 终端滚动条不再占用内容宽度。滚动时保留搜索高亮，拖动滑块时可越过分屏边界，点击滑块以外的区域仍会交给终端（PR [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802)）。
- 在首页和设置等页面，主机工具图标降低亮度。没有活动 SSH 连接时，提示会标明操作针对本机；OxideSens 关闭时，提示会指向启用说明。
- 11 个语言版 README 更新了演示截图，并把首页放在截图章节首位。

#### 插件兼容与会话安全

- 修复 Beta 版误判兼容插件的问题：插件仅声明稳定版范围时，按 Beta 的基础版本判断；明确包含预发行版本的要求仍按完整版本判断。
- Kitty 文件传输授权随终端会话结束而撤销。旧确认框不能授权新会话，重连后收到的新请求也不会被迟到的通知清除（PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)）。

#### 👥 贡献者

- 感谢 @BilityLeu 修复终端首屏和 macOS 全屏切换问题，并改进滚动条与搜索高亮（PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801)、[#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802)）。
- 感谢 @m00nLi 修复 Kitty 文件传输授权在会话结束时未撤销的问题（PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)）。

#### 升级与验证

试用前建议备份稳定版设置，以便回退。请重点验证 XTerminal 密码和私钥导入、插件在 Beta 上的加载、自定义字体的字距和行高、SSH 首屏配色，以及 macOS 的全屏和显示缩放切换。

### English

The first 2.3.4 beta builds on stable `v2.3.3`, adds XTerminal SSH import, streamlines first-run setup, and improves terminal typography, scrolling, and colors.

#### Connections and first-run setup

- Added SSH import from XTerminal. Passwords and key passphrases included in the export go to protected credential storage and stay out of the preview. XTerminal exports do not contain private key data; select the original key file alongside the export to copy it. Jump chains and non-SSH connections are not imported.
- Shortened first-run setup, trimmed the feature tour, and put the theme preview and common controls such as terminal fonts in one step. New profiles default to Code Light and GitHub Dark.

#### Terminal and workspace

- Added a terminal character spacing control and based line height on the selected font’s native metrics. The settings preview reflects both controls. Saved line heights are converted on upgrade to keep row spacing close to what it was.
- Aligned Latin and CJK text and prompt icons on a shared baseline, and improved pixel alignment for Powerline separators, Braille dots, underlines, and outline cursors. On macOS, dark text has clearer edges on opaque light backgrounds without affecting selected text.
- Applied the chosen palette to the first SSH frame and kept the sidebar collapsed when opening an SSH terminal. Prevented stretched frames during macOS fullscreen and display scaling changes (PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801)).
- Overlaid terminal scrollbars without taking up content width. Search highlights remain visible while scrolling, scrollbar drags can cross split-pane boundaries, and clicks outside the thumb go to the terminal (PR [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802)).
- Dimmed host tools on screens such as Home and Settings. Tooltips identify the local machine when there is no active SSH connection and point to setup instructions when OxideSens is off.
- Refreshed the demo screenshots in all 11 READMEs and put the welcome screen first in the gallery.

#### Plugin compatibility and session security

- Fixed compatible plugins being rejected on beta builds. Stable-only version ranges are checked against the beta’s base version, while requirements that explicitly name prereleases still use the full version.
- Revoked Kitty file-transfer approval when the terminal session ends. An old dialog cannot approve a new session, and a late notification no longer clears a request from a reconnected session (PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)).

#### 👥 Contributors

- Thanks to @BilityLeu for the terminal startup and macOS fullscreen fixes and the scrollbar and search highlight improvements (PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801), [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802)).
- Thanks to @m00nLi for fixing Kitty file-transfer approval persisting after a session ended (PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)).

#### Upgrading and testing

Back up your stable settings before trying the beta so you can roll back. Check XTerminal password and key import, plugin loading on the beta, character spacing and line height with a custom font, the first SSH frame, and macOS fullscreen and display scaling transitions.
