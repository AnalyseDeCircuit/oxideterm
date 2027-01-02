# OxideTerm 稳定版更新日志

[English](stable-changelog.md)

稳定版按从新到旧排列。发布工作流会将每个版本小节与 `stable-changelog.md` 合并，
作为对应 GitHub Release 的双语更新说明。

## 2.7.0

v2.7.0 是 OxideTerm 迄今体量最大的一次正式版更新（距 v2.6.0 累计 450+ 次提交），全面引入 Modern UI（OxideSens）现代外壳、74 款内置主题与跨平台毛玻璃体系、内置 SQLite 数据库工作台与插件声明式 UI 2.0、全新 AI 对话工作台及终端/对话大纲、多路复用器按用户 sudo 切换、远程桌面零拷贝 GPU 渲染管线、三层隐私与防录屏保护、快捷命令双建议栏与无 Shell 集成命令折叠、16 种界面语言及 CLDR 复数规则，以及覆盖渲染、终端、SFTP、AI 与主机运维的 100+ 项全栈性能与稳定性优化。

![OxideTerm 2.7.0 Modern UI（OxideSens）浅色毛玻璃工作区](https://analysedecircuit.github.io/oxideterm-media/screenshots/2.7.0/modern-ui-light.png)

#### ✨ 本版必看亮点

- **Modern UI 现代外壳、74 款内置主题与跨平台毛玻璃**：新增与 Classic 并列的 Modern 视觉风格（新配置默认启用，可随时切回），内置主题扩充至 74 款并配备亮/暗双槽与 HSV 拾色器；macOS 切换为原生窗口模糊半径与跨页面统一毛玻璃透明度预算（PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)、PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)），并向 Windows 与 Linux 扩展透明工作区及毛玻璃能力门控（PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)）。
- **内置数据库工作台、开放数据库协议与插件声明式 UI 2.0**：内置一等 SQLite 工作台（高密度虚拟化 DataGrid、内联事务编辑、可视化 DDL、自动排布 ER 图、BI 图表与 DBA 工具箱），本地与 SFTP 的 SQLite 预览直接走内置只读工作台；同步抽离 `oxideterm-db-core` / `oxideterm-gpui-database` 与 `db.*` 协议开放整套原生数据库 UI 与宿主托管 SSH 隧道，并为插件新增声明式 UI 2.0（复杂排版、菜单、浮层与原生图表）。
- **OxideSens AI 工作台、双大纲与流式输入框打磨**：新增完整 AI 对话工作台（标题与正文全文检索、按当前主机/进行中/已归档筛选、批量归档删除），上线可开关的 AI 对话大纲与终端命令大纲导轨浮层，轻量化 AI 窄栏 Markdown 发丝线表格与有界可滚动输入框，并新增低功耗空心游走流光边框。
- **远程桌面零拷贝 GPU 渲染管线与三层隐私保护**：在 macOS / Windows / Linux 上打通共享帧传输与 Metal / D3D11 / WGPU 原生表面后台合成、软/硬解策略切换及每连接启动分辨率；同步上线系统级防录屏、悬停窥视毛玻璃幕布、终端实时密钥/IP 打码与全工作区隐私遮罩。
- **终端引擎、快捷命令与主机运维全面跃升**：支持无 Shell 集成命令边界推断折叠（PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)）、终端内联建议栏与底栏快捷命令填入、视口自适应行号/时间戳、全套 OSC 协议界面、终端会话日志浏览器（[#489](https://github.com/AnalyseDeCircuit/oxideterm/issues/489)）、启动自动恢复上次工作区布局与活动会话栏「全部重连」（[#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)）、SSH 即时主机监控（PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)）、Tmux / Zellij / Herdr 远端用户 sudo 切换（PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)）、可隐藏/自由分组的右侧主机工具（[#1074](https://github.com/AnalyseDeCircuit/oxideterm/issues/1074)）及连接批量编辑（PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)）。
- **16 种界面语言与 100+ 项全栈性能优化**：新增俄语（PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)）、波兰语、乌克兰语、印尼语与土耳其语并引入 CLDR 复数规则；从 GPUI 图层重放与有界文本缓存到终端、SFTP、AI 与主机面板全面降内存提响应。

#### 🎨 界面、主题图库与工作区体验

- **Modern UI（OxideSens）工作区外壳**：推出与 Classic 并列的 Modern 外观风格（新配置默认启用，老配置升级提供一次性引导弹窗，也可随时在「设置 → 外观」或命令面板切换）；统一 `0–16px` 同心圆角层级、工作台顶部 `1px` 边线并在合并活跃标签正下方精准留白无缝衔接、首标签与左侧停靠栏平齐、右侧工具栏收拢进工作台边缘、浮动圆角终端底栏、远程桌面顶部停靠控制条、侧栏拖拽居中手柄以及大圆角窗口下的视口边缘避让。
- **跨平台窗口模糊与毛玻璃透明度预算**：macOS 窗口模糊背景改为透明 `NSWindow` 配合 `CGSSetWindowBackgroundBlurRadius`，模糊强度滑块实时映射真实模糊半径并修正中文字段「不透明度」文案（PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)）；终端及设置、首页、仪表盘、数据库、文件管理、通知/审计、云同步、知识库等主界面共享统一毛玻璃不透明度预算，移除停靠侧栏与工具栏冗余模糊叠影，避免多层叠底发黑与额外全屏模糊开销（PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)）；同步为 Windows / Linux 启用透明工作区并按平台渲染能力正确门控毛玻璃与壁纸优先级（PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)）。
- **全新「主题」图库与 41 款新内置主题**：独立「主题」设置页支持按全部 / 深色 / 浅色 / 自定义与「经典 / 矿物 / 意境」分类筛选，集中管理新建、导入与导出；重设计主题预览为随 Classic / Modern 外壳与明暗方案实时联动的微型 OxideTerm 工作区窗口，并在图库、选择器及跟随系统外观切换主题时启用平滑过渡动画；新增 41 款内置主题（总数达 74 款，含多款全新明暗、矿物与意境配色并精修内置主题命名），重调 `Spring Rice` 与 `Lunar Sea` 配色以提升亮底对比度与光标辨识度；支持应用与终端独立选色、跟随系统时的亮/暗双槽预览与编辑，并在主题编辑器、高亮规则、快速命令分类图标与本地文件收藏中全面支持 HSV 可视化拾色器。
- **字体分组搜索、UI 字体统一、编辑器光标与 Markdown 源码/阅读打磨**：终端字体与「设置 → 外观 → 界面字体」均升级为按内置/系统字体分组的可搜索选择器，并支持自定义字体栈；内置 JetBrains Mono 升级为 `JetBrainsMono NF`；将主题默认 UI 字体与 IDE、菜单、弹窗、命令面板、AI 和表单中写死的 `"SF Pro Text"` 统一改为 `.SystemUIFont` 并继承工作区 UI 字体设置，解决 macOS 小字号字符（如 `s`）粘连、自定义 UI 字体失效及终端右键菜单/浮层误继承终端等宽字体与行高的问题；文本编辑器光标扩展至 `100%` 完整行高以齐平选区与当前行高亮；Markdown 源码编辑器新增内置 LaTeX 数学公式（`$...$` / `$$...$$` / `math` 围栏）与遵循已装语言插件边界的嵌入代码块/HTML 语法高亮（增量解析与视口范围裁剪），渲染预览同步补齐 `math` / `katex` 别名并隔离 Mermaid / RaTeX 渲染异常以防崩溃；知识库、Remote IDE 与 SFTP 的 Markdown 预览统一启用 `1120px` 居中阅读限宽，将渲染后 Markdown 表格的一键 GFM 复制按钮外置至表格右上角，将普通引用重设计为轻量圆角竖线并精修 Callout 卡片，修复文档内锚点跳转、知识库顶栏 T 字分隔线与 SFTP 渲染预览无法滚动的问题（PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)），并为圆角容器、代码块与表格内缩滚动条避让圆角；翻新法律说明与第三方许可弹窗。
- **启动工作区布局恢复与「全部重连」**：退出与布局变更时将非敏感工作区元数据（标签顺序、分屏树与比例、活跃标签、环境色、本地 CWD 及连接引用，不含任何凭据）原子持久化至 `workspaces/last_layout.json`；在「设置 → 通用 → 启动」新增启动恢复策略（关闭 / 仅恢复标签布局（默认） / 恢复并自动重连），本地标签与纯本地分屏自动恢复，远端标签以带等比例分屏线框预览与待认证提示的原生占位页按需重连，自动重连跳过需交互输入密码/口令的主机以避免弹窗堆叠；退出应用、重启、关闭 SSH 与退出安装更新确认弹窗精简文案并按当前恢复策略动态提示；左侧活动会话栏标题栏新增「全部重连」快捷操作（[#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)）。
- **分屏、标签页、Zen 模式、锁屏与渲染打磨**：拖动分屏显示实时比例 HUD，支持任意窗格缩放、在深色/OLED/浅色主题下均匀柔和地降亮非活动分屏、标签环境色以及 Tab Scope 切换器（Modern 锚点气泡、Classic 居中弹窗）；对齐 Modern Zen 模式顶栏外观；左侧活动会话与连接管理栏空态保持纯净留白，主画布连接管理器采用与 Remote IDE 一致的毛玻璃徽章与快捷操作空状态，并统一收拢剩余 AI 与 SFTP 确认弹窗；命令面板展示已保存连接的协议图标与类型徽标；连接弹窗协议分页切换器移至右上角标题栏，并将已就绪插件徽标移至弹窗底部、统一未就绪告警横幅；合并知识库设置页至「AI」并移除 1.x → 2.0 迁移引导弹窗；Modern UI 锁屏新增光学玻璃徽章锁具外观、单行解锁与生物识别布局，优化便携启动页长路径换行；内置 Lucide 图标扩充 26 个高频图标，连接表单新增 17 个数据库与基础设施品牌图标；统一透明度/空间拆轨物理弹簧动效；全面清理 Modern UI 中 `.clip_rounded()` 弹窗、浮层、卡片、表格与 Markdown 块内部冗余的子元素圆角，消除连续圆角曲率不一致导致的四角月牙透色缝；消除分数 DPI 像素漂移并修复 WGPU 非 Quad 批次深度排序（PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)）。
- **OxideSens AI 对话工作台、大纲、统一工作日志与流式输入框打磨**：新增完整 AI 对话工作台（标题与正文全文搜索、按当前主机/进行中/已归档筛选、批量多选归档与删除、单条对话删除二次确认、单行撑满输入框行内重命名、行悬停操作置右下）及可开关的对话大纲导轨浮层；在「设置 → AI」新增可调 AI 对话窗口字号（[#1030](https://github.com/AnalyseDeCircuit/oxideterm/issues/1030)）；将多轮 Agent 思考与工具执行步骤收拢为单一统一工作日志；轻量化 AI 对话流排版（窄栏发丝线无厚框 Markdown 表格、单行吸顶问题条、用户消息分支切换与编辑/删除对齐同行、去掉免审模式冗余外框、内联工具耗时、限高 `180px` 内部滚动输入框），将 AI 提供商 API/代理协议与技能范围筛选升级为弹性分段控件，并为输出/待审批状态打造按圆角矩形周长等速游走的 `1px` 细微高亮弧线（壁纸/毛玻璃安全，空闲与失焦零重绘）。

#### 🗄️ 内置数据库工作台与开放插件协议

- **一等 SQLite 连接与原生数据库工作台**：SQLite 成为与 SSH / 串口 / 远程桌面并列的一等连接与活动会话类型，打开时校验文件头，内置可拖拽分栏、对象树（表 / 视图 / 索引 / 触发器）、多标签管理、5 大区域右键菜单与快捷键，以及 SQL 语法高亮、上下文补全、格式化、参数占位符、书签、精准锚点定位且不受壁纸染色影响的片段库/历史弹层与高危 SQL 二次确认。
- **高性能虚拟化 DataGrid**：新增独立 `oxideterm-gpui-datagrid` 组件，支持大数据量虚拟滚动、行内单元格编辑与多步 Undo/Redo（含变更 SQL 预览与事务原子提交）、可视化 `WHERE` 组合筛选、列显示/隐藏选择器、PK/FK 徽章与外键一键跳转、整行/整列/全选及多格式复制（值 / JSON / INSERT SQL）、单行插入/删除、焦点行号高亮，以及底栏自定义每页行数（1–5000）与直接跳页。
- **Inspector、ER 图、BI 图表与 DBA 工具箱**：单元格详情支持格式化 JSON、十六进制与 ASCII 对照、常见图片预览、秒/毫秒级 Unix 时间戳自动转 UTC 与二进制导出；交互式 ER 图支持 Sugiyama 横向分层自动排布、通道连线错位、孤立表归拢、一键「自动整理」、小地图、触控板双指平移/捏合缩放与 SVG 导出；提供可视化 DDL 设计器、库概览与 PRAGMA 维护浮层（完整性检查、`VACUUM`、`ANALYZE`、`WAL Checkpoint` 含只读保护）、全局搜索、Schema/数据对比、跨库导表、Mock 数据生成、多语言 Model/数据字典导出、CSV/JSON/XLSX/SQL 导入与 5 格式导出，以及一键柱状/折线/饼图；底层结合 SIMD 加速 UTF-8、十六进制与分隔符解析。
- **本地与 SFTP SQLite 预览收归内置**：本地文件管理器与 SFTP 预览 `.sqlite` / `.sqlite3` 及经文件头校验的 `.db` / `.db3` 文件时，直接以只读模式在内置工作台打开，SFTP 路径保留安全临时快照（`SnapshotDir`）与 WAL / Journal 一致性检查，不再提示安装 SQLite Preview 插件。
- **向插件开放整套原生数据库工作台**：抽离无引擎依赖的 `oxideterm-db-core`，将工作台演进为通用 `oxideterm-gpui-database`；插件清单新增向后兼容的 `workbench: "database"`、`supportsSshTunnel` 与 `database` 配置，宿主提供 `PluginDatabaseBackend` 与 `db.*` 协议（含大字段 `Deferred` 按需读取、结构化错误码、连接凭据自动零化与宿主托管的 SSH 跳板端口转发隧道）。

#### 🖥️ 远程桌面 GPU 渲染管线与体验

- **零拷贝共享帧与原生 GPU 表面**：在 macOS、Windows 与 Linux 上协商跨进程共享内存帧传输（对旧版对端保留 stdio 兼容），支持 Metal、D3D11 与 WGPU 原生 GPU 表面、无镜像 BGRA 帧槽位以及有序复制/填充批处理。
- **后台合成与软/硬解策略切换**：将帧合成移出 UI 绘制路径至后台合成器；新增视频解码策略（自动 / 优先硬解 / 仅用软解），支持全局默认、RDP / VNC / SPICE 单连接表单覆盖以及会话底部显示菜单实时切换，并展示当前解码后端与帧数/回退诊断；序列化 helper 恢复流程与规范化 RDP 视口尺寸请求。
- **启动分辨率预设与状态栏**：支持为每个连接保存启动分辨率（自动适应窗口或 1280×720 至 3840×2160 五档预设），稳定 VNC 状态指标排版并补齐 Fence RTT 本地化。

#### 🔒 隐私保护、安全与审计

- **三层隐私保护**：接入 macOS `NSWindowSharingType` 与 Windows `SetWindowDisplayAffinity` 系统级防截屏/防录屏；支持当前会话与窗格的悬停窥视毛玻璃幕布与标题栏常驻胶囊（单击直接展开下拉菜单，统一勾选切换隐私模式、隐私幕布、防截屏或一键关闭全部保护）；终端渲染层自动识别并打码常见密钥、令牌与 IP，并提供「脱敏复制」。
- **全工作区隐私遮罩与 AI 安全模式**：隐私遮罩覆盖动态 OSC 标题、Toast/通知与审计、主机工具、远程桌面、Known Hosts、AI Runbook/悬浮审批卡片、SQLite 敏感列/路径/检查器/搜索片段，以及 SFTP 与本地文件管理器路径；OxideSens 安全模式切换立即作用于当前进行中与排队中的对话轮次。
- **云同步、审计与 MCP 治理**：按 Classic / Modern 双风格重设计云同步配置/历史/差异视图、通知筛选栏（级别与类别升级为支持键盘导航的下拉选择器）与审计详情面板；MCP 客户端管理新增重命名、权限复制、凭据轮换、编辑器 IME 支持与按服务器自定义请求超时（`5–300s`，默认 `30s`；[#1084](https://github.com/AnalyseDeCircuit/oxideterm/issues/1084)），并修复单次请求超时误杀健康 stdio MCP 进程的问题（[#1086](https://github.com/AnalyseDeCircuit/oxideterm/issues/1086)）；修复 SSH 验证凭据在绑定对应传输尝试后再持久化的时序安全。

#### ⌨️ 终端引擎、快捷命令、会话与主机工具

- **Shell 集成、无集成命令折叠与全套 OSC 界面**：支持从 OSC 133 / 633 标记自动派生命令执行状态并与活动徽章解耦；重绘 OSC 7501 / 9;4 语义胶囊与 2px 进度条，新增 Gemini CLI、OpenCode 1、Copilot CLI 可选本地适配器；补齐 OSC 7577 应用内恢复弹窗、OSC 8 链接悬停预览、OSC 3008 底栏上下文胶囊与 OSC 9/99/777 后台标签高亮；为未配置 Shell 集成的本地和 SSH 终端新增可选命令边界推断与点击边栏折叠输出（PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)），在无 Shell 集成模式下于命令大纲中展示经校验的命令回显（PR [#1085](https://github.com/AnalyseDeCircuit/oxideterm/pull/1085)），并修复命令块复制/折叠（PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)）、Fish 动态时间戳提示符与待处理 AI 命令恢复（PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)）以及清屏后残留幽灵命令标记（PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)）。
- **快捷命令双建议栏、命令发送器增强、命令大纲、视口自适应边栏与 DEC 焦点交接**：终端光标下的内联建议弹层与底部命令栏自动建议菜单均接入快捷命令（按名称与正文检索，按当前窗格协议/主机过滤，单行统一只填入不执行，带参数/多行拉起参数弹窗或命令栏编辑）；展开态命令发送器恢复编辑器行号与当前行高亮、支持按发送器独立切换语法高亮语言（默认 `Bash`）、为模式/节流/目标范围分段控件接入弹性滑块动效、切换界面语言时即时刷新占位文案与右键菜单，并将最小展开高度下调至 `180px`；新增由 `oxideterm-terminal-lens` 解析引擎驱动、可在设置中开关的终端右上角命令大纲导轨与悬停浮层；时间戳改为写入网格时记录并支持精度选择，命令折叠与长行视图保持真实物理行号，行号采用与编辑器一致的当前行/选中行高亮且自动在视口内扣减宽度不溢出（横向滚动严格保留给长行视图，选项齿轮不再误亮）；支持一键隐藏/恢复终端底栏；全屏 TUI 焦点交接改由 DEC 备用屏模式自动驱动。
- **键盘协议、Unicode、图形与 tmux**：统一路由 Kitty 键盘协议、CSI-u 与 Win32 按键事件；扩展 DEC 字符集、REP 与查询序列；优化 Unicode 双向文本、宽字符与 IME 跟随回显列宽；修正 Kitty / Sixel 终端图片跨分屏裁切；强化 tmux 控制模式（窗格上下文隔离、嵌套客户端路由、copy mode 恢复、隐藏窗格延迟抓取、passthrough 保护、外层焦点恢复 PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048) 与录制中增量编码 tmux 布局和图形）；修复多字节/控制序列跨读截断、Unix PTY 退出截断尾部输出、Windows ConPTY 放大丢提示行与 Windows PTY 批量读取就绪重挂（PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)）；URL 识别保留方括号 IPv6 与成对定界符（PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)）。
- **日志浏览器、登录动作、触发器、受限高级正则与配置增强**：新增只读终端会话日志浏览器（[#489](https://github.com/AnalyseDeCircuit/oxideterm/issues/489)）；SSH 登录动作与终端触发器支持匹配历史输出并复用正则捕获（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）；通过全新基础模块 `oxideterm-user-regex` 为 **SSH 登录前文匹配**、**桌面端终端搜索**（有界逻辑行模式、不随远端输出自动重刷）与 **共享编辑器查找替换**（全量移出 UI 线程、超限整批回滚）按线性优先策略接入有界 `fancy-regex` 环视断言与反向引用（带回溯/输入/时间预算与熔断），同时保持触发器、实时提示符、TOTP、高亮与语义着色为纯线性引擎（[#1061](https://github.com/AnalyseDeCircuit/oxideterm/issues/1061)）；快捷命令支持跨全部分类搜索并优先当前分类；本地终端配置支持自定义可执行文件与启动参数（修复内置 Shell 忽略启动参数并在命令/rc 覆盖参数时自动跳过 Shell 集成注入，按平台提供示例并采用响应式 2×2 表单分组）；`oxideterm ssh` 新增 `--name` 自定义临时连接显示名称（PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)）。
- **主机监控、多路复用器用户 sudo 切换、自定义工具栏、端口转发、WindTerm 凭据迁移与会话管理**：重设计 Classic / Modern 双模式主机监控面板（齐边发丝线分区、架构与 RTT 标识、CPU/内存迷你曲线与每核网格、双序列网络曲线、存储/GPU 卡片与按比例进程条）；SSH 底栏新增按主机记住偏好的快捷监控（PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)）；Tmux / Zellij / Herdr 多路复用器面板支持按远端用户通过 sudo 切换会话（支持已保存凭据实时复验、隔离零化密码输入、保持 AI 仍限定于登录账号，并统一三标签滑动动画；PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)）；右侧主机工具栏默认按「监控 / 运维 / 工具」三大类收敛并支持悬停固定，且支持完全隐藏任意工具与自由创建/排序自定义分组（[#1074](https://github.com/AnalyseDeCircuit/oxideterm/issues/1074)）；美化端口转发与远程监听端口表格（修复类型徽章拉满整列、卡片底部空白与圆角裁切，优化列宽、等宽数字、状态流量胶囊与窄画布折行）；升级 **WindTerm 导入器**，支持直接选择 WindTerm 配置目录或 `user.sessions` + `user.config`，通过 PBKDF2-HMAC-SHA3-512 + AES-256-CBC 解密已保存的 SSH 用户名、登录密码与私钥口令（兼容无主密码与主密码保护配置，未输入主密码时仍可跳过密码仅导入主机，所有明文与派生密钥均经 `Zeroizing` 保护且不落入预览与普通配置）；会话管理器支持批量编辑已保存连接（PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)），所有实时会话类型统一新增「断开并移除会话」。

#### 📁 SFTP、本地文件管理器、IDE 与插件生态

- **SFTP 与本地文件管理器**：在「设置 → SFTP → 性能」将 **SFTP 预览大小上限** 与 **本地预览大小上限** 改为 `1–512 MB` 数值输入（默认 10 MB）；本地文件管理器工具栏拆分独立刷新/书签按钮，左侧栏新增磁盘容量条、「最近访问」分组、居中空目录提示，并为收藏夹新增自定义图标（40 款常用图标）与自定义颜色（8 个预设色点 + HSV 调色盘，向后兼容旧版收藏文件）；本地常规纯文本预览统一接入可选中复制的只读编辑器并修复三位数预览计数器折行；移除本地文件管理器与 SFTP 路径面包屑末尾当前目录的 `120px` 固定截断上限（并将父级目录上限放宽至 `180px`），让长目录名自然占满地址栏可用宽度；SFTP 侧栏新增排序控件与忽略大小写排序；修复压缩包预览列对齐与时间换行、失败压缩保护已有 ZIP（PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)）、损坏 ZIP 同目录重试（PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050)）、仅对受支持 ZIP 显示解压（PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049)）以及阻止向源目录递归复制（PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)）。
- **IDE、远端文件预览插件联动、Remote Agent 与知识库 Runbook**：Remote IDE 全模式（Remote Agent、SSH Commands、Shell-IDE、SFTP）接入已安装的预览插件、内置图片、字体样张（TTF/OTF/WOFF）、压缩包目录（ZIP/TAR/TAR.GZ/TAR.ZST）、超限文本/日志分块流式只读预览与内置只读 SQLite 工作台（支持直接预览及在文本/预览间切换，强化私有临时目录权限、PEM 仅提取证书剔除私钥与 WAL 快照一致性检查；[#1083](https://github.com/AnalyseDeCircuit/oxideterm/discussions/1083)）；知识库 Runbook 改为点击代码块底部内联展开紧凑执行栏与可折叠输出卡片；IDE 项目搜索跳转沿用当前搜索模式（PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)），收紧 Modern 模式 IDE 标签栏并移除标签栏中冗余的下载按钮，统一 IDE 在壁纸/毛玻璃模式下的不透明度层级（消除双层叠色），优化文件树拖拽热区跨接分界线、滚动条贴齐右缘以及长文件名截断与文本绘制异常保护；Remote Agent 升级至 1.0.1（兼容协议 7）并接入主题化更新提示。
- **插件市场、声明式 UI 2.0、预览器与运行时能力**：插件市场重设计为响应式双栏卡片网格，升级改为后台暂存校验就绪再平滑替换旧助手进程，修复本地 ZIP 插件安装自阻塞问题并加固权限与 WASM 缓存；全面重设计 **PDF、字体、二进制与证书预览界面**（PDF 补齐双向滚动、固定工具栏、页码滑块连续拖拽、触控板捏合与 `Cmd/Ctrl + 滚轮` 缩放及 `25%–400%` 可输入缩放控件与 `25%` 步进按钮；字体预览补齐 WOFF 1.0 解包与 Unicode 字族解析）；引入 **声明式 UI 2.0**（复杂布局、菜单、浮层与原生图表），新增插件活跃会话、统一 Studio 连接表单、全高自适应声明式工作台与 `dataGrid` 控件，并向插件开放受控 `sshStream` 与 `sshConnections` 选项源。

#### ⚡ 全栈性能与内存优化（100+ 项提速）

- **GPUI 渲染底层与启动/多媒体管线**：启动阶段将工作区数据准备与本地交互终端启动移出 UI 线程；回迁有界文本缓存、Layer Replay（图层重放）与按需帧调度，复用共享动态纹理上传并跳过冗余初始化；远程桌面合并帧投递、自动挂起隐藏标签页帧投递并在关闭时即时释放帧纹理；优化共享 SIMD 像素变换，音频播放改用整帧 PCM 队列并将设备启动移出协议读取线程。
- **终端、编辑器、Markdown 与录制**：终端网格空白行懒分配、不变 ASCII 行快路径进入回滚、紧凑存储命令与时间戳并释放空闲解码/录制缓冲；Fig 补全规格移出输入路径刷新，历史检索先排序再做风险校验；编辑器缓冲区索引、语法高亮与折行改为增量更新；Markdown 长代码块窗口化渲染并复用增量高亮状态；终端录制改为有序流式输出与分页回放；tmux 复用解码缓冲与快照行。
- **SFTP、本地文件与预览**：大目录建立索引、将差异与文件任务移出主线程、消除冲突检查重复排序、共享目录列表与树行、收敛中断传输恢复范围；文件预览全面分页并复用预览资源。
- **AI 对话、知识库与 MCP**：AI 对话仅刷新脏行并按需懒渲染工具详情、流式增量推送工具与历史变更、复用提示词预算；知识库按集合索引文档并批量重建 BM25 快照；MCP 复用服务端会话、合并发现请求并限制工具输出体积。
- **主机运维、拓扑、连接与设置**：拓扑画布复用布局并剔除视口外卡片与连线；远端主机工具探测（容器、日志、软件包、端口与服务）全面改为有界流式读取，避免大输出尖峰；Kubernetes / 容器列表分页、系统服务按 ID 合并并虚拟化快照与日志、Known Hosts 按需加载与虚拟化筛选、会话管理器缓存筛选/拖拽行布局、端口转发仅刷新可见隧道统计、监控采样跨工具与拓扑共享；设置、壁纸与国际化标签全面共享快照与零拷贝借用；终端 Git 面板完整变更列表虚拟化并取消过期探测。

#### 🛠️ 传输协议、会话与平台稳定性加固

- **SSH、串口、Telnet、Mosh / ET 与 X11**：底层 SSH 引擎升级至 `russh 0.67.1` 与 `ssh-key 0.7.0`；导入与跳板连接严格遵循 OpenSSH 身份文件与 Agent 策略（[#1035](https://github.com/AnalyseDeCircuit/oxideterm/issues/1035)）；加固休眠唤醒、网络切换与按传输身份协同重连；优化 HTTP Proxy CONNECT 分片握手、安全密钥签名帧限制与提供方复用、WSL 图形会话生命周期隔离与终端广播批量索引；串口改为异步预检打开并保持交互输入，串口与 Telnet 切为就绪事件驱动 I/O；保证 Mosh 关闭与 ET / Mosh 故障不受队列背压阻塞；X11 转发限制握手超时并加固帧边界。
- **文件传输与容器写入**：加固 FTP、SCP、Kermit、Modem、SFTP 控制台与 `trzsz` 传输（限制重试、保留取消、原子落盘与降低缓冲）；Docker / Pod 文件写入先暂存校验大小再替换，容器文件下载改为流式传输并防止后到任务覆盖。
- **钥匙串、应用锁与便携模式**：应用锁持久化移出 UI 线程并优化 macOS 锁屏密码即时重绘与安全输入；限制 macOS 钥匙串等待超时，Windows 钥匙串分块写入失败自动回滚不完整分块；便携保险库变更采用原子发布，协调优雅退出与锁定启动持久化；日志记录在入队前先完成敏感脱敏并安全丢弃超长行。
- **会话生命周期与跨平台细节**：统一协调终端关闭、断开与配置删除边界，会话关闭时自动取消延迟触发器动作；AI ACP 调用严格绑定轮次并限制诊断与技能读取；修复 macOS AccessKit Touch Bar 销毁崩溃（[#1032](https://github.com/AnalyseDeCircuit/oxideterm/issues/1032)）、BLE 写入期间通知保活与分片边界、Linux `apt` 监控强制 `LC_ALL=C` 与已安装包统计、Windows 主机监控 PowerShell 探测命令行超限与超时本地 Shell 子进程树 Job Objects 清理、Windows 托盘恢复、macOS 外部唤起窗口置前、PowerShell 的 OSC 7 路径格式，以及下拉框滚轮滚动与设置滑块失败回滚。

#### 🌍 国际化与发布可靠性

- **16 种界面语言与 CLDR 复数规则**：新增俄语（`ru`，PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)）、波兰语（`pl`）、乌克兰语（`uk`）、印度尼西亚语（`id`）与土耳其语（`tr`）共 5 门语言的完整本地化及对应 README（界面语言由 11 种扩充至 16 种）；引入零依赖 CLDR 基数复数引擎并迁移全仓 151 组复数词条。
- **更新分发与安全**：打通 GitHub 与 AtomGit 双源更新清单；新增稳定版紧急撤回与防重放校验机制；重启应用与退出安装更新时明确提示对当前活动会话的影响，文本框聚焦时剪贴板快捷键优先作用于文本框。

#### ⚠️ 升级前须知

- **默认外壳**：全新安装默认启用 **Modern UI**；已有配置升级后保持原外观并提供一次性切换引导，可在「设置 → 外观」随时切换 Classic / Modern。
- **内置字体变更**：内置 JetBrains Mono 已升级为 `JetBrainsMono NF`；不再随包分发 Meslo 字体，若此前选用 Meslo，请在系统中自行安装后重新选择。
- **SQLite Preview 插件**：官方 `SQLite Preview` 插件已收口为 `<2.7.0`，自 2.7.0 起所有本地与 SFTP SQLite 预览均由内置只读工作台接管，可放心卸载旧插件。
- **设置入口调整**：原「知识库」独立设置页已合并入「AI」设置页；已移除早期的 1.x → 2.0 迁移引导弹窗。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：无集成命令边界推断（PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)）、无集成命令大纲校验回显（PR [#1085](https://github.com/AnalyseDeCircuit/oxideterm/pull/1085)）、批量编辑已保存连接（PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)）、登录动作与触发器历史输出捕获复用（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）、命令块复制/折叠修复（PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)）与清屏幽灵标记修复（PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)）。
- @borisxxz：本地文件递归复制防护（PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)）、外层 tmux 焦点恢复（PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048)）、ZIP 压缩/解压边界修复（PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049)、PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050)、PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)）、IDE 搜索跳转修复（PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)）与 URL IPv6/定界符范围修复（PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)）。
- @rarnu：macOS 原生窗口模糊与模糊强度控制、跨页面统一毛玻璃透明度预算、跨平台毛玻璃能力门控、多路复用器按用户 sudo 切换以及 SFTP Markdown 预览滚动修复（PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)、PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)、PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)、PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)、PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)）。
- @jim139129：SSH 工具栏按主机即时监控（PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)）与 Contributing 文档链接修复（PR [#1038](https://github.com/AnalyseDeCircuit/oxideterm/pull/1038)）。
- @qud0：俄语（`ru`）界面本地化与俄语 README（PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)）。
- @Chabuduo66：CLI 临时 SSH 连接自定义 `--name` 显示名称（PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)）。
- @allegrox：WGPU 非 Quad 批次深度排序修复（PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)）。
- @DirType：Windows PTY 批量读取后就绪态重注册修复（PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)）。
- @AnityaLab：Fish 动态时间戳提示符识别与待处理 AI 命令恢复（PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)）。

## 2.6.0

#### ✨ 本版必看亮点

- **浮动侧栏与禅模式回归**：顶部标题栏一键切换传统固定布局与毛玻璃浮动侧栏，浮动模式下左右侧栏可同时展开且不挤压终端宽度，切换禅模式也能完整保留原有布局。（PR [#1009](https://github.com/AnalyseDeCircuit/oxideterm/pull/1009)）
- **SSH 顺序登录动作**：支持为已保存的 SSH 连接配置多步登录序列，按字面或正则等待提示并发送文本或引用凭据，连续出现相同 `Password:` 提示也能分步区分与随时接管。（[#924](https://github.com/AnalyseDeCircuit/oxideterm/issues/924)、[#993](https://github.com/AnalyseDeCircuit/oxideterm/issues/993)）
- **AI 提供商加密自定义请求头**：所有 HTTP AI 提供商均支持配置自定义请求头，设置文件只存名称、值加密保存于本地钥匙串，并在子代理切换提供商、向量嵌入和模型拉取间严格隔离。（[#1016](https://github.com/AnalyseDeCircuit/oxideterm/issues/1016)）
- **免重连切编码与灵活日志管理**：终端底部工具栏「视图与规则」（`⚙`）弹层即可临时切换当前会话编码，支持随时导出缓冲区快照、达到大小上限后自动切分编号文件，以及在线 `tail -f` 实时跟踪日志。（[#1004](https://github.com/AnalyseDeCircuit/oxideterm/issues/1004)、[#1005](https://github.com/AnalyseDeCircuit/oxideterm/issues/1005)、PR [#1003](https://github.com/AnalyseDeCircuit/oxideterm/pull/1003)）
- **自研终端字节解析器与全链路渲染提速**：用 OxideTerm 自研批量字节解析器替代 VTE 并与 Mosh（Fernomade）共用；同步打通 SSH/PTY 零拷贝接入、滚回与快照共享、稀疏单元格脏区更新，以及帧行、文本排版与 GPUI 已排序字形批次复用。

#### 🪟 工作区、侧栏与导航

- **统一浮动侧栏与禅模式**：标题栏提供单一开关切换固定模式与毛玻璃浮动模式；进入浮动模式后，左右侧栏开关自动出现在标题栏对应两侧（使用系统原生标题栏时自动落在标签栏外缘），左右浮动抽屉可同时打开且不挤压终端。点击抽屉外部一次即可收起并直接触发目标控件；两侧偏好、活动面板与禅模式重启后自动恢复。（PR [#1009](https://github.com/AnalyseDeCircuit/oxideterm/pull/1009)）
- **浅色主题适配、对比度保底与浮层打磨**：清除终端 Git/Project 芯片、SFTP 差异视图、端口转发、主机工具（各健康监控子页、进程列表与拓扑画布）、本地文件管理器、IDE 及基础控件中的暗底硬编码色值与错误前景色，统一改用主题语义色；拉开暗色主题表面明度台阶并对全部 33 套内置主题施加 `text_muted` / `text_secondary` 对比度保底；全仓浮层统一改用明暗自适应阴影；终端底栏各项弹层（Git、项目、目录、提权、视图与规则、广播、录制）统一为一致的锚点间距与弹层外壳；优化亮色主题搭配暗色背景图的合成观感（提高亮色默认面板/卡片乳白不透明度、修正亮色夜间昼夜染色发黑、对暗色壁纸按亮度自动叠柔白纱，并修复窗口背景下的主题预览卡发灰问题）。
- **外观页精简预览、分段控件与信息层级打磨**：移除「设置 → 外观 → 背景」卡片内重复的第二张预览，仅在顶部主题区块保留一张随页面滚动的实时预览卡；分段控件、标签切换与设置左侧选中导航项改用清晰凹槽轨道加独立实底高光胶囊，避免在背景图上退化成漂浮纯文字，同时将未选中的设置导航图标收敛为次级色调以突出当前激活项；加强主窗口与 IDE 当前标签页的字重与对比度（统一 IDE 标签页顶部高亮条与 `shell_bg` 标签栏层次），柔化状态标签边框与协议微标，并在活动会话树与会话管理器中拉开「标题 / 正文 / 元数据」三层文字对比。
- **滚动条、焦点环、命令面板、无障碍与防干扰 Tooltip**：增强自定义滚动条悬停加宽提亮与点击轨道跳转，并为下拉框及各弹层补齐可见滚动条；消除会话树聚焦时的边框抖动，为滑块、单选框、分段标签页、下拉触发器和 IDE 标签页补齐键盘焦点环与悬停反馈；微调 Tooltip 和字号 HUD 圆角，让工作区与原生 Tooltip 在点击触发器时立即零动画隐藏、鼠标移出前不再重弹；命令面板改用中性选中底色、减淡快捷键键帽边框、保护主标题不被长副标题挤占、补齐列表项无障碍语义，并修复 Web 端悬停触发列表自动滚动的问题。同时在基础组件（`icon_button_with_tooltip`、`switch`、三态 `checkbox`、`confirm_dialog`、`choice_dialog`、`toast`、`segmented_control`）、共享工具栏/输入框/下拉框/滑块枢纽（含严禁暴露明文的密码框 `PasswordInput` 规则）以及主窗口/IDE 标签栏、左右活动栏与设置导航侧栏补齐 AccessKit 无障碍语义。
- **编辑器查找替换、IDE 工程搜索与状态栏**：为编辑器查找/替换输入框补齐焦点边框及整词匹配（`Ab`）切换按钮；修复 IDE 工程搜索在窄/矮视口下的截断问题，补齐滚动条与大小写不敏感匹配高亮；在 IDE 状态栏新增当前行/列号（等宽数字）与检测语言显示。
- **安全审计应用内确认弹窗与详情布局**：将安全审计中的系统 `window.prompt()` 替换为应用内可滚动确认弹窗（导出详情前展示脱敏预览），并将事件详情调整为紧凑的双列可滚动网格。
- **右键自定义三处工具栏**：在左侧活动栏、右侧主机工具栏与终端底部工具栏上右键，即可按需显示或隐藏各项入口（含插件图标、自动收纳到「更多工具」的次要工具，以及终端底栏按钮与状态信息），支持分栏一键恢复默认并锁定「设置」入口防误藏，配置跨重启持久化。
- **键盘翻页与 Windows 整页滚轮**：设置页与文件浏览器支持聚焦后的 `PageUp` / `PageDown` / `Home` / `End` 键盘翻页，兼顾文本输入、终端快捷键、SFTP 过滤列表与展开树节点（[#1014](https://github.com/AnalyseDeCircuit/oxideterm/issues/1014)）；修复 Windows 整页滚轮按接收视口换算的问题，在嵌套滚动边界顺畅移交并保持终端鼠标滚轮上报单位一致（[#1013](https://github.com/AnalyseDeCircuit/oxideterm/issues/1013)）。
- **SFTP 过滤、预览搜索与焦点恢复**：SFTP 与本地文件管理器切换目录时自动清空当前过滤词（刷新和另一侧窗格保持不变），并忽略大小写高亮文件名匹配项且不误染符号链接目标（[#1011](https://github.com/AnalyseDeCircuit/oxideterm/issues/1011)）。修复切换面板后迟到的 SFTP 响应抢回侧栏焦点或弹出过期提示的问题，修复 SFTP 预览与归档命令编辑器中聚焦查找/替换输入框时按键被弹窗拦截的问题，并补齐侧边栏嵌入 SFTP 预览编辑器的搜索快捷键。
- **后台会话恢复**：修复后台会话列表刚打开即关闭或被其他面板遮挡的问题；角标仅统计已转入后台的终端，重新打开时精准回到原会话。（PR [#1008](https://github.com/AnalyseDeCircuit/oxideterm/pull/1008)）
- **会话管理器手动拖拽排序与自定义顺序**：在会话管理器及侧栏主机树中新增持久化的「自定义顺序」排序项与条目上下插入指示线。将连接或隧道拖到目标条目上/下半区可按落点插入排序（自动切到自定义顺序并保留同组其余条目位置，跨组拖到条目上则同时移入目标分组并定位插入），拖到分组标题仍保持移入分组，拖动同级分组标题可调整分组顺序；尚未排过序的条目自动回落到上次使用的字段排序，排序设置随配置文件持久化和云同步。（[#760](https://github.com/AnalyseDeCircuit/oxideterm/issues/760)）
- **知识库 Markdown 工具栏重整**：将知识库编辑器工具栏统一为图标按钮，并把标题（`H1–H6`）、列表与插入项（代码块、图片、表格、分隔线、行内/块级公式）收拢进三个紧凑下拉菜单，窄分屏下同样清晰不拥挤。

#### 🔐 SSH 与 FTP

- **SSH 有序登录步骤**：新建或编辑已保存的 SSH 连接时，打开「登录动作 (Expect / Send)」即可在清晰的分组卡片界面中编排最多 32 个步骤（支持行内上下排序、删除及「文本 / 凭据」分段切换），按字面文本或正则等待提示，发送非敏感文本或引用凭据并可选追加回车。主机工具、端口转发探测与 IDE Shell 新开通道时同样会自动执行已配置的登录动作（仅在单条 SSH 传输内共享环境与通道选择，需要凭据的步骤保持授权门控，探测诊断自动脱敏登录回显，并在共享 IDE 保存时保留文件属主）。（[#993](https://github.com/AnalyseDeCircuit/oxideterm/issues/993)、PR [#1025](https://github.com/AnalyseDeCircuit/oxideterm/pull/1025)）
- **按连接关闭远端环境探测**：SSH 连接配置新增开关，可在受限或非标准主机上按需禁用自动远端环境探测。（PR [#1023](https://github.com/AnalyseDeCircuit/oxideterm/pull/1023)）
- **从 OpenSSH 配置探测 `sftp-server`**：SFTP 提权现在会自动解析 `sshd_config` 中的 `Subsystem sftp` 配置，以兼容非标准路径的 `sftp-server`。（PR [#1021](https://github.com/AnalyseDeCircuit/oxideterm/pull/1021)）
- **相同提示区分与本机隔离**：在 SSH 认证完成、交互终端就绪后开始匹配，兼容跨包到达的提示，每步发送后仅匹配新输出，确保连续多个 `Password:` 提示可分配不同凭据。仅可选用当前连接已启用的密码型提权凭据，且登录动作仅保存在本机。（[#924](https://github.com/AnalyseDeCircuit/oxideterm/issues/924)）
- **随时接管与超时保护**：终端顶部显示当前步骤，每步默认超时 30 秒（可调 1–300 秒）。手动输入、取消、超时或断开连接都会立即停止后续步骤；原有的「连接后执行」命令仅在全部步骤完成后运行。
- **macOS X11 转发**：启用 X11 转发的 SSH 连接现在按需在后台启动 XQuartz，避免额外弹出 `xterm` 窗口。若 XQuartz 启动失败，仍可正常使用 SSH 终端。
- **FTP 未保存密码提示与被动模式**：打开未在钥匙串保存密码的已存 FTP 连接时，改为先停在密码输入提示（提供显式的「使用空密码」与「保存密码到钥匙串」开关），不再直接拿空密码尝试登录并报 `530`。新增按连接配置的 **被动模式** 选项（**自动 / EPSV / PASV**）；在「自动」模式下，IPv4 初始 `EPSV` 探测被服务器以 `550` 拒绝时也会自动回退到 `PASV`，且不重放数据传输命令。（[AtomGit #1](https://atomgit.com/AnalyseDeCircuit/oxideterm/issues/1)）

#### 🖥️ 终端仿真、编码与日志

- **历史命令提示**：停止输入 120 毫秒后才自动弹出候选框，减少快速输入短命令时的闪烁。候选框展开后随输入即时更新，按快捷键可直接调出，无需等待。
- **按连接设置终端类型（`TERM`）**：SSH、本地/WSL、Telnet、容器/Docker 和 Eternal Terminal 支持选择预设或自定义 `TERM`。默认仍为 `xterm-256color`；如需将 `TERM` 设为专属的 `oxideterm`，请先在远端主机安装可选的 [oxideterm.terminfo](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/crates/terminal/oxideterm-terminal-engine/terminfo/oxideterm.terminfo)。
- **实时切换编码与乱码提示**：UTF-8 会话检测到编码不匹配时会给出切换建议；在终端底部工具栏的「视图与规则」（`⚙`）弹层中选择「编码」即可仅对当前窗格临时切换，无需重连也不会修改已保存的连接配置。串口连接表单与串口控制栏同步支持切换编码。（Mosh、ET、SFTP 控制台与录制回放不提供临时切换。）（[#1004](https://github.com/AnalyseDeCircuit/oxideterm/issues/1004)）
- **统一会话内终端高亮弹层**：重构底栏「视图与规则 → 终端高亮」子页，与编码和终端模式弹层保持一致宽度与紧凑布局；移除嵌套折叠分组，将语义着色、命令上下文和选中匹配改为顶部直出开关（存在会话覆盖时支持行内一键恢复继承），下方提供可滚动的规则集切换与连接级操作。
- **按需导出与日志轮转**：即使未提前开启会话日志，也可随时将当前终端缓冲区文本另存为文件；持续记录日志达到体积上限时，可选择停止记录或自动切分到新的编号文件。（[#1005](https://github.com/AnalyseDeCircuit/oxideterm/issues/1005)）
- **日志实时落盘**：有新输出时每约 500 毫秒刷新一次缓冲，连接期间即可直接用 `tail -f` 跟踪日志，末尾尚未换行的内容同样可见。（PR [#1003](https://github.com/AnalyseDeCircuit/oxideterm/pull/1003)）
- **Asciicast v3 回放与 v2 标记修复**：新增 asciicast v3 录像回放支持（跨事件累加相对时间间隔，单独保留标记与退出状态），内置录制器仍默认输出 v2 以保持兼容；同时修复 v2 标记事件混入终端输出的问题。

#### 🖥️ 终端兼容性

- **会话内切换仿真模式**：除 Mosh 外，包括串口和 BLE 在内的终端都可设置默认仿真模式。在底栏「视图与规则 → 终端模式」中可即时切换自动、xterm (VT420)、VT320、VT220、VT100 或 VT52，保留屏幕内容。临时更改 `TERM` 需重连后生效。
- **VT52 至 VT420 与 xterm 兼容性**：支持 G0–G3 字符集、国家字符集、单字节与 UTF-8 切换、双宽双高行、保护区与选择性擦除、插删列、矩形编辑、状态行和跨页复制。修复全屏反色后旧文字颜色未更新，以及 VT52 输出因分包方式不同而显示不一致的问题。
- **按键与设备应答**：回车键遵循换行模式，Kitty 和 Win32 键盘协议优先于传统按键设置。设备应答遵循 7/8 位发送模式，按键能力查询反映当前配置，分数缩放下的鼠标像素坐标与窗口尺寸报告保持一致。
- **自定义字形与功能键**：程序可通过 DECDLD 加载会话内点阵字形（DRCS），无需安装字体。按下通过 DECUDK 重新定义的功能键时，需逐次确认才会将内容发送至原会话，不录制、不广播。
- **剪贴板、进度与会话恢复**：修复 SSH 大段剪贴板回复中断、PNG 写入误报成功和设备自动应答打断登录动作的问题。改进标签页任务进度显示、缩放文字部分写入时的处理，以及关闭窗格和重启应用后的本地程序恢复行为。

#### ⚡ 终端引擎与性能

- **SSH 输出更平稳**：多批输出已到达时合并重绘，减少执行 `ls` 等命令时的画面跳动，无需等待后续数据。
- **自研字节解析器**：终端引擎与 Mosh 状态同步组件 Fernomade 共用自研批量字节解析器并各自维护屏幕状态，正式移除 VTE 依赖；补齐录制回放、跨包 UTF-8、长控制序列与最终画面一致性的回归测试。
- **终端兼容性验证**：使用 `vttest 2.7` 抽测了 VT52 识别、设备应答、双宽双高行、保护区、矩形操作和状态行。各指令的支持范围与限制见[终端控制序列表](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/crates/terminal/oxideterm-terminal-engine/CONTROL_SEQUENCES.md)。
- **超长控制序列防护**：普通 OSC 元数据上限 1 MiB，OSC 52 剪贴板负载上限 128 MiB，超限时整条丢弃而不执行被截断的指令，同时保留原有剪贴板授权校验。
- **零拷贝流接入与自适应解析**：常规终端输出（含 Unicode 与 CSI 序列）经由 modem 和 `trzsz` 过滤器时直接借用不再整块拷贝，跳过无用标记扫描并延迟屏蔽控制字符串；复用 SSH 输出缓冲与已验证 UTF-8 文本供触发器、提权提示与纯文本日志共享，将解码预检与触发器正则移出网格锁，按吞吐自适应调整 PTY/SSH 解析切片，并为流式会话按窗格调度有界后台消费。
- **共享滚回历史、增量快照与稀疏脏区**：直接读取紧凑历史并保留 Unicode 宽度提示，共享折行滚回分段并累积重排摘要，混合输出中批量处理短 Unicode 片段，结合批量 SGR 写入、彩色历史直出、跳过无效擦除及按行索引 Kitty 图片占位符降低引擎开销；快照共享未变更行、预计算列签名、复用逻辑行映射并向下传递稀疏单元格编辑，在会话锁繁忙时延后重绘而非阻塞界面帧。
- **缓存帧行、链接与 GPUI 字形批次复用**：终端视图按逻辑行缓存链接并跳过不必要的 URL 扫描，共享链接与语义高亮映射，在缓存帧中仅修补脏行，复用行提示、文本排版段与背景图层，并按缩放倍率将平滑滚动偏移对齐设备像素，避免滚动动画期间文字发糊；GPUI 场景回放可对符合条件的静态批次直接复用已排序字形实例，无需额外纹理。
- **键盘模式栈与滚动边距修复**：修复 Kitty 键盘模式栈淘汰旧条目时误改动窗口标题栈的问题，并在裁剪到末行前校验 DECSTBM 滚动边距有效性。

**OxideTerm 2.6.0 实测结果：**每个测试场景处理 **16 MiB** 数据，**预热 1 次，正式测量 3 次**，下表列出耗时和吞吐量各自的中位数。测试时间：**2026-12-25 18:07:50 UTC**。

| 测试场景 | 耗时中位数（ms） | 吞吐量中位数（MiB/s） |
| --- | ---: | ---: |
| 纯文本（`plain`） | 49.296 | 324.572 |
| ANSI（`ansi`） | 55.442 | 288.591 |
| Unicode（`unicode`） | 112.208 | 142.592 |
| 长 CSI（`long-csi`） | 51.973 | 307.854 |

下图将本次结果与此前记录的历次基准并列展示，深蓝色为 2.6.0。本测试测量进程到伪终端的吞吐量，不代表画面帧率或 GPU 呈现速度。

![OxideTerm 2.6.0 历次版本终端吞吐量对比](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.6.0-comparison.png)

#### 🤖 OxideSens AI 与 MCP

- **AI 提供商加密自定义请求头**：所有 HTTP AI 提供商均支持配置自定义请求头，内置 RFC 9110 校验并拦截传输层及内置鉴权/协议头。设置文件只记录名称，请求头值在界面中始终掩码显示且不回显明文，加密保存在本地独立钥匙串（`com.oxideterm.ai.headers`）；全面接入对话、Responses、向量嵌入、模型拉取与在线探测，并在子代理切换提供商时严格清空隔离。（[#1016](https://github.com/AnalyseDeCircuit/oxideterm/issues/1016)）
- **更稳健的多轮任务执行**：连接或终端引用过期时可自动找回原目标并重新核对权限，避免跨目标复用旧授权。等待终端命令时，在确认上一条命令退出或提示符返回前不抢发后续命令，超时报错不泄露终端原文，连续无进展自动暂停并明确区分手动接管、工具后回复中断与对话保存失败。同步将 AI 侧栏过小的硬编码字号提升至遵循系统 UI 缩放下限，并将 AI 模型选择器底部的三行入口收拢为单行内缩底栏，修复悬停底色溢出圆角边框的问题。

#### 🛡️ 主机工具与 Docker

- **按主机定制采集与有界重试**：可在侧栏为单台主机单独覆盖各工具的开关与采集间隔，或继承全局默认；连续失败的探测会自动停止重试并支持单独手动重探，不拖累其他项。主机级设置随 SSH 连接同步并按工具独立合并（优先以连接所属的已保存配置为准，避免被过期缓存遮蔽），AI、MCP 与插件读取主机数据时统一遵循该主机开关（MCP 局部更新配置时保留未指定的工具权限）。（PR [#1006](https://github.com/AnalyseDeCircuit/oxideterm/pull/1006)）
- **使用 `sudo` 只读监控 Docker**：SSH 用户无权访问 Docker 套接字时，可通过「使用 sudo 重试」建立只读通道，仅读取容器列表与资源用量，不保存密码也不授予容器管理权限，授权过期后自动暂停刷新。（[#982](https://github.com/AnalyseDeCircuit/oxideterm/issues/982)）

#### ⌨️ 远程桌面

- **发送按键菜单与自定义组合键**：在 RDP、VNC 和 SPICE 会话底栏新增统一的「发送按键」入口，向上弹层内置常用组合键（`Ctrl+Alt+Del`、`Ctrl+Shift+Esc`、`Alt+Tab`、`Alt+F4`、`Win+L`）、Windows 快捷键、Linux `TTY1–TTY7`、特殊按键、弹层内自定义修饰键组合与「释放卡住的按键」。菜单展开时隔离键盘输入不泄漏给远端，按协议门控不支持的按键并附带提示，发送或关闭后自动恢复远端焦点。（[#1017](https://github.com/AnalyseDeCircuit/oxideterm/issues/1017)）
- **修饰键映射预设与自定义按键映射**：为 RDP、VNC 和 SPICE 新增 4 种修饰键映射预设（直通、`Cmd → Ctrl`、交换 `Cmd ↔ Ctrl`、交换 `Alt ↔ Win`），按「会话 > 连接 > 全局」生效，并支持全局自定义本地快捷键到远端组合键的映射。可在底栏「发送按键 → 按键映射」中按会话临时切换、在连接表单中按连接指定默认预设，或在「设置 → 快捷键 → 远程桌面」统一配置全局预设与自定义规则。

#### 🐧 Linux 与 Nix

- **客户端窗口边框与几何修复**：Linux 主窗口与独立窗口支持随主题变化的圆角边框、阴影和缩放手柄；修复 X11 与 Wayland 下恢复窗口或切换标题栏模式时的尺寸与位置偏移。（[#1007](https://github.com/AnalyseDeCircuit/oxideterm/issues/1007)）
- **Nix 构建修复**：开发环境与打包锁定项目指定的 Rust 工具链，并补齐 SQLite 等构建依赖。（PR [#1002](https://github.com/AnalyseDeCircuit/oxideterm/pull/1002)）

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：固定/浮动侧栏与禅模式、后台会话恢复、按主机采集控制，以及主机工具与 IDE Shell 的 SSH 登录动作支持（PR [#1009](https://github.com/AnalyseDeCircuit/oxideterm/pull/1009)、PR [#1008](https://github.com/AnalyseDeCircuit/oxideterm/pull/1008)、PR [#1006](https://github.com/AnalyseDeCircuit/oxideterm/pull/1006)、PR [#1025](https://github.com/AnalyseDeCircuit/oxideterm/pull/1025)）。
- @closehandle：支持按 SSH 连接配置关闭远端环境探测（PR [#1023](https://github.com/AnalyseDeCircuit/oxideterm/pull/1023)）。
- @TrustAsia：活跃会话日志定时刷新落盘（PR [#1003](https://github.com/AnalyseDeCircuit/oxideterm/pull/1003)）。
- @Ecamika：NixOS 开发环境工具链锁定、缺失打包依赖修复，以及从 `sshd_config` 自动探测 `sftp-server` 路径（PR [#1002](https://github.com/AnalyseDeCircuit/oxideterm/pull/1002)、PR [#1021](https://github.com/AnalyseDeCircuit/oxideterm/pull/1021)）。

同时特别感谢 @hotime 提供 Linux 窗口尺寸问题的复现方式、参考补丁及桌面实机测试（[#1007](https://github.com/AnalyseDeCircuit/oxideterm/issues/1007)）。

## 2.5.7

#### ✨ 本版必看亮点

- **直接编辑远端文件**：右键即可用内置或外部编辑器打开文件，外部编辑器保存后可自动回传，遇到远端变更默认先询问。
- **按窗格提权与批量改权限**：在当前 SFTP 窗格使用 `sudo` 访问受限目录，或一次修改多个文件的 POSIX 权限。
- **切换目录少等待**：SFTP 浏览复用已有通道，重访目录可先看缓存，连续导航不再排队等旧目录读完。
- **终端批量处理输出**：新终端引擎复用行边界与字符宽度，减少中英文混排、彩色日志和高频刷新时的重复工作。
- **先看命令，再决定是否批准**：内置 AI 和外部 MCP 的审批框直接展示待发送的终端输入，并标明是否追加回车。

#### 📂 SFTP 编辑与权限

- **编辑器选择**：在侧栏或双栏文件列表中右键选择「编辑」，无需先打开预览。可在「设置 → SFTP 传输」配置默认编辑器、启动参数和扩展名关联；扩展名匹配优先于默认编辑器，也可通过「使用外部编辑器打开」临时指定。（[#929](https://github.com/AnalyseDeCircuit/oxideterm/issues/929)）
- **保存与回传**：外部编辑器默认开启自动回传，也可暂停或手动同步。若远端文件已被他人修改，默认会询问是覆盖远端、重新拉取，还是保留本地副本并暂停回传。
- **使用 sudo 提权**：从窗格菜单或权限不足提示进入，选择目标用户，支持免密 sudo、手动输入密码或使用已保存的提权凭据。需要远端允许在不分配 TTY 的情况下运行独立的 `sftp-server`；仅提供 `internal-sftp` 或强制 `requiretty` 的主机不支持此方式。（[#983](https://github.com/AnalyseDeCircuit/oxideterm/issues/983)）
- **提权范围**：状态栏标明当前提权身份，可随时退出。提权仅作用于当前窗格，其他窗格、控制台、AI、MCP 和插件不会继承；重连后需重新授权。提权传输只走 SFTP，不切换到 SCP 或 tar。
- **修改权限**：侧栏、双栏和目录树都支持单选或多选后右键修改权限。勾选框与八进制输入双向同步，多选时可只改指定权限位；支持 SetUID、SetGID 和 Sticky 位。无法读取的权限不再显示为 `000`。（[#986](https://github.com/AnalyseDeCircuit/oxideterm/issues/986)）

#### ⚡ SFTP 浏览与传输

- **目录浏览**：目录切换、展开目录树和路径补全复用浏览通道，文件传输仍按原有连接策略运行。浏览含大量符号链接的目录时，最多并发执行 8 个目标查询请求。
- **连续导航**：新请求可立即开始，旧请求在当前回包后停止继续读取并关闭目录句柄。快速切换时保留列表，超过 150 毫秒才在底部显示加载提示。
- **返回最近目录**：每个窗格最多缓存 8 个目录，合计不超过 4,096 项、约 2 MiB，有效期 30 秒。缓存按实际会话隔离；旧列表和缓存预览在服务器确认前不可用于文件操作。
- **大文件与批量传输**：同一 SSH 连接上的后续文件可沿用近期验证过的传输窗口，上传、下载分别调整。乱序到达的数据纳入下载缓冲预算，上传缓冲按协商的写入上限分配，目录下载不再为每个数据块计算延迟分位数。
- **超时与取消**：等待数据、队列空间和最后一批写入确认时也有超时保护。取消可打断传输等待和限速休眠，不会断开共享 SSH 连接。
- **下载重名处理**：按本地磁盘上的实际文件检查冲突，不再只看当前列表。「保留两者」会复查新文件名；若文件在下载开始前被其他程序创建，SFTP 和 SCP 会重新提示处理冲突。（[#994](https://github.com/AnalyseDeCircuit/oxideterm/issues/994)）
- **SFTP 访问说明**：用户指南补充了全局和单个连接的面板设置，以及为什么关闭自动打开面板后，远程 Shell 集成仍可能在后台访问 SFTP。（PR [#998](https://github.com/AnalyseDeCircuit/oxideterm/pull/998)）

#### 🔐 SSH、FTP 与 FTPS

- **批量 SSH 登录**：共用同一 TOTP 凭据的连接会在认证前排队，等待下一个验证码不再占用交互认证的超时时间。「避免重复使用验证码」默认开启，可按凭据调整。（PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000)）
- **连接管理器**：「会话管理器」更名为「连接管理器」，侧栏标题改为「连接管理」。在这里管理已保存的连接，在「活动会话」中查看正在使用的会话。
- **SSH 系统图标**：选择「自动识别」后，连接成功并识别出远端系统时，「连接管理」中的已保存连接与「活动会话」会同步更新图标。识别结果保存在本机，手动指定的图标不受影响。
- **FTPS 登录兼容性**：对于要求先登录再协商数据通道保护的服务器，修复了因命令顺序不兼容而导致的 `530` 错误。显式 FTPS 仍在证书和主机名验证通过后才发送凭据；服务器未接受加密数据通道时，连接会中止，不会降级为明文。
- **FTP 连接诊断**：首次连接、浏览目录时重连或为文件传输新建连接时，错误提示会区分登录前协商、账号认证和登录后初始化三个阶段。即使服务器都返回 `530`，也能看出失败发生在哪一步。
- **已保存的 FTP 密码**：凭据无法读取或保存记录已变化时，会在连接前提示重新输入，不再尝试用空密码登录。仍支持主动使用空密码。

#### 🖥️ 终端引擎与性能

- **统一终端引擎**：本地 PTY、SSH、串口、Telnet、Mosh、ET 和 tmux 等共用 `oxideterm-terminal-engine`。OxideTerm 独立维护从 Alacritty 演化而来的屏幕和历史存储代码，ANSI 指令由引擎解释，底层字节流仍由 VTE 解析。
- **批量写屏与历史记录**：解析、写屏和写入历史共用已验证的 UTF-8、行边界及列宽信息。中英文混排行可直接复用连续双宽字符区间，并在支持的 ARM64 和 x86-64 处理器上使用 SIMD 加速。
- **彩色日志与图文混排**：批量处理常用颜色和样式指令，减少 Shell 集成与终端对同一 OSC 序列的重复解析。同步刷新时按原顺序处理图形和文本，减少临时复制，处理完大型 OSC 消息后释放过大的缓冲区。
- **终端图片**：Kitty 图片分包到达时逐步解码，收到最后一包再显示，减少大型图片的临时复制。
- **光标移动与闪烁**：光标独立于文本布局绘制。仅光标闪烁时无需重建终端视图；移动光标时，未变化的文本行可复用已有布局。
- **选择、搜索与链接悬停**：拖选文本、切换搜索结果或悬停链接时，只更新受影响的高亮区域，复用未变化行的绘制指令。长行和折叠区域的搜索定位也会复用已有结果。
- **繁忙与空闲会话**：持续输出时优先重试当前聚焦窗格的画面更新；会话空闲时释放不再使用的读取资源。修复录制回放到结尾时最后一帧可能未显示的问题。

**OxideTerm 2.5.7 纯文本实测结果：**`plain` 场景处理 **16 MiB** 数据，**预热 1 次，正式测量 3 次**，下表列出耗时和吞吐量各自的中位数。测试时间：**2026-12-22 15:55:05 UTC**。

| 测试场景 | 耗时中位数（ms） | 吞吐量中位数（MiB/s） |
| --- | ---: | ---: |
| 纯文本（`plain`） | 53.740 | 297.729 |

下图将本次 `plain` 结果与此前记录的历次基准并列展示，深蓝色为 2.5.7。本测试测量进程到伪终端的吞吐量，不代表画面帧率或 GPU 呈现速度。

![OxideTerm 2.5.7 历次版本纯文本终端吞吐量对比](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.5.7-comparison.png)

#### ⌨️ 终端输入与快捷键

- **快捷键优先级**：在「设置 → 快捷键」选择「终端优先」，即可在 Bash 中用 `Ctrl+W` 删除前一个单词，而不关闭标签页。默认仍为「应用优先」，也可选择「自定义」，逐项决定终端获得焦点时哪些 `Ctrl + 字母` 组合键交给终端。（[#991](https://github.com/AnalyseDeCircuit/oxideterm/issues/991)）
- **区分回车与换行**：新增 xterm `modifyOtherKeys` 支持，并修正 Kitty 键盘协议下 `Shift+Enter` 的编码，让启用这些协议的终端程序能区分它和普通回车。未启用时保留原有按键行为。（[#991](https://github.com/AnalyseDeCircuit/oxideterm/issues/991)）
- **Windows 粘贴**：「使用 Ctrl+V 粘贴」与快捷键设置同步，支持改绑、取消绑定和冲突检测，也适用于 `Win+V` 剪贴板历史。修复自由输入模式抢占已配置快捷键的问题；关闭该选项后，默认仍可用 `Ctrl+Shift+V` 或 `Shift+Insert` 粘贴。（[#1001](https://github.com/AnalyseDeCircuit/oxideterm/issues/1001)）
- **命令提示与历史**：关闭「读取本地 Shell 历史」后，终端命令提示和底部命令栏都不再使用本地 Shell 历史，当前会话中输入的命令仍会保留。
- **命令发送器**：可单独隐藏底部命令栏的输入行。工具栏按钮与「显示命令发送器」设置同步，重启后保留选择。（[#926](https://github.com/AnalyseDeCircuit/oxideterm/issues/926)）

#### 🛡️ 主机工具、AI 与 MCP

- **AI 提供商独立代理**：每个提供商可跟随应用网络、直连，或使用系统、共享、自定义代理。自定义代理支持 HTTP、HTTPS 和 SOCKS5 及代理认证。代理密码存入凭据库，相同配置可复用连接，不影响其他提供商和应用请求。
- **MCP 后台连接**：调用 `nodes_connect` 时指定 `background: true`，即可通过返回的 `operation_ref` 查询进度或取消等待。取消不会断开已被终端、SFTP 或端口转发接管的共享连接。（PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000)）
- **按连接控制主机工具**：新增「启用主机工具」开关，默认开启。关闭后，该连接的主机监控、快照和运维工具不可用，也适用于 AI、MCP 和插件发起的主机工具请求。监控面板隐藏时停止相应的页面采样，连续失败时延长重试间隔。
- **审批预览**：内置 AI 工具卡收起参数时仍可查看待执行命令。外部 MCP 的「查看详情」直接展开当前请求；终端输入预览区分控制键和追加回车。修复浮动审批框只能拖动滚动条、不能用滚轮查看长命令的问题。（[#996](https://github.com/AnalyseDeCircuit/oxideterm/issues/996)）
- **工具调用与续聊**：达到最大工具轮数或单轮调用数量上限时显示具体原因。遇到轮数限制、临时流式错误或用户取消时，续聊保留已完整配对的工具调用和结果。最大工具轮数不再限于 30，默认仍为 25。（[#995](https://github.com/AnalyseDeCircuit/oxideterm/issues/995)）
- **AI 设置滚动**：在「提供商设置」和「模型上下文容量（高级）」中，滚轮优先滚动指针下的列表，到达边界后再交给外层页面，避免内外列表一起移动。

#### 🛠️ 桌面兼容性修复

- **Windows**：修复切换应用图标后，系统托盘已更新但任务栏仍显示旧图标的问题。
- **Ubuntu**：修复在 X11 和 XWayland 下首次启动应用时，Dock 可能未高亮当前窗口的问题。
- **Nix**：修正 `russh` 源码校验值与锁定版本不一致导致的构建失败。（PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000)）

#### 👥 贡献者

感谢以下贡献者参与本次更新：

- @TrustAsia：补充 SSH 连接时的 SFTP 面板设置与后台访问说明（PR [#998](https://github.com/AnalyseDeCircuit/oxideterm/pull/998)）。
- @BilityLeu：改进共享 TOTP 凭据的批量 SSH 登录，并为 MCP 增加可取消的后台连接（PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000)）。

## 2.5.6

#### ✨ 本版必看亮点

- **全界面收敛、二级右键菜单与新版快捷命令**：精简终端命令栏（含 Git / 目录 / 项目弹层）、SFTP 工具栏、标签页标题与两级右键菜单，并将快捷命令重构为带 28 条内置运维命令的紧凑抽屉。
- **27 款应用图标与 Windows 满幅图标升级**：新增 15 款暗黑质感与创意特别版应用图标并在外观设置中按四类分组展示，同步升级 Windows 全套 32 位满幅图标与高 DPI 大小图标加载。
- **SSH 连接失败智能诊断与恢复**：精准定位多级跳板失败跳数与网络/握手/认证/私钥/PTY 故障，提供脱敏诊断报告与一次性键盘交互（2FA）重试。
- **GPUI 0.3.0 / WGPU 31.0.1 引擎升级与全面降耗**：升级底层渲染栈，以事件驱动替代空闲轮询、按窗格与工具栏局部刷新，并消除嵌套毛玻璃模糊。
- **零留痕关闭日志与连接可靠性增强**：诊断日志升级为「关闭 / 标准 / 调试」三档（关闭时零写盘、不启日志队列）；SFTP 补齐超时边界与属主保留，并发 TOTP 自动排队防重放。

#### 🎨 界面收敛与交互体验

- **终端底部命令栏与弹层重构**：将次级选项收拢进单一「视图与规则」弹层（支持弹层内直切高亮规则），合并活跃广播按钮，移除重复录制控制与装饰性本地/远程图标，仅在开启长行视图时显示一键退出徽章，并去掉紧凑输入栏聚焦时的整条顶边高亮；重构 Git 弹层（一键 **Fetch / Pull / Push** 提至顶栏，精简为「更改 / 分支 / 更多」三页，干净工作区隐藏提交框，危险操作警示着色），目录弹层改为紧凑单行并支持单击进入、`←`/`→` 导航与搜索排序修正，同时修复芯片提示浮层遮挡弹层的问题。
- **SFTP 侧边栏与双栏工具栏精简**：嵌入式 SFTP 侧边栏由 12~13 个折行图标收拢为两行共 5 个图标与统一面板操作菜单（含单层书签切页及终端跟随/固定主机的角标圆点）；双栏 SFTP 顶栏减至左 3 右 4，`↑ 上级` 移至路径栏左侧，路径栏空白处支持单击直接编辑，修正本地根路径 `/` 图标，同步浏览按钮仅在开启时露出。
- **标签页瘦身与右键二级菜单**：SFTP、IDE 与端口转发标签去掉与独立图标重复的类型前缀（悬停提示保留完整类型与主机名），将简体中文标签统一为 `SFTP`，调整标签字号至 13px 并收紧留白；标签右键菜单（18 项 → 7 项）与终端窗格右键菜单（18~22 项 → 9 项）重构为带自动翻转与贴边裁剪的两级菜单。
- **新增 15 款应用图标与分组选择**：应用图标扩充至 27 款，新增 9 款暗黑与风格版（黑曜氧化、极夜哑黑、暗夜铜绿、锻造钛金、CRT 磷光、琥珀古董机、赛博霓虹、像素 8-Bit、微型终端窗）和 6 款创意特别版（日环蚀、立体机械键帽、LED 点阵、玻璃霓虹管、机械光圈、沉金焊盘），在外观设置中按「浅色 / 纯色 / 暗黑与风格 / 创意特别版」四组展示，并修正 `.oxide` 文档图标的右上缺缝对齐。
- **快捷命令、设置页与连接表单打磨**：快捷命令重构为等宽字体双行紧凑分类抽屉，内置运维命令由 11 条扩充至 28 条（覆盖系统、网络、磁盘与 Docker）；设置次级切换改为带底部分割线的下划线标签栏；连接表单中对 RDP / VNC / SPICE 插件明确区分「未安装 / 未启用 / 不可用 / 就绪」并提供对应安装/启用入口；修复 4K/超宽屏下侧边栏最小宽度偏宽的问题；统一错误与常规 Toast 的边框与底面表现。

#### 🔗 SSH 诊断、SFTP 与认证可靠性

- **SSH 连接失败智能诊断与快捷修复**：自动区分网络、握手、主机密钥、认证、私钥、Agent、PTY 与 Shell 阶段故障并标明多级跳板失败跳数；按失败原因提供编辑连接、选择私钥、调整算法、编辑跳板或一次性键盘交互（2FA）重试等快捷操作（不改动已保存认证策略），支持按白名单生成不含原始日志与凭据的脱敏诊断报告，并统一表单中的交互认证表述。
- **SFTP 请求超时边界与属主保留**：为 SFTP 通道打开、子系统初始化及 `stat`/`symlink_stat`/目录列举等元数据 RPC 补齐显式超时与错误映射，防止半开死链导致界面永久挂起；普通远程编辑保存同步支持尽力保留 `uid/gid`（先 `chown` 再 `chmod` 以保留 `setuid`/`setgid` 位），在服务端不支持或无权限时自动降级为仅保留权限。
- **同堡垒机并发 TOTP 防重放**：按 `totp_credential_id` 串行消费同一时间片的一次性验证码，同周期二次登录自动等待下一周期新码再提交（支持取消，不阻塞其他连接）。

#### ⚡ 渲染引擎、性能与平台体验

- **迁移至 Zed GPUI 0.3.0 与 WGPU 31.0.1**：同步适配全部 OxideTerm 补丁，修复跨 DPI 缩放时的过期字形缓存失效与 GPU 纹理上传失败校验，在 X11 下遵循 XIM 同步提交标记正确投递组合文本；桌面资源请求改为流式响应。
- **终端调度优化与毛玻璃降耗**：合并 SSH 终端唤醒、按窗格可见性调度解析与回收隐藏视图缓存、将历史搜索移出 UI 线程并在分屏竞争时优先服务聚焦窗格；将 AI 侧栏吸顶提示词保持为无嵌套毛玻璃的纯实色遮挡（豁免外层侧栏透明预算压制，避免下方滚动文字透字），并将底部命令栏与紧凑输入栏合并为单次模糊遍历。
- **空闲防唤醒与按需采样**：设置与连接文件改用系统文件通知，插件浮层随窗口与焦点更新，空闲时降低 Git 与项目检测频率并在命令结束后恢复；隐藏延迟指示器时停止采样（同连接并发采样共用请求，健康检查仍独立探测），隐藏窗口或锁定应用时暂停录屏计时与回放并在返回后自动追平进度。
- **多会话、输入与插件局部刷新**：活动会话侧栏每次刷新复用同一份列表，批量应用终端设置复用公共配置并保留各自背景与滚回设置；紧凑命令发射器输入局部刷新、广播按标签顺序单遍收集目标；同规则会话共享已编译触发器正则并提示编译错误；跨段拖选复用文本片段位置索引；插件工具栏按单个窗格局部更新并按当前语言复用译文。
- **Windows 满幅 32 位图标、元数据与安装源**：将 `icon.ico` 及全部 27 款变体 `.ico` 重导为 100% 满幅 32 位 RGBA（16–256px，去除 macOS 外圈透明留白与旧版小尺寸 8 位黑边锯齿），在 Win32 运行时按 DPI 分别加载 `SM_CXICON`（大图标）与 `SM_CXSMICON`（小图标/托盘）句柄；为 Windows 发布二进制嵌入并校验产品版本信息；同步更新全部 11 份 README 中的 Homebrew Cask（`brew install --cask oxideterm`）与 Winget（`winget install AnalyseDeCircuit.OxideTerm`）安装命令。

#### 🛠️ 日志隐私与稳定性修复

- **三档诊断日志与零留痕关闭模式**：「设置 → 帮助」中的调试日志开关改为「关闭 / 标准 / 调试」下拉框（兼容既有 `diagnostics.debugLogging` 配置）；选择「关闭」时不创建运行日志与崩溃日志、不启动后台非阻塞日志队列、停用并清空内存 Flight Recorder 且点击「打开日志」不触发快照落盘，切回「标准 / 调试」时惰性激活。
- **插件兼容性提示**：插件要求的版本与当前版本不符时，提示中显示实际运行的 OxideTerm 版本，而非插件管理界面组件的版本。
- **Windows 多显示器启动崩溃**：修复在不同缩放比例的显示器间恢复窗口时，窗口宽度或高度占满工作区可能导致应用启动后立即退出的问题，并保留副屏有效负坐标。（[#990](https://github.com/AnalyseDeCircuit/oxideterm/issues/990)）
- **Debian / Ubuntu 安装说明**：README 和发布说明改用 `sudo apt install ./OxideTerm_*_linux_*.deb` 由 APT 一步补齐依赖；若旧命令已使软件包未配置，运行 `sudo apt --fix-broken install` 即可完成。（[#989](https://github.com/AnalyseDeCircuit/oxideterm/issues/989)）
- **AI 命令跟踪与帮助页修复**：修复常见提示符或滚回缓冲写满时 AI 命令提示符跟踪死锁的问题；无活动会话时持久化草稿 AI 安全模式并在首次建会话时继承；将「帮助」页外部链接与目录打开移出 UI 线程，避免 Windows 上 `ShellExecuteW` 在输入分发期间重入消息循环。（[#987](https://github.com/AnalyseDeCircuit/oxideterm/issues/987)）

## 2.5.5

#### ✨ 本版必看亮点

- **Windows 原生 X11 转发**：免 `xauth` 本机回环与 X11 SECURITY 协商，支持受管 VcXsrv 插件及自动识别拉起系统 VcXsrv / Xming。
- **Linux 原生系统标题栏热切换**：外观设置一键在自定义标题栏与桌面原生边框间即时切换，无需重启。
- **统一可滚动悬浮审批条**：AI 实时工具审批与外部 Public MCP 请求统一在右下角直接预览并就地批准/拒绝。
- **一键复制当前终端**：通过 `Cmd/Ctrl+Shift+N` 或标签右键复制当前 SSH / 本地 / WSL 终端并继承工作目录。
- **核心体验与稳定性修复**：修复 Windows 大选区右键卡死、Linux 自动挂载拖卡文件管理器、Unix FTP 根目录为空与 WSL 目录跳转。

#### 🖥️ Windows、Linux 与平台体验

- **Windows 原生 X11 转发**：通过本机回环与 X11 SECURITY 协商支持 Windows 原生 X11 转发（无需本地 `xauth`），提供可选的受管 VcXsrv 运行时插件（支持 x64 / ARM64，多 SSH 会话共享），自动识别并拉起系统已安装的 VcXsrv / Xming，并在连接表单中实时展示 X11 运行时状态与插件安装引导。
- **Linux 系统原生标题栏**：外观设置新增「使用系统标题栏」开关，支持在不重启应用的前提下热切换自定义标题栏与桌面环境原生窗口边框。（[#977](https://github.com/AnalyseDeCircuit/oxideterm/issues/977)）
- **Linux DEB 桌面图标**：统一打包图标与桌面 ID，安装时刷新图标缓存，并在 `/usr/share/pixmaps` 补充主题回退链接，修复部分 Qt 与 Dock 启动器不显示图标的问题。（[#978](https://github.com/AnalyseDeCircuit/oxideterm/issues/978)）
- **在文件管理器中打开 WSL 终端目录**：正确解析当前活跃的 WSL 发行版、将标准盘符挂载映射为 Windows 路径，并在面包屑与返回上级导航中保留 UNC 共享根目录。（[#980](https://github.com/AnalyseDeCircuit/oxideterm/issues/980)）
- **Windows 自定义 Git Bash 探测**：按注册表、`PATH` 和常见安装路径准确识别自定义安装的 Git for Windows，不再将其他 Bash 误判为 Git Bash。（PR [#971](https://github.com/AnalyseDeCircuit/oxideterm/pull/971)）
- **Windows CLI `--cwd` 路径规范化**：改用 `dunce` 规范化工作目录，修复 `oxideterm terminal --cwd` 将 `\\?\` 扩展路径前缀带入 `cmd.exe`、PowerShell 与默认 Shell 提示符的问题。（[#985](https://github.com/AnalyseDeCircuit/oxideterm/issues/985)）

#### ⌨️ 终端与工作区

- **复制当前终端**：新增可自定义快捷键（`Cmd+Shift+N` / `Ctrl+Shift+N`）与标签页右键菜单「复制终端」，一键复制当前 SSH、本地或 WSL 终端并继承当前工作目录。（[#972](https://github.com/AnalyseDeCircuit/oxideterm/issues/972)）
- **右键菜单流畅度与 Windows 剪贴板**：修复存在大选区或跨折叠命令选区时打开终端右键菜单导致主线程卡死的问题（渲染前先过滤 Free-Type 条件，不再每帧提取历史）；优化 Windows 剪贴板写入为单遍流式 UTF-16/CRLF 编码，减少大文本复制时的峰值内存拷贝。
- **毛玻璃独立控制与背景流式加载**：将毛玻璃模糊强度与背景透明度解耦（强度为 0 时跳过模糊），并改为有界缓冲流式解码 PNG / JPEG 背景封面图。
- **Kermit 设置与命令面板**：将 Kermit 传输选项从 SSH 右键菜单移至「设置 → 终端 → 传输」持久化保存（与 XMODEM 并列），并在命令面板中为当前 SSH 和串口终端提供手动 Kermit 上传与接收入口。
- **密码框眼睛按钮居中**：修复新建/编辑连接表单与已保存密码框中的明文切换眼睛图标偏下的问题，在紧凑、舒适、宽松三种界面密度下均保持垂直居中。

#### 🤖 AI 助手与 MCP

- **统一可滚动悬浮审批条**：AI 实时工具审批不再因为命令较长或多行而隐藏「拒绝 / 允许一次」按钮，改为在浮窗内直接提供可滚动完整预览并就地审批；外部 Public MCP 待审批操作也接入同一个右下角悬浮条，支持直接点「批准 / 拒绝」或一键跳至 MCP 设置页（已打开 MCP 设置页时自动隐藏）。
- **旧版 MCP HTTP 网关兼容**：初始化遇到 method-not-found 时自动协商受支持的旧版 MCP 协议版本。（PR [#970](https://github.com/AnalyseDeCircuit/oxideterm/pull/970)）

#### 🔗 SSH、端口转发、文件与云同步

- **单跳 SSH 主机密钥预检**：从会话树直接发起的单跳 SSH 连接现在同样会预检未知主机密钥并弹出信任确认，不再在传输层直接报错失败。（PR [#976](https://github.com/AnalyseDeCircuit/oxideterm/pull/976)）
- **远端监听端口归属区分与即时扫描**：远端监听端口列表现区分「我的远端转发 / 其他 SSH 隧道 / 普通服务」并提供筛选标签（[#975](https://github.com/AnalyseDeCircuit/oxideterm/issues/975)）；首次采样即展示检测结果，不再等待延迟轮询。（PR [#974](https://github.com/AnalyseDeCircuit/oxideterm/pull/974)）
- **FTP 根目录读取修复**：兼容 Unix FTP 服务器的 RFC 3659 `OS.unix=symlink` / `slink:` 字段、5 位 `UNIX.mode`、POSIX ACL 标记（`+`/`.`/`@`），并在根目录列举受限时自动回退 `CWD` + 无参 `MLSD`/`LIST`。
- **Linux 本地目录异步加载**：容量查询前跳过自动挂载路径，并将磁盘探测与本地目录读取移出 UI 线程，避免失效挂载点拖卡文件管理器和 SFTP 面板。（[#981](https://github.com/AnalyseDeCircuit/oxideterm/issues/981)）
- **云同步本地导出核对**：导出前列出未勾选但关联了端口转发规则的 SSH 连接，需明确确认后才在本次导出中跳过孤立规则。
- **主机工具容器探测与状态清理**：在没有容器引擎的主机上，自动探测失败改为静默且不再随生命周期轮询反复重试（手动刷新仍可重试并提示一次）；关闭、重连、切换主机或关闭容器监控时统一清空容器状态并丢弃迟到的在途采集结果。（PR [#984](https://github.com/AnalyseDeCircuit/oxideterm/pull/984)）
- **插件授权与录屏回放修复**：插件设备授权进度仅回报给发起进程；回放旧版录屏时规范化网格高度以兼容历史记录格式。

#### 👥 贡献者

感谢以下贡献者参与本次更新：

- @samchaolau：远端端口首次采样即时展示与单跳 SSH 主机密钥预检（PR [#974](https://github.com/AnalyseDeCircuit/oxideterm/pull/974)、PR [#976](https://github.com/AnalyseDeCircuit/oxideterm/pull/976)）。
- @sichunqin：旧版 MCP HTTP 网关协议协商与 Windows 自定义 Git Bash 探测（PR [#970](https://github.com/AnalyseDeCircuit/oxideterm/pull/970)、PR [#971](https://github.com/AnalyseDeCircuit/oxideterm/pull/971)）。
- @moro-s：主机工具容器探测静默单次失败与随会话重置容器状态（PR [#984](https://github.com/AnalyseDeCircuit/oxideterm/pull/984)）。

## 2.5.4

OxideTerm 2.5.4 支持在同一窗口并排使用两组标签。左边盯着生产日志，右边切换测试环境，两边互不打断。这一版还优化了大量历史记录下的窗口缩放，减少了同时打开多个终端时的内存开销。

#### 🗂️ 工作区与会话管理

- **独立标签组**：右键点击标签页，选择「移至另一标签组」。两组各有自己的标签栏和当前标签，组内仍可分屏。移动标签不会中断会话，调整两组宽度后会记住分隔线位置。（PR [#955](https://github.com/AnalyseDeCircuit/oxideterm/pull/955)）
- **侧边栏换位**：右键选择「交换左右侧边栏」，即可把活动会话和主机工具整组换到另一侧。当前选中的主机、面板状态和监控任务都会保留，下次启动沿用新布局。（PR [#953](https://github.com/AnalyseDeCircuit/oxideterm/pull/953)）
- **关闭最后一个窗格**：「关闭窗格」快捷键在只剩一个窗格时会关闭当前标签页，与点击窗格关闭按钮一致，并保留相应的关闭确认。（PR [#967](https://github.com/AnalyseDeCircuit/oxideterm/pull/967)）
- **拼音搜主机**：会话管理器和命令面板支持用全拼或拼音首字母查找中文主机名。例如，输入 `shanghai` 或 `sh` 即可匹配「上海」。
- **滚动与调整宽度**：修复了拖动左侧面板的垂直滚动条时容易误调面板宽度的问题。

#### ⌨️ 终端阅读与复制

- **长行查看**：从终端菜单或命令面板开启「长行查看模式」，横向滚动查看宽表格和长日志，不改变远端终端列数。进入备用屏幕或应用接管鼠标时会暂时停用。
- **全选与复制全部**：终端右键菜单和可自定义的快捷键现在能覆盖当前屏幕及仍保留的滚动历史。「复制全部」不改变选区或滚动位置，单次提取上限为 32 MiB。（PR [#954](https://github.com/AnalyseDeCircuit/oxideterm/pull/954)）
- **复制命令及输出**：在命令块上单击复制按钮，仍然只复制输出。展开复制选项可单独复制命令，或把命令和输出一起复制，方便提交故障报告。
- **鼠标选择优先级**：默认「应用优先」，按住 `Shift` 拖动可选字。改为「终端优先」后可直接拖选，按住 `Alt`（macOS 为 `Option`）把拖动交给应用。已有的「按住 Shift 才能选择文本」设置优先。（PR [#956](https://github.com/AnalyseDeCircuit/oxideterm/pull/956)）

#### ⚡ 终端性能与内存

- **调整窗口时的历史重排**：调整分屏、窗口宽度或字号时，终端按页计算折行变化。连续拖动窗口时，暂时看不到的历史页可以跳过中间尺寸，等滚动到那一页再按最终宽度排版。
- **中文与 Unicode 输出**：减少重复判断字符边界的开销，扩大中文等 Unicode 文本的批量写入范围。向上翻看日志或保留选区时，新输出也能继续批量写入。
- **高负载下的输入**：本地终端和 SSH 在大批量输出之间给按键和 `Ctrl+C` 留出处理时间。粘贴等依赖终端模式的操作仍按先后顺序处理。
- **首次打开终端**：中日韩字体设为自动时，只有遇到需要这些字形的文本才加载内置的 Maple Mono 后备字体。macOS 还减少了注册字体时的整份数据拷贝。
- **多会话内存**：多个窗格共享已编译的内置语义高亮规则。本地终端每块预读缓冲区从 8 KiB 起步，填满后再扩至 64 KiB，减少空闲会话的预分配。
- **高分辨率背景**：静态背景成功上传到 GPU 后可释放 CPU 端的像素副本。设置页只在预览可见时加载图片，动画背景不再因同一帧内的重复状态更新反复唤醒解码器。
- **性能面板**：将「输入延迟」改为「输入 → 下一帧」，按输入到下一帧的时间计量，不再把后台输出当作命令回显。

#### 📁 文件传输与串口

- **原生 Kermit**：终端菜单新增 Kermit 上传和接收。可选择二进制模式或 UTF-8、Latin-1 文本模式，支持递归传输目录。遇到同名文件时可选择重命名、跳过或覆盖。
- **续传与传输速度**：对端支持时可协商长包和滑动窗口，SSH 会话还可选择流式传输。二进制文件可请求断点续传，接收时会核对文件身份和续传位置。
- **U-Boot `loadb`**：识别设备的接收提示后，可直接选择单个文件发送。按对端能力使用长包或短包，串口超时会考虑波特率，传输中可按 `Ctrl+C` 取消。
- **ZMODEM 与 trzsz**：修复了中文输出后 `sz` 可能一直等待、分段到达的握手未被识别，以及协商时无法取消的问题。传输结束后保留紧随其后的 Shell 提示符，减少与 trzsz 同时识别时的干扰。
- **SFTP 路径书签**：可以直接编辑书签的本地目录、远端目录及同步浏览选项。悬停可预览两侧路径；重复收藏时可更新已有书签，本地目录失效时会提示修复。

#### 🔗 SSH 重连、转发与命令行

- **SSH 连接进度**：从解析密钥、执行连接前命令开始就显示进度和错误。修复了 SSH 已重连、活动会话却仍在转圈的问题。（PR [#964](https://github.com/AnalyseDeCircuit/oxideterm/pull/964)）
- **从命令面板重新打开连接**：优先切回可用终端。原 Shell 已退出时会在原窗格恢复，重复打开同一离线连接只排队一次。（PR [#964](https://github.com/AnalyseDeCircuit/oxideterm/pull/964)）
- **端口转发提示**：本地转发和动态转发绑定失败时，只有明确指定 1–1023 端口且权限不足才会提示可能需要提权。（PR [#965](https://github.com/AnalyseDeCircuit/oxideterm/pull/965)）
- **CLI 共享登录与空密码**：`connections create` 和 `connections edit` 可用 `--auth login-credential --login-credential "Team SSH"` 绑定已有凭据，或用 `--auth empty-password` 指定空密码。JSON 支持为目标主机和每个跳板分别设置。（PR [#969](https://github.com/AnalyseDeCircuit/oxideterm/pull/969)）
- **CLI 编辑与预览**：连接和凭据优先匹配准确 ID，重名时需指定 ID。`--dry-run` 会列出跳板增删及认证绑定变化，不显示密码。启用 Kerberos 优先认证时，`--auth` 只更换备用方式；用 `--clear-kerberos` 可关闭优先认证。主机和跳板均不再接受端口 `0`。（PR [#969](https://github.com/AnalyseDeCircuit/oxideterm/pull/969)）

#### 🖥️ 主机工具与 AI 助手

- **独立刷新间隔**：系统监控、进程列表、GPU / NPU 监控和容器列表可以分别设置采样间隔，点击面板上的时间即可切换。服务、日志、监听端口和文件系统默认手动刷新，也可在面板可见时自动刷新。
- **监控目标与容器开关**：主机工具显示已保存的连接名称，便于区分相似主机。关闭容器监控后立即停止刷新，之前发出的请求即使稍后返回，也不会重新填充列表。
- **后台 AI 操作确认**：其他对话或智能体等待确认时，浮窗会显示待处理请求，不打断当前输入。可直接拒绝，部分操作可选择「允许一次」。预览不完整时，需打开 AI 面板核对全文后再批准。

#### 🛠️ 输入、更新与平台修复

- **密码输入**：修复了密码框无法粘贴或重复粘贴的问题。Windows、macOS、X11 和 Wayland 下的密码框不再触发输入法组合候选，仍支持直接输入和粘贴 Unicode 文本。
- **编辑快捷键**：在命令发射器、SFTP 等输入框和展开的编辑器之间切换时，全选、复制、剪切、粘贴和撤销只作用于当前输入框。切换焦点会保留草稿并清理旧选区和输入法组合状态。
- **应用更新**：更新提示和「帮助与关于」页面现在显示下载速度和预计剩余时间，更新失败时可以复制错误信息。
- **Linux / X11**：修复了部分使用 RandR 的 X11 桌面环境中，OxideTerm 启动时因显示器索引错误而崩溃的问题。

#### 👥 贡献者

感谢以下贡献者参与本次更新：

- @ulventrek：侧边栏换位、终端全选与复制全部、独立标签组和鼠标选择优先级（PR [#953](https://github.com/AnalyseDeCircuit/oxideterm/pull/953)、PR [#954](https://github.com/AnalyseDeCircuit/oxideterm/pull/954)、PR [#955](https://github.com/AnalyseDeCircuit/oxideterm/pull/955)、PR [#956](https://github.com/AnalyseDeCircuit/oxideterm/pull/956)）。
- @BilityLeu：SSH 连接进度与重连恢复、CLI 共享登录和空密码支持（PR [#964](https://github.com/AnalyseDeCircuit/oxideterm/pull/964)、PR [#969](https://github.com/AnalyseDeCircuit/oxideterm/pull/969)）。
- @samchaolau：修正端口转发绑定失败时的权限提示（PR [#965](https://github.com/AnalyseDeCircuit/oxideterm/pull/965)）。
- @hehe77xiao：统一关闭最后一个窗格和关闭标签页的行为（PR [#967](https://github.com/AnalyseDeCircuit/oxideterm/pull/967)）。

## 2.5.3

OxideTerm 2.5.3 带来隐私优先的 AI 智能导入与双模式外部 AI 导入、SSH 密钥生成与一键公钥部署、4 层 AI 模型上下文窗口自动发现、主机列表隐私模式，以及终端紧凑存储与 Longbridge GPUI 0.3.16 升级，并同步修复了 ProxyJump 重复节点、传统加密 PEM 解密、更新默认代理与报错溢出等问题。

#### 🔗 连接管理、批量迁移与密钥工具

- **AI 智能导入与多客户端批量导入**：新增隐私优先的 **AI 智能导入**（本地 Fast Path、脱敏字段骨架与本机声明式解密/映射，凭据不离开本机；本地解密配方现已覆盖 XChaCha20-Poly1305、Argon2i/d、AES-192/ECB、EVP_BytesToKey、派生 IV 及字段级密码解密，并支持联网查格式文档与附加本地说明文档），原生新增 **Tabby、WinSCP、PuTTY、SuperPuTTY、Remote Desktop Manager (JSON)、Royal TS、mRemoteNG、FileZilla、Cyberduck、Transmit、ZOC、CSV** 导入器，升级 Xshell 整目录树与 RDP 连带导入，支持直接打开 `.xsh` / `.xrdp` 会话文件与 `jms://` 链接。
- **外部 AI 导入重设计与多协议 JSON 规范**：为无需内置 AI 服务商的外部导入新增 **JSON 转换** 与 **单文件 Python 3 本地转换脚本** 双模式本地化提示词、包含全部 6 种协议（`ssh` / `sftp` / `ftp` / `ftps` / `rdp` / `vnc`）及 `proxy_chain` / `auth_type` / `password` 的多协议示例与在线 Schema/解析器源码参考链接；后端解析器新增严格 JSON 边界扫描、常见字段别名容错、逐条脱敏错误提示、密码跳过提醒，并在外部 AI 面板新增「选择 JSON 文件」入口。
- **SSH 密钥生成与一键公钥部署（图形化 `ssh-copy-id`）**：支持在设置页本机生成 Ed25519 / RSA / ECDSA OpenSSH 密钥对并纳管，同时支持在侧边栏、连接管理器、仪表盘拓扑画布与命令面板一键将受管公钥部署至活跃 SSH 主机——POSIX 远端按 `0700`/`0600` 权限原子写入并自动去重，Windows OpenSSH 远端写入用户 `.ssh\authorized_keys` 并提示管理员账户注意事项（[#842](https://github.com/AnalyseDeCircuit/oxideterm/issues/842)）。
- **修复 SSH ProxyJump 重复节点与跳板机名称丢失**：通过 `proxy_chain` 打开已保存的跳板连接时优先复用匹配路由、持久化跳板来源连接 ID 以保留跳板机名称，并在重启恢复会话树时清理已确认重复的失效路由，同时完整保留仍在被终端、SFTP、转发或子节点使用的共享连接（[#791](https://github.com/AnalyseDeCircuit/oxideterm/issues/791)）。
- **传统加密 PEM 私钥只读解密与报错分类修复**：在底层 `russh` 补齐传统加密 PEM 私钥（`Proc-Type: 4,ENCRYPTED` + `DES-EDE3-CBC`、`AES-192-CBC`、`AES-256-CBC`，遵循 OpenSSL `EVP_BytesToKey(MD5)`，派生密钥与明文缓冲全程零化且不提供 3DES 导出）的只读解密支持，并修正私钥解码错误分类，避免不支持的加密算法或格式再被误报为 `Invalid SSH key passphrase`（[#949](https://github.com/AnalyseDeCircuit/oxideterm/issues/949)）。
- **主机列表隐私模式（Privacy Mode）**：新增纯展示层、重启自动关闭的运行时隐私模式开关（侧边栏/会话管理器右键菜单、连接管理器工具栏、命令面板及默认快捷键 `Cmd+Shift+H` / `Ctrl+Shift+H`），一键掩码连接管理器、活动会话（含跳板链路与 Tooltip）、标签栏与窗口标题、欢迎页最近连接、命令面板、终端目标芯片、SFTP 远端标题与端口转发地址中的 IP/域名/账号，同时保留可读自定义别名。
- **动态发现目标列表本地副本（可选开启）**：新增 opt-in 设置，支持按发现源保存最近一次完整目标列表的本地副本并在重启后即时恢复；当发现源停用、配置变更或访问权限被撤销时自动清理持久化副本，并落实跨重启撤销代次隔离、私有文件权限与串行持久化写入（PR [#945](https://github.com/AnalyseDeCircuit/oxideterm/pull/945)）。
- **连接分组一键全部连接与默认展开选项**：主机分组右键与卡片菜单新增「连接分组」，可一键批量打开分组下所有可连接成员（PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)）；新增「主机列表默认展开分组」设置项以统一控制分组初始折叠状态（PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)）。
- **连接管理器多选批量操作、紧凑协议徽章与 32 枚 OS 图标**：在连接管理器标签页与侧边栏新增多选模式与批量操作；为连接管理器与活动会话行新增紧凑型协议徽章（含 SSH / SFTP / RDP 等）并提供统一显隐开关；补齐 32 枚经过授权核验的操作系统与发行版图标及第三方许可声明。
- **专属 `.oxide` 加密包图标、双击导入与 8 种外部 URI 协议对齐**：设计深色加密挂锁箱图标（含 16/24/32px 小尺寸独立优化）并完成 macOS / Windows / Linux 三端文件关联与应用内文件管理器图标接入，支持在系统文件管理器双击 `.oxide` 直接拉起导入对话框；打包与 Nix 配置同步对齐全部 8 种外部连接 URI 协议（`ssh://`、`telnet://`、`mosh://`、`et://`、`rdp://`、`vnc://`、`spice://`、`jms://`），并补充 `.oxide` 归档格式说明与离线解包示例文档。

#### 🤖 AI 上下文自动发现与交互体验

- **4 层模型上下文窗口自动发现与上下文设置页重设计**：将未知模型默认回退上限提升至 `128K`，扩展 `/models` 多种上下文长度字段与 Ollama `<arch>.context_length` 解析，支持从运行期上下文溢出报错中自学习实际窗口上限，并新增默认关闭、尊重离线模式的 `models.dev` 模型目录同步（附明确联网与隐私说明）；同步重设计 **AI → 上下文** 设置页，采用标准卡片布局、搜索与「全部 / 已自定义」筛选、默认仅展开当前活跃供应商、`128k` / `1m` 人性化输入与快捷档位，并仅在已覆写项显示重置按钮。
- **AI 提问卡片与表单弹窗打磨**：重设计 AI `ask_user` 交互式提问卡片视觉层级，并统一凭据、子代理、MCP、触发器与确认弹窗的表单间距和交互状态。

#### ⌨️ 终端体验、SFTP / 文件管理、IDE 与 CLI

- **SFTP / FTP 与本地文件管理器滚动条、精简状态栏与双击返回上级**：为 SFTP / FTP 面板及本地文件管理器列表补齐竖向滚动条，底部状态栏精简为紧凑的条目数/已选数与大小摘要，并支持双击列表空白区域快速返回上级目录（[#871](https://github.com/AnalyseDeCircuit/oxideterm/issues/871)）。
- **终端跨行 URL 与路径识别修复**：修复软换行场景下跨多行 URL 和文件路径识别截断的问题，结合卷动回滚上下文还原完整目标并保持布局缓存一致性（[#941](https://github.com/AnalyseDeCircuit/oxideterm/issues/941)）。
- **无终端目录时的拖放 `rz` / `trz` 回退与 ZMODEM 跳过修复**：在 **设置 → 终端 → 传输与日志** 新增默认关闭的「终端拖放上传备用方式」（`关闭` / `ZMODEM (rz)` / `trzsz (trz)`）；当 SSH 终端无法获取当前目录时，经安全护栏检查与窗格内确认后发送固定 `rz` / `trz` 并在 10 秒窗口内直传单个拖入文件；同步修复 ZMODEM 远端发送 `ZSkip` 时被误报为上传成功的问题（[#942](https://github.com/AnalyseDeCircuit/oxideterm/issues/942)）。
- **内置交互式 SFTP 控制台（默认关闭可选开启）**：新增内置交互式 SFTP 命令行控制台，在 **设置 → 文件传输** 提供默认关闭的 opt-in 开关；同步修复输入广播在 `TerminalPane` 更新租约期间重入读取导致的崩溃。
- **远程 IDE 删除确认弹窗增强**：删除文件/目录确认弹窗清晰列出待删除目标条目及高风险操作警告提示。
- **CLI 快捷命令编辑与精准 ID 匹配修复**：修复仅修改快捷命令元数据时未持久化的问题并按存储规则校验编辑预览（PR [#946](https://github.com/AnalyseDeCircuit/oxideterm/pull/946)）；修复通过 CLI 查找快捷命令时未优先精确匹配 ID 的问题（PR [#947](https://github.com/AnalyseDeCircuit/oxideterm/pull/947)）。
- **终端扩展能力增强**：
  - 支持在命令块左侧边轨任意行点击快速折叠/展开长命令输出；
  - 新增可选的 **DEC Mode 2027** 字素簇宽度支持并修复宽字符占位符选区问题；
  - 新增可选可配置的光标拖尾效果与动画护栏，在窗口帧回调中复用兼容 WGPU 渲染场景、追踪图集版本并在动画结束后释放中间离屏目标（PR [#944](https://github.com/AnalyseDeCircuit/oxideterm/pull/944)）；
  - 支持自主选择并记忆终端会话日志保存目录（PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937)）；
  - 命令面板支持直接搜索与派发快捷命令（支持单条配置是否自动发送回车）；
  - macOS 新增 **XQuartz** 检测、一键复制安装命令引导与连接时自动拉起，并移除 README 中过时的 `xattr` 隔离指令说明。

#### 🔄 自动更新、界面视觉、主机工具与底层引擎

- **自动更新默认遵循应用/系统代理、`Auto` 镜像回退与报错可复制**：将更新代理默认模式从直连修正为 **跟随应用网络**（默认自动走 Windows / macOS 系统代理）；新增默认启用的 **自动（GitHub → AtomGit）** 下载源，在 GitHub 不可达或返回 5xx 时自动回退至 AtomGit 官方镜像（覆盖更新检查、包下载与版本历史），手动选择单源时仍严格锁定；版本信息页报错改由下方独立错误卡片完整折行展示（含长 URL 断点）并新增一键复制按钮，右上角错误 Toast 同步适配长 URL 折行（[#951](https://github.com/AnalyseDeCircuit/oxideterm/issues/951)）。
- **全界面可选毛玻璃与便携解锁页视觉对齐**：新增独立开关控制的「界面毛玻璃」及 `0–100%` 线性不透明度滑块，统一覆盖顶部标题栏、标签栏、侧边栏、独立窗口、分屏头、终端命令栏与浮层 Toast；将便携模式启动解锁页视觉样式与 App Lock 对齐。
- **设置页视觉规范统一、分类精简与帮助页刷新**：统一设置页卡片壳体、表单行分隔线、最小行高、`220px` 右列主对齐轨道与 `1440px` 响应式阅读宽度上限；在完整兼容旧版自定义侧边栏布局的前提下，将 **便携运行时** 并入 **常规**，将 **连接与密钥** 拆分为 **常规 · 密钥与信任 · 导入**，将 **终端** 8 个子页收拢为 5 个，将外部 MCP 服务器与对外 MCP 控制合并至 **AI → MCP**（[#824](https://github.com/AnalyseDeCircuit/oxideterm/issues/824)）；同步对齐标题栏右侧工具图标，并刷新帮助与关于页资源入口（移动端、插件仓库、AtomGit 镜像、社区交流）、等宽技术栈徽章与安全声明布局。
- **主机工具容器采样统一与稳定性加固**：将主机工具容器监控统一为单一容器采样管线、移除废弃的独立 Docker 面板 UI 并保留 AI Docker 操作执行器（PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940)、PR [#943](https://github.com/AnalyseDeCircuit/oxideterm/pull/943)）；重新发现失败时保留最近一次健康容器清单与时间戳并上报错误，按 SSH 传输身份自动退场旧采样器，右侧服务器选择器支持滚动、日志弹窗改用双向滚动条、表格行高跟随 UI 字号令牌缩放。
- **终端紧凑存储、GPU 绘制与启动延迟初始化优化**：
  - 终端回滚历史、渲染快照与行时间戳全面紧凑化存储并批量解析 PTY 输入，同时在 GPUI 渲染侧缓存终端单元格几何并直接在 GPU 上绘制盲文点阵条带，降低高吞吐输出与滚动场景的内存和 CPU 开销；
  - 延后空闲服务、注册表与平台发现初始化以加快冷启动并降低空载常驻内存；
  - `oxideterm-i18n` 改为共享 Key 表与按语种压缩按需解压以减小二进制体积与常驻内存，补全原生自动更新安装阶段与状态提示的多语言本地化。
- **Longbridge GPUI 0.3.16、Rust 1.100.1 与渲染修复**：升级 Longbridge GPUI 至 `0.3.16`（含独立 D3D11 后端、异步窗口适配与更新绘制 API）、Rust 工具链升级至 `1.100.1`、更新 `libzstd` 至 `1.6.0`（PR [#948](https://github.com/AnalyseDeCircuit/oxideterm/pull/948)）；同步修复 WGPU 滤镜分 Pass 时帧查询未成对关闭及保留路径中间帧缓冲缺失问题。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @yma-het：新增连接分组一键全部连接（PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)）及主机列表「默认展开分组」设置项（PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)）。
- @moro-s：新增会话日志目录选择与记忆功能（PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937)），统一主机工具容器采样并移除独立 Docker 面板与加固容器采样生命周期（PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940)、PR [#943](https://github.com/AnalyseDeCircuit/oxideterm/pull/943)）。
- @SweerItTer：优化终端光标拖尾动画以复用已渲染的 WGPU 场景并在结束后释放离屏目标（PR [#944](https://github.com/AnalyseDeCircuit/oxideterm/pull/944)）。
- @a76yyyy：新增动态发现源目标列表本地副本持久化与生命周期清理支持（PR [#945](https://github.com/AnalyseDeCircuit/oxideterm/pull/945)）。
- @GGGODLIN：修复 CLI 仅修改快捷命令元数据时未持久化的问题（PR [#946](https://github.com/AnalyseDeCircuit/oxideterm/pull/946)）及快捷命令优先精确匹配 ID（PR [#947](https://github.com/AnalyseDeCircuit/oxideterm/pull/947)）。

## 2.5.2

OxideTerm 2.5.2 带来可复用 SSH 登录凭据、外部 MCP 终端借用与发现主机连接，以及空载与 GPU 离屏内存深度优化，同时补齐 SFTP 自动化工作流并集中修复多平台交互与兼容性问题。

#### 🔐 SSH 凭据管理、终端历史与 SFTP 工作流

- **可复用 SSH 登录凭据**：新增全局可复用的 SSH 登录凭据条目（支持密码与密钥引用），多个 SSH 主机可共享同一凭据并在更新时集中生效，同步保护加密导入导出与云同步边界（PR [#907](https://github.com/AnalyseDeCircuit/oxideterm/pull/907)）。
- **改进多密钥 SSH Agent 认证对代理断流的兼容性**：改为在每次签名请求时按端点新开受超时保护的 SSH Agent 连接，避免部分 Agent 在列举身份或拒签后关闭本地流导致后续密钥全部失败；同时区分端点不可用与单把密钥拒签并补齐脱敏调试日志（PR [#923](https://github.com/AnalyseDeCircuit/oxideterm/pull/923)）。
- **无 Shell 集成时的 SSH 客户端命令历史回退**：**设置 → 终端 → 命令栏**新增默认关闭的 opt-in 开关，开启后在未安装远程 Shell Integration 的 SSH 会话中自动按主机记录客户端可见回显命令并提供仅插入式内联补全（检测到远程 Shell Integration 时自动优先让位）；内置主屏幕限定、密码/口令/PIN/OTP 提示抑制、屏幕可见回显（`ECHO=0`）校验与忽略前导空格等防护，且与命令标记、审计与 AI 上下文完全隔离（[#896](https://github.com/AnalyseDeCircuit/oxideterm/issues/896)）。
- **SFTP 全局「连接 SSH 时自动打开」偏好与单连接三态覆盖**：**设置 → 文件传输**新增「连接 SSH 时默认自动打开 SFTP」开关（默认关闭），开启后新建与未单独覆盖的 SSH 连接在建立会话后按当前「SFTP 打开位置」（标签页或主侧栏）自动打开 SFTP；Connection Studio 同步升级单连接设置为「跟随全局 / 开启 / 关闭」三态并保持旧版配置兼容（[#912](https://github.com/AnalyseDeCircuit/oxideterm/issues/912)）。
- **SFTP 侧边栏可选自动跟随 SSH 终端当前目录**：在 SFTP 侧边栏工具栏与 **设置 → 文件传输** 新增「跟随终端目录」开关（默认关闭）；开启后当绑定的 SSH 终端通过 OSC 7 / Shell 集成上报目录变化或在同节点切换终端窗格时，侧边栏在不抢占终端键盘焦点的前提下自动切换至对应目录，正在输入路径/过滤、打开弹窗/菜单、拖拽或侧边栏固定在其他节点时自动暂停跟随且不影响独立 SFTP 标签页（[#913](https://github.com/AnalyseDeCircuit/oxideterm/issues/913)）。
- **SFTP 双栏同步浏览与按书签持久化同步开关**：在双栏 SFTP 标签页工具栏新增同步浏览开关，开启后在本地或远端进入子目录 / 返回上级目录时自动镜像切换对端相对路径（若对端目录不存在自动暂停并保留当前列表）；每条 SFTP 路径书签新增独立的「启用同步浏览」持久化状态，可在添加书签弹窗或书签列表中一键切换，点击书签跳转双端目录时自动恢复该书签的同步状态（[#576](https://github.com/AnalyseDeCircuit/oxideterm/issues/576)）。
- **SSH / Mosh / ET 连接配置支持默认项目目录**：新增可选的「默认项目目录」字段（同步持久化至 `.oxide` 导入导出与云同步）；SSH / ET 在登录 Shell 中先执行安全转义的 `cd` 再运行连接后命令（附着已有 `tmux` 会话时不会改动其工作目录），Mosh 在启动 `mosh-server` 前进入该目录；打开远程 IDE 时自动预选该目录（支持 SFTP / Shell Commands / SSH Agent 三种模式且仍可手动覆盖），Convert to IDE 与 SFTP 在实时终端目录不可用时自动回退至该目录（[#804](https://github.com/AnalyseDeCircuit/oxideterm/issues/804)）。
- **SSH 连接新增按主机可选的伴生工具开关（SFTP / IDE / 端口转发 / 钻入下一跳）**：在新建/编辑 SSH 连接的 **SSH 选项** 中新增四项默认开启的工具开关（全默认时零冗余序列化，完整兼容 `.oxide` 导入导出、云同步、Public MCP 与 Web）；关闭某项工具后自动隐藏对应节点的侧边栏/标签右键/仪表盘卡片/终端目录栏入口并置灰全局命令与既有转发启动按钮，同时支持热编辑即时生效（不中断正在进行的传输、不强关已打开 IDE 的未保存缓冲区、策略停机保留原 `auto_start` 配置），且不影响跳板机底层链路、远程桌面私有隧道、X11/Agent 转发与 IDE 内部子系统。
- **修复本地 Zsh 历史补全中文乱码**：读取 `~/.zsh_history` 时新增按行 Zsh Metafy 解码（还原 `0x83` 转义字节并保留纯 UTF-8 行不被误改），解决本地 Zsh 命令历史候选列表中的中文等非 ASCII 字符变成 `佃` 等乱码的问题。
- **修复终端 `sz`（ZMODEM）接收文件到 100% 后卡住超时失败**：完成 CRC 与 `ZEOF` 校验并交换 `ZFIN` 后，将可选的 `"OO"` 尾字节改为短超时有界吸收，不再因对端未发送 `"OO"` 而超时丢弃已完整接收的文件；外发 hex 帧头改用标准 ASCII `\r\n`（避免 `0x8a` 在 Windows ConPTY 等 UTF-8 通道中被改写），同时兼容重发 `ZEOF`、多 `ZPAD` 前导与 PTY `\r\r\n` 行尾（[#922](https://github.com/AnalyseDeCircuit/oxideterm/issues/922)）。

#### 🤖 外部 MCP 控制与 AI / MCP 稳定性

- **外部 MCP 支持查看已打开终端并连接发现主机**：在显式客户端授权范围内，支持外部编码 Agent 浏览与借用用户已打开的终端窗格、检索终端保留输出，并向受取消守卫保护的传输（本地 PTY / SSH / Telnet）发送经审批的输入；支持通过可取消操作连接动态发现主机，完整保留提供方认证、SSH 节点所有权与撤销/重连生命周期（PR [#910](https://github.com/AnalyseDeCircuit/oxideterm/pull/910)）。
- **修复 Windows 下手动连接/刷新/断开本地 MCP Server 导致主线程崩溃**：将 `DesktopMcp` 的 `connect`、`refresh`、`disconnect`、`remove` 统一调度至 Tokio runtime 执行并安全处理取消状态，彻底解决在设置页手动操作本地 Stdio MCP Server 时触发 `there is no reactor running` 崩溃的问题（[#911](https://github.com/AnalyseDeCircuit/oxideterm/issues/911)）。
- **修复 AI 侧边栏输入 `@` / `/` / `#` 补全确认后光标停留在符号后**：键盘 `Enter` / `Tab` 与鼠标点击确认补全后，同步将输入框光标移至补全内容的 UTF-16 末尾并刷新光标显示（[#920](https://github.com/AnalyseDeCircuit/oxideterm/issues/920)）。
- **修复知识库 Markdown 预览代码块点击「运行」发生崩溃**：修复 `open_runbook_command` 在持有 `WorkspaceApp` 可变借用期间重入读取 `run_targets(cx)` 导致的 GPUI 实体借用 panic，同时为 Runbook 后台执行任务补齐丢弃即中止（`AbortOnDrop`）以便点击停止或关闭抽屉时立即终止子进程与 SSH 远端命令（[#873](https://github.com/AnalyseDeCircuit/oxideterm/discussions/873)）。

#### ⚡ 内存深度优化与性能 HUD

- **终端性能调试气泡重构为可折叠诊断 HUD 与去重内存统计**：将终端角落的性能调试浮层重构为可展开/折叠的悬浮气泡式 HUD，支持一键复制诊断快照，分模块展示当前终端后端类型（Local / SSH / Mosh / ET / Telnet / Serial / BLE / Container）、渲染档位（Boost / Normal / Idle）、帧耗时拆分（Snapshot / Layout / Paint / 缓存命中率）、输入延迟、回滚行数、I/O 排空与解析/锁等待（Writes/s、Queued、Drain P95、Parse、Lock Wait），并新增覆盖网格行槽、图像缓存、搜索与命令折叠等全链路去重核算的「终端内存」真实占用指标。
- **终端、GPU 离屏纹理与空载内存大幅压缩**：
  - 关闭终端窗格或清空/缩减回滚历史时主动释放 GPU 图集纹理与外部行槽容量；未压缩内置字体改用只读段借用（零堆拷贝）；延迟初始化审计录屏协程、命令历史 SQLite 线程与 HTTP 客户端，并收紧 VTE 解析缓冲。
  - GPUI Metal / wgpu 离屏滤镜与路径纹理改为按需拆分与干净帧即时回收，避免弹出 Toast / 弹窗遮罩或绘制路径后多张全屏离屏纹理长期驻留；实例缓冲起步大小从 `2 MiB` 降至 `256 KiB`，连续 4 帧低负载后自动缩容并限制空闲池上限。
  - `oxideterm-i18n` 改为编译期静态排序表（运行期堆占用 0 B）；7.5 MB `MapleMono` 延后至首次打开终端时再解压；自动更新检查持久化 24 小时冷却，避免 24 小时内重启 8 秒后无条件拉起 TLS 与系统根证书栈；Public MCP 在零启用客户端时不提前绑定监听与投递协程；RAG 闲置清理改为按需唤醒，切离外观设置页即释放 3 个背景预览缓存；修复审计录屏 sink 关闭时的锁竞态，使全部会话结束后后台定时器立即挂起。

#### 🖼️ 壁纸渲染、外观与 Linux 龙芯兼容

- **修复 4K 背景图（含静态 WebP）解码超预算无法加载**：将单帧静态 WebP 解码工作内存预估从 12× 修正为 4×，在模糊阶段前及时释放解码与缩放临时租约，并按当前缓存预算缩放目标尺寸，4K 背景图可稳定加载。
- **龙芯 LoongArch64 发行包切换至 Deepin 25 `crimson`（glibc 2.38）基线**：消除 `GLIBC_2.39` 的 `pidfd` 符号绑定与 `libglib2.0-0t64` / `libasound2t64` 依赖不满足问题，同时覆盖 Deepin 25 与 Debian 13/Forky；并将内嵌 CLI 与更新助手纳入 glibc 2.38 打包校验。
- **修复 Linux 精简窗口管理器（如 Fedora + i3）下新建连接点击“浏览”密钥文件无反应**：补全 `xdg-desktop-portal` 缺少 `FileChooser` 接口/后端（`UnknownMethod` / `UnknownInterface` / `UnknownObject` / `PortalError::NotFound` 等）时的回退判定；移除 `zenity --file-selection` 不支持的 `--ok-label` 参数（改用 `--title`）并在单个回退工具启动失败时继续尝试 `kdialog` / `yad`；新建连接表单不再静默吞掉文件选择器错误（并补齐独立 SFTP 副连接密钥/证书路径回填）（[#917](https://github.com/AnalyseDeCircuit/oxideterm/issues/917)）。
- **仪表盘拓扑画布升级与界面细节打磨**：拓扑连线升级为基于卡片相对方位的四向智能吸附路由（上/下/左/右边缘与垂直对称贝塞尔曲线），重构主机卡片信息层级、紧凑操作条与圆角顶部状态条，并为选中/悬停节点连线及活跃端口转发新增按需驱动的柔和脉冲光点（完全静置零重绘）；清理仪表盘连接菜单与独立 SFTP 生命周期边界；移除应用主题选择器和预览卡片中多余的背景/强调色描述副标题；整理「设置 → 外观」主题与背景两张卡片层级（主题预览置顶、编辑配色方案收紧为单行、主题操作按钮改为紧凑图标工具组、背景高频视觉参数前置并将排版/解码限制收进默认折叠区），同时将背景素材库升级为严格 4 列铺满的 2 行紧凑预览（移除嵌套框与内嵌竖向滚动，当前生效壁纸在折叠时自动保底置顶，超过 8 张时通过底部「展开全部 / 收起」横条展开完整网格并支持「全部 / 内置 / 自定义」筛选，完整保留缩略图原有角标样式）。
- **修复三端原生文件选择对话框默认英文界面**：macOS 打包 `Info.plist` 补全全部 11 种语言的 `CFBundleLocalizations` 与 `CFBundleAllowMixedLocalizations`，使系统打开/保存面板与原生菜单跟随系统语言；Linux 去除 Portal 与 `zenity` / `kdialog` / `yad` 回退中硬编码的英文 `"Open File"` / `"Open Folder"` / `"Save File"` 标题；Windows 保存对话框去除硬编码英文 `"All files"` 筛选标签。
- **修复 Windows / Linux 终端标签页无法使用 `Ctrl+W` 或自定义快捷键关闭标签页**：将 `app.closeTab` 的终端拦截策略调整为 `TerminalBehavior::Always`（与 `Ctrl+T` / `Ctrl+N` / `Ctrl+K` 保持一致），并在 `CloseTab` action 处理中阻止重复传播（[#919](https://github.com/AnalyseDeCircuit/oxideterm/issues/919)）。
- **修复设置搜索结果行纵向重叠与左侧栏 SFTP 右键菜单鼠标透传**：为共享 `entity_list_row` 补齐 `flex_shrink_0()`，避免搜索结果超过视口高度时被纵向压缩至 `min_h` 导致标题与面包屑上下叠字；将 SFTP 右键/书签菜单的全窗口透明遮罩与弹窗一并移入 `deferred(anchored(...))` 浮层并给 `overlay_content_boundary` / `context_menu_pointer_event_boundary` 补齐 `.occlude()`，消除左侧栏 SFTP 菜单在越过侧栏边界覆盖终端或其他面板时的鼠标悬停、滚动与点击透传。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：新增可复用 SSH 登录凭据（PR [#907](https://github.com/AnalyseDeCircuit/oxideterm/pull/907)），以及外部 MCP 查看已打开终端与连接发现主机（PR [#910](https://github.com/AnalyseDeCircuit/oxideterm/pull/910)）。
- @Forest-Isle：改进多密钥 SSH Agent 认证在代理关闭本地流后的恢复能力（PR [#923](https://github.com/AnalyseDeCircuit/oxideterm/pull/923)）。

## 2.5.1

OxideTerm 2.5.1 是一次幅度较大的更新，聚焦 Eternal Terminal（ET）持久终端接入、容器与 Kubernetes 日常运维、信创与 Linux 桌面适配、更新与云同步体验以及低功耗与稳定性打磨。本次正式引入完整的 Eternal Terminal 协议、隧道转发与工作区支持，为容器工作流补齐了 Kubernetes 命名空间、实时日志、文件传输、临时调试容器与原生端口转发，带来 AtomGit 官方更新镜像源、在线历史版本查看、云同步引导配置、升级版 AI 对话压缩与知识库代码块一键运行；面向信创与国产 Linux 桌面正式新增龙芯 LoongArch64（新世界）与 RISC-V 64 发行包（`.deb` / `.rpm` / 便携 `.tar.gz`）、安全渲染模式（Vulkan / OpenGL / 软件渲染与 Wayland / X11 切换）、离线模式与本地插件包导入，放宽依赖并将 glibc 基线降至 2.31、修复 DDE 双重标题栏并启用默认混合双槽本地凭据库；同时完成空闲事件驱动与后台降频优化、引入全链路本地脱敏日志与崩溃黑匣子、将远程 Agent 拆分为按需插件以进一步缩减发布包体积，升级底层 SSH 协议栈至 `russh 0.66.1`，并集中修复了 SSH 超时取消与重连、VNC 兼容、Windows MCP 启动及启动期卡顿等问题。

#### 🔌 Eternal Terminal（ET）持久终端协议

- **SSH 引导与断网无缝续连**：原生集成 Eternal Terminal 传输引擎（通过插件市场 `et` 插件按需加载，覆盖包括龙芯 LoongArch64 与 RISC-V 64 在内的全部 8 个桌面平台）；通过 SSH 认证引导建立持久终端会话（凭据经标准输入传递，不经由远程 Shell 暴露），支持 libsodium 兼容 SecretBox 端到端加密、经典 v6 握手与认证纪元重置，以及网络抖动、Wi-Fi/蜂窝切换或休眠唤醒后的按序列号自动重连与增量续传。
- **原生隧道与端口转发**：内置支持本地 TCP、反向 TCP（`-r`）以及 Unix Domain Socket 转发（含 IPv6 地址支持与半关闭状态保留），会话重连后自动恢复隧道通道。
- **全工作区与生态打通**：Connection Studio 新增独立 Eternal Terminal 连接表单与配置管理，全面接入终端会话、快捷命令、触发器、`.oxide` 加密导入导出、云同步（含凭据与墓碑同步）、CLI / `et://` URI 启动以及 AI / 公共 MCP 工具链。

#### 🐳 容器与 Kubernetes 工作流

- **Kubernetes 命名空间、实时日志与文件浏览**：容器面板新增命名空间选择器（支持「全部命名空间」）、只读实时日志流，以及直接复用 SFTP 工作区的容器/Pod 文件浏览与传输能力。
- **临时调试容器、Pod 端口转发与本机运行时扩展**：新增 Kubernetes 临时调试容器（Ephemeral Debug Container）启动模式与随窗口生命周期管理的原生 Pod TCP 端口转发（支持内联复制端点地址）；Docker / Podman 执行新增用户、工作目录配置与一键启动已停止容器，并扩展对 Rancher Desktop、Lima、Podman Machine、Colima 与 Windows 命名管道的自动发现。

#### ☁️ 云同步、应用更新与标签页体验

- **AtomGit 镜像下载源与更新管理增强**：**设置 → 帮助与更新**新增更新下载源选择，可在 GitHub 与 AtomGit 官方镜像之间切换（两种来源均强制校验 Minisign 签名与 SHA-256）；同时新增自动检查更新开关、跳过指定版本、流式下载校验与 macOS 安装目录可写性预检。
- **在线历史版本查看**：**设置 → 帮助与更新**新增历史版本查看弹窗，支持按 GitHub / AtomGit 源分页浏览各正式版本的 Markdown 更新日志并直达发布页。
- **云同步引导配置与回滚备份**：新增云同步引导式配置流程、冲突批量处理操作以及基于文件的本地回滚备份，提升首次接入与多端冲突恢复的可靠性。
- **标签页边界停止循环切换**：**设置 → 通用 → 窗口行为**新增开关，允许在切换到首个或最后一个标签页时停止循环跳转（PR [#894](https://github.com/AnalyseDeCircuit/oxideterm/pull/894)）。

#### 🤖 AI 对话压缩、历史检索与 MCP 兼容

- **渐进式长对话上下文压缩与可配置策略**：全面升级 AI 上下文压缩管线，**设置 → AI** 新增「上下文压缩」面板，支持自定义自动压缩阈值（上下文窗口占比）、自动摘要早期历史与「折叠旧工具输出」（裁剪早期大体积工具输出同时保留摘要、证据与最新工具回合）；支持工具回合内自动压缩续跑，并在对话流中展示压缩/折叠状态与一键「查看摘要」。
- **跨对话原文回溯与对话间消息协作**：新增 `read_conversation_transcript`（分页检索当前对话被压缩前的历史原文）、`read_other_conversation`（搜索并读取其他历史对话）与 `send_conversation_message`（向已有或新建对话排队发送指令或留下「备忘」）三大内置工具，消息卡片同步展示来源对话与备忘标识，并在 **设置 → AI** 的工具权限策略中提供细粒度开关。
- **知识库 Markdown 代码块一键运行**：知识库预览区的 Shell 代码块在「复制」按钮左侧新增「运行」按钮，点击后展开底部运行抽屉，支持选择本地 Shell、已连接 SSH 节点或已保存 SSH 主机直接捕获执行（含退出码、标准输出/错误输出与停止取消），并支持一键切入终端继续交互（[#873](https://github.com/AnalyseDeCircuit/oxideterm/discussions/873)）。
- **修复 Windows 下 stdio MCP 启动失败**：为 stdio MCP 与 ACP 进程补充 Windows `PATHEXT` 命令解析（支持 `.cmd` / `.bat` 等脚本入口）并保留基础环境变量，解决 Windows 下 `npx` 等本地 MCP 服务无法启动的问题（[#898](https://github.com/AnalyseDeCircuit/oxideterm/issues/898)）。

#### 🖥️ 远程桌面、SSH 与终端修复

- **VNC 扩展剪贴板开关与远程桌面报错保留**：VNC 连接配置新增单连接「禁用扩展剪贴板」选项以兼容部分服务端；修复远程桌面失败后尾随 `Disconnected` 事件覆盖原始报错的问题，非活动状态下隐藏待定能力提示并补齐失败日志（[#897](https://github.com/AnalyseDeCircuit/oxideterm/issues/897)）。
- **SSH 认证/跳板超时收紧与连接中取消**：为 RSA 算法协商、公钥/证书/Agent 认证、链式键盘交互与跳板 `direct-tcpip` 通道统一施加超时上限（在交互式签名确认期间自动暂停计时）；在活动会话中为「连接中」节点提供断开按钮，中止排队连接并避免后续连接被 `CHAIN_LOCK_BUSY` 卡住（[#851](https://github.com/AnalyseDeCircuit/oxideterm/issues/851)）。
- **SSH 重连后命令与畸形 RSA 主机密钥诊断**：修复手动与自动重连 SSH 终端时未重新执行已配置连接后命令的问题（[#895](https://github.com/AnalyseDeCircuit/oxideterm/issues/895)）；服务端返回非法长度 RSA 主机密钥时给出准确提示，不再误报 `Wrong server signature`（[#900](https://github.com/AnalyseDeCircuit/oxideterm/issues/900)）。
- **升级 SSH 协议栈至 `russh 0.66.1`（安全修复与后量子算法扩展）**：同步上游证书角色校验修复（`GHSA-x27v-4rm5-89m6`）与 Agent 锁定节流修复（`GHSA-x28r-6p66-v6mv`）；支持上下行独立加密算法协商；新增 `ssh-mldsa44-ed25519` / `ssh-mldsa87-p384` 后量子混合主机密钥与可选的 RFC 10042 `mlkem768nistp256-sha256` / `mlkem1024nistp384-sha384` 密钥交换，并同步接入 Connection Studio 算法编辑器与能力诊断报告。
- **老旧交换机与设备 `ssh-dss`（DSA）兼容支持**：为老旧 SSH 兼容模式与自定义算法选择器补齐 `ssh-dss` 主机密钥验签与 OpenSSH 格式 DSA 私钥直接认证支持，默认连接策略保持不变，提升对老款网络交换机与嵌入式设备的兼容性。
- **修复 Xshell 导出的 Ed25519 私钥托管导入失败**：在导入托管 SSH 密钥时自动识别并规范化 Xshell 导出的缺少空注释字段的未加密 OpenSSH Ed25519 私钥，校验密钥完整性后再入库保存（PR [#906](https://github.com/AnalyseDeCircuit/oxideterm/pull/906)）。
- **修复远程 Bash 集成导致 Debian/GDM 桌面登录循环**：将远程 Shell 集成升级至 v8，为 `~/.profile` 中的 Bash 加载块增加 `BASH_VERSION` 守卫，并将 `bash.sh` 入口拆分为纯 POSIX `/bin/sh` 合法守卫 + 独立 `bash-hooks.bash`，同时在升级时一并修复旧版留在 `~/.profile` 中的无条件加载块，避免 `dash` / `/etc/gdm3/Xsession` 解析 Bash 数组语法报错（[#904](https://github.com/AnalyseDeCircuit/oxideterm/issues/904)）。
- **终端输出覆写选区文本时自动清除高亮**：当终端输出原地覆写、擦除或改写换行导致已选文本内容变化时自动取消残留选区高亮，同时保留纯样式重绘与未受影响行的选区（PR [#902](https://github.com/AnalyseDeCircuit/oxideterm/pull/902)）。
- **启动期本地 Shell 探测异步化**：将本地 Shell 枚举移出 UI 启动主线程并为 WSL 探测增加超时边界，避免 Windows / WSL 环境下应用启动卡顿（[#899](https://github.com/AnalyseDeCircuit/oxideterm/issues/899)）。

#### 🐧 信创与 Linux 桌面适配、低功耗与本地凭据库

- **新增龙芯 LoongArch64（新世界）与 RISC-V 64 官方发行包及插件市场支持**：新增 `loongarch64-unknown-linux-gnu` 与 `riscv64gc-unknown-linux-gnu` 架构支持，随正式版同步提供 `.deb`、`.rpm` 与便携 `.tar.gz` 安装包（含串口支持）；插件市场同步为 RDP / VNC / SPICE / Mosh / ET、MQTT、SQLite / 证书 / 二进制预览、Tailscale / Ansible 主机源、工作概览及全部 9 个 ACP 代理插件补齐龙芯与 RISC-V 64 原生安装包。
- **openEuler 国密 SSH 套件（SM2 / SM3 / SM4）**：新增可选国密 SSH 协议支持（`sm2-sm3` 密钥交换、`sm2` 主机密钥与用户公钥认证、`sm4-ctr` / `sm4-cbc` 加密、`hmac-sm3` / `hmac-sm3-etm@openssh.com` 校验，以及 `id_sm2` 自动发现与 PKCS#8 / SEC1 / OpenSSH 私钥加载）；Connection Studio 的 SSH 选项新增「国密套件」开关（与「兼容旧版 SSH 服务器」并列），算法编辑器保留国密算法标识，默认连接保持不变。
- **信创与国产显卡安全渲染模式、glibc 2.31 基线**：新增 `--safe-render`、`--gpu-backend`（`auto` / `vulkan` / `opengl` / `software`）与 `--display-protocol`（`auto` / `wayland` / `x11`）启动参数及对应环境变量，Linux **设置 → 外观**新增图形后端与显示协议选项，并在 `.desktop` 右键菜单提供「以安全渲染模式启动（OpenGL / X11）」快捷入口，帮助国产显卡与信创桌面云一键规避黑屏或建窗崩溃；同时放宽 Linux 打包依赖、将 glibc 基线降至 2.31（更好覆盖统信 UOS、银河麒麟及主流 LTS 发行版），并全面以 `aws-lc-rs` 替代 `ring`。
- **离线模式、本地插件包导入与全平台主题导出**：**设置 → 通用**新增「离线模式」开关（同步支持 `--offline` 与 `OXIDETERM_OFFLINE=1` 启动前强制生效），彻底停掉更新检查、历史版本与在线插件市场外网请求而不影响内网连接；插件管理器新增本地 `.zip` / `.tar.gz` / `.tgz` 插件包导入与安全校验预检卡片；**设置 → 外观**新增全平台主题导出为标准 JSON 功能。
- **Linux 文件选择器与国产中文字体回退兜底**：Linux 下缺少 `xdg-desktop-portal` 或 D-Bus 不可用时，文件打开/保存弹窗自动按 `zenity` → `kdialog` → `yad` 顺序回退；补齐 GPUI 与默认 Linux UI 字体回退链（`Liberation Sans`、`Noto Sans CJK SC`、`Source Han Sans CN / SC`、`WenQuanYi Micro Hei / Zen Hei`、`Droid Sans Fallback`），避免精简国产桌面启动崩字或错选字形。
- **修复 AppImage 在较新 Linux 发行版上的 `libstdc++` / GPU 驱动库冲突**：从 AppImage `usr/lib` 打包列表中排除 `libstdc++`、`libgcc_s` 及 Vulkan / Mesa / OpenGL / Wayland / X11 / `libxkbcommon` 等宿主图形与运行时库，并在打包校验中拦截，修复 Ubuntu 26.04 等新系统因捆绑旧版 `libstdc++.so.6` 导致 Vulkan ICD 加载失败报 `No GPU adapters found` 的问题（[#908](https://github.com/AnalyseDeCircuit/oxideterm/issues/908)）。
- **修复 DDE 等 Linux 桌面双重标题栏**：Linux 下当窗口管理器或 Wayland 合成器提供服务端装饰（如统信 UOS / Deepin DDE、XFCE 及部分 Wayland 合成器）时，自动隐藏客户端自绘标题栏与重复窗口按钮，并在装饰模式异步切换后立即刷新窗口布局。
- **默认混合双槽本地凭据库**：启用混合双槽本地加密凭据库（存放于 `security/` 目录）并自动清理陈旧审计锁文件，改善无系统钥匙串或精简桌面环境下的凭据持久化体验。
- **空闲事件驱动、后台降频与失焦停光标闪烁**：将终端工作目录同步、原生插件投递与后台连接延迟探针改为事件驱动或按需启停；当监控面板隐藏、窗口最小化/被遮挡或锁屏时跨平台暂停后台采样，窗口失焦时自动 3 倍降频；窗口失焦、隐藏或锁屏后停止 500ms 光标闪烁定时器，显著减少空闲唤醒与 GPU 提交。

#### 🩺 诊断日志与发布体积优化

- **本地全链路日志、强制脱敏与内存黑匣子**：为 `oxideterm-native.log` 增加本地毫秒时间戳、完整非敏感运行环境指纹、全局行级强制脱敏（防止底层错误文本泄露凭据）以及 256 条常驻内存黑匣子（发生崩溃、开启 Debug 或打开日志目录时自动落盘回放）；同时桥接远程桌面与原生插件子进程 `stderr`，并补齐 SSH / 终端 / SFTP / 端口转发 / 远程桌面 / AI / 容器等核心链路的 Span 关联与错误详情（全部日志仅存本地，继续保持零遥测）。
- **桌面端发布体积优化**：在保持终端仿真、图形渲染与异步运行时热路径 `-O3` 编译的前提下，对冷路径依赖启用体积优化并恢复依赖级 `codegen-units = 1`，显著减小发布二进制与安装包体积。
- **远程 Agent 拆分为按需插件分发**：桌面安装包不再随包内嵌 Linux `oxideterm-agent` 二进制，改为通过纯 `manifest-only` 插件包（仅校验 Linux ELF 与 SHA-256，不在本地执行，仅按需上传至远端 SSH 主机）分发，进一步减小安装包体积并支持独立更新。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @yma-het：新增标签页首尾边界停止循环切换设置（PR [#894](https://github.com/AnalyseDeCircuit/oxideterm/pull/894)）；修复终端输出覆写已选文本时残留选区高亮的问题（PR [#902](https://github.com/AnalyseDeCircuit/oxideterm/pull/902)）。
- @closehandle：修复导入 Xshell 导出的未加密 OpenSSH Ed25519 私钥失败的问题（PR [#906](https://github.com/AnalyseDeCircuit/oxideterm/pull/906)）。

## 2.5.0

OxideTerm 2.5.0 正式引入 SPICE 远程桌面协议并全面升级 RDP/VNC 体验，新增插件驱动的动态主机发现、Docker/Podman/Kubernetes 容器直连终端与 nerdctl 支持，大幅增强 IDE 与终端工作流，并上线 Public MCP 审批挂起与远程桌面手势控制。

#### ⚠️ 升级提示

- **请同步升级已安装的 RDP 与 VNC 插件**：本版本升级了远程桌面辅助进程协议与能力集。从 2.4.2 或更早版本升级后，请前往 **插件管理器 → 插件市场** 将 **RDP** 插件更新至 `0.3.0` 及以上（推荐最新 `0.3.5`），将 **VNC** 插件更新至 `0.2.0` 及以上（推荐最新 `0.2.4`）。旧版插件（RDP `<= 0.2.1`、VNC `<= 0.1.1`）仅兼容 OxideTerm `<= 2.4.2`，升级主程序后会被自动标记为不兼容。
- **按需安装 SPICE 插件**：如需连接 QEMU/KVM 或 Proxmox SPICE 控制台，请在插件市场直接安装 **SPICE** 插件（`0.1.6` 及以上）。

#### 🖥️ 远程桌面与音频

- **新增 SPICE 连接与 `.vv` 导入**：完整接入 SPICE 新建连接表单、原生会话查看器、CLI 与 11 种语言包，配合 SPICE 插件（`0.1.6+`）支持直连、TLS 证书校验、HTTP 代理与 SSH 跳板，以及直接导入 virt-viewer / Proxmox `.vv` 连接文件。
- **SPICE 共享目录、虚拟光驱、文件上传与双向音频**：支持 WebDAV 共享本地文件夹、通过虚拟 USB 光驱在运行时挂载/卸载本地 ISO 镜像、向虚拟机上传文件、多显示器光标按布局原点精准换算，以及 SPICE 音频播放与麦克风上行采集。
- **跨平台相对指针捕获（Pointer Lock）**：支持远端进入相对鼠标模式时锁定本地指针并平滑节流相对位移，按 `Esc`、窗口失焦或断开时自动释放指针并复位按键。（部分设计源自 PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891)）
- **拉伸填充、本机指针与界面通透度**：远程桌面底部菜单新增**拉伸填充窗口**（仅缩放本地画面不改远端分辨率，点击坐标同步换算）和**使用本机指针**（只显示本地光标、不再叠画远端指针）；修复 macOS / Windows / Linux 跨平台隐藏系统光标不一致的问题，并为远程桌面工具栏补齐背景半透明效果。（部分设计源自 PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891)）
- **macOS AirPods 音频路由协同**：通过宿主应用统一协调 RDP / VNC / SPICE 辅助进程的音频路由仲裁、默认输出设备切换与系统 Now Playing 状态，改善 macOS 下使用 AirPods 收听远程桌面音频时的自动切换与音质体验。
- **RDP 可写共享目录与 `.rdp` 启动选项**：RDP 连接支持配置可写共享文件夹、导入标准 `.rdp` 配置文件及启动程序/工作目录选项。
- **VNC 路由选项与帧管线优化**：VNC 新增路由与色深配置；三协议统一优化单通道二进制帧编解码与宿主帧队列，改善动态调整分辨率后的画面恢复速度与提示反馈。

#### 🐳 容器管理与动态主机发现

- **容器直连终端（Docker / Podman / Kubernetes）**：支持直接进入 Docker、Podman 与 Kubernetes 容器的交互式终端，并修复容器启动身份、取消、代理路由与流错误处理，无需再手动连上宿主机执行 `exec`。（PR [#879](https://github.com/AnalyseDeCircuit/oxideterm/pull/879)）
- **主机工具新增 `nerdctl` 引擎支持**：统一容器管理面板新增 `nerdctl` 自动探测、资源统计与容器/镜像日常操作，同时补齐可选子命令探测与不支持 TLS 端点的显式提示。（PR [#884](https://github.com/AnalyseDeCircuit/oxideterm/pull/884)）
- **插件驱动的动态主机发现**：新增动态发现框架并接入会话树与命令面板，按发现插件来源自动分组展示动态主机，支持直接搜索并打开会话。（PR [#872](https://github.com/AnalyseDeCircuit/oxideterm/pull/872)）
- **发现会话原地重连**：从动态发现打开的终端断开后支持在原窗格内原地重连，并完整保留已绑定的广播组与终端触发器。（PR [#885](https://github.com/AnalyseDeCircuit/oxideterm/pull/885)）

#### 🔌 连接迁移与云同步

- **MobaXterm `.mobaconf` 导入（含已保存密码）**：第三方连接导入新增对 MobaXterm `.mobaconf` 与 `MobaXterm.ini` 的支持，可将已保存凭据直接导入本地安全凭据库。
- **OpenSSH `ssh_config` 导出**：支持将已保存的 SSH 连接导出为独立的 OpenSSH 配置文件（不含明文密码或私钥），方便在系统终端直接通过 `ssh -F` 复用。
- **云同步预览字段级差异**：云同步预览新增远程桌面与容器配置的字段级 diff 展示，同步前即可清晰核对具体改动项。
- **云同步稳定性修复**：修复 GitHub 云同步缺少 `User-Agent` 请求头导致请求失败的问题；修复留空凭据框失焦时误覆盖已保存凭据、确认弹窗重入读取及解密错误提示本地化问题。（GitHub 同步修复：PR [#888](https://github.com/AnalyseDeCircuit/oxideterm/pull/888)）

#### 📝 IDE 工作区升级

- **统一单文件上传与下载**：IDE 文件树支持直接对单个文件发起上传与下载，统一覆盖 SFTP、纯 Shell 与 Agent 三种传输后端，传输刷新失败时保留已打开缓冲区。（PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878)）
- **终端一键转 IDE**：支持直接从当前终端会话一键切换到对应目录的 IDE 工作区，省去手动重新打开与定位目录的步骤。（PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878)）
- **按名称/路径快速打开文件**：IDE 内新增 `Cmd+P` / `Ctrl+P` 快速打开浮层，支持按文件名或项目相对路径即时检索并跳转。（PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878)）
- **多光标编辑与高亮修复**：编辑器新增多光标同时编辑支持；修复首次打开 IDE 标签页时编辑器表面未挂载导致缺少语法高亮的问题，并修正不同键盘布局下带修饰键符号快捷键的匹配。（PR [#877](https://github.com/AnalyseDeCircuit/oxideterm/pull/877)、PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878)）

#### ⚡ 终端体验与性能

- **剪贴板图片直接上传**：在 SSH 终端粘贴剪贴板中的图片时，自动通过 SFTP 上传到远端主机并将远端路径插入终端。
- **逐行粘贴发送**：粘贴确认弹窗新增逐行发送开关，并默认聚焦「粘贴」按钮，按回车即可确认发送。（PR [#876](https://github.com/AnalyseDeCircuit/oxideterm/pull/876)）
- **终端解析与渲染加速**：加速 UTF-8 / ANSI 流解析与历史记录直接打包，并在渲染层合并连续中文等宽字符、减少逐格文本运行克隆，降低大输出场景下的 CPU 占用。
- **默认回滚行数扩容至 10,000 行**：将新终端默认回滚历史提升至 10,000 行，并扩大设置中的可调范围上限。
- **复制命令输出取消 400 行截断限制**：移除命令块「复制命令输出」按钮的 400 行 / 24,000 字符硬上限，改为按终端当前回滚缓冲完整复制（[#892](https://github.com/AnalyseDeCircuit/oxideterm/issues/892)）。
- **柔和视觉响铃与动效打磨**：在终端画布上方渲染柔和闪屏视觉响铃；新增平滑终端滚动条、折叠面板错峰展开动效，并稳定标签页关闭按钮区域布局。

**OxideTerm 2.5.0 实测结果：**每项测试处理 **16 MiB** 数据，**预热 1 次，正式测量 3 次**，下表列出耗时和吞吐量各自的中位数。测试时间：**2026-12-02 08:49:04 UTC**。

| 测试场景 | 耗时中位数（ms） | 吞吐量中位数（MiB/s） |
| --- | ---: | ---: |
| 纯文本（`plain`） | 68.854 | 232.375 |
| ANSI（`ansi`） | 97.616 | 163.908 |
| Unicode（`unicode`） | 114.149 | 140.168 |
| 长 CSI 序列（`long-csi`） | 86.144 | 185.736 |

下图与此前记录的历次基准结果并列展示，深蓝色为 2.5.0。本测试测量进程到伪终端的吞吐量，不代表画面帧率或 GPU 呈现速度。

![OxideTerm 2.5.0 历次版本终端吞吐量对比](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.5.0-comparison.png)

#### 🤖 AI 与 Public MCP

- **Public MCP 高风险调用挂起审批**：外部 MCP 客户端发起高风险操作时挂起等待桌面端交互确认，审批通过后再放行执行。
- **Public MCP 远程桌面读取与手势控制**：新增通过 Public MCP 打开已保存远程桌面、截取当前画面以及执行点击/拖拽/按键手势的能力，本机键鼠输入可即时接管并中断远端手势。
- **AI 侧边栏图片灯箱与消息折叠**：支持点击放大查看对话中的图片附件，较长的用户消息支持内联折叠与展开，并修复图片圆角裁切问题。

#### 🛠️ 修复、文档与打包优化

- **SSH 与非 POSIX Shell 兼容**：升级内置 `russh` 至 `0.65.4`；修复远端默认登录 Shell 为 Fish 等非 POSIX 环境时探针、采样与主机工具解析失败的问题；插件启动遇到 `ETXTBSY` 时自动重试。
- **输入、复制与滚动修复**：修复显式 `terminal.copy` 快捷键误落入 Smart Copy `Ctrl+C` 回退的问题；修复密码框明文显示状态下复制得到掩码圆点的问题；修复 Windows 窗口激活（`WM_ACTIVATE`）时修饰键状态重置、设置页嵌套垂直滚动到顶/底后事件未继续传递及并发审计数据库初始化问题。
- **完整中英双语文档体系**：全面重构并扩充用户指南与开发文档，新增独立 AI/MCP 实战指南，将全部 25 篇开发文档升级为中英双语，并逐张校准架构文档中的 48 对 Mermaid 架构图。
- **安装包体积与构建优化**：精简桌面安装包中的冗余图标资源，优化非热路径重型 crate 的发布编译体积，并将 macOS x64 发布包迁移至 `macos-15` 交叉编译流水线。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：插件驱动动态主机发现与原地重连、IDE 统一单文件传输 / 终端转 IDE / 快速打开 / 多光标编辑、IDE 首次挂载语法高亮修复、终端逐行粘贴发送（PR [#872](https://github.com/AnalyseDeCircuit/oxideterm/pull/872)、PR [#876](https://github.com/AnalyseDeCircuit/oxideterm/pull/876)、PR [#877](https://github.com/AnalyseDeCircuit/oxideterm/pull/877)、PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878)、PR [#885](https://github.com/AnalyseDeCircuit/oxideterm/pull/885)）。
- @allegrox：Docker / Podman / Kubernetes 容器直连终端（PR [#879](https://github.com/AnalyseDeCircuit/oxideterm/pull/879)）。
- @moro-s：容器工具新增 `nerdctl` 支持，以及相对指针捕获、拉伸填充、本机指针、麦克风音频采集与 SPICE 插件多项改进（PR [#884](https://github.com/AnalyseDeCircuit/oxideterm/pull/884)、PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891)）。
- @yma-het：修复 GitHub 云同步缺少 `User-Agent` 请求头的问题（PR [#888](https://github.com/AnalyseDeCircuit/oxideterm/pull/888)）。

## 2.4.2

OxideTerm 2.4.2 在主机工具中新增容器管理（Docker / Podman / WSL）与 Redis 工具，增强 SSH 弱网保活与老旧设备兼容，加入 AI Auto 安全模式与 Public MCP 本地路径大文件传输，并改进多行命令栏、终端链接菜单、标签页菜单和连接表单体验。

#### 🐳 主机工具与监控

- **容器管理与 Redis 工具**：主机工具新增统一容器管理，支持自动探测 Docker、Podman 和 WSL 容器引擎，涵盖容器、镜像、卷、网络与 Pod 视图，提供启停/重启/暂停/日志跟踪/进入终端/导出，以及镜像运行向导、拉取推送、构建、搜索和磁盘占用分析；新增 Redis 工具，支持端点发现、按库键树搜索与 TTL 筛选、文本与 JSON 预览、重命名、TTL 编辑和写前一致性校验的内联编辑，密码与值经标准输入传输，不进入命令行参数或日志。（PR [#854](https://github.com/AnalyseDeCircuit/oxideterm/pull/854)）
- **非 POSIX 远程 Shell 兼容**：Unix 主机工具探针与操作脚本改由 `/bin/sh -c` 执行，修复远端默认登录 Shell 为 Fish 等非 POSIX 环境时的解析失败。

#### 🔌 连接、SSH 与 SFTP

- **弱网保活与系统唤醒感知**：SSH 活跃探测改用对端确认的全局请求并开启系统级 `TCP_KEEPALIVE`，放宽弱网和 RTT 自适应超时预算，并监听网络接口切换与系统休眠唤醒以合并触发即时探活；连接表单支持按连接配置保活间隔与最大重试次数，并从 OpenSSH 配置导入 `ServerAliveInterval`、`ServerAliveCountMax` 与 `Compression`。
- **老旧 SSH 设备兼容**：兼容模式下优先协商固定群组密钥交换（`group14-sha1` / `group1-sha1`），避免旧设备返回 1024 位 DH-GEX 导致握手失败；支持 `3des-cbc` 算法、放宽显式 `diffie-hellman-group-exchange-sha256` 群组下界、兼容模式采用 2 MiB 窗口与 32 KiB 最大包长，并在服务端未返回 RFC 8308 算法列表时优先尝试 `ssh-rsa`。
- **连接表单与会话管理**：重做连接表单布局，提供响应式摘要导航、独立拆分的端点输入框（用户名 / 主机 / 端口）和三列终端选项网格，并将独立 SFTP 表单统一至相同折叠结构；修复会话管理器树形视图搜索时无法展示折叠分组内匹配项的问题；代理 TCP 拨号错误现包含目标端点与协议信息。（搜索修复：PR [#861](https://github.com/AnalyseDeCircuit/oxideterm/pull/861)）
- **SFTP 交互修复**：修复点击或拖拽 SFTP 过滤框、路径栏或弹窗输入框时的重入更新崩溃；发起快速 SCP 下载时自动聚焦远程路径提示框，点击路径栏空白处不再重置当前输入内容。

#### 🤖 AI 与 MCP

- **AI Auto 安全模式**：新增 `Auto` 安全模式，对已知只读 Shell 命令快速放行，对灰区执行、写入或交互调用交由缓存隔离的 fail-closed 分类器判定；工具设置改为显式启用/禁用开关，`Bypass` 模式跳过所有已启用非凭据工具的审批。
- **Public MCP 本地路径大文件与目录传输**：`transfers_start` 上传与下载支持传入绝对 `local_path`，直接流式传输大文件与目录（目录优先采用流式 tar 打包/解包并自动回退递归 SFTP），不受 MCP JSON-RPC 或 64 MiB 产物大小限制，同时保留 SFTP 根目录/符号链接边界与审批检查。

#### ⚡ 终端、标签页与界面

- **多行命令栏自动展开**：当快捷命令填入、终端右键填入、粘贴多行命令或在紧凑命令栏按 `Shift+Enter` 输入换行时，底部命令栏自动展开为多行命令编辑器并保留全部内容，方便修改参数后再发送。
- **终端右键打开链接**：在终端输出中的网址或可打开路径上右键时，菜单新增“打开链接”操作。
- **标签页与分离窗口**：标签页右键菜单新增“编辑连接”，并将标签合并操作收拢为级联子菜单；修复分离窗口中设置页及其他标签页的文本输入快捷键、删除/导航键与失焦清理行为。
- **外观、插件与底层整理**：背景媒体支持调节表面不透明度，统一标签页、侧边栏与终端的半透明遮罩层级；云同步卡片标题与设置页样式对齐，知识库源码/预览切换改为轻量化图标按钮；语言插件支持声明自定义浅色/深色 SVG 文件图标（校验 SHA-256 且优先于内置图标）；抽取共享工作区壳层 `oxideterm-gpui-shell`、引入支持 `wasm32` 的浏览器预览基础并优化原生安装包构建与压缩。

#### 👥 贡献者

- 感谢 @idxdy 实现主机工具中的容器管理（Docker / Podman / WSL）与 Redis 工具（PR [#854](https://github.com/AnalyseDeCircuit/oxideterm/pull/854)）。
- 感谢 @heinhtetag-dev 修复会话管理器搜索时折叠分组内匹配项不显示的问题（PR [#861](https://github.com/AnalyseDeCircuit/oxideterm/pull/861)）。

## 2.4.1

OxideTerm 2.4.1 重做了新建连接表单，改进了 AI 的多轮工具调用和提示缓存，并让活动会话和会话管理侧栏支持多选批量删除。

#### 🔌 连接与会话管理

- **新建连接表单重做**：顶部协议栏加单开分类抽屉，基础字段按名称/分组与主机/端口/用户对齐，测试操作与反馈移到底部。隧道、SFTP 和 FTP 表单沿用同一布局，SSH 隧道表单调换了连接弹窗的轴向并重新设计。SSH 与 BLE 连接进度改为分阶段信号轨，SSH 算法在独立页面编辑，SFTP 独立端点和路由在表单中归组。
- **批量添加与跳板机编辑**：批量添加弹窗重新设计，批量预览仅在本地生成，跳板机编辑更顺手；多语言下表单不再截断。
- **多选批量删除**：活动会话和会话管理侧栏支持单击、Ctrl 切换、Shift 范围选择，批量删除会先断开在线节点，并提示被跳过的数量；折叠分组内的隐藏成员不会被 Shift 范围选中。终端标签右键菜单提供 SSH 节点操作。（PR [#821](https://github.com/AnalyseDeCircuit/oxideterm/pull/821)、[#848](https://github.com/AnalyseDeCircuit/oxideterm/pull/848)）
- **已关闭会话清理与空闲连接回收**：已关闭的会话按保留策略清理，空闲的 SSH 连接会被回收。（PR [#843](https://github.com/AnalyseDeCircuit/oxideterm/pull/843)）
- **SSH 重连**：多服务器分屏重连不再被全局多跳锁阻塞，已关闭或过期的连接句柄不再复用，物理传输断开时会如实报告；跳板链串行建立，冲突的重连会延后；MCP 租用目标前会等待跳板链就绪。
- **RDP 与 VNC**：支持保存并同步显式的空密码；修复 Windows 上剪贴板文件列表发布与重复复制的识别。
- **标签页**：分离或折叠合并标签后恢复终端标题与图标。

#### 🤖 AI

- **工具调用的上下文不再丢失**：多轮工具调用会按发送给提供方的原样重放，OpenAI 兼容、Anthropic 和 Gemini 请求都保留工具轮次；子智能体与摘要轮次共用相同的工具定义，权限在执行时检查，摘要期间不会执行工具。
- **更稳定的提示缓存**：各提供方的提示前缀保持稳定，系统提示与工具说明去除了重复内容，请求体更短，缓存更容易命中。
- **缓存用量可见**：上下文弹窗新增“提示缓存”区域，显示上一次请求和本会话累计的命中率（缓存读取 / 输入 token），以及缓存写入量。预计的下次输入量以上次实际用量为基准，保留输出改为显示 token 数。
- **崩溃修复**：刷新模型列表时设置页不再崩溃。

#### ⚡ 终端

- **渲染**：增强终端渲染和语义着色，行高按像素对齐；macOS Metal 增加深色背景的字形边缘补偿；数字读数启用 OpenType 等宽数字；可选的 OLED 泛光和 CRT 效果覆盖各 GPU 后端；Windows 与 wgpu 复合着色器改用矢量边界；修复 Windows 丢失 DirectX 渲染器后的恢复。
- **提示与标签**：可按连接配置视觉响铃，并高亮后台标签。
- **交互修复**：拖选时鼠标移出窗口会正确结束选择；右键菜单从输出区域点击时，“上一条命令”会跳回该输出所属的命令；终端补充 Windows 与 Linux 的 emoji 字体回退；未启用 shell 集成时，`df`/`free` 输出按列着色；本地 shell 的命令历史绑定到各自使用的文件。（emoji、拖选与着色：PR [#840](https://github.com/AnalyseDeCircuit/oxideterm/pull/840)）
- **Zen 模式**：可选择保留标签栏，退出按钮不再被标签遮挡。（PR [#839](https://github.com/AnalyseDeCircuit/oxideterm/pull/839)）

#### 🛠️ 设置与其他

- **设置**：打开搜索结果后保持查询和结果可见。
- **布局**：菜单、分段控件和选择器按各语言文本自适应宽度；主机工具的紧凑表格不再截断主标签；快捷命令编辑器字段不再溢出，翻译补齐，命令首尾空格得以保留。
- **Markdown**：文档排版、代码高亮和中日韩图表有所改进。
- **桌面**：遵循窗口按钮布局，说明 macOS 登录项；记录发布版崩溃并支持重载桌面日志过滤。
- **依赖与构建**：清理未使用依赖，更新 RustSec 公告涉及的锁定版本；调整 macOS Metal 着色器源码的解析方式；Windows 便携压缩包列入发布说明。（PR [#819](https://github.com/AnalyseDeCircuit/oxideterm/pull/819)、[#820](https://github.com/AnalyseDeCircuit/oxideterm/pull/820)）

#### 👥 贡献者

- 感谢 @allegrox 实现活动会话侧栏的本地多选与批量删除（PR [#848](https://github.com/AnalyseDeCircuit/oxideterm/pull/848)）。
- 感谢 @BilityLeu 实现已关闭会话保留与空闲 SSH 连接回收，以及 Zen 模式保留标签栏（PR [#843](https://github.com/AnalyseDeCircuit/oxideterm/pull/843)、[#839](https://github.com/AnalyseDeCircuit/oxideterm/pull/839)）。
- 感谢 @backkoom 完善终端拖选收尾、`df`/`free` 着色和 emoji 字体回退（PR [#840](https://github.com/AnalyseDeCircuit/oxideterm/pull/840)）。
- 感谢 @moro-s 实现会话节点批量移除与侧栏多选删除（PR [#821](https://github.com/AnalyseDeCircuit/oxideterm/pull/821)）。
- 感谢 @HarpeLm 清理未使用依赖并更新 RustSec 公告涉及的依赖（PR [#819](https://github.com/AnalyseDeCircuit/oxideterm/pull/819)、[#820](https://github.com/AnalyseDeCircuit/oxideterm/pull/820)）。

## 2.4.0

OxideTerm 2.4.0 新增连接前命令和 XTerminal 的 SSH 连接导入，恢复底部命令栏的命令补全，并更新锁屏、终端排版和分组统计。

#### 🔌 连接与会话管理

- **连接前命令**：可为已保存的连接设置在本机执行的命令，例如先启动 VPN 或唤醒主机。命令失败或超时会停止本次连接；在已连接的节点上再开终端不会重复执行。（PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)）
- **从 XTerminal 导入 SSH 连接**：导出文件中的密码和私钥口令会存入受保护的凭据存储，不会出现在预览中。需要迁移私钥时，请同时选择原私钥文件；跳板链和非 SSH 连接不会导入。
- **分组总数修复**：父组包含各级子组的已保存连接，搜索、展开和折叠不会改变分组右侧的总数。
- **BLE 多适配器修复**：已保存的连接会使用指定适配器，并阻止对同一设备发起重复连接。（PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807)）

#### ⚡ 终端与命令栏

- **命令补全恢复**：底部命令栏支持内置和自定义补全。没有历史记录也能从 `docker ` 等命令获得候选；保存自定义补全规范后立即生效，历史补全照常可用。
- **右键三档可选**：打开菜单、仅普通终端粘贴、始终粘贴。「仅普通终端粘贴」让启用鼠标跟踪的应用仍能收到右键；Shift+右键始终打开 OxideTerm 菜单。
- **焦点切换**：从主机工具搜索框切回终端正文或命令栏时，Delete 交给新的输入目标，搜索词保持不变。
- **排版与滚动**：新增字距设置，基于字体原生度量计算行高，并在升级时换算已保存的行高。滚动条不再占用内容宽度，搜索高亮和软换行文本的语义颜色在滚动时保持稳定；大量输出时也减少了终端网格锁竞争。（PR [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802)、[#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)）
- **首屏与全屏**：SSH 首屏直接使用所选配色，打开 SSH 终端不再自动展开侧栏；macOS 切换全屏或显示缩放时不再用旧尺寸绘制新窗口。（PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801)）

#### 🖥️ 工作区、插件与安装

- **新版锁屏与首次启动**：锁屏采用双栏布局和挂锁动画，遵循减少动效设置。首次启动引导更短，新配置默认使用浅色 Code Light 和深色 GitHub Dark。
- **命令面板**：键盘导航会跳过不可用选项，当前会话和最近使用项更容易辨认。
- **插件与 AI**：修复 Windows 上以 `.cmd` 或 `.bat` 为入口的进程型插件无法启用的问题，普通 `.exe` 入口保持原有启动方式；修复部分 AI 提供方在多轮工具调用中丢失上下文的问题。（Windows 插件修复：PR [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)）
- **Kitty 文件传输授权**：终端会话结束时撤销授权。旧确认框不能授权新会话，迟到的通知也不会清除重连后收到的新请求。（PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)）
- **macOS 安装包**：使用 Developer ID 签名并经 Apple 公证。
- **内部整理**：设置、连接、SFTP、文件管理、云同步和公开 MCP 等功能拆分为独立模块。

#### 👥 贡献者

- 感谢 @alkaid-ops 实现连接前命令（PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)）。
- 感谢 @allegrox 修复多适配器 BLE 连接和 Windows 进程型插件启动（PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807)、[#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)）。
- 感谢 @BilityLeu 修复终端首屏、macOS 全屏切换、滚动条和语义着色（PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801)、[#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802)、[#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)）。
- 感谢 @m00nLi 修复 Kitty 文件传输授权的会话边界（PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)）。

## 2.3.3

OxideTerm 2.3.3 将会话管理器迁入侧边栏并重做紧凑主机监控，同时带来模板批量创建 SSH 连接、BLE 设备插件协议、受信任主机密钥管理、默认可编辑的多行粘贴预览、终端缩放与高吞吐渲染优化，以及跨平台字体和输入法修复。

#### 🗂️ 会话管理、工作台与导航

- **侧边栏会话管理器**：会话管理器现可直接作为侧边栏面板使用，在保持 SFTP 停靠于侧栏下方的同时与独立标签页互斥切换；面板支持本地搜索（Esc 关闭并重置输入）、整行拖拽排序，以及基于 Ctrl/Cmd 和 Shift 的多选操作与右键批量删除。（PR [#796](https://github.com/AnalyseDeCircuit/oxideterm/pull/796)）
- **分组统计修复**：会话管理器分组徽标现在将已保存的 BLE 设备配置纳入计数统计。（PR [#793](https://github.com/AnalyseDeCircuit/oxideterm/pull/793)）
- **模板批量添加 SSH 连接**：在会话管理器工具栏与命令行（`oxideterm connections batch-create`）中支持按 OpenSSH 风格模板搭配逐行主机清单批量生成连接，覆盖 `{host}`、`{profile}`、`{user}`、`{port}`、`{name}`、`{group}` 占位符与最多 2,000 条记录的预检。应用前会区分新增、更新、跳过与错误条目并采用整批原子写入（存在任何无效行即拒绝部分写入）；已保存模板写入系统钥匙串或加密便携保险库，并严格保留 `ProxyCommand` 的参数边界。（PR [#773](https://github.com/AnalyseDeCircuit/oxideterm/pull/773)）
- **紧凑主机监控侧栏**：重构连接监控面板，以更紧凑的信息布局集中呈现 CPU 使用率与走势、可按需展开的逐核负载网格、内存与交换空间、系统运行时间、磁盘容量与 I/O 速率、网络收发走势以及连接延迟。
- **精简活动会话树**：移除了活动会话面板中冗余的焦点钻取视图与面包屑导航，统一为树形视图与主机视图，并梳理节点、端口转发和终端编号展示，配合导轨线、分组状态指示与直达操作按钮提升浏览效率。
- **欢迎工作台与标签作用域**：优化欢迎页最近连接与快捷入口排版，在标题栏新增标签作用域选择器以按组快速筛选标签页，并精简设置页卡片外壳、规则编辑器及快捷命令发送栏布局。

#### ⚡ 终端体验、粘贴与编解码

- **多行粘贴默认可编辑**：开启粘贴保护时，多行粘贴会直接进入可编辑预览框，支持 Enter 换行、Esc 取消、撤销/重做与一键剥离 Markdown 代码块围栏；若未作修改，则沿用原样文本并保持原始换行交由终端粘贴处理。
- **禅模式边缘退出按钮**：处于禅模式时将鼠标移至窗口顶部边缘即可呼出退出按钮，无需记忆快捷键也能随时退出，同时避免顶部提示控件抢占终端输入焦点。（PR [#799](https://github.com/AnalyseDeCircuit/oxideterm/pull/799)）
- **终端缩放与高吞吐输出优化**：修复终端调整尺寸时网格短暂空白与提示符重绘不完整的问题；优化 PTY 缩放调度并减少高吞吐输出期间的重复文本快照、样式哈希、高亮扫描与流式链接识别分配，兼顾合并字符输入边界与流畅度。（PR [#784](https://github.com/AnalyseDeCircuit/oxideterm/pull/784)）
- **传统编码与分包 UTF-8 修复**：在 GBK、Big5、Shift_JIS、EUC-JP、EUC-KR、Windows-1252 等旧编码以及 Telnet 用户名输入场景中，无法编码的字符现改为发送 `?` 而非 HTML 数字实体；跨多次读取分包到达的合法 UTF-8 字符也不再触发误报编码切换提示。（PR [#776](https://github.com/AnalyseDeCircuit/oxideterm/pull/776)、[#777](https://github.com/AnalyseDeCircuit/oxideterm/pull/777)）

#### 🔐 SSH、主机密钥与 Shell 集成

- **受信任主机密钥管理**：在「设置 → 连接」中新增受信任主机（Known Hosts）管理界面，支持按主机、端口或指纹搜索、复制指纹、删除条目以及直接打开信任文件；当服务器公钥变更时，确认弹窗支持直接「替换密钥并连接」，且仅替换本次核对过主机、端口、密钥类型与预期指纹的对应条目。
- **ProxyJump 跳板路由修复**：拆分跳板节点的路由归属与连接身份，修复已保存的多跳 SSH 路由在恢复和复用时的匹配问题，保留每一跳独立的连接策略与上游代理策略。
- **远程 Shell 集成 v7**：仅在经会话校验的对应 SSH 通道内启用 OSC 133 命令标记与私有 OSC 钩子，同时即使服务端拒绝传递 `LC_OXIDETERM_SESSION` 也继续保留 OSC 7 工作目录追踪；已注入的 v6 集成脚本可平滑升级。
- **SFTP 与连接表单修复**：恢复独立 SFTP 表单的高级选项配置与页面滚动，使 SSH 隧道对话框复用统一的连接表单背景，并修复密钥导入弹窗及多行输入框无法滚动的问题。

#### 🔌 插件生态、BLE 与 MCP

- **BLE 设备插件接口、工具栏与浮窗**：新增 `ble.read` 与 `ble.write` 插件权限及 `ble.sessions`、`ble.describe`、`ble.read`、`ble.write`、`ble.onNotification`、`ble.offNotification` 宿主接口，支持通过插件配置声明终端工具栏三态功能按钮以及跟随活动终端窗格切换的浮动面板；GATT 负载不落盘、不写入日志或错误文本。由于 BLE 断线重连会分配新的终端会话 ID，插件需重新查询 `ble.sessions` 并重新订阅通知。（PR [#775](https://github.com/AnalyseDeCircuit/oxideterm/pull/775)）
- **MCP 终端历史分页工具**：新增独立于可见视口的 `terminals_history` 工具，支持 AI 助手基于快照槽位与游标（`next_cursor`）分页读取完整回滚缓冲区或当前屏幕，用户滚动终端窗口不会打断读取进度。（PR [#790](https://github.com/AnalyseDeCircuit/oxideterm/pull/790)）

#### 🖥️ 界面统一、输入法与平台兼容

- **深色主题层次与菜单统一**：增强深色主题（含 One Dark）下侧边栏、标题栏等周边壳层与主工作区画布的明暗对比并补全折叠态边栏边框；统一终端、编辑器、IDE、SFTP、文件管理器、标签页、会话管理器及 SSH 算法编辑器的右键菜单和下拉菜单样式、图标行、快捷键对齐与分割线。
- **按钮反馈与知识库弹窗键盘交互**：保持实底工具栏按钮悬停时的独立色调及危险操作按钮悬停填充透明度一致；新建知识库文档弹窗支持在标题框直接按 Enter 提交，并将 Tab 焦点循环稳定锁定在弹窗内直至关闭。（PR [#781](https://github.com/AnalyseDeCircuit/oxideterm/pull/781)、[#783](https://github.com/AnalyseDeCircuit/oxideterm/pull/783)、[#785](https://github.com/AnalyseDeCircuit/oxideterm/pull/785)、[#786](https://github.com/AnalyseDeCircuit/oxideterm/pull/786)）
- **标签栏触控板滚动与编辑器输入法修复**：标签栏横向滚动优先跟随触控板主滑动轴以减少斜向手势抖动；修复内置编辑器在输入法组字期间的光标位置、可见性、选区隔离与自动折行锚点错位问题。（PR [#780](https://github.com/AnalyseDeCircuit/oxideterm/pull/780)、[#782](https://github.com/AnalyseDeCircuit/oxideterm/pull/782)）
- **GPUI 0.3.12 升级与三大平台底层修复**：升级内置 GPUI，恢复 Linux XIM 在异常复合文本编码下的字符提交避免输入丢字，修正 Windows DirectWrite 分段字体渲染时的字距与原生 Windows 路径下的本地项目探测，并修复 macOS Core Graphics 在不同回退字体共享 PostScript 名称时偶发查表错字的问题。

#### 👥 贡献者

感谢 @idxdy（PR [#773](https://github.com/AnalyseDeCircuit/oxideterm/pull/773)）、@allegrox（PR [#775](https://github.com/AnalyseDeCircuit/oxideterm/pull/775)、[#793](https://github.com/AnalyseDeCircuit/oxideterm/pull/793)、[#796](https://github.com/AnalyseDeCircuit/oxideterm/pull/796)）、@HarpeLm（PR [#776](https://github.com/AnalyseDeCircuit/oxideterm/pull/776)、[#777](https://github.com/AnalyseDeCircuit/oxideterm/pull/777)）、@BilityLeu（PR [#782](https://github.com/AnalyseDeCircuit/oxideterm/pull/782)、[#784](https://github.com/AnalyseDeCircuit/oxideterm/pull/784)、[#790](https://github.com/AnalyseDeCircuit/oxideterm/pull/790)）、@m00nLi（PR [#780](https://github.com/AnalyseDeCircuit/oxideterm/pull/780)、[#781](https://github.com/AnalyseDeCircuit/oxideterm/pull/781)、[#783](https://github.com/AnalyseDeCircuit/oxideterm/pull/783)、[#785](https://github.com/AnalyseDeCircuit/oxideterm/pull/785)、[#786](https://github.com/AnalyseDeCircuit/oxideterm/pull/786)、[#799](https://github.com/AnalyseDeCircuit/oxideterm/pull/799)）对本版本的贡献！

## 2.3.2

OxideTerm 2.3.2 扩展了 macOS 主机工具和 Herdr 会话管理，支持从命令行在指定目录打开终端，并改进已保存 BLE 设备的重连。这一版还修复了窗口缩放丢失终端历史、清屏丢失当前输入、连接导入冲突和远程文件保存问题。

#### 🧰 主机工具与 macOS 监控

- Herdr 按会话加载工作区、标签和窗格，显示代理状态与恢复错误。可新建会话和工作区、重命名对象、拆分窗格、运行命令、读取最近输出，以及附加到会话或未关联的代理。（PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753)）
- 停止 Herdr 会话、删除已停止的会话，以及关闭工作区、标签或窗格前会要求确认。面板分别提示未安装、服务器未运行和查询失败，不再把这些情况都显示为空列表。（PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753)）
- macOS 主机支持查看 Apple GPU 利用率和已用统一内存；统一内存按实际已用量显示，当前不提供 GPU 进程占用数据。
- macOS 本机监控加入逐核心 CPU 数据，macOS 主机监控加入磁盘读写速率。
- 修复部分 Linux 主机的磁盘容量被错误显示为约 2 GB、使用率显示为 100% 的问题；旧版 mawk 的整数格式上限不再截断磁盘采样数值。
- Homebrew 软件包列表区分 formula 与 cask，显示已安装版本和可用更新，并支持查看详情、升级和卸载。
- macOS 服务与计划任务显示所属系统域或用户域、运行状态和启用状态。服务支持启动、停止和重启；计划任务支持启用、禁用，以及立即运行已加载的任务。系统日志保留时间和级别，查询失败时显示错误。
- Docker 服务未启动或无法连接时会明确提示原因。仅在权限不足时尝试免密码提权，提权失败后保留原始错误。

#### ⚡ 终端与工作区

- 缩窄终端时，自动折行不再丢弃已有历史；随后调整高度也会保留这部分内容。继续输出时仍会回收超出配置上限的历史，避免反复缩放后无限增长。（PR [#766](https://github.com/AnalyseDeCircuit/oxideterm/pull/766)）
- 清屏保留当前提示符、输入和光标位置，包括折行后延伸到屏幕外的输入，后续键入可以继续原来的命令。（PR [#759](https://github.com/AnalyseDeCircuit/oxideterm/pull/759)）
- 拖动标签并停在标签栏边缘时，标签栏会持续滚动，便于把标签移到当前可见范围之外；放置标记随滚动更新。
- 侧边栏内容刷新时不再反复播放入场动画。
- 安装命令行伴侣后，可用 `oxideterm terminal --cwd ~/project` 打开指定目录，也可在 `--` 后指定程序及参数。应用未运行时会启动，已运行时新增标签。参数按原样传递，Shell 表达式需显式调用 Shell；此命令使用应用当前数据目录，不接受 `--config-dir` 或 `--profile`。

#### 🔗 连接与文件传输

- 已保存的 BLE 连接优先使用设备身份直接重连，只有无法直接定位时才扫描；系统重启或适配器重启后，会通过扫描重新找到对应设备。（PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757)）
- BLE 连接复用已经验证的设备链路，并处理 Linux 上通知订阅失败后的有限重试和残留连接清理。取消连接或关闭会话后，迟到的连接结果不会重新打开终端。（PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757)）
- 兼容部分旧设备在 ECDSA 主机签名中添加的冗余零字节。显式启用旧版 SSH 兼容或选择 SHA-1 分组交换时，允许设备使用 2048 位分组；普通连接维持原有算法与分组限制。
- 导入连接时按名称和分组判断冲突，保留连接 ID 匹配。移动或替换连接也会检查目标位置，避免同批导入产生重复名称；“未分组”名称按实际存储规则统一处理。（PR [#769](https://github.com/AnalyseDeCircuit/oxideterm/pull/769)）
- SFTP 编辑保存前检查远程文件是否已被修改，发生冲突时提示，而不是直接覆盖。保存使用临时文件替换；服务器不支持原子重命名时，先保留原文件备份再替换，不再退回直接截断原文件的写入方式。
- SFTP 文件操作保留非 UTF-8 文件名的原始身份，避免显示名称相同的不同文件被混淆；路径处理与 IDE 文件映射同步使用这一身份。
- XMODEM 和 YMODEM 上传允许设备在协商前输出启动文字，并在数据块或结束确认超时后进行有限重试。
- 只有收到完整的 tmux 控制模式确认后才接管终端；普通输出中出现相似控制序列不会直接触发 tmux 命令。

#### 🖥️ 平台兼容与文档

- Linux 图形初始化现在读取 wgpu 环境配置，支持通过 `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` 显式允许未通过一致性认证的适配器，适用于部分 PanVK 环境。未设置时保持原有行为。（PR [#765](https://github.com/AnalyseDeCircuit/oxideterm/pull/765)）
- 更新各语言 README 的功能说明和截图，加入混合工作区展示、微信群入口，并补充命令行打开终端与复用器操作说明。

#### 👥 贡献者

- @idxdy：扩展 Herdr 会话、工作区和窗格管理。（PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753)）
- @allegrox：改进已保存 BLE 设备的直接重连与链路恢复。（PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757)）
- @HarpeLm：修复清屏时丢失输入、缩放时丢失历史以及导入冲突识别问题。（PR [#759](https://github.com/AnalyseDeCircuit/oxideterm/pull/759)、[#766](https://github.com/AnalyseDeCircuit/oxideterm/pull/766)、[#769](https://github.com/AnalyseDeCircuit/oxideterm/pull/769)）
- @alkaid-ops：修复 Linux 图形初始化忽略 wgpu 适配器环境配置的问题。（PR [#765](https://github.com/AnalyseDeCircuit/oxideterm/pull/765)）

## 2.3.1

OxideTerm 2.3.1 把主机工具带到了本机：查端口、看进程或管理容器，不必先建立 SSH 连接。已有终端可以直接平铺在一起；经常同时使用多条隧道的用户，也可以留在会话管理器里一次启动所选隧道。

#### 🖥️ 本机与远程主机工具

- 在主机选择器中选择本机或 SSH 连接，查看进程、端口、服务、日志、文件系统、容器和软件包，并执行当前平台支持的管理操作。Windows 支持按 winget 包 ID 查看、升级和卸载；即使默认终端是 WSL，Windows 本机操作也留在宿主系统。取消或超时的本机采集会清理其子进程。（PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750)）
- 终端复用器面板现在可以切换 tmux、Zellij 和 Herdr。展开会话即可查看标签和窗格；Herdr 还显示工作区。可以在所选主机上附加到会话，并按工具支持的范围聚焦、新建、拆分或关闭窗格。（PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750)）
- 主机监控减少了 Docker、系统、日志及部分 AMD、Intel GPU 采样中的无用字段。过大的 Docker 输出会报告采样不完整，不再显示为空列表；旧于 20.10 的 Docker CLI 也能读取容器状态。

#### ⚡ 终端绘制与会话布局

- 持续输出和滚动时，终端会复用未改变的字形与排版结果。在 Windows x64 的绘制基准复测中，纯文本持续输出耗时从 1,108 降至 773 微秒，混合 Unicode 从 1,133 降至 824 微秒。这里测的是绘制工作负载，不含 SSH 网络传输。[基准条件与完整结果](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.3.1/docs/development/performance-and-benchmarking.md#incremental-terminal-drawing-2026-11-03)
- 标题和超链接等 OSC 序列的载荷改为批量扫描。修复了 UTF-8 编码的 C1 控制字符跨输入块时可能被当作文字显示的问题，以及自定义背景上的透明 Powerline 分隔符。
- 可将 2 到 16 个已打开的终端平铺到一个标签页，无需重新连接。双击窗格标题可单独放大，再还原原布局；也可以将窗格移出为独立标签页。
- 浏览 Shell 历史后可恢复命令建议。替换或执行前会重新核对当前输入，迟到的终端回显不会覆盖新输入；上一个和下一个候选的快捷键可在设置中修改，默认按键不变。

#### 🔗 SSH、隧道与文件传输

- SSH 终端工具栏可显示当前连接的请求往返延迟。同一连接共享采样，默认每 10 秒探测一次；可调整间隔或关闭显示，超时状态与有效读数分开呈现。
- 在会话管理器里启动隧道不再切换标签页。多选启动时，同一已保存主机共用一次认证并逐条启动；失败提示给出隧道名，转发表也显示自定义名称。
- 命令面板可以搜索并打开各类已保存连接。SFTP 列表和按钮随界面字号缩放；悬停在修改日期上可查看精确到秒的本地时间。
- Linux 重新连接已保存的 BLE 设备时，不再把 BlueZ 缓存中的离线设备误判为当前可连接设备。（PR [#749](https://github.com/AnalyseDeCircuit/oxideterm/pull/749)）

#### 🎛️ 外观与快捷键

- 外观设置可在普通圆角与连续曲线之间切换。macOS 的隐藏应用和最小化窗口快捷键也可在快捷键设置中修改。

#### 👥 贡献者

- @idxdy：将主机工具扩展到本机，加入 winget 操作并改进 Windows 采样。（PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750)）
- @allegrox：修复 Linux BLE 重连时对离线设备的误匹配。（PR [#749](https://github.com/AnalyseDeCircuit/oxideterm/pull/749)）

## 2.3.0

OxideTerm 2.3.0 的首要更新是终端内存改造：重新设计历史存储，减少搜索临时分配，并回收后台标签页和图片的闲置缓存。这一版还扩展了 Kitty 与 Sixel 图形支持，加入 BLE 蓝牙终端，并改进大文件编辑、Markdown 预览和 SFTP 文件操作。

#### ⚡ 终端内存大幅降低

##### 两万行满行历史，从 196.47 MB 降到 15.50 MB

![20,000 行、400 列历史内存对比：普通 ASCII 从 196.47 MB 降至 15.50 MB，每行十段着色从 196.47 MB 降至 21.26 MB](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/v2.3.0/.github/release-notes/assets/terminal-memory-2.3.0-comparison.png)

以前，满行历史中的每个字符都要保存一份完整颜色和属性。现在，普通历史行把文本与样式分开保存，相邻文字共享样式；即使每个字符都不同、整行都写满，也能省下大量内存。

在 **20,000 行历史 × 400 列，另含 40 行屏幕**的相同工作负载中：

| 满行文本场景 | 完整单元格基线 | 本版紧凑历史 | 降幅 |
| --- | ---: | ---: | ---: |
| 普通 ASCII 文本 | 196.47 MB | **15.50 MB** | **92.1%** |
| 每行十段着色 | 196.47 MB | **21.26 MB** | **89.2%** |

数据来自本轮分阶段基准，完整单元格基线已包含尾部压缩。测量范围是终端与解析器的堆分配，MB 使用十进制；完整环境和各阶段结果见[终端基准](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/docs/development/performance-and-benchmarking.md#text-run-history-and-sequential-reads-2026-10-26)。

重复尾部继续压缩；样式变化频繁的行按存储成本选择 8 字节紧凑单元格或完整单元格。宽字符、组合字符、超链接和颜色信息保持完整。搜索和复制直接读取紧凑历史，避免为了读取而把整份历史展开。

##### 搜索时少复制，多开终端时及时回收

- 搜索共享文本快照，并压缩复杂 Unicode 和跨行匹配的位置记录。在中文与组合字符的正则命中基准中，位置映射优化将额外峰值堆占用从 **119.79 MiB 降至 74.13 MiB**。
- 隐藏的终端标签页释放字形排版、绘制、高亮和链接布局缓存，重新显示时再构建。会话、选区、滚动位置和搜索状态继续保留。在 8 个终端、其中 7 个隐藏的基准中，额外堆分配从 **60.02 MiB 降至 35.25 MiB**。
- 静态终端图片共享像素，多个放置不复制整张图片。图片淘汰时同步释放后台持有的数据，隐藏终端释放派生渲染缓存；动图继续复用完整帧，避免用反复解码换取更低的缓存占用。

#### ✨ 图形与设备新功能

##### Kitty 与 Sixel：图片跟随文本，动画复用完整帧

- Kitty 加入 Unicode 占位符、虚拟放置和相对定位。图片可以跟随占位文本或父图片移动，主屏与备用屏切换、局部滚动、窗口重排和历史裁剪也会同步更新图片位置。
- Kitty 动画支持帧合成、局部更新、透明混合、循环次数、暂停与继续、加载等待和帧删除。播放复用完整解码帧，到下一帧实际需要显示时才刷新。
- Sixel 图片随正文滚动、重排和清理。文字覆盖或擦除时，只清除对应的图片区域；插入、删除字符时，相应图片部分跟着移动。tmux 分屏中的图片保持原始尺寸，并裁剪在所属面板内。
- 修复 Retina 等高分屏上图片被放大、裁掉一部分或像素偏移错误的问题；Kitty 图片到达屏幕底部时也不再盖住后续提示符。

##### 新增 BLE 蓝牙终端

授予系统蓝牙权限后，可以扫描适配器和附近设备、查看 GATT 服务，再连接 Nordic UART Service 或具有兼容通知／写入特征的自定义服务。（PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731)）

- 支持文本和十六进制收发，可分别设置发送、接收换行，并配置本地回显、MTU 和写入方式。连接可以保存、编辑和重连，也支持云同步与加密 `.oxide` 导入导出。（PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731)）
- 新建连接时可以选择分组，已有 BLE 配置也能在会话管理器中移动分组。（PR [#735](https://github.com/AnalyseDeCircuit/oxideterm/pull/735)）
- 改善设备身份匹配，同名设备无法区分时会给出提示。取消扫描或连接后，过时的结果不会再打开会话；关闭连接会清理通知订阅和设备连接。（PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731)）

#### 🛠️ 功能详情与修复

##### 终端交互修复

- 本地终端在后台回复光标、颜色和窗口尺寸查询，不再等待界面处理，修复程序等待响应以及响应内容混入 Shell 输入的问题。SSH 终端也能回复像素尺寸查询。（Issue [#733](https://github.com/AnalyseDeCircuit/oxideterm/issues/733)）
- 串口文本模式会正确解析 Shell 标记、工作目录等有效 OSC 序列，不再把它们显示成普通文字；异常启动输出的处理仍然保留。（Issue [#732](https://github.com/AnalyseDeCircuit/oxideterm/issues/732)）

##### 大文件编辑与 Markdown 阅读

- 编辑、撤销、保存和语法分析共享分块文本，减少整份文件的复制。批量编辑一次更新文本结构，删除大片内容时复用原有存储来保存撤销信息。
- 搜索在后台执行，文本扫描不再占用界面线程，匹配范围也使用更紧凑的存储。百万匹配专项基准中的额外堆占用从 **16.00 MiB 降至 4.78 MiB**。
- 超长行增加水平可见区的分段排版，折行和折叠使用紧凑行映射。后台编辑器释放排版、高亮和语法树缓存，未保存正文、撤销历史与滚动位置继续保留。
- IDE 中的 `.md` 文件默认进入预览，可一键切换到源码。预览支持鼠标选择、跨段落复制和全选，复制得到阅读文本。切回编辑时保留焦点、未保存内容和撤销记录。（PR [#726](https://github.com/AnalyseDeCircuit/oxideterm/pull/726)）
- Markdown 预览共享解析结果，用高度索引定位可见内容，减少滚动长文档时的重复遍历。IDE、本地文件和 SFTP 预览都会复用未变化内容的解析结果，在切换模式或关闭后释放不再使用的缓存。

10,000 段 Markdown 的额外布局内存从 **6.26 MiB 降至 0.31 MiB**，测量不含原始正文、解析树、字形和图片。编辑器与 Markdown 的对比条件见[编辑器内存记录](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/docs/development/native-editor-memory.md)。

##### 图片传输与资源限制

- Kitty 支持分块上传、压缩载荷、图片编号与多处放置，以及裁剪、像素偏移、层级和多种删除条件。同一图片的多个放置共享数据。
- Kitty 文件与共享内存传输可在会话授权后直接访问本地资源，无需使用私有传输目录。可从终端菜单提前授权，也可在请求被阻止后授权并重试。**该权限也适用于会话中的远端程序**，关闭或重连后失效；直接传输图片数据不需要这项权限。
- Sixel 解码先检查完整画布和内存预算，再一次分配所需空间。支持像素比例、颜色寄存器、透明背景、能力与尺寸探测，以及固定显示和随文本滚动两种模式。
- 默认质量档的每终端图片保留预算提高到 **256 MiB**，随图片传入按需占用。终端图片、解码与上传缓冲、背景图片共用 **512 MiB CPU 图片预算**，GPU 存储另计。单帧和像素数量限制仍然生效，低功耗与兼容档保留较小预算。

##### 图片、知识库与后台内存

- 图片按显示尺寸解码，放大或移到高分屏后再加载更清晰的版本。PNG、JPEG、背景图和旋转预览的解码路径都做了调整，降低首次打开大图片的内存峰值。
- 默认图片缓存按字节占用清退闲置内容，关闭 SFTP 预览后释放相应资源。CPU 像素与上传数据减少重复副本，空闲界面内存池也会回收多余容量。
- 动图加载时解码并缓存完整帧，播放时直接复用；可见动画复用已上传帧，隐藏后停止无效刷新并释放相应纹理。
- 聊天历史、知识库和传输进度数据库改用较小的页缓存预算。知识库切到后台后释放可重建缓存，统计信息不再每次绘制都扫描向量。向量索引构建减少数据复制，保存和加载改为流式处理，并限制解压大小。
- WSL 图形桌面减少一份完整 CPU 帧副本，降低高分辨率桌面的驻留内存。

##### SFTP 与会话管理

- SFTP 侧边栏可以切换列表或目录树，按需展开子目录，并记住视图偏好。目录树会处理符号链接循环，右键操作使用选中条目的完整路径。（PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729)）
- 可以把 SFTP 选中目录同步到对应终端，终端忙碌时会提示。将文件拖入 SSH 终端，可通过对应连接上传到该终端的当前目录。（PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729)）
- 路径书签保存一组本地与远端目录，支持重命名、删除和按连接管理；远端到远端标签页不提供路径书签。（PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729)）
- 上传和文件选择流程会检查目标连接、目录是否已经变化，防止切换页面后仍向旧目标上传。（PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729)）
- 活动 SSH 会话按主机和用户分组，显示已保存连接的名称，并区分端口和跳板路径，方便辨认同一主机上的不同会话。（PR [#727](https://github.com/AnalyseDeCircuit/oxideterm/pull/727)）

##### SSH、云同步与配置

- SSH 协议依赖升级到 russh 0.65.0，保留 OxideTerm 的既有补丁，并更新依赖锁和 Nix 源码配置。
- Windows 启动 SSH `ProxyCommand` 辅助程序时，不再弹出额外控制台窗口。（PR [#730](https://github.com/AnalyseDeCircuit/oxideterm/pull/730)）
- 修复阿里云 OSS 的 S3 兼容寻址，支持官方 S3 端点、原生 OSS 端点及已包含同一存储桶名称的端点。使用说明补充区域、权限和 STS Session Token 配置。（PR [#725](https://github.com/AnalyseDeCircuit/oxideterm/pull/725)）
- 同步独立连接配置时，预览和实际传输都会遵循用户选择的删除记录，覆盖上传、下载及 `.oxide` 导入导出。（PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731)）

##### 窗口与日常交互

- 修复工作区启动焦点，统一主窗口和独立窗口的关闭、退出行为。macOS 全屏隐藏失败后可以恢复，锁定应用时退出会给出明确提示。（PR [#721](https://github.com/AnalyseDeCircuit/oxideterm/pull/721)）
- 命令面板优先显示名称相关的结果，减少描述文字造成的误命中，并修正搜索来源和文本高亮。（PR [#722](https://github.com/AnalyseDeCircuit/oxideterm/pull/722)）
- 复选框的动画状态相互独立，切换一项不再让另一项的对号消失。
- 终端滚动条及点击范围统一为 8 px。仪表盘卡片与标题区域对齐，移除没有实际限制作用的固定“容量 128”显示。

#### 👥 贡献者

- @BilityLeu：工作区焦点、窗口关闭和命令面板搜索改进（PR [#721](https://github.com/AnalyseDeCircuit/oxideterm/pull/721)、[#722](https://github.com/AnalyseDeCircuit/oxideterm/pull/722)）。
- @livy：Markdown 默认预览和阿里云 OSS 兼容修复（PR [#725](https://github.com/AnalyseDeCircuit/oxideterm/pull/725)、[#726](https://github.com/AnalyseDeCircuit/oxideterm/pull/726)）。
- @idxdy：活动会话分组、SFTP 目录与传输工作流，以及 Windows `ProxyCommand` 窗口修复（PR [#727](https://github.com/AnalyseDeCircuit/oxideterm/pull/727)、[#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729)、[#730](https://github.com/AnalyseDeCircuit/oxideterm/pull/730)）。
- @allegrox：BLE 蓝牙终端连接及 BLE 会话分组支持（PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731)、[#735](https://github.com/AnalyseDeCircuit/oxideterm/pull/735)）。

本版更新范围：[v2.2.6…v2.3.0](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.6...v2.3.0)。

## 2.2.6

OxideTerm 2.2.6 修复 Windows 构建中 Shell 集成脚本的换行问题，并完善已有损坏安装的更新与校验。本版完整包含 2.2.5 的更新：加入按连接筛选标签、快捷命令分组筛选与图标颜色、独立 SSH 隧道和可选的命令输出折叠，统一终端与编辑器搜索，并支持在当前终端环境中打开远程 IDE。同时完善界面动效、提权认证、明暗外观方案、插件连接同步及 RDP 显示器布局，修复中文选区、文件链接、SSH Agent 和受限服务器上的文件访问问题。

#### 🛠️ Shell 集成修复

- 修复 Windows 构建将 CRLF 换行带入自带 Shell 脚本，导致远端 Bash 加载时报语法错误的问题；同时覆盖本地 Shell、WSL 启动脚本及编辑器适配脚本。（Issue [#720](https://github.com/AnalyseDeCircuit/oxideterm/issues/720)）
- 已有旧版集成可通过更新重新写入，同版本内容不符或文件缺失可通过修复恢复。只替换 OxideTerm 自带文件和带标记的启动引用，内容未变的启动文件跳过写入。
- 安装、更新和修复后回读校验完整内容；写入失败或校验不符时保留重试入口，确认完整后才提示成功。

#### 🗂️ 工作区与标签

- 顶部范围选择器可显示全部标签、全局页面、本地终端或指定连接的标签，切换连接时保留各自的页面选择。筛选状态显示可见数量与总数，并提供“显示全部”；取消筛选时保持当前页面。
- 范围名称在标题栏中居中显示。标签宽度按标题和控件内容计算，改善长标题、关闭按钮和横向滚动的布局一致性。
- 标题栏加入常用工作区操作和后台任务摘要，可从任务列表定位对应工作。悬停提示的切换、移动和消失更平滑，禅模式提示使用实际配置的快捷键。
- 助手与主机工具整理到右侧活动栏，工具按用途分组并使用更明确的图标；空间不足时才显示溢出入口。

#### ⚡ 快捷命令

- 命令条左侧增加固定的分组选择入口，支持搜索分组，右侧命令独立滚动。选择会保存到下次启动，与管理面板的筛选相互独立；分组删除后回到全部，空分组仍可切换。（Issue [#717](https://github.com/AnalyseDeCircuit/oxideterm/issues/717)）
- 分组图标支持自定义颜色、输入校验和恢复主题色，组内命令继承该颜色；颜色随分组保存、导入导出及云同步。
- 长命令名称自动显示省略号，悬停可查看完整名称和命令预览。超长正文限制预览行数与字符数，避免提示覆盖大片终端；排序继续由管理面板负责。

#### 🔎 搜索与远程 IDE

- 终端、IDE 和 SFTP 编辑器统一搜索控件，支持区分大小写、正则表达式和多行输入；编辑器支持捕获组替换与批量替换。（PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)）
- 终端搜索优先定位当前视口附近的结果，手动滚动后重新按当前视口导航；持续输出时更新匹配结果，并修正中文宽字符的高亮范围。编辑器可将最后一行滚入视口，光标与搜索定位同步处理水平滚动。（PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)）
- 完善多行查找与替换的换行输入、独立窗口的搜索焦点，以及拖动选择文本到编辑器边缘时的自动滚动。
- 远程 IDE 可选择 SFTP 或 SSH 文件访问；SSH 可使用纯 Shell 或按需安装／复用代理。支持从当前终端“转换为 IDE”，继承当前用户、容器和目录，并返回原终端。（PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716)）
- 远程代理安装显示进度；文件读取提前识别二进制内容，保存按文件串行执行并保留冲突检测。纯 Shell 搜索有结果和执行边界，远程保存临时文件采用受限权限。（PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716)）
- IDE 文件树分隔线支持拖动调整；文件访问方式选择复用应用主题对话框，并支持键盘操作。

#### ⌨️ 终端与 Shell 集成

- 增加默认关闭的命令输出折叠，启用后可收起已完成命令的输出，保留摘要、退出码和展开入口；调整窗口大小后保持折叠范围，并增强左侧标记的辨识度。
- 终端触发器增加匹配文本的点击操作、菜单项和悬停提示，可在文本与地址中使用匹配内容和命名捕获组。
- Shell 集成报告工作目录、命令起止和退出状态，并协调 Shell 原生标记与注入标记。远程集成区分安装、更新和修复，支持稍后处理；更新后在新终端中生效。
- 鼠标悬停 Unix 时间戳时显示本地时间。点击受支持的压缩包路径可根据当前 Shell 和可用工具生成解压命令，先预览再填入命令栏。
- 修正半透明选区在中文双列字符上的重复叠色，并正确使用主题的选区颜色和透明度；Windows 文件链接正确处理盘符、网络共享路径、中文及特殊字符。
- 已配置的中键／右键粘贴优先于终端程序的鼠标跟踪；修复 Kitty 图片在同步重绘期间丢失的问题，完善等宽字体回退和不可用字体提示。
- 本地 Shell 支持为当前设备指定程序路径并恢复自动检测；该路径不会作为跨设备设置导出。
- 删除已保存的 Telnet、Mosh 或串口配置时同步清理关联命令历史，并防止异步恢复重新带回已删除历史；空的清理前缀不会误删全部历史。（PR [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709)、[#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)）

#### 🔌 SSH、隧道与设备连接

- 新增独立 SSH 隧道配置，支持本地、远程和动态 SOCKS5 转发，保存后可直接启动或设置随应用启动。隧道可在没有终端窗格时运行，配置支持云同步与加密 `.oxide` 导入导出；退出应用会停止隧道。
- SSH Agent 认证先尝试所有身份，再进行 RSA 算法兼容重试，避免无效身份过早耗尽服务端认证次数。同一物理连接上的多个 Shell 通道复用已接受的 Agent 转发。
- SFTP 在服务端 SSH 会话数量受限时复用可用通道，减少额外打开会话导致的失败。
- 主机工具兼容拒绝 exec、仅支持 Shell 或 PTY 的 SSH 服务端，并正确处理探测命令回显。命令已发送但结果未知时不自动重放，避免重复执行。（PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701)）
- Telnet 支持分别配置发送与接收换行方式；XMODEM 上传块大小可选择 128 字节或 1024 字节。

#### 🔑 提权凭据与认证

- SSH 通用提权凭据支持主机通配匹配，按连接专属、主机匹配、通用默认的顺序选择。唯一匹配时可选择自动填入并回车。（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)）
- 提示类型与响应模式独立配置，支持仅密码、密码后单独输入 TOTP，以及密码与 TOTP 合并响应。二阶段验证支持独立提示匹配和用户提示；再次要求第二因素时转为手动输入。（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)）
- 加密连接导出仅携带匹配当前连接主机的通用提权凭据副本及其引用的 TOTP 凭据，导入后保持连接作用域。（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)）
- 仅导入凭据元数据时，保留身份、类型和连接作用域一致的本地密钥串引用；替换凭据时清理旧秘密，延迟清理不会删除仍被使用的引用。（PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703)）
- 保存凭据失败时保留真正的持久化错误，清理失败会安排重试，避免被后续清理错误掩盖。（PR [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706)）

#### 🎨 外观与 AI

- 支持固定浅色、固定深色或跟随系统外观，分别配置明暗方案中的应用与终端主题，并可将当前外观保存为所选方案。
- 统一侧边栏、选项高亮、弹窗、通知和按钮反馈的过渡；连续切换或反向操作时从当前状态平滑衔接，避免动画重新开始造成跳变。
- 界面动效统一遵循标准、快速、减少和关闭四档设置。减少模式省略位移和旋转，保留轻量淡入淡出；关闭后立即更新界面，不等待动画结束。
- 知识库顶部“笔记”栏与左侧导航使用一致的半透明主题底色，增强背景素材下的界面层次。
- 网络请求使用操作系统证书信任库，支持已安装的企业或代理 CA；模型刷新失败时显示更明确的错误。（PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)）
- Nix 包保留用户指定的证书环境变量，并优先使用宿主证书；模型刷新通知避免展示服务端原始错误正文及凭据。（PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)）
- 修复自定义 OpenAI 兼容端点的模型列表识别；对话图片显示在文字气泡上方。

#### 🧩 插件连接与远程桌面

- 插件可提供持续更新的工作台和可保存的连接类型，连接配置可在会话管理中打开、编辑和删除。
- 插件连接配置及凭据支持云同步和加密 `.oxide` 导入导出，并保留预览、变更合并和敏感信息选择。
- 统一 RDP 单屏与多屏尺寸控制：单屏随窗口请求分辨率，多屏使用活动显示器布局，窗口调整只改变本地显示比例。完善内置屏关闭、外接屏变化和重连时的布局更新，避免窗口尺寸覆盖多屏布局。
- macOS 发行包改用较新的 SDK 构建，统一发行构建的系统控件样式基础；Intel 与 Apple Silicon 构建均显式使用 macOS 13.0 最低目标，修复 Intel 包的版本信息校验失败。

#### 👥 贡献者

- @BilityLeu：Shell-only SSH 主机工具兼容、终端环境远程 IDE，以及终端与编辑器搜索改进（PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701)、[#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716)、[#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)）。
- @m00nLi：提权凭据保存与清理，以及命令历史删除和恢复一致性修复（PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703)、[#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706)、[#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709)、[#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)）。
- @idxdy：主机匹配、自动填入和两阶段提权认证，以及系统证书信任支持（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)、[#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)）。

#### 📌 使用与升级说明

- 若曾使用 2.2.5 安装远程 Shell 集成，升级应用后请对受影响主机执行集成“更新”或“修复”，成功后打开新终端；仅升级应用不会立即改写所有远端主机。启用自动集成时会在新建远程终端的检查流程中更新，询问模式需按提示确认。本地集成脚本在新建本地终端时重新生成。

- RDP 显示器与尺寸重新协商修复需搭配 RDP 插件 0.2.0；该插件要求 OxideTerm 2.2.5 或更高版本。
- 从当前终端转换为 IDE 前，应回到空闲 Shell 提示符并处理未提交输入。转换期间该终端输入暂停；纯 Shell 文件访问需要 Linux 和 GNU find、stat、grep、coreutils，代理方式会在所选环境安装或复用代理。
- 自动填入提权凭据需主动开启；SSH 通用凭据的主机匹配为 `*` 时覆盖所有主机，请按实际使用范围配置。
- 本版更新日志范围：[v2.2.4…v2.2.6](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.4...v2.2.6)。

## 2.2.5

OxideTerm 2.2.5 加入按连接筛选标签、快捷命令分组筛选与图标颜色、独立 SSH 隧道和可选的命令输出折叠，统一终端与编辑器搜索，并支持在当前终端环境中打开远程 IDE。同时完善界面动效、提权认证、明暗外观方案、插件连接同步及 RDP 显示器布局，修复中文选区、文件链接、SSH Agent 和受限服务器上的文件访问问题。

#### 🗂️ 工作区与标签

- 顶部范围选择器可显示全部标签、全局页面、本地终端或指定连接的标签，切换连接时保留各自的页面选择。筛选状态显示可见数量与总数，并提供“显示全部”；取消筛选时保持当前页面。
- 范围名称在标题栏中居中显示。标签宽度按标题和控件内容计算，改善长标题、关闭按钮和横向滚动的布局一致性。
- 标题栏加入常用工作区操作和后台任务摘要，可从任务列表定位对应工作。悬停提示的切换、移动和消失更平滑，禅模式提示使用实际配置的快捷键。
- 助手与主机工具整理到右侧活动栏，工具按用途分组并使用更明确的图标；空间不足时才显示溢出入口。

#### ⚡ 快捷命令

- 命令条左侧增加固定的分组选择入口，支持搜索分组，右侧命令独立滚动。选择会保存到下次启动，与管理面板的筛选相互独立；分组删除后回到全部，空分组仍可切换。（Issue [#717](https://github.com/AnalyseDeCircuit/oxideterm/issues/717)）
- 分组图标支持自定义颜色、输入校验和恢复主题色，组内命令继承该颜色；颜色随分组保存、导入导出及云同步。
- 长命令名称自动显示省略号，悬停可查看完整名称和命令预览。超长正文限制预览行数与字符数，避免提示覆盖大片终端；排序继续由管理面板负责。

#### 🔎 搜索与远程 IDE

- 终端、IDE 和 SFTP 编辑器统一搜索控件，支持区分大小写、正则表达式和多行输入；编辑器支持捕获组替换与批量替换。（PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)）
- 终端搜索优先定位当前视口附近的结果，手动滚动后重新按当前视口导航；持续输出时更新匹配结果，并修正中文宽字符的高亮范围。编辑器可将最后一行滚入视口，光标与搜索定位同步处理水平滚动。（PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)）
- 完善多行查找与替换的换行输入、独立窗口的搜索焦点，以及拖动选择文本到编辑器边缘时的自动滚动。
- 远程 IDE 可选择 SFTP 或 SSH 文件访问；SSH 可使用纯 Shell 或按需安装／复用代理。支持从当前终端“转换为 IDE”，继承当前用户、容器和目录，并返回原终端。（PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716)）
- 远程代理安装显示进度；文件读取提前识别二进制内容，保存按文件串行执行并保留冲突检测。纯 Shell 搜索有结果和执行边界，远程保存临时文件采用受限权限。（PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716)）
- IDE 文件树分隔线支持拖动调整；文件访问方式选择复用应用主题对话框，并支持键盘操作。

#### ⌨️ 终端与 Shell 集成

- 增加默认关闭的命令输出折叠，启用后可收起已完成命令的输出，保留摘要、退出码和展开入口；调整窗口大小后保持折叠范围，并增强左侧标记的辨识度。
- 终端触发器增加匹配文本的点击操作、菜单项和悬停提示，可在文本与地址中使用匹配内容和命名捕获组。
- Shell 集成报告工作目录、命令起止和退出状态，并协调 Shell 原生标记与注入标记。远程集成区分安装、更新和修复，支持稍后处理；更新后在新终端中生效。
- 鼠标悬停 Unix 时间戳时显示本地时间。点击受支持的压缩包路径可根据当前 Shell 和可用工具生成解压命令，先预览再填入命令栏。
- 修正半透明选区在中文双列字符上的重复叠色，并正确使用主题的选区颜色和透明度；Windows 文件链接正确处理盘符、网络共享路径、中文及特殊字符。
- 已配置的中键／右键粘贴优先于终端程序的鼠标跟踪；修复 Kitty 图片在同步重绘期间丢失的问题，完善等宽字体回退和不可用字体提示。
- 本地 Shell 支持为当前设备指定程序路径并恢复自动检测；该路径不会作为跨设备设置导出。
- 删除已保存的 Telnet、Mosh 或串口配置时同步清理关联命令历史，并防止异步恢复重新带回已删除历史；空的清理前缀不会误删全部历史。（PR [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709)、[#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)）

#### 🔌 SSH、隧道与设备连接

- 新增独立 SSH 隧道配置，支持本地、远程和动态 SOCKS5 转发，保存后可直接启动或设置随应用启动。隧道可在没有终端窗格时运行，配置支持云同步与加密 `.oxide` 导入导出；退出应用会停止隧道。
- SSH Agent 认证先尝试所有身份，再进行 RSA 算法兼容重试，避免无效身份过早耗尽服务端认证次数。同一物理连接上的多个 Shell 通道复用已接受的 Agent 转发。
- SFTP 在服务端 SSH 会话数量受限时复用可用通道，减少额外打开会话导致的失败。
- 主机工具兼容拒绝 exec、仅支持 Shell 或 PTY 的 SSH 服务端，并正确处理探测命令回显。命令已发送但结果未知时不自动重放，避免重复执行。（PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701)）
- Telnet 支持分别配置发送与接收换行方式；XMODEM 上传块大小可选择 128 字节或 1024 字节。

#### 🔑 提权凭据与认证

- SSH 通用提权凭据支持主机通配匹配，按连接专属、主机匹配、通用默认的顺序选择。唯一匹配时可选择自动填入并回车。（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)）
- 提示类型与响应模式独立配置，支持仅密码、密码后单独输入 TOTP，以及密码与 TOTP 合并响应。二阶段验证支持独立提示匹配和用户提示；再次要求第二因素时转为手动输入。（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)）
- 加密连接导出仅携带匹配当前连接主机的通用提权凭据副本及其引用的 TOTP 凭据，导入后保持连接作用域。（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)）
- 仅导入凭据元数据时，保留身份、类型和连接作用域一致的本地密钥串引用；替换凭据时清理旧秘密，延迟清理不会删除仍被使用的引用。（PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703)）
- 保存凭据失败时保留真正的持久化错误，清理失败会安排重试，避免被后续清理错误掩盖。（PR [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706)）

#### 🎨 外观与 AI

- 支持固定浅色、固定深色或跟随系统外观，分别配置明暗方案中的应用与终端主题，并可将当前外观保存为所选方案。
- 统一侧边栏、选项高亮、弹窗、通知和按钮反馈的过渡；连续切换或反向操作时从当前状态平滑衔接，避免动画重新开始造成跳变。
- 界面动效统一遵循标准、快速、减少和关闭四档设置。减少模式省略位移和旋转，保留轻量淡入淡出；关闭后立即更新界面，不等待动画结束。
- 知识库顶部“笔记”栏与左侧导航使用一致的半透明主题底色，增强背景素材下的界面层次。
- 网络请求使用操作系统证书信任库，支持已安装的企业或代理 CA；模型刷新失败时显示更明确的错误。（PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)）
- Nix 包保留用户指定的证书环境变量，并优先使用宿主证书；模型刷新通知避免展示服务端原始错误正文及凭据。（PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)）
- 修复自定义 OpenAI 兼容端点的模型列表识别；对话图片显示在文字气泡上方。

#### 🧩 插件连接与远程桌面

- 插件可提供持续更新的工作台和可保存的连接类型，连接配置可在会话管理中打开、编辑和删除。
- 插件连接配置及凭据支持云同步和加密 `.oxide` 导入导出，并保留预览、变更合并和敏感信息选择。
- 统一 RDP 单屏与多屏尺寸控制：单屏随窗口请求分辨率，多屏使用活动显示器布局，窗口调整只改变本地显示比例。完善内置屏关闭、外接屏变化和重连时的布局更新，避免窗口尺寸覆盖多屏布局。
- macOS 发行包改用较新的 SDK 构建，统一发行构建的系统控件样式基础；Intel 与 Apple Silicon 构建均显式使用 macOS 13.0 最低目标，修复 Intel 包的版本信息校验失败。

#### 👥 贡献者

- @BilityLeu：Shell-only SSH 主机工具兼容、终端环境远程 IDE，以及终端与编辑器搜索改进（PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701)、[#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716)、[#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)）。
- @m00nLi：提权凭据保存与清理，以及命令历史删除和恢复一致性修复（PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703)、[#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706)、[#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709)、[#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)）。
- @idxdy：主机匹配、自动填入和两阶段提权认证，以及系统证书信任支持（PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708)、[#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)）。

#### 📌 使用与升级说明

- RDP 显示器与尺寸重新协商修复需搭配 RDP 插件 0.2.0；该插件要求 OxideTerm 2.2.5 或更高版本。
- 从当前终端转换为 IDE 前，应回到空闲 Shell 提示符并处理未提交输入。转换期间该终端输入暂停；纯 Shell 文件访问需要 Linux 和 GNU find、stat、grep、coreutils，代理方式会在所选环境安装或复用代理。
- 自动填入提权凭据需主动开启；SSH 通用凭据的主机匹配为 `*` 时覆盖所有主机，请按实际使用范围配置。
- 本版更新日志范围：[v2.2.4…v2.2.5](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.4...v2.2.5)。

## 2.2.4

OxideTerm 2.2.4 为 OxideSens 加入图片输入、工具返回图片、小米 MiMo 提供商，以及独立配置的 DeepSeek 搜索与网页读取；同时完善 SSH 提权凭据、命令历史、文件导航和离线端口转发管理，整理设置与首次使用引导，并修复云同步初始化、主机监控和 SSH 重连问题。

#### 🖼️ AI 图片输入与工具图片

- 对话支持从剪贴板粘贴图片或选择图片文件，输入区以可移除的缩略图展示附件；发送后的图片随对话保存，重新打开历史对话时仍可查看。
- 图片输入适配 OpenAI Chat Completions、Responses、Anthropic 和 Gemini 接口。图片会经过格式、尺寸及请求大小检查，并在发送前缩放；上下文预算纳入图片 token 估算，未确定的计费规则按暂估处理，实际用量以服务商返回值为准。
- 修正模型图片能力判断：明确不支持图片的模型会在添加附件时提示；能力未知的自定义模型不再被直接当作纯文本模型。模型图片能力仍可在设置中指定。
- 切换到不支持图片的模型时，如果历史上下文包含图片，会先确认是否保留对话中的图片、仅以文字继续，不会直接删除历史附件。
- 工具返回的图片贯通工具消息、模型请求和对话存储，包括 MCP 图片结果与 ACP 宿主工具回复；图片附件与普通工具文字输出分开处理。
- 新增小米 MiMo 提供商配置，并补充对应模型的图片能力与推理设置适配。

#### 🌐 独立联网工具与全局子 Agent 设置

- 新增 DeepSeek 搜索和网页读取工具，搜索账号独立于聊天模型配置。可在全局 AI 设置中选择已保存的官方 DeepSeek 配置，让其他聊天模型通过工具使用搜索服务。
- 搜索与网页读取结果显示来源链接，并区分认证、余额不足、限流、页面不可用及请求失败等情况。网页读取限于受支持的公开 HTTP/HTTPS 地址。
- 子 Agent 的启用状态、默认模型和并发限制统一为全局设置；所有对话共享并发上限，等待中的任务释放运行名额。关闭后不再启动新子任务，已运行任务可继续完成。
- 工具设置明确区分“允许使用工具”和“自动批准操作”。自动批准列表中未勾选的操作仍可在确认后运行；停用工具则不能运行。子 Agent 沿用父任务允许的工具范围与审批规则。

#### 🔑 SSH 提权凭据与动态验证码

- 新增 SSH 通用提权凭据范围，可复用 sudo、su 和自定义密码提示凭据；连接专属匹配优先，本地终端保持独立范围。
- 密码提示只有一个匹配凭据时，可按 Enter 填入；存在多个匹配时，先显示名称、类型和来源供选择，支持方向键、Enter、鼠标和 Esc。开始手动输入或切换终端会关闭选择器。
- 启用敏感凭据同步且同步全部连接时，SSH 通用凭据随连接同步；只同步部分连接时不改动通用范围。包含密码的加密连接导出包会保存按连接限定的副本，导入后不会自动变成全局默认凭据。
- 共享 TOTP 凭据支持在设置中编辑连接绑定，保存时应用替换关系；命令行创建和编辑连接支持按名称或 ID 选择已有 TOTP 凭据，也可清除绑定。

#### ⌨️ 命令历史与快捷命令

- 已保存的 SSH、Telnet、Mosh 和串口连接可选择在本机保存命令历史，重启后继续使用；补齐 Telnet、Mosh 及串口文本控制台的历史建议。
- 历史列表支持当前连接与全部连接范围，可暂停当前连接记录、删除单条记录或清空历史；保留天数可配置，所有已保存连接合计最多保留 10,000 条。
- 快捷命令匹配规则支持选择主机地址、连接名称或全部字段，结合通配符与逗号分隔规则定位目标。
- 简化命令历史范围切换控件，协调终端输入栏、快捷命令面板与命令发送器在背景下的表面样式。

#### 📁 文件导航与端口转发

- SFTP 新增“前往终端目录”，按同一服务器的当前终端或最近使用终端定位目录，也适用于独立 SFTP 窗口。默认快捷键为 macOS `⌘⇧G`、Windows/Linux `Ctrl+Shift+G`，支持自定义；终端目录变化不会自动移动文件浏览器。
- 本地文件管理器支持拖动收藏项排序、调整收藏侧栏宽度及双击恢复默认宽度，顺序和宽度会保存；系统目录与驱动器保持原有位置。
- 已保存的端口转发规则在连接断开时仍可查看、编辑、保存和删除。“保存并启动”可通过现有连接流程建立 SSH 连接，无须额外打开终端。（Issue [#694](https://github.com/AnalyseDeCircuit/oxideterm/issues/694)）
- 停止转发后保留规则并关闭自动启动，手动停止的规则不会因重连再次启动；断线恢复保留规则身份，避免旧连接清理影响替换后的运行实例。

#### 🎨 设置、技能管理与首次使用引导

- 统一设置行的名称、说明、控件对齐和窄窗口换行；路径输入、代理表单、带单位数字框和背景预览继续使用适合各自内容的布局。
- 技能管理新增名称与说明搜索、范围筛选、启用数量、可展开详情和格式、读取、同名覆盖诊断，并提供打开所在目录的入口；停用技能保留原文件。
- 重新组织 AI 提供商与上下文页面，明确当前聊天配置、搜索服务配置和高级上下文容量设置；整理工具审批与子 Agent 的作用范围说明。
- 外部 MCP 控制页分别展示服务端点、监听端口、待审批操作和客户端权限；细粒度权限按功能分组，允许使用的工具与审批模式分别设置，保留原有权限含义。
- 协调壁纸下的标签、卡片、输入控件和终端辅助面板底色，限制嵌套表面的不透明度累加，并减弱侧栏分隔边缘；文字、强调色和媒体保持各自的绘制规则。
- 继续整理五页首次使用引导：统一内容宽度与间距，把连接流程与功能介绍分栏，更多功能按需展开；AI 开关前置，背景素材区限制高度，开始使用页采用更紧凑的操作入口并移除重复快捷键。

#### 🛠️ 连接、监控与同步修复

- SSH 连接失败时只重置仍在等待连接的窗格，保留已经进入 Shell 启动阶段的重连，防止重复发起。（PR [#682](https://github.com/AnalyseDeCircuit/oxideterm/pull/682)）
- 修复同一节点同时存在重连和新终端打开请求时，关闭重连窗格会丢失临时节点清理标记的问题。（PR [#685](https://github.com/AnalyseDeCircuit/oxideterm/pull/685)）
- X11 转发按终端报告协商成功、缺少本地显示或授权、服务端拒绝和超时等状态，并补充 Windows 本地 X Server 的要求；远端 `DISPLAY` 仍由 SSH 服务端分配。
- 远端平台检测显式使用 POSIX Shell，并支持仅接受交互式 Shell、不接受 exec 请求的 SSH 服务端；不支持的 Shell 不再反复触发自动集成检查提示。
- 主机监控打开后立即采样，刷新时保留现有数据直到新数据到达；区分环境检测中、无法识别系统和采样失败，并提供重试入口。修复列表行提示状态互相影响的问题。
- VNC 查看器断开或失败后保持停止，等待用户明确重连，不因页面重新绘制而重复启动连接。
- 修复部分 WebDAV 服务在首次同步目录尚不存在时返回 409 导致初始化失败的问题；首次同步失败或取消后，密码仍可重新设置，已有加密数据则继续走密码更换流程。
- 修正工作区启动和生命周期定时任务的调度，改善通知、后台状态和界面更新的时序一致性。

#### 📦 构建环境

- Nix 开发环境补齐图形运行库搜索路径，以及 `libdrm` 和 Mesa，使通过 `nix develop` 后执行 `cargo run` 的程序能够找到相关运行库；此项针对开发环境，发行包无法启动的反馈仍需单独定位。（PR [#688](https://github.com/AnalyseDeCircuit/oxideterm/pull/688)）
- macOS 构建通过 Xcode 查找已安装的 Metal 工具链，避免仅依赖默认工具路径；本机仍需安装 Metal Toolchain。

#### 👥 贡献者

- @m00nLi：修复 SSH 重连状态与临时节点清理问题（PR [#682](https://github.com/AnalyseDeCircuit/oxideterm/pull/682)、[#685](https://github.com/AnalyseDeCircuit/oxideterm/pull/685)）。
- @sincerely-hello-world：修复 Nix 开发环境的图形运行库配置（PR [#688](https://github.com/AnalyseDeCircuit/oxideterm/pull/688)）。

#### 📌 使用与升级说明

- 本机命令历史保存默认关闭；开启后完整命令会写入未加密的本地文件，参数中的密码或令牌也可能被记录。仅记录开启后的命令，默认保留 90 天，设为 0 可永久保留。
- 联网工具需启用工具调用并配置官方 DeepSeek 账号；搜索词和网页地址会发送给 DeepSeek，搜索及网页读取按请求单独计费。
- 图片输入能力取决于实际模型和接入端点，图片 token 估算不代替服务商账单。
- 本版更新日志范围：[v2.2.3…v2.2.4](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.3...v2.2.4)。

## 2.2.3

OxideTerm 2.2.3 新增动态背景、可叠加的视觉效果和按需安装的背景素材包，允许为系统浅色与深色模式分别配置完整外观，并重新整理首次使用引导。同时明确云同步的下载、合并与上传方向，修复 SSH 会话重连、Linux 粘贴编辑、macOS 远程桌面文件剪贴板，以及更新与便携版数据保留问题。

#### 🎨 完整亮暗外观与背景编辑

- “跟随系统外观”支持分别配置浅色和深色两套外观，每套包含应用主题、终端主题与背景。切换系统亮暗模式时，界面、现有终端和背景一起更新，无须重新连接会话。
- 背景设置将图片或视频素材、叠加特效和背景交互分区展示；可以单独使用程序生成的效果，也可以把效果叠加在图片、动图或视频上。
- 新增九点对齐，结合现有适配方式决定裁切后保留的位置；素材不透明度、模糊、阅读遮罩、作用范围和启用页面可分别调整。
- 主题预览与编辑预览同时呈现背景、透明度和裁切效果。主题编辑使用独立草稿，取消后恢复原来的外观。
- 素材卡片左上角显示文件格式，右上角保留删除按钮，并标明当前使用的素材。修复部分视频和导入图片无法显示缩略图的问题。
- 按素材和效果的实际能力显示参数，静态内容不再出现无效的播放速度等控制。修复新增滑杆点击、拖动时偏离鼠标的位置，以及切换选项后设置页滚动位置跳动的问题。

#### ✨ 程序生成效果与背景交互

- 新增轻纹理、雾光、光潮、光潮与粒子组合、流星、景深粒子和水面折光；各效果提供适用的强度、颜色、大小、速度、方向、粗糙度、光泽或密度控制，默认颜色可取自当前主题。
- 特效强度与素材不透明度分别控制，统一有无素材时的强度表现，改善特效叠加在图片、视频和动图上过淡的问题。
- 新增“输入时暂停动效”，连续输入时暂停动态素材和效果，停止输入约一秒后恢复。此选项由用户开启。
- 新增背景视差，静态图片和效果层可随鼠标轻微移动；景深粒子的不同层使用不同位移幅度，终端文字保持固定。
- 新增静态图片的缓慢运镜，支持平移、推近和拉远，可调整幅度与速度，并在往返运动时保留画面边缘覆盖。
- 新增全天候光照，按本地时间渐变背景光线与色彩，并可预览清晨、午后、傍晚和夜间。应用与终端主题仍按各自的亮暗配置切换。
- 背景切换增加平滑过渡；窗口不活跃、不可见或最小化时暂停播放，并遵循现有减少动态效果设置。

#### 🎬 原生视频播放与按需素材包

- 视频背景接入 macOS 系统媒体解码、Windows Media Foundation 和 Linux GStreamer；支持原生视频缓冲或纹理进入对应图形后端，在能力允许时减少 CPU 拷贝与重复上传。
- 保留软件解码和像素上传路径；自动模式按持续处理负载调整播放尺寸与帧率，用户手动设置的上限保持不变。硬件加速是否可用取决于设备、驱动和视频格式。
- 背景与预览复用同一媒体处理结果，按视频时间调度显示，限制提前解码和缓冲占用；将支持路径上的缩放、裁切与模糊交给图形后端处理。
- 修复 Windows 视频缓冲未提供行跨度时导致缩略图和背景不显示的问题；修复 4K 软件缩放后不透明视频的颜色与透明度处理。
- Linux 发行包补齐媒体解码组件及插件扫描器定位，使打包后的程序能够发现自带的解码支持。
- 新增插件市场“背景素材”分类与素材库“获取更多背景”入口。视频素材独立于主程序分发，可按需安装，主程序保留现有静态背景。
- 背景包安装后将声明的素材导入当前配置的素材库；便携版使用自己的数据目录。安装不改变当前主题和背景，卸载包后已导入素材继续保留，可在素材库单独删除。
- 已发布的 OxideTerm Backgrounds 1.0.0 提供“晨雾”和“夜流”两段原创 3840 × 2160、24 帧/秒、16 秒循环视频，适用于浅色和深色外观；需使用本次或更高的主程序版本安装。

#### 🧭 首次使用引导与界面体验

- 首次使用引导整理为五页：欢迎与须知、外观、连接与操作、AI 与命令行、开始使用。宽窗口采用分栏，窄窗口自动调整布局，内容区随窗口尺寸变化。
- 首页使用独立应用标记与标题，保留语言选择和必要说明；主题预览集中在外观页，最后一页聚焦打开终端、新建连接和导入连接。
- 步骤导航和页数居中，复用现有切换与入场动画；按钮颜色跟随当前主题，提示与说明重新整理为更直接的引导文案。
- 新用户只显示欢迎引导，不再同时显示旧版迁移介绍；完成引导前先保存状态，避免重新启动后重复出现。保存失败时保留引导并给出提示。（Issue [#666](https://github.com/AnalyseDeCircuit/oxideterm/issues/666)）
- 半透明面板与侧边区域新增随主题和透明度调整的柔和边缘层次，改善背景下分割线突兀的问题；背景和媒体绘制保留圆角裁切。
- 新建连接表单改用已安装插件的状态判断，避免绘制时反复探测外部程序；SSH 代理发现也减少阻塞探测，改善 Windows 打开表单和切换远程桌面页面的卡顿。
- 调整 Windows 背景与界面绘制路径，减少重复图形工作；修复依赖真实时间的弹层关闭状态，保持界面动画时钟一致。

#### ☁️ 云同步方向与首次下载

- 新增只读“查看云端”入口，允许先检查云端配置，再决定是否应用。
- 同步预览明确提供“使用云端配置”“合并本机与云端”“用本机更新云端”三种方向，并使用对应的说明和确认按钮。
- 新设备首次发现已有云端配置时，默认预览“使用云端配置”，确认后下载应用并建立同步基线，不上传本机默认设置；首次自动同步同样需要明确确认。（Discussion [#663](https://github.com/AnalyseDeCircuit/oxideterm/discussions/663)）
- 预览中的本机更改保留在计划内，取消不会提前推进已保存的同步基线。合并时重新读取本机当前设置，纳入预览期间发生的本机更改；各方向均保留未选同步范围，云端自身存在冲突时，下载前需完成选择。
- 下载完成后记录正确的云端状态与下载历史，保留现有恢复机制和同步密码修改流程。

#### 🔌 终端、SSH、SFTP 与远程桌面修复

- SSH 远端 Shell 退出后，可通过原窗格的重连按钮或 Enter 恢复会话，保留窗格身份和滚动历史；仍在使用的 SFTP、端口转发和其他消费者继续持有共享连接。（Issue [#669](https://github.com/AnalyseDeCircuit/oxideterm/issues/669)）
- 远程 Shell 集成失败时显示具体原因，包括 SFTP 不可用、不支持的 Shell、读写权限和安装未完成，并明确终端本身是否仍可使用，避免把可选集成问题误认为 SSH 连接失败。（Issue [#664](https://github.com/AnalyseDeCircuit/oxideterm/issues/664)）
- 修复 Linux 多行粘贴编辑窗口只能退格、删除却无法输入字符的问题；文字输入进入现有编辑器，编辑期间不会被转发给后台终端，确认粘贴后才发送。（Issue [#677](https://github.com/AnalyseDeCircuit/oxideterm/issues/677)）
- 修复 SFTP 文件拖放释放鼠标时先清理拖动状态的问题，使跨窗格拖放正确进入上传、下载或冲突处理流程。
- 修复 macOS RDP 文件剪贴板同步，连接建立或切回窗口时同步本地复制的文件，使远端菜单能直接识别可粘贴文件，并避免把远端文件重复回传。（Issue [#670](https://github.com/AnalyseDeCircuit/oxideterm/issues/670)）
- 修复 Linux 客户端标题栏关闭窗口时的工作区重入问题。

#### 📦 更新与便携版

- 更新完成后先释放当前工作区更新，再执行保存历史和退出流程，修复 macOS 旧进程在更新退出时出现崩溃提示的问题。
- Windows 应用内更新统一由主程序启动更新辅助程序，等待旧进程结束后替换并启动新版，避免安装器重复启动辅助程序影响自动重启。
- 启用便携存储时，更新包仍匹配当前运行形式：macOS 应用包、Linux AppImage 和解压式便携版分别使用对应安装包。
- macOS 替换应用包时保留包内的便携标记、配置和数据目录；替换或数据恢复失败时回滚，避免更新后丢失便携数据。

#### 📌 升级说明

- 背景动效、输入时暂停、视差、运镜和全天候光照均可自行选择；需要保持静态外观时可关闭这些选项。播放性能和可用加速路径随硬件、驱动及媒体格式变化，可在自动模式之外手动设置分辨率和帧率。
- 视频素材包从插件市场按需安装，不随主程序携带。背景包导入的视频会占用当前配置的数据目录空间；卸载插件不会自动删除这些已导入的素材。
- 更新退出、安装和重启修复由新版客户端执行，从旧版首次升级时，旧客户端仍使用原有更新逻辑。
- 本版更新日志范围：[v2.2.2…v2.2.3](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.2...v2.2.3)。

## 2.2.2

OxideTerm 2.2.2 将 ACP 代理适配器、RDP/VNC 引擎和 Mosh 传输移入独立插件，新增 FIDO 安全密钥认证，并启用可持续扩展的 v2 插件市场。语言识别和嵌入语法由插件动态声明，同时完善插件安装、AI 对话、文件预览和连接交互。

#### 🧩 插件市场与独立更新

- 插件市场切换到 v2：先加载插件摘要，再按需获取各插件的版本历史并校验内容；继续按应用版本和平台选择最高兼容版本。
- 新增按名称、最近更新、最近上架排序，记住用户选择。排序作用于完整筛选结果，再进行分页；切换排序时回到第一页，保留搜索和分类条件。
- 安装采用队列和单插件状态，分别显示安装中、排队、失败重试和取消排队入口；安装期间仍可搜索、筛选、翻页和添加其他安装任务。
- 市场与已安装插件的展开详情显示许可证；插件提供相应地址时，可查看许可证和第三方许可说明。
- 缺少、禁用或不兼容的 ACP、RDP、VNC、Mosh 插件会提供明确说明和插件管理入口，避免旧连接升级后只显示“提供器不可用”。

#### 🔌 ACP 与远程连接插件

- Codex、Claude Code 的 ACP 适配器，以及 RDP、VNC 和 Mosh 的运行程序改为从市场插件加载，独立于主程序更新。原生聊天、远程桌面、终端、连接配置和认证流程继续由应用提供。
- ACP 代理通过标准 ACP 直接与主程序通信；RDP/VNC 和 Mosh 也使用各自的专用通信协议。停用、更新或卸载插件时会停止其相关进程和会话。
- 删除设置中的 ACP 页面。安装并启用 ACP 插件后自动创建代理配置，无须填写启动命令；工作目录、额外参数和环境变量仍可按需设置。
- 支持复用本机已安装的 OpenCode、Antigravity、Cursor、Grok Build、GitHub Copilot CLI、Qwen Code 和 Kimi CLI。此类插件负责发现和启动程序，用户需要先安装对应官方命令行程序并完成登录。
- 接入 Cursor 的提问选择和计划确认，支持单选、多选、批准、拒绝及取消，避免代理等待这些交互时停滞。
- RDP/VNC 连接底栏与工作区状态栏对齐；SSH 活动会话的展开箭头与其他连接类型统一。Nix 打包同步移除已外置的远程桌面程序。

#### 🔐 FIDO 安全密钥认证

- 新增 FIDO Security Key 插件入口，支持使用现有 `ed25519-sk`、`ecdsa-sk` 私钥文件进行 SSH 认证；应用提供原生 PIN 输入、触摸提示和取消操作。
- 签名程序按认证请求启动，通过私有管道通信，校验协议版本和签名，并在取消、超时或插件停用后停止并回收。PIN 和凭据句柄不写入设置或日志，临时缓冲区使用后清理。
- 插件不生成安全密钥、不导出设备私钥、不缓存 PIN；请先通过支持 FIDO 的 OpenSSH 生成密钥并将公钥配置到服务器。协议和软件签名路径已有验证，真实设备的触摸、PIN 和 SSH 登录仍需硬件实测。

#### 🎨 动态语言支持

- 语言插件可声明语言名称、扩展名和精确文件名；宿主动态识别并提供安装入口，后续新增语言不再需要逐个修改主程序中的语言名单。
- 安装、启用、停用或更新语言插件后，已打开的编辑器和本地、SFTP 代码预览会刷新语言支持。
- 支持插件携带嵌入语法，供 Vue、Svelte 等混合语言文件分别高亮脚本、样式与标记内容。
- 市场新增 XML、DTD、INI、Kotlin、Dart、Nix、Julia、Vue、Svelte、Slint，以及 AWK、jq、Justfile、Groovy、Clojure/ClojureScript、Erlang、OCaml、OCaml Interface 和 Typst 等语言插件。Lua、TOML、YAML 继续内置。

#### 💬 AI 与工作区体验

- AI 工具活动改为紧凑的平面列表，聚合相关工具调用，展示状态、数量和耗时，并可展开查看具体调用与结果；减少逐项卡片占用的空间。
- ACP 上下文用量使用代理报告的数据，不再用普通模型对话历史的估算值代替，避免过早显示接近上限的提示。
- 动态运行观察放在固定提示前缀之后，保留最新目标、状态和时间信息，同时减少固定提示内容的变化。
- 开始页的连接、终端、导入和管理入口统一为按钮，保留最近连接和快捷键入口。
- 本地 PDF 预览上限放宽至 100 MiB，本地音视频直接使用原文件播放。其他本地预览仍保留原有大小限制，SFTP 预览限制不变。

#### 🛠️ 连接与输入修复

- 本地与 SFTP 路径栏按 Enter 默认进入输入的路径；只有方向键明确选择候选后才进入候选目录，Tab 仍可接受补全，避免候选加载快慢改变导航结果。（Issue [#659](https://github.com/AnalyseDeCircuit/oxideterm/issues/659)）
- 终端右键菜单按实际渲染尺寸定位，在窗口边缘正确调整位置，覆盖缩放显示和插件菜单。（Issue [#658](https://github.com/AnalyseDeCircuit/oxideterm/issues/658)）
- SSH 交互式认证弹窗使用不透明遮罩，并在等待输入期间暂停连接动画，减少光标和倒计时重绘触发的图形工作。（Issue [#612](https://github.com/AnalyseDeCircuit/oxideterm/issues/612)）

#### 📌 升级说明

- 从旧版升级后，请在插件市场安装并启用需要的 ACP、RDP、VNC、Mosh 插件；原连接配置继续使用。各插件的平台支持与外部程序要求以详情为准。
- FIDO 和新增动态语言能力需要 OxideTerm 2.2.2 或更高版本；原生进程插件仍需用户确认本机代码权限。
- 插件市场 v1 已永久冻结，原地址、索引内容和对应安装包继续保留。后续插件及版本只更新 v2，旧客户端需升级主程序才能获取新的插件和更新。

## 2.2.1

OxideTerm 2.2.1 完善了插件市场、按需语言支持和文件预览，新增供工作概览、主机来源与文本工具使用的原生插件能力。同时，本版本升级云同步合并与恢复机制，支持分别设置应用和终端主题，并修复 SFTP 文件夹上传导致连接中断、IDE 多选、终端输入和 Windows 控制台兼容问题。

#### 🧩 插件市场与按需语言支持

- 插件市场和已安装列表统一采用紧凑行布局，保留介绍、版本、状态与操作入口，展开详情减少重复说明和嵌套容器。分类来自市场索引，已安装插件也可以按分类筛选。
- 两个列表均支持分页，默认每页 10 项，可自定义每页数量并直接跳转页码；每页数量设置放在列表底部。启用、禁用等结果提示使用插件名称。
- 修复插件管理器搜索框及分页输入框获得焦点后无法输入文字的问题。
- 刷新插件列表或启用、禁用、卸载其他插件时，保留未发生变化的运行中插件入口和界面，修复 Toolbox 等插件报“标签页未声明”的问题。
- 插件入口集中排列在内置工具下方，以分隔线区分；修复插件侧栏面板声明底部位置却显示在上方的问题。插件标签页复用应用统一页头、原生控件和主题。
- 将 C、C++、C#、CSS、Common Lisp、Elixir、Go、HTML、Java、JavaScript、Objective-C、Perl、PHP、R、Ruby、Rust、Scala、Swift、TypeScript、TSX、Zig 共 21 种语言的语法支持移入独立插件；另增加 Nginx、Terraform/HCL 和 Protobuf 的识别与插件入口。
- 继续内置 Bash、Zsh、Fish、PowerShell、JSON、YAML、TOML、Markdown、Dockerfile、Make、CMake、Diff、Python、Lua、SQL 共 15 种语言。外置语言缺少插件时仍可编辑文件，并通过语言插件提示补装语法支持。
- 市场按当前主程序和平台选择最高兼容插件版本，区分可安装更新与需要升级主程序的新版。启动时重新检查已安装插件，覆盖应用升级和降级；不兼容时保留插件文件和设置。

#### 🔎 原生文件预览与插件工作区

- 本地文件管理器和 SFTP 的文件预览入口支持调用已安装的 PDF、SQLite、证书和二进制检查插件，无需为每种文件打开额外工作区。
- 本地代码预览也会显示缺少语言支持的安装入口；只读预览接入原生编辑器，并在安装语言插件后更新高亮。
- PDF 预览支持翻页；SQLite 使用原生表格展示表和分页数据，保持只读。远程数据库存在非空 WAL、回滚日志或下载期间发生变化时会拒绝预览，避免展示不完整的数据库副本。
- 证书预览支持浏览同一文件中的多个证书，分别展示有效期和详细字段；有效期不等同于系统信任或吊销检查。二进制检查可展示格式、架构和节区，并结合现有十六进制预览定位文件偏移。
- 关闭预览会取消相关后台任务并释放远程临时文件，继续使用共享 SSH 连接的终端和其他消费者不受影响。进程插件沿用启用时的本机代码信任确认。
- 为 Workspace Dashboard 提供工作区状态摘要和跳转能力，可聚合最近连接、活动标签页、录制状态、连接与插件问题，并返回对应应用页面；终端正文和诊断内容不包含在摘要中。
- 为 Tailscale、Ansible 等主机来源插件提供原生连接表单入口：发现的主机信息交由用户检查并配置认证，再保存或连接。
- 为 Toolbox 等文本工具提供多行输入、只读结果、复制及连续处理能力。终端右键入口在点击时捕获选区，切换标签后仍使用当时选择的内容；结果不会自动发送回终端。

#### ☁️ 云同步合并与恢复

- 云同步改为汇总各设备的独立加密快照，自动合并互不冲突的修改；并发冲突保留候选值，由用户明确选择。未纳入同步的资源不会因此从云端删除。
- 新增同步应用中断后的恢复记录，协调连接、转发、设置、快捷命令、插件数据和凭据变更。上传重试复用已准备的数据，上传期间的新本地修改继续保留待同步状态。
- 桌面、命令行和 MCP 使用同一同步流程；命令行支持预览合并结果后再应用。旧云端数据可导入新机制，原对象保留，旧版 `.oxide` 文件仍可读取。
- 修复旧备份和旧云同步数据升级时丢失应用主题选择的问题。

#### 🎨 主题与工作区

- 应用界面和终端配色可以分别选择，并在设置中通过同一个工作区预览查看组合效果；透明度在接近不透明的区间提供更细调整。（PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650)）
- 终端使用当前配色响应颜色查询和明暗外观请求；SSH 主题更新通过队列发送，避免阻塞界面。（PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650)）
- 各类工作区页面均可放入分屏标签布局。IDE 文件树支持修饰键多选、连续选择和对应批量操作，底栏高度与其他工作区统一。
- 命令面板可以找到已保存的本地终端和 WSL 配置；启动失败会在工作区显示原因，列表悬停状态也能正确刷新。（PR [#649](https://github.com/AnalyseDeCircuit/oxideterm/pull/649)）

#### 🛠️ 连接、传输与终端修复

- 修复 SFTP 上传文件夹时共享 SSH 传输可能被关闭、连带断开终端的问题，完善底层通道流控和断开诊断。
- 恢复已保存连接的认证选择，并仅在认证成功后持久化用户确认的凭据，确保保存目标对应实际完成认证的连接。（PR [#647](https://github.com/AnalyseDeCircuit/oxideterm/pull/647)）
- 修复 JumpServer 等回显验证码提示下的 TOTP 自动填写，以及便携模式从错误目录查找用户 SSH 配置的问题。
- trzsz 和 ZMODEM 下载正确执行用户选择的覆盖行为。
- 修复双向文本中的宽字符网格定位、输入法候选位置与预编辑颜色、触控板滚动增量，以及括号粘贴中的换行保留。（PR [#651](https://github.com/AnalyseDeCircuit/oxideterm/pull/651)）
- Windows 随包提供固定版本的 ConPTY，修复管道就绪与空读取处理、Ctrl+J 身份以及按键释放与已发送按下事件的配对。（PR [#648](https://github.com/AnalyseDeCircuit/oxideterm/pull/648)）
- 修复窗口宽度或时间戳栏变化时，未修改的终端行被重新标记为当前时间的问题；保留对有样式空白的实际内容变化识别。（PR [#655](https://github.com/AnalyseDeCircuit/oxideterm/pull/655)）
- 更新原生界面依赖与相关平台适配，撤回会触发重复悬停样式断言的标签页改动。

#### 👥 贡献者

- @stabey：贡献应用与终端主题分离、本地和 WSL 配置查找、SSH 认证恢复，以及终端输入和 Windows 控制台修复。（PR [#647](https://github.com/AnalyseDeCircuit/oxideterm/pull/647)、PR [#648](https://github.com/AnalyseDeCircuit/oxideterm/pull/648)、PR [#649](https://github.com/AnalyseDeCircuit/oxideterm/pull/649)、PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650)、PR [#651](https://github.com/AnalyseDeCircuit/oxideterm/pull/651)）
- @m00nLi：修复终端行时间戳随网格宽度变化而错误更新的问题。（PR [#655](https://github.com/AnalyseDeCircuit/oxideterm/pull/655)）

#### 📌 升级说明

- 外置语言及本次新增宿主能力对应的插件需要 OxideTerm 2.2.1 或更高版本，通过插件市场按需安装；插件独立发布，具体平台支持和运行依赖以插件详情为准。
- 多设备同步请将参与设备统一升级。新版本升级旧云端数据后使用新的同步机制，不再向旧机制回写；HTTP JSON 自托管后端需要支持新的对象列表和删除接口。
- RDP、VNC 本版继续内置，插件化安排在后续版本。

## 2.2.0

OxideTerm 2.2.0 新增了通知与审计工作区、加密会话录制和可复用的 TOTP 验证码凭据，让连接、命令、文件操作及自动化任务可以在同一个应用中回顾。同时，本版本加入终端粘贴编辑，完善本地会话管理和快捷命令分组，提供 Linux Nix 安装方式，并修复云同步闪退、Windows 终端输出和 Linux 录制恢复等问题。

#### 📋 通知与审计工作区

- 通知中心扩展为“通知与审计”，提供通知、审计记录、会话汇总和会话录制入口。审计开关直接显示在页面顶部，**默认关闭**；开启后记录后续操作，关闭后仍可查看已经保存的记录。
- 审计记录可以按时间、类别、级别、事件来源和结果筛选，并按内容、连接、会话、本机账号或远程账号等字段搜索。记录详情展示操作过程、耗时、结果依据，以及可获得的退出码或传输字节数。
- 会话视图汇总命令、文件操作、其他操作和连接次数，支持继续查看该会话的相关记录。操作详情可沿父子关系查看子操作，方便追踪一次请求触发的后续任务。
- 事件来源区分用户、命令栏、快捷命令、广播、AI、MCP、插件、命令行和系统。操作结果区分已发送、成功、失败、取消、部分完成、中断和未知，保留判断结果所依据的协议响应、退出码或生命周期事件。
- 操作记录的默认保留策略为 **90 天、512 MiB**。保留天数和容量均可直接输入，支持 1–3650 天和 1 MiB–64 GiB；达到保留条件后自动清理，也可手动清除记录。
- 支持按当前筛选范围导出 JSON 或 CSV 摘要。需要命令、路径、账号和端点等详情时，可单独选择“导出受保护详情”，确认后生成明文文件。

使用方法：打开侧栏的“通知与审计”，在顶部启用审计，再通过筛选和会话汇总查看操作。审计数据在本机保存，敏感详情加密存储。

#### 🔎 覆盖连接、文件和自动化操作

- SSH 审计覆盖主机密钥验证、认证尝试、交互式认证、连接状态、共享连接使用关系和重连阶段。终端与文件浏览等功能共用连接时，记录仍保留各自的会话、通道和实际连接代次。
- 本地终端、Telnet、Mosh、串口以及远程桌面的连接和退出过程接入审计；串口控制、Telnet 控制、远程桌面剪贴板与文件传输等操作也有相应记录。
- 终端命令、快捷命令、广播发送和 tmux 操作可以追溯到发起入口。命令完成状态使用可获得的 Shell 集成或退出码信息，单纯发送输入会保留“已发送”这一结果。
- 文件审计覆盖本地和远程文件浏览、搜索、预览、打开、创建目录、复制、移动、重命名、删除、上传下载及编辑器保存，也记录传输的暂停、恢复、取消和中断，以及文件冲突处理。
- 端口转发的创建、启动、停止、暂停、恢复和规则变更接入审计；主机面板中的进程、服务、容器、计划任务及日志查询等操作保留对应目标和结果。
- 设置、连接配置、密钥与凭据管理、云同步、备份恢复、应用锁、便携保险库、更新和诊断报告等操作接入记录。凭据管理记录操作及结果，省略密码、私钥和令牌内容。
- AI 工具调用、后台任务、MCP 请求及权限变更、插件操作和知识库管理可以关联到具体请求。授权、拒绝、取消和执行结果保留各自状态，便于了解自动化任务执行到了哪一步。

#### 🎞️ 加密会话录制与回放

- 新增本地终端、SSH、Telnet、Mosh 和串口的审计录制，保存终端显示的输出与尺寸变化。**输出录制默认关闭**，首次开启时会单独确认。
- 录制内容在本地加密保存，不参与云同步；不采集键盘输入和终端文件传输载荷。终端显示出的敏感内容仍可能进入录制，开启时会明确提示。
- 录制页面支持播放、暂停、从头播放、时间定位和倍速播放，并显示录制中、已结束、已中断、不完整或已过期等状态。回放按需读取内容，长录制无需一次载入全部输出。
- 录制使用有容量上限的队列与后台写入。存储处理不及时会向终端读取路径传递背压，输入、取消和关闭继续获得处理；输出及尺寸变化保持原有顺序，采集缺口会明确标记。
- 修复 Linux 在录制队列恢复容量后，PTY 读取未重新启用、持续输出停住的问题。
- 录制内容默认保留 **7 天、2 GiB**，可独立于操作记录设置保留时间和容量。

使用方法：先启用审计，再进入“会话录制”开启“记录终端输出”。需要回顾时，从录制列表打开对应会话。

#### 🔐 可复用的 TOTP 验证码凭据

- “设置 → 凭据”统一放置提权凭据和动态验证码凭据。TOTP 支持 Base32 密钥及 `otpauth://` 链接，并支持 SHA-1、SHA-256、SHA-512、6 位或 8 位验证码和自定义更新周期。
- 一个验证码凭据可以供多个 SSH 连接使用，目标主机和各级跳板分别选择自己的凭据。它可以配合已有密码、密钥或交互式认证使用。
- 自动填写仅处理 SSH 认证阶段的提示。默认识别 `MFA CODE`、`Verification code`、`OTP` 等验证码提示，也支持自定义正则表达式；只有一个明确匹配的隐藏输入项时才自动填写。
- 同一轮认证包含其他问题时，先收集人工回答，再生成当前验证码。每次认证只自动提交一次，服务器继续追问时转为人工输入；多个连接需要人工验证时会排队显示。
- 密钥存入受保护存储，连接配置只保存凭据引用。凭据可编辑、停用并被多个连接共用，仍有连接绑定时会阻止删除。
- 加密连接文件和云同步保留凭据及连接之间的关系，仅在选择包含敏感凭据时携带密钥。接收端将密钥存入自己的受保护存储；仅同步元数据时，不会把旧密钥当成已经更新的新密钥。

使用方法：在“设置 → 凭据”中添加动态验证码凭据，然后在 SSH 连接或跳板的编辑页面选择它。

#### ✍️ 终端粘贴前编辑

- 新增“编辑后粘贴”，使用应用现有编辑器修改剪贴板中的命令或脚本，支持多行编辑、选择和撤销。多行粘贴确认流程也可以进入编辑，确认后才发送到终端。
- 提供明确的代码围栏移除操作，方便处理从 Markdown 文档或对话中复制的代码块。仅在用户选择该操作时移除包裹代码的围栏。
- 打开编辑器后未修改内容，或撤销全部修改时，保留原始粘贴内容及换行；编辑后的内容保留来源的 CRLF 换行约定。

#### 💻 本地会话与远程终端管理

- 已保存的本地终端配置在侧栏拥有独立的会话条目，按配置组织正在运行的终端；可以折叠、展开，并从该配置继续新建终端。（PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631)）
- 选择本地会话时可以聚焦其运行中的终端，移除会话会关闭该配置对应的终端并记住侧栏隐藏状态；从会话管理器重新打开配置后，会再次显示并获得焦点。（PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631)）
- 修复 Windows 将暂时没有输出的 PTY 读取误判为结束，导致后续终端输出不再显示的问题。（PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631)）
- SSH、Telnet、Mosh 和串口会话结束后保留终端窗格与已有输出，便于查看退出原因或最后的错误信息；本地命令行环境保留原有退出自动关闭行为。
- 打开会话不再改变用户选择的侧栏可见状态，退出专注模式时恢复原有侧栏选择。

#### 🗂️ 快捷命令分组

- 支持删除“系统”“网络”“文件”“Docker”等预设分组，组内命令会移动到“自定义”分组。“自定义”作为接收命令的默认分组保留。
- 在快捷命令管理页拖动分组左侧的手柄即可调整顺序，重启后保持排序。
- 删除和排序在保存成功后生效；保存失败时保留原有分组及命令状态。

#### 🛠️ 界面、输入与同步修复

- 修复云同步预览渲染中的状态借用冲突，解决相关同步及本地导出流程可能触发的闪退。
- 修复终端视口短暂改变后恢复原尺寸，仍应用过期尺寸请求的问题，避免侧栏动画等操作留下错误的终端行列数。
- 修复相邻滚动区域共用交互状态导致滚动异常的问题，让各区域保持独立滚动。
- 终端右键菜单和串口传输菜单会随焦点离开而关闭，打开串口传输菜单时先聚焦对应窗格。
- 手动 X/Y/ZMODEM 操作集中到串口控制栏的“二进制传输”；SSH 等终端继续在检测到远端传输程序后提示选择文件或目录。传输失败提示区分超时、协议错误、文件读写和文件过大等原因。
- 修复替换已保存密码时首个字符与光标位置不同步的问题，以及会话日志遇到连续回车或跨数据块回车时产生多余空行的问题。
- 终端与 IDE 的中文／CJK 字体设置均支持手动填写自定义字体名称。笔记页面未使用背景图片时恢复不透明背景。
- 审计事件、会话和录制列表的行背景及分隔线铺满可用宽度，搜索与保留策略字段使用现有输入框交互。
- Windows 安装脚本明确采用 UTF-8 编码，修复本地化安装提示在系统代码页下显示异常的问题。

#### 🐧 Linux Nix 支持与项目文档

- 新增 Linux x86_64 和 aarch64 的 Nix Flake，提供应用包、命令行入口、开发环境、overlay 与 NixOS 模块，可使用 `nix build .#oxideterm`、`nix run .#oxideterm` 或 `nix develop`。（PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623)）
- Nix 安装由应用识别，更新交由 Nix 管理；包内包含运行所需资源、辅助程序和桌面集成，并完善 Linux 视频预览依赖处理。（PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623)）
- 更新 Nix 使用的 SSH 依赖哈希，加入打包校验，并补充 Nix 构建、开发及依赖维护文档。（PR [#632](https://github.com/AnalyseDeCircuit/oxideterm/pull/632)）
- Nix 校验现由独立工作流执行，按相关文件变更触发，也可手动运行。
- 各语言 README 增加贡献者墙及内存占用对比说明，更新了相关用户指南。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @dzzzc：完善已保存本地会话的侧栏管理、移除与聚焦行为，并修复 Windows PTY 后续输出丢失的问题。（PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631)）
- @sgnay：引入 Linux Nix 打包、NixOS 集成及 Nix 更新识别，并完善依赖哈希、打包校验和维护文档。（PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623)、PR [#632](https://github.com/AnalyseDeCircuit/oxideterm/pull/632)）

#### 📌 使用与升级说明

- 审计与会话输出录制均需主动开启。操作记录和输出录制的保留策略分别管理，关闭审计不会删除已有记录。
- 审计记录反映 OxideTerm 能观察到的操作及结果；本机账号表示操作系统会话，命令退出状态取决于对应协议或 Shell 集成提供的信息。
- 选择导出受保护详情会生成明文文件；会话录制则继续在本机加密保存，不随云同步上传。
- Nix 安装请通过 Nix 更新；其他安装方式继续使用对应平台的安装包或应用内更新。

## 2.1.0

OxideTerm 2.1.0 带来了跨主机混合分屏、可重复使用的本地终端配置、更直观的主题预览，以及可折叠的串口和 tmux 控制栏，同时改善了持续输出处理、AI 消息编辑和原生窗口体验。祝大家中秋节快乐！感谢你让 OxideTerm 成为日常工作的一部分。

![OxideTerm 2.1.0 中秋更新海报](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/d7f50e8b633fc0c01cd0ad600e4c2279a16e36db/docs/media/releases/oxideterm-2.1.0-mid-autumn.png)

#### 🪟 跨主机、跨窗口的混合工作区

- 一个标签页现在最多可以容纳四个窗格。本地、SSH、Mosh 终端可以与 SFTP、编辑器、端口转发页面组合，也可以来自不同主机。例如，本地开发终端、远程终端、远程文件和编辑器可以放在同一个布局中协作。
- 新增按边缘放置标签页的交互。将一个标签拖入另一个页面的内容区域，在左、右、上、下边缘松开，即可放到目标窗格旁边。拖动过程中会显示落点预览，组合后的分隔线仍可调整。
- 组合工作区可以整体移到独立窗口，也可以返回主窗口，保留正在运行的会话和分屏布局。移动页面时保留原有会话与页面身份，无需重新建立连接。
- 文件浏览、传输对话框、端口转发操作、键盘焦点和输入路由都与发起操作的窗格及窗口关联。多个文件或转发页面可以保留各自的工作状态；已关闭页面的延迟操作不会误作用到其他页面。
- 窗格相关命令、文件操作和 AI 上下文会跟随混合工作区中当前聚焦的页面。读取多个终端的上下文时，会区分各窗格对应的会话、目标主机和运行环境。
- 串口终端因设备独占访问继续使用独立标签页。混合工作区支持上述终端与工具页面，本次没有将所有应用页面都开放为可分屏窗格。

使用方法：先打开需要的终端或工具页面，将其中一个标签拖到另一个页面的边缘，再按需要继续组合。希望将整组工作放到另一块屏幕上时，可以把组合标签移到新窗口。

#### 💻 可保存的本地终端配置

- 本地终端现在也可以像远程连接一样保存配置，记录名称、命令行环境、起始目录、分组、图标、图标颜色和背景色，方便重新打开常用项目。
- 支持仅连接、仅保存、保存并连接三种操作。仅保存时不要求当前机器已经具备对应环境或目录；实际打开时会先检查启动目标，明确提示环境或目录不可用，避免先创建一个注定失败的会话。
- 本地终端配置已接入会话管理器的搜索、分组、编辑、删除和批量分组操作。打开保存的配置时，也会记录其使用情况。
- 云同步的选择与预览已包含本地终端配置，支持字段差异、冲突合并和删除记录处理。同步的是启动配置，打开它的机器仍需具备对应的命令行环境和目录。
- 新建本地分屏会继承来源终端的启动环境，并在能够取得当前目录时使用该目录。WSL 的起始目录通过其启动参数传入，包含空格的路径也会作为完整参数处理。
- 活动会话侧栏将本地终端集中到一个“本地终端”分组中，数量按正在运行的本地会话统计。每个子项保留自身标题和图标，“新建终端”入口放在现有终端列表底部。

使用方法：在新建连接中选择本地终端，设置命令行环境和工作目录，填写名称并保存。以后即可从会话管理器重新打开，不必每次重复选择。

#### 🎨 主题预览与连接图标

- 主题列表新增配色色板，并与终端示例预览联动。鼠标悬停时可以先查看主题效果，点击或确认后才应用到工作区。
- 支持使用上下方向键、Home、End 浏览并预览主题；Enter 或空格确认，Escape 或 Tab 关闭列表而不应用预览。打开列表时会定位到当前主题。
- 自定义主题预览读取实际配置的背景、前景、光标及所展示的 ANSI 颜色。预览标签与操作提示也会跟随应用语言。
- 新增保留原始色彩的 Ubuntu、Debian、Arch Linux、Linux Mint、Gentoo、Rocky Linux 和 NixOS 发行版图标。SSH 会话可以根据识别到的远程发行版选择图标；明确指定的自定义图标优先显示。
- SSH 连接属性中的“自动”和“自定义”图标选项更加明确。选择后自动收起图标列表，自动模式会解释图标与远程系统的关系。发行版图标的来源说明与许可文件已包含在安装包中。

#### 🎛️ 更清爽、可折叠的串口与 tmux 控制栏

- 将密集的胶囊按钮改为轻量文字控件与短竖线分隔，与终端命令栏的风格保持一致。已开启的设置、当前会话和当前窗口使用主题强调色，不可用操作保持淡化显示。
- 工具栏分为信息行和操作行。串口上行显示连接名称、设备参数、连接状态和端口状态，下行提供发送模式、显示模式、收发换行、回显、刷新、Break、DTR、RTS。tmux 控制模式上行显示会话、窗口和状态，下行提供重命名、命令、切换、新建、分屏、尺寸调整、关闭及分离操作。
- 信息行最左侧新增固定折叠箭头，可隐藏或恢复下方操作行，并始终保留连接信息。每个窗格在本次运行期间独立保留展开状态，终端可用高度随工具栏同步调整。
- 两行可以独立横向滚动，折叠箭头保持可见。终端内容边界和 tmux 消息位置也会跟随当前工具栏高度更新。
- 修复侧栏终端子项的选中与悬停背景在右侧超出父级的问题。各连接类型共用的终端条目现在保留左侧树形缩进，并在不同侧栏宽度下与父级右边缘对齐。

#### ⚡ 终端输出与画面快照性能

- 对长 CSI 参数序列、DEC 线条字符和 OSC 内容采用批量处理，减少重复的逐字节操作。
- macOS 新增有容量上限的 PTY 预读，改善持续大量输出；构建画面快照时复用对比度计算结果及共享元数据。
- 修复 SSH 解析器忙碌时，界面读取 tmux 状态仍需等待解析锁的问题。延后的输出会继续安排重绘，最后一段输出无需等待下一个数据包才能显示。

**OxideTerm 2.1.0 实测结果：**每项测试处理 **16 MiB** 数据，**预热 1 次，正式测量 3 次**，下表列出耗时和吞吐量各自的中位数。测试时间：**2026-09-25 17:35:10 UTC**。

| 测试场景 | 耗时中位数（ms） | 吞吐量中位数（MiB/s） |
| --- | ---: | ---: |
| 纯文本（`plain`） | 111.104 | 144.009 |
| ANSI（`ansi`） | 131.939 | 121.268 |
| Unicode（`unicode`） | 146.536 | 109.188 |
| 长 CSI 序列（`long-csi`） | 124.260 | 128.763 |

下图与此前发布的基准结果并列展示，金色为 2.1.0。本测试测量进程到伪终端的吞吐量，不代表画面帧率或 GPU 呈现速度。

![OxideTerm 历次版本终端吞吐量对比 · 中秋版](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/34657ab9a2ffc0975660283c72f6a9618ab4ef42/.github/release-notes/assets/terminal-performance-2.1.0-comparison.png)

#### 🤖 AI 消息编辑与输入

- 历史消息支持多行编辑，包括主动换行、自动折行和有高度上限的纵向编辑区域。长消息编辑时会保持光标可见。
- 鼠标定位、文本选择、上下移动光标和输入法候选位置与实际显示的文本行保持一致，已通过针对 Unicode、空行、自动折行及主动换行边界的检查。
- 修正 AI 侧栏输入框按实际折行定位鼠标的问题。在混合工作区中，AI 上下文和工具目标跟随当前内容页面，并区分各终端的运行环境。

#### 🛠️ 原生窗口与安装修复

- 启动阶段尚未获得显示器信息时，保留有效的已保存窗口尺寸，包括 Wayland 启动路径。临时启动尺寸不会再提前裁小保存的窗口；已知显示器边界限制和首次启动默认值继续生效。
- Windows 从托盘恢复时仅对最小化窗口执行还原。隐藏前处于最大化或全屏的窗口重新显示时，会保留原有尺寸和状态。
- Windows 安装器会在覆盖所选安装目录前检查占用文件的应用，先询问是否请求正常关闭，再确认文件已释放。关闭失败可重试，取消操作或静默安装发生占用冲突时会停止；分阶段自动更新流程保持原有行为。
- 安装提示及新增界面文案已同步维护现有 11 种语言。

#### 🧪 验证与平台范围

- 开发验证覆盖终端解析、网格行为、真实本地 PTY 协议回复与退出清理、SSH 输出绘制、tmux 交互、工具栏折叠与恢复、主题预览数据和侧栏行布局。最终终端视图测试通过 221 项，另有 1 项手动测试未纳入常规执行；应用全目标检查通过。此前性能验证还通过了终端和网格测试、VTE 全特性及固定缓冲区配置测试，以及原生应用构建。
- 本次性能测量来自 Apple M5 上的 macOS 环境。Windows 原生运行和 Ubuntu Wayland 环境下的平台专项实机验证仍待完成，自动化与无界面检查不能替代这些平台验证。

## 2.0.31

OxideTerm 2.0.31 新增独立终端同步组及独立 FTP／显式 FTPS 连接，将快捷命令移至可调整高度的底部面板，并改善终端历史建议、AI 交互和原生窗口行为。

#### ⌨️ 终端同步组与命令

- 将全局交互广播改为按具体终端窗格组成的同步组。多个组可独立启用或暂停，组外窗格输入不再广播给该组成员。同一主机的不同终端可加入不同组，每个窗格最多属于一个组。
- 新增单窗格隔离与恢复操作，成员终端上方显示组名及同步中、已暂停或已隔离状态，分离窗口同样适用。隔离同时停止发送和接收同步输入，保留成员归属，恢复后不补发隔离期间的输入。
- 保留已保存的连接分组作为首次选择窗格的模板。选择模板不会立即开始同步，已初始化的组不会自动吸收新窗格。重连后的窗格保留分组但先隔离，需手动恢复；最后一个成员关闭后停用该组。
- 快捷命令按发起窗格所属的活动同步组分发，保留每个目标独立的参数展开。批量发送器继续使用显式目标选择，其已保存连接分组仍匹配对应终端，不受交互同步隔离影响，界面增加了说明。
- 快捷命令由悬浮卡片改为终端工具栏下方可调整高度的面板，保留分类、搜索、管理、固定及参数填写，终端内容在上方保持可见；快捷命令与批量发送器分别保留面板状态。
- 新增模糊历史建议、匹配高亮、可滚动候选列表和操作提示。键盘选择时保持候选可见，点击只填入命令而不执行；接受模糊匹配时替换查询内容，并处理 Unicode 输入。
- 按窗格隔离终端搜索状态与焦点，避免分屏或分离终端共用错误的查询内容或输入目标。

#### 📁 FTP、FTPS 与文件传输

- 新增独立 FTP 和显式 FTPS 连接的创建、保存、编辑及打开，复用现有文件传输界面。支持目录浏览、文件和目录上传下载、文件预览与编辑、创建目录、重命名及删除。
- FTP 控制连接与被动数据连接支持直连、全局代理及自定义代理。优先使用 EPSV，在服务器明确不支持时回退到 PASV，数据连接仍指向配置的主机。本版支持普通 FTP 和显式 TLS，不支持隐式 FTPS 或主动模式传输。
- FTPS 使用系统信任验证证书。保存的密码进入现有凭据存储；FTP 配置及选定凭据通过“文件传输连接”参与云同步和加密 `.oxide` 导入导出。
- FTP 操作接入取消及超时处理。上传先写远端临时文件再重命名，下载先写本地临时文件再替换目标；远端重命名失败时不会删除已有目标文件。
- 将 SFTP 依赖升级至 `russh-sftp` 3.0.0，并保留 OxideTerm 维护的传输补丁。

#### 🤖 OxideSens 与 AI 交互

- AI 侧栏遵循配置的 AI 发送快捷键，支持自定义修饰键组合。选择其他发送组合后，普通回车可用于换行；输入法组字和可见补全项选择不会误发消息。
- 阅读长对话时新增问题吸顶栏及“返回问题”操作。展开或折叠思考过程、工具详情时保持阅读位置，并统一聊天、模型选择和工具调用控件的间距与样式。
- 改善命令审批预览的可读性，调整执行指引，使 AI 在已有授权范围内继续完成工作，同时遵守仅诊断的请求和现有审批策略。
- 将每次可见终端观察限制在 30 秒内，避免缺少完成信号时单次观察长时间不返回。区分提示符恢复、已取得输出和已确认命令退出；观察操作不会中断运行中的命令。
- 区分本地应用的操作系统与所选终端环境，包括 SSH、Mosh、Telnet 和串口目标，避免把远端设备当作本机。

#### 🪟 导航与原生界面

- 命令面板支持任意顺序的多关键词搜索，并匹配连接详情。根据可用空间加宽面板，新增完整连接预览，便于区分相似条目。
- 调整活动会话导航、会话管理器搜索与操作、欢迎页和快捷键提示，以及插件管理器间距。简化批量发送器控件并改善面板切换动画。
- 统一浮动界面材质，为侧栏、折叠区、菜单、提示和分段控件加入遵循主题及减少动态效果设置的过渡。连接表单保持不透明，改善背景图片上的可读性；Markdown 引用块按完整圆角区域渲染。
- 修复分离窗口的输入与窗口样式，包括将 RDP／VNC 键盘及剪贴板快捷键发送到该窗口自身的会话；修复分离标签时的实体重入错误。
- 修复终端触发器连接选择器的滚动问题。

#### 🛠️ 平台修复与验证

- 修复 Wayland 启动时浮动窗口恢复尺寸的问题，同时遵循合成器对最大化、全屏和平铺窗口的尺寸控制；即使像素尺寸不变，也记录窗口状态变化。
- macOS 窗口销毁时停止帧回调，避免窗口关闭后继续渲染。
- 使用 Zstd 压缩内置 MapleMono 字体，并让 SVG 渲染复用应用字体资源；改善缺字回退，减少成功字体回退产生的诊断信息。
- 同步更新涉及的全部 11 种语言文案。维护者已运行 GUI 并批准发布。版本升级前，应用测试通过 775 项、忽略 7 项，终端测试通过 218 项、忽略 1 项；格式、语言一致性、应用检查及构建亦通过。这些检查不代表完成了全部平台及多主机运行场景验证。

## 2.0.30

OxideTerm 2.0.30 新增原生笔记工作区，支持 Markdown 源码与预览分栏及双向滚动同步，扩展文档渲染能力，并为 Telnet 接入代理支持。本次更新还改善了主机监控、会话管理、配置传输和终端输入体验。

#### 📝 笔记与 AI 知识库

- 新增原生笔记工作区，支持笔记本、标题与正文搜索、文件导入，以及笔记新建、重命名、移动、复制、剪切、粘贴和删除。紧凑文件列表、可折叠导航栏与笔记本控件沿用应用主题和动画设置。
- 新增 Markdown 源码、只读预览及“源码｜预览”分栏模式。分栏支持边编辑边预览、在 20%～80% 范围内拖动分隔线，并按源码位置进行双向垂直滚动同步，包含虚拟化预览内容的定位。
- 切换模式时保留同一编辑器的内容、选区、光标与撤销历史。提供 Markdown 格式工具栏、自动保存、手动保存，以及切换或关闭笔记时的未保存提示；保存冲突时保留草稿，不静默覆盖已存内容。
- 将最近使用的 Markdown 模式与分栏比例保存为本机偏好，不进入云同步或 `.oxide` 导出；导入设置时保留接收设备原有的这些偏好。
- 笔记接入现有知识库存储和 AI 索引操作。未变化的分块可保留嵌入向量，编辑或删除内容会使旧向量失效。保存状态与 AI 索引状态分别展示，嵌入配置缺失或生成失败时提供更明确的反馈。

#### 📖 Markdown 渲染与阅读

- 保留嵌套列表、列表项内多段文字及 Markdown/HTML 混排结构。新增受支持 HTML 块和行内格式的原生解析、`details` 折叠区、图片尺寸与对齐，以及带链接的图片。HTML 仍按有限的原生渲染子集处理，不执行脚本、事件处理器或嵌入的活动内容。
- 改善文字、链接与行内公式混排，修正公式基线及表格内公式对齐，调整标题字号与字重、段落间距、表格文字及代码块留白，使阅读层级更一致。
- 接入预览文本选择与复制、标题及脚注导航，以及相对文档和图片路径解析。宽表格和代码内容支持横向滚动，源码与预览为溢出内容提供滚动条。
- 使用 `mermaid-rs-renderer` 在后台渲染 Mermaid，替换原有渲染引擎，并为笔记预览接入图表放大和本地化提示。
- 修复图片不显示、无法滚到文档末尾、过度滚动及快速同步滚动时预览短暂空白的问题。预览组件遵循图片背景透明度设置，不再限制固定的最大阅读宽度。

#### ⌨️ 终端与编辑器交互

- 在快捷键设置中新增可配置的终端向前／向后移动一个词操作：macOS 默认使用 Option+左／右方向键，Windows 和 Linux 默认使用 Alt+B/F，可修改或禁用。
- 恢复 macOS 上由 Shell 处理 Ctrl+L；应用侧清屏的默认快捷键统一为 Ctrl+Shift+L，用户自定义绑定仍可配置。
- TUI 接管终端输入时抑制 Shell 历史建议，包含会报告工作目录的内联应用。通过历史导航或补全提交命令后，也会退出 Shell 提示符输入跟踪；TUI 内输入不会被记录为命令历史。
- 新增 UUID、完整十六进制 MD5/SHA 摘要，以及对应命令输出中的短 Git 对象 ID 和容器 ID 语义着色，保留程序原有 ANSI 颜色及优先级更高的网址、路径和引号内容。
- 修复终端搜索刷新打断手动滚动位置的问题；打开命令面板后立即聚焦搜索框。
- 共享文本编辑器按实际字体度量处理换行与滚动，输入超出视口时保持光标可见，并修复最后一行被裁切的问题。多行选区高亮所选行，同时保留光标所在行独立的行号高亮。
- 快捷命令正文改用共享多行编辑器，改善表单滚动稳定性和超出输入区域后的显示。

#### 🔗 连接、会话与配置传输

- Telnet 新增“使用全局／直连／自定义”代理选项，复用代理认证、远端 DNS 和绕过列表。代理配置支持保存、重新连接、云同步及 `.oxide` 导入导出，敏感凭据遵循现有加密传输选项。旧 Telnet 配置升级后仍默认直连。
- 新增会话搜索，以及按名称或连接状态排序并保存偏好的能力；连接编辑器中的 SSH 算法列表支持调整顺序。
- 从已有活动 SSH 会话再打开终端时，执行当前保存的连接配置中的连接后命令。
- 修复缺少密码时的提示，同时保留用户明确选择的空密码认证，包括已保存连接和可移植配置传输。临时 SSH 连接在建立连接前接入主机密钥确认流程。
- 修复 Windows 命令行连接请求因单实例锁错误识别差异而无法转交给已运行应用的问题。
- 本地加密配置归档复用云同步的范围选择、条目选择和预览流程。修复 WebDAV 目录创建，仅在配置的端点下逐级创建缺失子目录，不尝试创建服务根目录。
- 将各连接表单的备注字段统一放到基本信息区域。

#### 📊 监控、外观与响应

- 主机工具监控新增使用率指示和趋势图，沿用主题配色，同时保留系统、存储、网络和延迟的详细数值。
- 限制待处理监控通知与采样历史的规模，避免界面处理较慢时持续积压采样；停止监控后释放保留的历史数据。
- 文件列表采用 Material 文件和文件夹图标，包含语言专属图标，并在发布包中附带图标主题许可证。
- 减少会话树和排序的重复计算，将本地目录读取移出界面线程，合并频繁串口输出刷新，并降低适配窗口的背景图片内存占用和重复解码。
- 修复启动及切换语言后的原生菜单语言。AI 命令审批展示临时命令预览，退出时即使调用线程没有活动 Tokio 运行时，也会写完待保存的 AI 历史。

#### 🧰 维护与验证

- macOS DMG 创建遇到 `hdiutil` 的临时资源忙错误时进行有限重试，其他创建错误仍立即终止打包。
- 将维护中的 `russh` 依赖移到独立仓库并固定具体修订，同时让应用各 crate 采用工作区 Clippy 规则。
- 更新涉及的全部 11 个语言包。维护者已完成 GUI 验证并批准发布；最新标识符着色改动通过 44 项分类测试、11 项渲染测试及应用构建。Windows 命令行转交仍需 Windows 环境的运行确认。

## 2.0.29

OxideTerm 2.0.29 为 OxideSens 增加了更多模型接入、可恢复任务执行、完整历史持久化和对话归档，同时改善终端响应与命令输出观察，降低编辑器内存占用和后台计算开销，并新增独立的 IDE 字体设置。

#### 🤖 AI 模型接入与任务执行

- 新增 OpenAI Responses API 支持及无状态历史重放，恢复后续请求所需的对话上下文。
- 新增原生 xAI Grok 提供商，支持模型发现及模型能力设置。
- 将 DeepSeek Flash 推荐模型名更新为 `deepseek-flash`，同步上下文容量与思考档位识别。旧 Flash 别名仍可识别，`deepseek-v4-pro` 保持原名；已保存的自定义模型列表不会被重写。
- 新增任务检查点和可恢复执行、有界条件等待、按依赖安排的读取调度，以及中断或失败操作的分类恢复。
- 使用自动预算管理替代手动上下文与回复限制，并改善任务运行期间追加指令的处理。
- 新增执行中的澄清提问：代理可以提出问题、等待用户回答，再继续任务。

#### 💬 完整聊天历史与归档

- 移除对话消息数量上限，持久化保留消息、工具活动、子代理历史和替代分支，不再按固定条数丢弃较早消息。
- 重构历史存储，采用增量写入、独立元数据、内容分块和消息按需加载；浏览对话列表时不再需要加载大对话的全部正文。
- 新增对话归档、已归档列表和恢复操作。归档后对话从普通列表隐藏，历史记录继续保留；归档本身不会取消正在执行的任务。
- 普通与归档对话分别使用索引分页。启动只加载首批 50 条普通对话，归档列表打开时才读取，后续按需加载更多。清空全部对话仍包含尚未加载的历史记录。
- 修复旧历史元数据导致的加载失败。现有历史会迁移到新存储，同时保留原数据库；迁移后产生的对话记录写入新数据库，不会回写到旧版本使用的数据库。
- 补充归档与恢复持久化、元数据分页、消息保留，以及切换对话时保留草稿的回归验证。

#### 🖱️ 聊天展示与滚动

- 新增聊天滚动条，改善向上阅读历史时的滚动位置保持，减少内容更新导致的回跳。
- 修复工具活动和历史加载期间，列表渲染借用冲突可能引发的应用崩溃。
- 简化工具活动展示，移除内部活动翻页、JSON 路径控件及重复的“更多内容”行，自动展示消息的完整活动内容。
- 修复已停止或历史工具调用仍持续转圈的问题，避免操作结束后继续动画和无效刷新。
- 调整对话列表标题字号和选中行圆角，使高亮符合列表实际边界。

#### 🛠️ AI 与终端命令处理

- 移除反复要求手动交还终端控制权的阻塞机制。工具请求结束后释放该请求的控制权，旧请求不会错误释放新操作持有的控制权。
- 改善命令完成、取消和所属进程的清理处理；停止观察不会被表述为已经停止远端命令。
- 改善缺少 Shell 集成事件时的输出捕获。稳定输出可以作为已捕获快照返回，不会被误报为已确认的命令退出。
- 关闭可视命令标记后，AI 命令跟踪仍可正常工作。
- 特权认证输入保持在正在运行的命令中处理，并改善其与普通终端输入处理的隔离。

#### ⚡ 终端、连接与远程桌面

- 将 SSH 终端解析移到具有明确生命周期的后台工作线程，减少输出复制并限制批量刷新延迟，降低连续输出时的界面线程开销。
- 修复切出终端后，已展示输出被误判为未读的问题，包括终端打开后的第一次切换。
- 修复点击终端窗格后，命令发送栏仍占用键盘焦点的问题。
- 通过带确认的剪贴板传输改善 RDP 文本粘贴。
- 编辑未命名的已保存连接时，自动提供默认名称。
- 修复 Windows 原生窗口关闭后的分离标签清理问题。

#### ✍️ IDE Mini 与编辑器性能

- 在现有字号、行高设置基础上，新增独立的 IDE 字体、中文/CJK 回退字体和字重设置，可继续跟随终端默认值，也可单独覆盖。
- 编辑器快照与保存请求共享不可变文档文本，并回收不再使用的文本存储，减少常驻内存。
- 将可取消的语法分析移出界面线程，避免为已经过期的文档版本重复排队计算。
- 复用语法块、局部更新展示索引，减少临时高亮复制与重复派生计算。
- 修复编辑器回调所有权循环，使光标闪烁任务在失焦或编辑器释放时正确取消。

#### ⌨️ 快捷键与验证

- 设置中展示上下文专用快捷键和插件快捷键，修复运行时更新后旧快捷键仍被注册的问题。
- 扩充混合语言终端基准覆盖，并记录 SSH 后台解析的测量结果。
- 修复 CI 格式检查和异步调度问题，调整大型存储测试的超时保护，同时保留数据完整性断言。
- 相关界面文案同步维护全部 11 种语言。归档、分页、草稿保留及存储的聚焦回归检查通过；维护者已完成 GUI 验收并批准发布。

## 2.0.28

OxideTerm 2.0.28 新增 AI 消息排队与可选的子 Agent 协作，扩展加密凭据同步和 RDP 代理支持，将 IDE 编辑上限提高至 100 MiB 并保留文件编码，同时改进终端交互、会话恢复和设置导航。

#### 💬 OxideSens 对话与子 Agent

- 支持在回复生成期间排队发送后续消息，并提供编辑、删除、调整顺序和立即发送操作。正常完成后发送下一条；停止或本轮失败时保留待发消息，等待手动继续。每条消息保留所属对话、模型和已准备的上下文。
- 增加独立的调整方向与打断后发送操作。调整方向向原生运行中的任务补充指令，不替换模型或权限；打断后发送取消当前轮次，并优先于队列发送替代消息。草稿与待发队列保存在内存中，重启工作区后不会自动重放。
- 原生 AI 对话新增可选的子 Agent 协作，默认按对话关闭。子任务可继承父任务模型或选择其他已配置模型；应用内同时运行的子 Agent 上限可设为 1–4 个，默认 2 个。ACP 会话不作为子 Agent 后端。
- 增加任务组进度、单个及整组停止、补充指令、可展开的任务详情，以及父子任务的 Token 用量展示。已完成的子任务历史归属父对话；历史中未完成的运行恢复为已中断状态。
- 子任务的终端、SFTP 和 IDE 访问限定在分配给它的资源内，用户在终端中的输入优先于排队的 AI 工作。停止 Agent 不代表已经发出的远程命令一定结束；未确认释放的终端控制需要显式处理。

#### 🖱️ 终端输入、选择与显示

- 新增关闭终端命令提示的设置，并保留当前输入草稿。Windows 本地 PowerShell 的命令建议现可读取 PSReadLine 历史。
- 新增独立的水平、垂直终端边距设置，默认均为 1 px。修正内容边缘的选择行为，支持通过 Shift-click 扩展已有选区。
- 新增可选的选中文本同词高亮，在现有高亮界面提供全局与会话级控制，默认关闭。
- 滚动和历史缓冲淘汰时，选区继续跟随原始内容；稳定时间戳的行身份，并修复退出历史搜索后自由输入模式的鼠标定位。
- 改进框线、方块等终端图形与单元格的对齐；Windows 下保留 DirectWrite 实际选用的后备字体，避免错误字形渲染。
- 修复 Vim、tmux 等备用屏幕程序中的 IME 候选框定位，包括从其他终端切回的场景。回归检查已覆盖终端输入接口路径，Windows 原生中文输入法的实际表现仍待确认。

#### ⚡ 终端输出与文件传输

- 减少普通终端输出的重复扫描和复制，同时保留控制字符串、图形、触发器和传输协议所需的有状态检测。
- 本地终端快照遇到繁忙的解析锁时采用有上限的延后重试，减少持续输出期间的界面等待，避免无限推迟快照更新。
- 修复过长或被截断的类命令输出误触发 XMODEM/YMODEM 传输。后续完整的传输命令仍可正常识别，并支持跨输入分块检测。
- trzsz 等待完整握手行后再启动传输，避免协议标记跨读取分块时提前触发。

OxideTerm 2.0.28 本机基准结果，测试时间为 2026-09-10 09:00:29 UTC，使用[仓库内的 benchmark](https://github.com/AnalyseDeCircuit/oxideterm/tree/v2.0.28/benchmark)：每种负载 16 MiB，预热 1 次、实测 3 次，下表为中位数。

| 负载 | 耗时中位数（ms） | 吞吐量中位数（MiB/s） |
|---|---:|---:|
| plain | 133.606 | 119.755 |
| ansi | 159.822 | 100.111 |
| unicode | 165.883 | 96.454 |
| long-csi | 153.803 | 104.029 |

该结果衡量进程向 PTY 输出的吞吐量，不代表完整渲染耗时或输入延迟。

#### 🔌 连接、恢复与加密同步

- 补齐独立串口、Telnet、Mosh、RDP 和 VNC 会话条目的跨重启恢复，覆盖临时会话。条目以断开状态恢复；临时凭据不落盘，重连时需重新提供。恢复的是会话条目，不包含过去的终端输出。
- RDP 新增 SOCKS5 路由，支持认证、会话管理中的编辑及已保存配置的同步。选择 SSH 网关时使用网关自身的代理设置；未使用 SSH 网关时才采用 RDP 的 SOCKS5 设置。
- 将可单独选择的加密凭据同步范围扩展至独立 SFTP、Mosh 认证、RDP/VNC 密码，以及受支持的 SOCKS5/HTTP 上游代理凭据。接收设备将恢复后的秘密写入受保护存储，不直接沿用其他设备的钥匙串引用。
- SSH 主机密钥预检和正式连接均遵循显式配置的算法偏好；改进终端通道清理和启动失败信息保留，并清除过期的键盘交互认证提示。
- 恢复查看已保存 SSH 密码的功能，不替换原凭据；串口活动会话保留已保存配置的名称。
- 更新 IronRDP，兼容 RDP 服务器额外发送的 Font Map 消息。

#### 📂 SFTP、IDE 与知识库

- SFTP 侧栏跟随活动 SSH 终端，并支持固定指定服务器。目标变化时清理待处理的文件选择，防止上传到错误服务器；从会话管理重新打开 SFTP 时保留已有的完整标签页。
- IDE 编辑上限提高至 100 MiB，与文件预览上限分离，覆盖本地、SFTP 和远程 Agent 文件访问。大文件模式关闭语法处理与自动折行，以控制编辑开销。
- 打开和保存文件时保留编码、BOM 与换行格式；IDE 状态栏新增编码及换行入口，支持按指定编码重新打开和修改保存格式。文本在内部统一换行；所选编码无法表示部分字符时拒绝有损保存。
- 知识库文档超过 100 个后可继续分页查看，支持翻页，并在最后一页变空时回退。嵌入配置独立成卡片，尚未创建集合时也可访问。

#### ⚙️ 设置整理

- 调整连接和网络页面名称以明确范围，整理通用、终端、外观、连接、SFTP 和 IDE 页内卡片，并恢复缺失的卡片说明。终端输入分为剪贴板、鼠标与链接、键盘与输入提示三组。
- 将外部连接链接移至“网络与外部访问”，终端性能浮层移至“帮助与关于 → 诊断”。说明两处 MCP 的访问方向，将外部 MCP 待审批操作置于客户端管理之前，并支持按需展开客户端权限。
- 分开当前会话的子 Agent 选项与全局工具并发设置；修正搜索漏项和错误位置，移除不可用目标，搜索进入 AI 设置时展开对应折叠区域。同步更新全部 11 种语言及平台专用文案。

#### 🖥️ 桌面交互

- 修复 Windows 动画帧调度挤占输入与退出消息处理的问题。
- 连接标签在鼠标按下时切换，避免全屏下输入事件顺序导致松开前待切换状态丢失。
- 恢复非阻塞连接进度卡片中持续可见的关闭按钮。

![OxideTerm terminal throughput comparison through 2.0.28](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.0.28-comparison.png)

## 2.0.27

OxideTerm 2.0.27 扩展终端语义着色，新增将已有终端标签合并为分屏的操作和更灵活的会话日志配置，并改进串口输出、连接提示、AI 流式响应及桌面平台兼容性。

#### 🎨 终端着色与显示

- 扩展编译器诊断、Git 状态与差异、systemd 服务与日志、测试结果以及 Docker/Kubernetes 资源状态的命令感知着色。分类依据命令上下文，不会把所有同名词语都当成状态。
- 为 `ls`、`stat`、`getfacl`、`df`、`free`、`ip`、`ss` 和 `ping` 增加结构化着色，覆盖文件元数据、容量、网卡与套接字状态及丢包率。文件列表解析兼顾省略所有者或组列的情况，以及常见 GNU/BSD 输出差异。
- 为 Unix 读取、写入、执行和特殊权限位增加不同颜色。星期与月份名称也使用独立颜色，并支持普通输出中的识别。
- 新增嵌套括号配色，以及明确错误、警告行的浅色背景带。语义着色继续尊重终端显式颜色与手动前景高亮；自动识别的 URL 不再覆盖 Shell 提供的颜色。
- 在启用时间戳时增加横向滚动，可查看被遮挡的终端列，而不改变终端列数。
- 改进自定义字体列表解析，正确处理带引号的字体名称与后备字体。

#### 🪟 终端标签与会话日志

- 在终端标签右键菜单中新增横向、纵向合并操作。相同终端类型的已有会话可移入当前标签形成分屏，无需重新建立连接。
- 支持自定义会话日志根目录和相对子目录模板，例如 `{session}/{date}`，便于按会话、日期整理日志。
- 支持将日志最大文件大小设为 `0`，表示不限制大小；仍可设置正数限制。无限制记录可能持续占用磁盘空间。

#### 🔌 串口与连接可靠性

- 为串口会话增加独立的发送、接收换行控制。接收转换正确处理跨数据块的 CRLF；换行选择会保存到连接配置，并随云同步传递。
- 修复普通终端输出的末尾字节类似文件传输握手开头时，内容可能一直不显示的问题。不完整的待判定前缀会在等待到期或数据流结束时释放。
- 将连接与重连进度卡片改为非阻塞显示。关闭后的卡片不会因重试重新弹出；键盘交互认证对话框出现时，进度卡片会让出位置，不再遮挡认证提示。
- 从已保存连接创建会话时，保留用户明确配置的旧版 SSH 算法偏好。

#### 🖥️ 桌面兼容性与凭据

- 修复 macOS 全屏窗口顶部附近的标签点击，并将红绿灯控件调整为原生尺寸。
- 修复 macOS 钥匙串读取可能改变已保存密码原文的问题，包括看起来像十六进制数据的密码。受影响的旧条目会通过原生钥匙串读取并迁移，迁移时 macOS 可能请求访问授权。
- 规范 Windows ConPTY 环境变量块，避免同名变量的大小写变体互相冲突。
- 去除 Linux 本地 Shell 列表中的重复条目，并提升界面复选框的辨识度。

#### 💬 AI 对话

- 复用应用的 HTTP 连接池，减少 AI 对话及工具调用轮次中的重复连接准备，同时将认证信息保持在单次请求范围内。
- 修复窗口更新期间流式对话事件可能丢失的问题，改善增量回复与工具活动的连续性。

#### ⚡ 终端性能与贡献者文档

- 修复回滚历史裁剪后命令标记仍保留过期坐标的问题。新输出不再被误认为旧命令，仍保留的输出也会继续关联正在运行的命令。在 macOS Apple M5 上，包含 2000 条历史命令的合成渲染场景从约 4.5–4.8 ms/帧降至 0.58–0.66 ms/帧；该结果仅针对这一场景，不代表跨平台吞吐量提升。
- 语义分类复用当前帧的逻辑行索引，避免反复扫描自动换行的长行，不增加持久缓存。
- 新增开发文档，覆盖 crate 职责、平台环境、验证流程、运行时所有权、GPUI CE 维护、调试、敏感数据、设置、国际化、性能基准及发布流程。

## 2.0.26

OxideTerm 2.0.26 新增可配置终端字重和多行快捷命令编辑，改进三个桌面平台的原生拖放与输入处理，并修复 macOS 钥匙串兼容性，同时避免重新引入启动时重复认证。

#### ✨ 终端显示与快捷命令

- 新增 100 至 900 的终端字重设置。普通文本使用所选字重，终端粗体单元格至少保持粗体；若字体没有完全对应的字重，系统可选择最接近的可用字重。
- 将快捷命令正文改为多行编辑器。Enter 和粘贴内容中的换行会被保留，因此 Shell 续行、heredoc 及其它结构化命令不再被压成一行。
- 将快捷命令模板展开限制在明确的 `{{param.*}}` 和 `{{ctx.*}}` 命名空间。其它双花括号语法会保持原文，包括 `{{.LogPath}}` 等 Docker Go 模板。
- 支持删除所有自定义快捷命令分组。操作前会显示确认说明，被删除分组中的命令会移至内置默认分组，而不会随分组一起删除。

#### 🖥️ 桌面输入与拖放可靠性

- 为 macOS 本地终端窗格新增文件和文件夹拖放。拖入路径会作为经过 POSIX 引用的 Shell 单词插入，并在末尾保留空格，但绝不会自动执行；远程及非终端会话不会接受该拖放路径。
- 修复使用 `COMPOUND_TEXT` 的 XIM 输入法在 Linux 上的文字输入；格式错误或不支持的输入会被安全拒绝，不再作为无效文字接收。
- 修复 Windows 编辑 SFTP 与本地文件管理器地址栏时可能出现的重绘循环。
- 修复 Windows 标签拖动在鼠标已经松开后仍可能保持活动并影响后续点击的问题。

#### 🔐 macOS 钥匙串与托管 SSH 密钥

- 在新版 macOS 钥匙串中完整保留多行托管 SSH 私钥，并为此前被保存为十六进制文本的条目增加受限恢复路径。未加密私钥只有在公钥指纹与已保存元数据一致后才会写回；加密私钥在使用口令完成验证前不会改写钥匙串。
- 恢复使用单次 Touch ID 打开加密连接数据，不再先出现密码提示再要求 Touch ID，同时继续正确读取多行托管密钥。

#### 🧰 软件包兼容性

- 将 Linux arm64 发布构建迁移至 Ubuntu 22.04 runner，并增加 ELF 符号版本检查，拒绝依赖高于 glibc 2.35 的二进制文件，使其与现有 Linux 兼容基线一致并覆盖银河麒麟 V11 等发行版。
- 补齐 Windows 安装器文件属性，包括软件包版本、应用说明和版权信息。

## 2.0.25

OxideTerm 2.0.25 更新原生 GPUI 桌面运行时，新增共享连接及独立认证两种 SSH 终端分屏模式，统一独立协议的断联重连行为，改进会话与 SFTP 管理，并修复多项 Windows 指针、文本选择、编辑器字体和原生窗口回归，同时继续提升终端吞吐量。

#### ⚡ 终端性能与窗格工作流

- 在滚动损伤期间保留终端物理行，复用带代次标记的字形数据，批量执行原生绘制工作，并减少重复快照与绘制准备；未启用额外投影时继续沿用原有快速路径。
- 在当前可复现的 16 MiB 基准中，纯文本、ANSI 输出、Unicode 输出及长 CSI 序列的进程到 PTY 吞吐量中位数分别达到 89.959、94.358、77.642 和 100.820 MiB/s。相较已发布的 2.0.24 数据，分别进一步提升 8.6%、3.0%、10.9% 和 1.2%。
- 基准采用一次预热及三次测量的中位数。该结果衡量进程到 PTY 的吞吐量，不代表绘制完成耗时或输入延迟。
- 为符合条件的 SSH 终端补齐与本地终端一致的分屏控件，移除干扰视觉的活动窗格背景高亮，并将分隔线调整为静止时 3 px、悬停时 4 px、拖动时 5 px，同时不扩大布局占用。
- 保留 tmux 分屏尺寸，清空缓冲区后将光标恢复到起始位置，维持 `Ctrl+L` Shell 清屏行为，并避免 OxideTerm 历史建议在 Shell 自身补全界面应处理上下键时抢占按键。

#### 🔗 共享连接与重连

- 支持在一个由连接注册表持有的物理 SSH 传输上创建多个终端。关闭单个窗格不会再断开仍由其它终端、SFTP、端口转发或监控消费者使用的节点。
- 新增为每个 SSH 新终端单独认证的配置，同时保留相同的分屏工作流和稳定的已保存连接身份。共享与独立通道均使用明确的消费者租约，并会在创建失败时清理消费者，而不会把节点所有权交给窗格。
- 重构串口、Telnet、Mosh、RDP 和 VNC 会话记录，使断联会话保留原始配置身份，并通过与 SSH 一致的明确重连模型恢复，而不是被其它目标替换。
- 合并重复重连请求并正确取消过期重试，防止恢复的 SSH 节点标识与活动节点冲突；串口设备打开失败现在会直接显示，不再留下看似已连接但无法使用的会话。

#### 🗂️ 会话与文件管理

- 为已保存连接和分组新增拖拽整理，支持嵌套文件夹、覆盖整个分组范围的放置区域、明确的新建子分组、重命名与删除操作，以及位于目标分组旁的右键菜单。
- 将会话管理器顶部收敛为一个“新建分组”入口；具体分组的维护继续由对应文件夹的右键及更多菜单承担，统一编辑器仍一致处理创建与重命名。
- 通过有界调度、更少的逐条目协调、可取消任务及合并进度更新优化 SFTP 递归删除和传输进度交付，并恢复 SFTP 文件行的键盘焦点导航。
- 调整连接表单顺序，使传输类型与目标端点字段位于可选名称、分组和备注之前；同时从应用界面移除已经退役的独立连接监控入口和 macOS 启动台。

#### 🖥️ 原生桌面与编辑器可靠性

- 更新内置 GPUI 运行时并完成 macOS、Linux 和 Windows 上的应用迁移，覆盖文本、场景、输入、可访问性、调度及原生窗口集成。
- Linux 客户端标题栏现在遵循桌面按钮所在侧及顺序，隐藏不支持的最小化或最大化按钮，支持双击最大化和右键打开合成器窗口菜单，在完整点击后才执行按钮操作，并让关闭按钮经过正常关闭请求流程。
- 修复 Windows 在缺少鼠标松开或捕获丢失消息时的指针捕获与光标协调，恢复窗口失焦后的场景，补齐窗口边缘及四角缩放命中测试，并清理过期标题栏按钮状态；这可避免与可选文本或控件交互后鼠标持续显示工字形且整个应用无法点击。
- 将可选文本命中范围限制到实际测量的字形区域，避免零长度选区吞掉无关点击，并阻止页面标题、空状态及控件进入只读文本选择所有权。
- 恢复 Windows 编辑器对终端及代码字体配置的使用，为新运行时打包所需代码字体资源，并为非拉丁字符保留界面字体回退；全部静态 AI 工具调用名称现已在 11 个支持语言中保持完整本地化。

#### 🔒 安全、同步与便携运行时

- 将 Kitty 本地文件传输限制在逐会话明确授权之后。获准会话会得到私有传输目录，只有确认后才复制目录路径；权限及目录生命周期均在终端会话结束时终止。
- 恢复 Cloud Sync 和加密 `.oxide` 文件对新增 SSH 算法偏好字段之前所创建认证归档的兼容，同时继续拒绝受保护连接数据确实被修改的内容。
- 新增可选的便携模式自动解锁，通过当前设备的系统凭据管理器保存派生解锁密钥。将文件夹移动到其它设备后仍需便携密码，过期设备凭据会先被删除，再回退到正常密码输入。
- 维护者已完成本版本的 GUI 验证；发布准备检查同时验证语言目录、已注册工具名称覆盖、发布元数据及合成后的双语说明。

## 2.0.24

OxideTerm 2.0.24 新增原生 tmux 控制模式、参数化快捷命令、可配置会话日志、命名广播组、跨平台 Kerberos 认证、更完整的远程桌面工作流及分作用域终端历史，同时继续提升终端吞吐量并修正已保存连接的路由复用。

#### ⚡ 终端性能进一步强化

- 减少 PTY 排空、快照转换、文本布局、链接准备及绘制中的重复工作；压缩终端快照单元存储并更积极地复用未变化数据；同时在内置终端栈中批量处理常见 ASCII 解析与网格写入。
- 在 OxideTerm 可复现的 16 MiB 发布构建基准中，纯文本的进程到 PTY 吞吐量中位数由 69.031 MiB/s 提升至 82.864 MiB/s，ANSI 输出由 88.384 MiB/s 提升至 91.609 MiB/s，Unicode 输出由 68.711 MiB/s 提升至 69.988 MiB/s，长 CSI 序列由 96.685 MiB/s 提升至 99.644 MiB/s；相较 2.0.23 分别进一步提升 20.0%、3.6%、1.9% 和 3.1%。
- 综合两轮优化后，2.0.24 的纯文本、ANSI 输出、Unicode 输出及长 CSI 序列吞吐量分别达到最初基线的 26.36 倍、12.50 倍、15.93 倍和 9.78 倍。
- 对比采用相同的测试数据规模、一次预热及三次测量的中位数。该结果衡量进程到 PTY 的吞吐量，不代表绘制完成耗时或输入延迟。
- 修正精确触控板的平滑滚动：新手势会保留原有的小数行视觉位置并消费首段像素增量，不再先向相反方向短暂回跳。

#### ✨ 原生 tmux、会话日志、广播组与历史记录

- 新增原生 tmux `-CC` 控制模式，支持会话、窗口与窗格操作、同步窗格布局、可拖拽分隔线、重命名与命令输入，以及在终端工作区内明确分离或关闭会话。
- 新增可配置终端会话日志，提供全局与单连接策略、文件名及行内容模板、创建唯一文件、追加或覆盖模式、可选 ANSI 控制序列、保留期限与大小上限，以及开始、暂停、继续、停止和打开日志操作。由于终端输出可能包含敏感数据，自动记录默认保持关闭。
- 新增命名广播组并保留临时目标选择。组成员始终需要明确指定，已关闭目标不会被其他终端静默替换，命令发送器会跳过不可用成员而不会擅自扩大目标范围。
- 将紧凑 Rich Input 恢复为单行文本框，并新增分作用域幽灵文本补全及上下键历史菜单。终端历史建议仅保存在当前进程内，按本地会话或 SSH 节点隔离，不写入操作系统凭据存储。

#### 🧩 参数化快捷命令

- 新增文本、选项及敏感参数，并提供主机、用户名、端口、当前目录、连接、分组和选区等目标上下文令牌。模板支持显式 POSIX Shell 转义，并会为每个选中目标分别展开。
- 新增协议与主机模式可用范围、逐目标预览、不可用目标提示、有界展开及单命令确认策略。用户批准后的命令会在分发前冻结，后续目标或输入变化无法修改已经授权的内容。
- 敏感参数值使用短生命周期受保护缓冲区，不进入持久化快捷命令定义或诊断输出；可能暴露敏感值的展开预览会被隐藏。风险分级与确认针对最终展开后的命令执行。
- 扩展桌面界面、CLI、插件、Public MCP、终端触发器、Cloud Sync 及 `.oxide` 传输中的快捷命令管理。分类和命令现可明确排序，桌面导出采用原子快照替换。

#### 🤖 AI 服务兼容性

- 统一 OpenAI-compatible 模型发现、模型选择器就绪状态与聊天执行。对本地及私网服务的就绪探测现会复用可选的系统凭据和相同的 `/v1` 回退规则，同时继续允许选择兼容的无密钥网关。

#### 🔐 SSH、Kerberos 与连接身份

- 在 macOS、Linux 和 Windows 上新增优先使用当前操作系统凭据的 Kerberos SSH 认证，并提供常规认证回退、可选服务端身份、凭据可用性提示，以及明确的凭据委派警告与开关。
- 新增密钥交换、主机密钥、加密算法、MAC 及压缩类别的 SSH 协商顺序编辑，并提供分阶段连接进度、已脱敏连接追踪，以及可在不取消连接的情况下关闭的进度卡片。
- 新增操作系统连接协议处理及外部链接开关，支持 `ssh://`、`telnet://`、`mosh://`、`rdp://` 和 `vnc://`，并可将第二次应用启动收到的链接安全交付到现有工作区。
- 修复已保存连接的复用规则：只有路由端点、完整代理路径、运行时所有者及工作区所有者全部匹配时，才会聚焦已有逻辑节点或终端。即使多个配置共用相同主机、用户名和端口，逻辑终端仍彼此隔离；端口不同的连接也会使用不同的物理连接身份。
- 在同步连接元数据新增或修改 Kerberos 设置时保留本机认证材料，避免元数据更新丢弃设备本地的密码或口令。

#### 🖥️ 远程桌面与 SFTP

- 扩展远程桌面文件传输，新增远端浏览、根目录与上级目录导航、下载、进度与取消、目标位置选择，以及覆盖、重命名或跳过冲突策略。
- 扩展 VNC 安全兼容性，支持 TLS 上的 VeNCrypt Plain 与 SASL 认证及经过验证的 X.509 变体，并根据凭据选择可用子类型，对协议交换设置边界，同时以受保护方式处理用户名和密码。
- 新增 RDP 网络质量配置，可选择自动检测、局域网、宽带或低带宽链路，使视觉效果与带宽提示更符合当前连接。
- 优化 SFTP 上传缓冲区；加强流式归档传输的有界错误、空闲超时、取消、清理及解包字节进度；同时避免较慢的终端工作目录探测过早中止本来正常的 SFTP 工作流。

#### ☁️ 备份与同步工作流

- 将本地加密 `.oxide` 导入与导出移入 Cloud Hub，使本地备份与云同步集中在同一位置，同时在未配置云服务商时仍可使用。
- 扩展同步的快捷命令与 SSH 元数据，并继续将设备本地敏感值排除在可移植快照之外，在兼容更新中保留这些值。

![OxideTerm 2.0.24 release highlights: native tmux, parameterized Quick Commands, session logging, Kerberos SSH, and a faster terminal](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/v2.0.24/.github/release-notes/assets/oxideterm-2.0.24-release-highlights.png)

![OxideTerm terminal throughput before optimization, in 2.0.23, and in 2.0.24](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.0.24-comparison.png)

## 2.0.23

OxideTerm 2.0.23 新增终端输出触发器，显著提升终端吞吐量，加强跨设备云同步冲突处理，并修复多项 SSH、快捷命令、语义高亮、编辑器和原生窗口问题。

#### ✨ 终端触发器与工具栏工作流

- 新增全局触发器规则库及当前会话临时开关。用户可在终端设置中管理规则，也可从终端工具栏、右键菜单或命令面板直接进入，并保持来源窗格不变。
- 新增普通文本与正则表达式匹配，支持区分大小写、完整单词、命名捕获、立即或下一次换行时执行、可选延迟，以及用于避免回显循环和短时重复触发的规则级最小间隔。
- 新增向匹配终端发送文本、运行已有快捷命令及启动本机程序的触发动作。直接程序模式会保持参数边界；Shell 执行则必须单独明确授权并经过风险提示。
- 新增全部终端、本地终端或指定已保存 SSH、Telnet、Mosh、串口连接的适用范围。延迟及待确认动作始终绑定产生匹配的窗格；当窗格、会话或规则不再有效时会自动取消。
- 触发器扫描可在拆分的 UTF-8、ANSI 控制序列、行覆写及输出分块之间进行有界增量处理。没有活动规则的会话继续使用专用空操作路径，也不会开启完整终端输出事件。
- 将“录制会话”和“打开录制”合并为一个终端工具栏控件，并通过紧凑气泡菜单选择具体操作。

#### ⚡ 终端性能

- 优化终端输出处理及高密度滚动，减少重复扫描、复制、调度、布局和绘制工作，同时保持协议探测能力及终端兼容性。
- 在 OxideTerm 可复现的 16 MiB 发布构建基准中，纯文本的进程到 PTY 吞吐量中位数由 3.144 MiB/s 提升至 69.031 MiB/s，ANSI 输出由 7.330 MiB/s 提升至 88.384 MiB/s，Unicode 输出由 4.393 MiB/s 提升至 68.711 MiB/s，长 CSI 序列由 10.191 MiB/s 提升至 96.685 MiB/s，分别达到原来的 21.96 倍、12.06 倍、15.64 倍和 9.49 倍。
- 对比采用相同的测试数据规模、一次预热及三次测量的中位数。该结果衡量进程到 PTY 的吞吐量，不代表绘制完成耗时或输入延迟。

#### ☁️ 云同步可靠性

- 修复其他设备发布空结构化分区时的同步行为，使删除结果和空基线能够正确应用，不再被跳过并在后续同步中误报冲突。
- 修复空连接、快捷命令、端口转发、各类配置、凭据、应用设置及插件设置分区的冲突预览选择。
- 当真实冲突需要检查时保持“拉取并预览”可用，并为确实希望用本地状态替换远端状态的用户新增需要单独确认的“强制上传”选项。

#### 🔐 SSH 与连接工作流

- 将 OpenSSH 的 `RemoteCommand` 导入现有连接后命令字段，并支持相应的令牌展开，以及 `~/.ssh/config` 变化时按配置来源更新。
- 修复已保存密码认证的编辑流程：输入或粘贴新密码时会替换钥匙串中的值，而不会先将旧密码载入表单；清空尚未完成的替换内容时会恢复受保护的已保存密码占位状态。
- 在编辑、同步、导入导出已保存连接，以及通过受支持的公共连接工作流打开连接时，完整保留跳板主机与代理链路由。
- 将连接超时、每个终端单独认证、SSH Agent 转发、X11 转发及旧版服务器兼容性的高级说明统一收进现有信息提示中，在保留帮助内容的同时减少表单中的常驻文字。

#### 🛠️ 终端、编辑器与窗口修复

- 修复宽字符和多列字符两侧语义高亮丢失的问题，使 `6月22` 等本地化日期能够完整着色，而不是只处理其中一部分。
- 恢复快捷命令分类列表的滚动及需要批准的命令确认界面，并正确处理超过面板可见高度的长命令。
- 修复 Wayland 与 macOS 窗口状态切换后普通、最大化和全屏状态无法正确持久化的问题。
- 修复编辑器选区跨越空行时未完整绘制的问题，并在水平滚动时将编辑器内容正确裁剪在行号栏边界内。

#### 🧰 Linux 构建维护

- 从 Linux 依赖安装脚本中移除已不再需要的 GTK、JavaScriptCoreGTK、Soup 和 WebKitGTK 开发包，同时保留系统钥匙串集成所需的 DBus 开发文件。OxideTerm 的原生 GPUI 界面继续直接通过 GPU 绘制，不依赖 WebView 运行时。

![OxideTerm release-build terminal throughput before and after optimization](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/v2.0.23/.github/release-notes/assets/terminal-performance-release-comparison.png)

## 2.0.22

OxideTerm 2.0.22 是一次包含多项子系统级新增能力的功能密集型更新。在继续保持 2.0 版本线的同时，本次更新引入独立及双远程 SFTP 工作流、完整且可配置的终端语义着色系统、更丰富的连接配置，并广泛改进终端、远程桌面、编辑器和原生窗口体验。

#### ✨ 独立 SFTP 与连接工作流

- 新增独立 SFTP 配置，适用于 SFTP 端点不应复用已保存 SSH 主机的场景，包括 SSH 与 SFTP 端口或凭据不同的服务器。
- 新增本地与远程、远程与远程两种传输方式。双远程配置包含两个独立认证的端点，每个端点都可分别设置主机、端口、用户名、认证方式、初始目录、超时、`ProxyCommand` 和上游代理。
- 新增专用高级 SFTP 工作区，复用双栏文件传输体验，清晰分隔不同端点的设置，并支持创建、保存、重新打开和编辑独立配置。
- 新增两个远程 SFTP 端点之间由应用管理的中继，并限制缓冲区及并发量，传输大文件或大型目录时无需将全部内容一次性载入内存。
- 新增单文件远程中继的持久化重启恢复。续传前会校验配置、两个端点、源文件身份、部分目标文件及暂存元数据；目录中继继续使用会话内的有界调度，但暂不支持应用重启后续传。
- 将独立 SFTP 配置接入会话管理器和连接打开流程，并在 `.oxide` 导入导出、云同步及共享连接数据模型中完整保留。
- 在 SFTP 侧栏新增紧凑的可编辑路径，支持远程目录补全、键盘导航、直接提交路径，并与普通目录导航同步，无需复用占用空间较大的面包屑组件。
- 为除本地终端外的所有已保存连接类型新增可选多行备注。备注可在编辑、导入导出、云同步及公共或命令行连接数据链路中保留，并明确提醒不要存储密码、私钥或其他凭据。
- 新增 SSH `ProxyCommand` 的配置和持久化，并重新组织连接表单，使传输方式选择先于其控制的端点表单展开。

#### 🎨 终端语义着色与高亮

- 新增用于处理终端无样式文本的语义着色引擎，同时保留终端应用显式发送的 ANSI 前景色、背景色及文字属性。
- 为命令、关键字、选项、运算符、字符串、变量、注释、链接、路径、网络地址、时间戳、数字、错误、警告、成功和信息值提供独立语义类别与颜色，不再让无关内容共用同一种强调色。
- 扩展 IPv4、IPv6、MAC 地址、UUID、POSIX 与 Windows 路径、网址、本地化日期、十二小时制与二十四小时制时间、运行时长、长耗时、赋值、`key=value` 字段及常见日志状态短语的结构化识别。
- 新增 Bash、Zsh、Fish 和 PowerShell 命令语法识别，并加入专用的 `ps` 输出解析器，可按列和上下文区分进程标识、资源数值、状态、日期、运行时间、选项、赋值、命令和路径。
- 新增管道符、赋值号、分隔符、星号及相关 Shell 符号的标点和运算符着色，并可独立处理时间中冒号等结构化值内部的标点。
- 新增圆括号、方括号、花括号和受支持全角括号的多层平衡着色。嵌套层级会循环使用不同颜色，未配对分隔符也不会触发对整个终端缓冲区的递归扫描。
- 新增内置的均衡与保守方案，并支持用户管理自定义语义方案，可按类别设置颜色以及创建、导入、导出、选择和删除方案。
- 新增临时命令上下文高亮，可从 `grep` 和 `rg` 提取字面查询词，仅在对应命令的输出块内生效，并在后续命令中自动失效，而不是创建永久规则。
- 将终端高亮菜单重新组织为语义着色、持久化关键词或正则规则、`grep` 或 `rg` 命令上下文高亮三层。每层均可独立控制，并可对当前会话进行覆盖。
- 语义着色默认关闭，用户可从终端高亮控制中明确选择全局开启或仅对当前会话开启。
- 更新终端行时间戳的括号样式，同时继续将时间戳界面与文本语义着色分开处理。

#### ⚙️ 兼容性、性能与可靠性

- 减少终端调度、布局和渲染中的重复工作，限制高输出场景的单次排空量并采用按字节计算的背压，同时更有效地复用滚动快照、行和布局结果。
- 将语义分析限制在相关的可见逻辑行，复用已编译方案和布局缓存，并在功能关闭或终端运行全屏交互应用时完全跳过语义处理。
- 新增 RDP 图形管线兼容选项；当服务器无法正确渲染 Progressive RemoteFX 时，可让相应配置回退到位图更新，而无需修改端点本身。
- 紧凑重组远程桌面会话功能控制，同时保留已保存的 RDP 与 VNC 行为。
- 修复图形设备恢复后 GPU 场景未正确重建的问题，稳定 Windows 后备字体标识，并一致应用用户配置的系统字体回退。
- 恢复 Linux 原生客户端窗口的边缘缩放，并为编辑器长行和宽内容增加横向溢出滚动条。
- 修复活动终端仍可见但键盘焦点暂时由工作区持有时普通字符无法输入的问题，使其与已有的回车、制表、导航和协议按键后备路径一致，同时不拦截快捷键或输入法组合输入。
- 修复 Kitty 键盘模式中的移位文本保留，确保较长的快捷命令仍可编辑，并阻止端口转发统计事件形成重复更新回路。
- 在复制命令行连接规格时保留已存储的终端选项。
- 修复从 SSH 配置导入 Windows 盘符路径和 UNC 私钥路径时反斜杠丢失的问题。
- 新增可复制的外部 MCP 标准输入输出 JSON 配置，使受支持的外部客户端无需手工重建启动参数即可连接。
- 调整本地终端表单和编辑器选区行为，使其与其他连接工作流保持一致。

#### 🧰 发布维护

- 合并重复及低价值测试，使用共享默认值或构建器替代重复初始化，并将依赖 PTY、网络、线程和平台运行时的行为移至集成测试，同时保留安全、凭据、持久化、迁移、协议兼容和数据丢失防护测试。
- 恢复独立 SFTP 的同步快照及全部受支持语言的本地化完整性检查。
- 将稳定版发布说明改为中英双语，并让每个新版本的英文与中文内容逐项对应。
