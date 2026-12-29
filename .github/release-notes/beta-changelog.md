# OxideTerm Native Beta Changelog

Keep the newest beta release entry first. The native package workflow extracts
the section whose heading matches the release version, so older beta entries can
remain in this file.

## 2.7.0-beta.3

### 中文

2.7.0 的第三个 Beta 在 `v2.7.0-beta.2` 的基础上，将右侧主机工具栏收敛为三大类分组与按需固定快捷入口，全面扩展三层隐私模式（系统防截屏、悬停窥视毛玻璃幕布、终端渲染层实时打码与脱敏复制、工作区文件名遮罩），新增 SSH 登录动作与终端触发器的历史输出匹配及捕获复用，完善命令与 Agent 的 OSC 协议界面呈现，并将新配置默认界面切换为 Modern UI。

#### ✨ 本版必看亮点

- **右侧主机工具栏三大类收敛**：12 个主机工具默认收拢为「监控 / 运维 / 工具」3 个大类图标，每组记住上次使用的工具，标题栏直接内嵌零增高下拉切换器并支持悬停固定高频工具为独立入口。
- **三层隐私保护体系**：新增系统级防截屏/录屏、当前窗格悬停窥视毛玻璃幕布、终端渲染层密钥与 IP 实时打码及「脱敏复制」，并支持按需遮罩仪表盘名称与 SFTP / 本地文件管理器文件名和路径。
- **SSH 登录动作与终端触发器捕获复用**：支持匹配此前终端输出并在后续登录动作与触发器指令中复用正则捕获值（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）。
- **命令/Agent 状态与全套 OSC 界面打磨**：支持从 OSC 133/633 自动推导命令运行状态、重绘 OSC 7501 / 9;4 标签与侧栏语义胶囊及内嵌进度条，并补齐 OSC 7577 应用内恢复弹窗、OSC 8 链接预览、OSC 3008 上下文胶囊与 OSC 9/99/777 后台标签高亮。

#### 🧭 主机工具与侧栏体验

- **右侧栏分组与按需固定**：默认将 12 个主机工具按现有结构收敛为「监控（系统监控 / 进程 / GPU / 容器）」「运维（服务 / 日志 / 端口 / Tmux）」「工具（文件系统 / 计划任务 / 软件包 / Redis）」3 个入口；大类图标悬停显示当前记忆项（如「监控 · 容器」），面板标题栏左上角升级为同组下拉触发器（不增加垂直高度），悬停菜单行可一键固定或取消固定单个工具到右侧栏；右键右侧栏随时可切换回经典 12 图标平铺模式并保留原有隐藏配置。
- **底栏快捷监控打磨**：将原独立的 SSH 延迟（Ping）收拢进快捷监控读数最前端，并为快捷监控读数条补齐弹簧展开/收起动画与右键菜单缩放淡入效果。

#### 🔒 隐私模式与安全保护

- **全界面脱敏补齐**：补全动态 OSC 标签/窗口标题、Toast/通知与审计记录、主机工具、远程桌面、Known Hosts 与 AI Runbook/悬浮审批卡片的隐私打码，并在标题栏提供可点击的隐私模式常驻提示胶囊。
- **演示防采集与局部模糊**：新增独立的 OS 级防截屏/防共享保护（macOS `NSWindowSharingType` 与 Windows `SetWindowDisplayAffinity`）及工作台悬停窥视毛玻璃幕布，支持在「设置 → 通用 → 隐私」和命令面板中快速开关。
- **终端渲染层实时打码与工作区文件名遮罩**：在不改动 PTY 缓冲与交互的前提下对终端可见输出中的常见密钥/令牌与 IP 实时脱敏（鼠标悬停临时窥视），右键菜单新增「脱敏复制」；并新增按需遮罩仪表盘/欢迎页名称、SFTP 文件名与路径、本地文件管理器文件名与路径的选项。

#### 🖥️ 终端、OSC 协议与工作区打磨

- **命令与 Agent 状态指示**：未上报原生 OSC 7501 状态的普通命令现可复用 OSC 133/633 的 C/D 边界自动显示运行中、完成或失败；标签页与活动会话侧栏统一改用 Lucide 语义胶囊与内嵌 2px 进度条，标签宽随状态徽章自动延展；新增面向 Gemini CLI、OpenCode 1 与旧版 GitHub Copilot CLI 的本地可选 OSC 7501 状态适配器（`scripts/agent-status/`）。
- **其余 OSC 协议界面补全**：OSC 7577 程序恢复改用应用内主题确认弹窗展示命令、参数与工作目录；OSC 8 显式超链接悬停显示清洗脱敏后的真实目标 URI 与点击提示；OSC 3008 上下文栈在桌面端与 Web 端底栏独立展示胶囊；后台标签收到 OSC 9/99/777 通知请求时同步点亮注意高亮且不泄露远端文本。
- **终端视觉与交互微调**：美化命令选区块卡片与毛玻璃悬浮操作条，重调 4 种终端视觉响铃特效（`SoftFlash`、`EdgeGlow`、`HeaderStrip`、`CursorPulse`）；终端底栏现支持在右键菜单、终端右键子菜单与命令面板中一键隐藏或恢复；标签颜色圆点纳入标签自适应宽度并支持再次点击取消；新用户配置默认启用 Modern UI（老配置保持 Classic 并保留引导提示）。
- **细节与文案统一**：插件市场已生效插件状态徽章同步 16 种语言统一改为「已启用 / Enabled」；通知与审计页补齐 1280px 居中限宽；调整「设置 → 帮助 → 诊断」条目顺序。

#### ⚙️ 自动化、SSH 与平台修复

- **登录动作与触发器增强**：SSH 登录动作与终端触发器支持匹配此前输出并在后续发送文本中复用捕获结果，同时将登录捕获限定到新提示符并加固终端替换边界（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）。
- **OxideSens 安全模式实时生效**：切换会话安全模式时立即作用于当前进行中与排队中的对话轮次，在工具分派前重新核验权限。
- **SFTP 与 SSH 体验修复**：改善空闲 SSH 提示符识别与确认后的目录跟随表现，修复关闭 SSH 会话后 SFTP 侧栏未能继续跟随当前焦点的问题。
- **平台修复与发布保障**：修复 macOS 上从外部唤起 OxideTerm 时窗口未能切至前台的问题；修复本地 PowerShell 的 OSC 7 输出路径格式使其生成合规绝对 `file://` URI；新增面向正式版的双源紧急撤版工作流与防重放校验。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @BilityLeu：为 SSH 登录动作与终端触发器新增历史输出匹配与正则捕获复用能力（PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)）。

#### 升级与验证

此 Beta 会替换已有的 OxideTerm 安装；macOS 安装包已完成 Developer ID 签名与 Apple 公证，更新清单已同步发布到 GitHub 与 AtomGit。升级后建议重点验证右侧主机工具 3 大类分组/标题下拉/悬停固定与平铺切换、快捷监控展开收起动画、三层隐私模式（防截屏、悬停窥视幕布、终端打码与脱敏复制）、OSC 7501/133 状态胶囊与 OSC 8 链接悬停预览、SSH 登录动作捕获复用以及 OxideSens 运行中切换安全模式。

### English

The third 2.7.0 beta builds on `v2.7.0-beta.2` by consolidating the right-side Host Tools rail into three default groups with on-demand pinning, expanding Privacy Mode across OS capture protection, blur curtains, render-layer terminal redaction, and optional file masking, adding previous-output matching and capture reuse to SSH login actions and terminal triggers, polishing OSC protocol UI surfaces, and defaulting new user profiles to Modern UI.

#### ✨ Key Highlights

- **Grouped right-rail Host Tools with pinning**: Collapsed 12 host tool icons into three default groups (Monitor, Operations, Tools) with per-group last-used memory, a zero-height inline titlebar switcher with hover-to-pin shortcuts, and a right-click toggle back to the classic 12-icon flat rail.
- **Three-layer Privacy Mode**: Added OS screen-capture protection, a hover-to-peek blur curtain for active panes, render-layer secret/endpoint redaction with Copy Redacted, and optional masking for Dashboard names, SFTP files/paths, and Local File Manager files/paths.
- **Previous-output captures in SSH login actions & triggers**: Match earlier terminal output and reuse regex captures across subsequent SSH login steps and terminal trigger actions (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)).
- **Command/Agent status & full OSC UI polish**: Derived running/done/error status from OSC 133/633 shell markers, redesigned OSC 7501 / 9;4 badges and recessed tab progress tracks, and added an in-app OSC 7577 resume modal, OSC 8 hyperlink hover previews, an OSC 3008 context chip, and OSC 9/99/777 background tab attention.

#### 🧭 Host Tools & Sidebar

- **Three-group rail & hover pinning**: Grouped the 12 host tools into Monitor (Monitor, Processes, GPU, Container), Operations (Services, Logs, Ports, Tmux), and Tools (Filesystems, Schedules, Packages, Redis). Each group remembers its last active tool (shown in the rail tooltip, e.g., `Monitor · Container`), switches in place via a zero-height titlebar dropdown, lets you pin frequent tools as standalone rail shortcuts, and offers a right-click toggle back to the flat 12-icon layout while preserving prior hidden-item settings.
- **Quick Monitor polish**: Folded SSH latency into the front of Quick Monitor readings and added smooth spring expand/collapse motion plus zoom-fade animation for its context menu.

#### 🔒 Privacy Mode & Security

- **Complete UI masking**: Closed remaining privacy masking gaps across dynamic OSC tab/window titles, Toasts, Notifications & Audit, Host Tools, Remote Desktop, Known Hosts, and AI Runbooks/floating approvals, and added a clickable active Privacy Mode pill in the titlebar.
- **Capture protection & blur curtain**: Added independent OS screen-capture protection (macOS `NSWindowSharingType` and Windows `SetWindowDisplayAffinity`) and a hover-to-peek workbench blur curtain, controllable from Settings → General → Privacy and the Command Palette.
- **Render-layer redaction & surface masking**: Added non-destructive render-layer redaction for common secrets/tokens and endpoints with hover-to-peek and a right-click **Copy Redacted** action, plus optional toggles to mask Dashboard/Welcome names, SFTP filenames and paths, and Local File Manager filenames and paths.

#### 🖥️ Terminal, OSC Protocols & Workspace

- **Command & Agent status indicators**: Commands without native OSC 7501 reports now derive working, done, and error states from OSC 133/633 shell boundaries. Redesigned OSC 7501 / 9;4 indicators into semantic Lucide pills and recessed 2px tab progress tracks with auto-expanding tab width across both the tab strip and active-session sidebar, and added opt-in local OSC 7501 adapters for Gemini CLI, OpenCode 1, and legacy GitHub Copilot CLI (`scripts/agent-status/`).
- **Complete OSC UI surfaces**: Replaced native OS prompts for OSC 7577 program resume with a themed in-app confirmation modal; added sanitized target URI hover previews for explicit OSC 8 hyperlinks; surfaced OSC 3008 context stacks as a bottom-bar chip on desktop and web; and linked OSC 9/99/777 notifications to background tab attention without exposing remote text.
- **Terminal & workspace polish**: Refined command selection cards, the frosted floating action bar, and all four visual bell effects (`SoftFlash`, `EdgeGlow`, `HeaderStrip`, `CursorPulse`); added hide/restore controls for the terminal bottom bar across the right-click customize menu, terminal context menu, and Command Palette; auto-sized tab width for color tags with click-to-clear toggle; and set Modern UI as the default for new profiles while keeping existing profiles on Classic with the optional switch prompt.
- **Copy & layout consistency**: Updated the plugin marketplace status badge from "Active" to "Enabled" across all 16 locales, centered Notifications & Audit to the 1280px content width, and reordered the Diagnostics rows in Settings → Help.

#### ⚙️ Automation, SSH & Platform Fixes

- **Login actions & triggers**: Added previous-output matching and regex capture reuse to SSH login actions and terminal triggers, scoped login captures to fresh prompts, and hardened terminal substitutions (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)).
- **Live OxideSens safety modes**: Safety mode changes now take effect immediately across active and queued turns, rechecking tool permissions before dispatch.
- **SFTP & SSH reliability**: Improved idle SSH prompt detection and confirmed directory following, and kept the SFTP sidebar tracking focus after an SSH session closes.
- **Platform & release reliability**: Fixed external macOS launches not bringing OxideTerm to the foreground, fixed local PowerShell OSC 7 directory reports to emit valid absolute `file://` URIs, and added an Emergency Withdraw Release workflow with public-key Minisign verification and replay protection.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: Added previous-output matching and regex capture reuse for SSH login actions and terminal triggers (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)).

#### Upgrade & Verification

This beta replaces an existing OxideTerm installation. macOS packages are Developer ID signed and Apple notarized, and beta updater manifests are published to both GitHub and AtomGit. After upgrading, please verify the three-group Host Tools right rail, titlebar dropdown, hover pinning and flat-mode toggle, Quick Monitor animations, three-layer Privacy Mode (capture protection, blur curtain, terminal redaction and Copy Redacted), OSC 7501/133 status pills and OSC 8 link previews, SSH login-action capture reuse, and live OxideSens safety mode switches.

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
