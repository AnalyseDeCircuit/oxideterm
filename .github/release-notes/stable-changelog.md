# OxideTerm Stable Changelog

Stable releases are listed newest first. The release workflow uses each versioned
section as the detailed changelog attached to the corresponding GitHub Release.

## 2.5.3

### 中文

OxideTerm 2.5.3 带来隐私优先的 AI 智能导入与多款主流客户端批量迁移、主机列表隐私模式、专属 `.oxide` 加密包图标与双击导入、可选内置交互式 SFTP 控制台、终端跨行链接识别与拖放 `rz`/`trz` 回退、全界面可选毛玻璃与主机工具统一容器采样。

#### 🔗 连接管理、批量迁移与隐私保护

- **AI 智能导入与多客户端批量导入**：新增隐私优先的 **AI 智能导入**（支持本地 Fast Path、脱敏字段骨架与本机声明式解密/映射执行，凭据不离开本机，并支持联网查格式文档与附加本地说明文档），同时原生支持从 **Tabby、WinSCP、PuTTY、SuperPuTTY、Remote Desktop Manager (JSON)、Royal TS、mRemoteNG、FileZilla、Cyberduck、Transmit、ZOC、CSV** 导入连接，升级 Xshell 整目录树与 RDP 连带导入，并支持直接打开 `.xsh` / `.xrdp` 会话文件与 `jms://` 链接。
- **主机列表隐私模式（Privacy Mode）**：新增纯展示层、重启自动关闭的运行时隐私模式开关（左侧「活动会话 / 连接管理器」标题栏眼睛图标、连接管理器工具栏、命令面板及默认快捷键 `Cmd+Shift+H` / `Ctrl+Shift+H`），一键掩码连接管理器、活动会话（含跳板链路与 Tooltip）、标签栏与窗口标题、欢迎页最近连接、命令面板、终端目标芯片、SFTP 远端标题与端口转发地址中的 IP/域名/账号，同时智能保留语义别名方便投屏演示。
- **连接分组一键全部连接与默认展开选项**：主机分组右键与卡片菜单新增「连接分组」，可一键批量打开分组下所有可连接成员（PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)）；新增「主机列表默认展开分组」设置项以统一控制分组初始折叠状态（PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)）。
- **连接管理器多选批量操作与紧凑协议徽章**：在连接管理器标签页与侧边栏新增多选模式与批量操作（批量移动/删除等）；为连接管理器与活动会话行新增紧凑型协议徽章（SSH / SFTP / RDP 等）并提供统一显隐开关；补齐 32 枚经过授权核验的操作系统与发行版图标及第三方许可声明。
- **专属 `.oxide` 加密包图标与双击直达导入**：基于 OxideTerm 品牌几何 `O` 标志设计了深色加密挂锁箱图标（含 16px / 24px / 32px 小尺寸独立光学优化），并完成 macOS（`UTExportedTypeDeclarations` + `.icns`）、Windows（NSIS 注册 + `.ico` + 资源管理器图标刷新）、Linux（Shared MIME XML + hicolor 图标）三端关联与应用内文件管理器图标接入；支持在系统文件管理器中直接双击 `.oxide` 文件拉起 OxideTerm 并自动预加载至导入对话框，同时补充 `.oxide` 归档格式说明与离线解包示例文档。

#### ⌨️ 终端体验、SFTP 与 X11 工作流

- **终端跨行 URL 与路径识别修复**：修复软换行场景下跨多行 URL 和文件路径识别截断的问题，支持结合卷动回滚上下文还原完整目标并保持布局缓存一致性（[#941](https://github.com/AnalyseDeCircuit/oxideterm/issues/941)）。
- **无终端目录时的拖放 `rz` / `trz` 回退与 ZMODEM 跳过修复**：在 **设置 → 终端 → 带内文件传输** 新增默认关闭的「终端拖放上传备用方式」（`关闭` / `ZMODEM (rz)` / `trzsz (trz)`）；当 SSH 终端无法获取当前目录时，在通过全屏/鼠标追踪/密码提示/半截输入等护栏检查并经窗格内确认后，向当前窗格发送固定 `rz` 或 `trz` 并在 10 秒窗口内直传拖入的单个文件（免二次文件选择框）；同时修复 ZMODEM 远端发送 `ZSkip` 跳过同名文件时被误报为上传成功的问题（[#942](https://github.com/AnalyseDeCircuit/oxideterm/issues/942)）。
- **内置交互式 SFTP 控制台（默认关闭可选开启）**：新增内置交互式 SFTP 命令行控制台，并在 **设置 → 文件传输** 提供默认关闭的 opt-in 开关（关闭时隐藏侧边栏、SFTP 工具栏、会话管理器及命令面板入口）；同步修复输入广播在 `TerminalPane` 更新租约期间重入读取导致的崩溃。
- **终端扩展能力增强**：
  - 支持在命令块左侧边轨任意行点击快速折叠/展开长命令输出；
  - 新增可选的 **DEC Mode 2027** 字素簇宽度支持并修复宽字符占位符选区问题；
  - 新增可选可配置的光标拖尾效果与动画护栏；
  - 支持自主选择并记忆终端会话日志保存目录（PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937)）；
  - 命令面板支持直接搜索与派发快捷命令（支持单条命令配置是否自动发送回车）；
  - macOS 新增 **XQuartz** 检测、一键复制安装命令引导与连接时自动拉起，并移除 README 中过时的 `xattr` 隔离指令说明。

#### 🎨 界面视觉、主机工具与性能优化

- **全界面可选毛玻璃与提问卡片重设计**：新增独立开关控制的「界面毛玻璃」及 `0–100%` 线性不透明度滑块，统一覆盖顶部标题栏、标签栏、左右图标栏与侧边栏抽屉、独立窗口标题栏、分屏头、终端底部命令栏/同步头、浮层与 Toast；重设计 AI `ask_user` 交互式提问卡片视觉层级。
- **主机工具容器采样统一与交互改进**：将主机工具容器监控统一为单一容器采样管线并移除冗余的独立 Docker 工具入口（PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940)）；右侧主机工具服务器选择器支持滚动，日志弹窗改用双向滚动条，主机工具表格行高跟随 UI 字号令牌自动缩放。
- **国际化表体积与启动性能及更新文案优化**：`oxideterm-i18n` 改为共享 Key 表与按语种压缩按需解压以显著减小二进制体积与常驻内存；补全原生自动更新安装阶段与状态提示的多语言本地化。

#### 👥 贡献者

感谢以下外部贡献者参与本次更新：

- @yma-het：新增连接分组一键全部连接（PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)）及主机列表「默认展开分组」设置项（PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)）。
- @moro-s：新增会话日志目录选择与记忆功能（PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937)），以及统一主机工具容器采样并移除独立 Docker 工具（PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940)）。

### English

OxideTerm 2.5.3 introduces privacy-preserving AI Smart Import and 12 new third-party client importers, a session-only Host List Privacy Mode, dedicated `.oxide` encrypted bundle icons with double-click import, an opt-in interactive SFTP console, wrapped terminal link resolution and opt-in `rz`/`trz` drop fallback, full-chrome in-app frosted glass, and unified container sampling.

#### 🔗 Connection Management, Migration & Privacy

- **AI Smart Import and expanded third-party client migration**: Added a privacy-preserving **AI Smart Import** pipeline (local fast paths, redacted structural skeletons, and 100% local declarative decryption/mapping so credentials never leave the machine, with optional online format lookup and user-provided format docs). Added built-in importers for **Tabby, WinSCP, PuTTY, SuperPuTTY, Remote Desktop Manager (JSON), Royal TS, mRemoteNG, FileZilla, Cyberduck, Transmit, ZOC, and CSV**, upgraded Xshell directory-tree and RDP import, and added direct launch support for `.xsh`/`.xrdp` session files and `jms://` URIs.
- **Host List Privacy Mode**: Added a session-only presentation toggle (resets on restart) via eye icon buttons in the Active Sessions and Session Manager headers, the Session Manager tab toolbar, the Command Palette, and `Cmd+Shift+H` / `Ctrl+Shift+H`. Masks IPs, hostnames, usernames, ports, and jump-host routes across the Session Manager, Active Sessions (including hover tooltips), tab/window titles, Welcome recent connections, Command Palette, terminal target chips, SFTP headers, and Port Forwards while preserving human-readable custom aliases.
- **Connect Group and "Expand groups by default"**: Added **Connect Group** actions to open every connectable member of a host group at once (PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)) and added an **Expand groups by default** preference for the host list (PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)).
- **Multi-select batch actions, protocol badges, and OS icons**: Added multi-select mode and batch actions across both the Session Manager tab and sidebar; added compact connection protocol badges with a global visibility toggle; added 32 verified OS and distribution icons with third-party license notices.
- **Dedicated `.oxide` encrypted bundle icons and double-click import**: Added custom dark obsidian vault padlock icons for `.oxide` archives (with optically tuned 16/24/32px small sizes) across macOS (`UTExportedTypeDeclarations` + `.icns`), Windows (NSIS file association + `.ico` + Explorer icon refresh), Linux (Shared MIME XML + hicolor mimetype icons), and the in-app file manager. Double-clicking a `.oxide` archive now opens OxideTerm directly into the `.oxide` import dialog with the file preloaded, alongside new `.oxide` format documentation and an offline unpack example.

#### ⌨️ Terminal, SFTP & X11 Workflows

- **Fixed soft-wrapped URL and path detection in terminals**: Resolved wrapped URLs and file paths across soft-wrapped lines (including scrollback continuation context) with coherent per-line cache invalidation ([#941](https://github.com/AnalyseDeCircuit/oxideterm/issues/941)).
- **Opt-in `rz`/`trz` terminal drop fallback and ZMODEM `ZSkip` fix**: Added an opt-in **Terminal drag-and-drop fallback** setting (`Off` / `ZMODEM (rz)` / `trzsz (trz)`, default `Off`) under **Settings → Terminal → In-Band File Transfer**. When an SSH terminal working directory cannot be resolved, OxideTerm checks safety guards (alt-screen, mouse mode, password prompts, unfinished input, IME composition, active transfers), requests pane-local confirmation, submits fixed `rz`/`trz`, and supplies the dropped file directly on the matching handshake within a 10-second window without opening a second file picker. Also fixed ZMODEM uploads misreporting remotely skipped (`ZSkip`) files as completed ([#942](https://github.com/AnalyseDeCircuit/oxideterm/issues/942)).
- **Opt-in built-in interactive SFTP console**: Added an interactive SFTP console gated behind an opt-in **Settings → File Transfer** switch (off by default, hiding sidebar, toolbar, Session Manager, and Command Palette entry points when disabled), and fixed a re-entrant `TerminalPane` borrow panic during input broadcast.
- **Additional terminal and X11 enhancements**:
  - Click anywhere along a command block's gutter rail to collapse or expand long output;
  - Added opt-in **DEC Mode 2027** grapheme cluster width support and fixed wide-spacer selection;
  - Added an optional configurable cursor trail effect with animation guards;
  - Added choosing and remembering the session log directory (PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937));
  - Added searching and dispatching Quick Commands directly from the Command Palette with per-command send-Enter support;
  - Added macOS **XQuartz** detection, copyable install command guidance, and automatic launch on connect, and removed the outdated `xattr` quarantine workaround from the README.

#### 🎨 Visual Polish, Host Tools & Performance

- **Full-chrome in-app frosted glass and redesigned question cards**: Added an opt-in **In-App Frosted Glass** toggle with a linear `0–100%` opacity slider spanning the titlebar, tab strip, left/right activity rails and sidebars, detached window titlebars, split pane headers, terminal command/sync bars, overlays, and toasts; redesigned the AI `ask_user` interactive question card.
- **Unified Host Tools container sampling and layout fixes**: Unified container monitoring into a single sampler and removed the redundant standalone Docker tool (PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940)); made the right-sidebar server selector scrollable, switched Host Tools log dialogs to bidirectional scrollbars, and scaled table row heights with UI font tokens.
- **i18n compression and localized native updater states**: Deduplicated `oxideterm-i18n` key tables with per-locale lazy decompression to cut binary size and runtime memory, and localized native update installation states and messages.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @yma-het: Added Connect Group to open every member of a host group (PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)) and added the "Expand groups by default" host list option (PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)).
- @moro-s: Added choosing and remembering the session log directory (PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937)), and unified Host Tools container sampling while removing the standalone Docker tool (PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940)).

## 2.5.2

### 中文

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

### English

OxideTerm 2.5.2 introduces reusable SSH login credentials, External MCP open-terminal inspection and discovered-host connections, and deep idle and GPU offscreen memory reductions, alongside new SFTP workflow controls and cross-platform interaction and compatibility fixes.

#### 🔐 SSH Credentials, Terminal History & SFTP Workflow

- **Reusable SSH login credentials**: Added shared SSH login credentials that can be referenced across multiple SSH profiles and updated centrally, with full protection across encrypted imports/exports and Cloud Sync (PR [#907](https://github.com/AnalyseDeCircuit/oxideterm/pull/907)).
- **Resilient multi-key SSH agent authentication across agent stream disconnects**: Opened a fresh, timeout-bounded agent connection per sign request instead of reusing the identity-listing stream across keys so agents that close the socket/pipe after listing or refusing a key do not fail remaining identities; separated endpoint-open failures from per-key refusals and added redacted debug outcome logs (PR [#923](https://github.com/AnalyseDeCircuit/oxideterm/pull/923)).
- **Opt-in client-side SSH command history fallback without Shell Integration**: Added an opt-in toggle (off by default) under **Settings → Terminal → Command Bar** that records visibly echoed normal-screen SSH commands per host and offers insert-only inline autosuggestions when remote Shell Integration is absent (automatically yielding whenever Shell Integration is detected). Includes normal-screen-only gating, password/passphrase/PIN/OTP prompt suppression, visible screen-echo (`ECHO=0`) verification, leading-space exclusion, and full isolation from command marks, audit logs, and AI context ([#896](https://github.com/AnalyseDeCircuit/oxideterm/issues/896)).
- **Global "Auto-open SFTP on SSH connect" preference with per-connection override**: Added a global toggle under **Settings → File Transfer** (off by default) so SSH connections automatically open SFTP in your chosen surface (tab or primary sidebar); Connection Studio upgrades the per-connection setting to a 3-state override (Follow Global / On / Off) while staying fully compatible with existing profiles ([#912](https://github.com/AnalyseDeCircuit/oxideterm/issues/912)).
- **Optional automatic SFTP sidebar directory following for SSH terminals**: Added a "Follow terminal directory" toggle (off by default) in both the SFTP sidebar toolbar and **Settings → File Transfer**. When enabled, the embedded SFTP sidebar automatically follows directory updates reported by the bound SSH terminal via OSC 7 / Shell Integration (and active SSH pane switches on the same node) without stealing terminal keyboard focus, while suspending auto-follow during path/filter editing, dialogs, menus, drags, or when pinned to a different node, and leaving standalone SFTP tabs untouched ([#913](https://github.com/AnalyseDeCircuit/oxideterm/issues/913)).
- **SFTP synchronized browsing with per-bookmark sync toggle**: Added a Synchronized Browsing toggle to the dual-pane SFTP tab toolbar that mirrors relative ancestor/descendant navigation across Local and Remote panes (pausing cleanly and keeping the existing listing if the counterpart folder does not exist), and added a persistent per-bookmark "Synchronized browsing" switch in the bookmark dialog and popover that restores sync state when jumping to a bookmark ([#576](https://github.com/AnalyseDeCircuit/oxideterm/issues/576)).
- **Default project directory per SSH, Mosh, and Eternal Terminal profile**: Added an optional **Default project directory** field persisted across restarts, `.oxide` export/import, and Cloud Sync. SSH and ET execute the safely quoted `cd` in the login shell *before* any post-connect command so attaching to an existing `tmux` session leaves its working directory untouched, while Mosh starts `mosh-server` in that directory when available. Opening the remote IDE preselects the configured directory across all access modes (SFTP, Shell Commands, SSH Agent) while remaining manually overridable, and both Convert to IDE and SFTP fall back to it when live terminal cwd is unavailable ([#804](https://github.com/AnalyseDeCircuit/oxideterm/issues/804)).
- **Per-connection SSH companion tool toggles (SFTP / IDE / Port Forwarding / Drill-Down)**: Added four default-on switches under **SSH Options** in the SSH connection form (omitted when all defaults, with full `.oxide`, Cloud Sync, Public MCP, and Web support). Disabling a tool hides node-specific action entries across the Active Sessions tree, tab context menu, dashboard topology cards, and terminal CWD popover, grays out global commands and saved tunnel start buttons, and applies live on save without breaking in-flight SFTP transfers, dirty IDE buffers, saved `auto_start` preferences, jump-host chaining, Remote Desktop private tunnels, X11/Agent forwarding, or internal IDE/shell SFTP operations.
- **Fixed garbled CJK/non-ASCII commands in local Zsh history suggestions**: Added per-line Zsh metafy decoding (`0x83` escape un-XOR) when reading `~/.zsh_history` while preserving already-valid plain UTF-8 lines, eliminating garbled characters and replacement glyphs in local Zsh history popups.
- **Fixed ZMODEM (`sz`) file downloads hanging at 100% and failing with timeout**: Treated the optional trailing `"OO"` ("Over and Out") bytes in `finish_zmodem_receive` as a short bounded drain so completed `ZEOF` + `ZFIN` transfers commit cleanly even when the sender exits without sending `"OO"`; switched outgoing hex headers to plain ASCII `\r\n` (avoiding `0x8a` corruption over Windows ConPTY / UTF-8 bridges), and handled retried `ZEOF`, extra `ZPAD` prefixes, and PTY-expanded `\r\r\n` line endings ([#922](https://github.com/AnalyseDeCircuit/oxideterm/issues/922)).

#### 🤖 External MCP Control & AI/MCP Stability

- **Inspect open terminals and connect to discovered hosts via External MCP**: Within an explicit client scope, external coding agents can browse and borrow user-opened terminal panes, search retained output, and send approved input to transports with writer-side cancellation guards (local PTY, SSH, Telnet), as well as connect to discovered hosts through cancellable operations preserving provider auth, SSH ownership, and revocation lifecycles (PR [#910](https://github.com/AnalyseDeCircuit/oxideterm/pull/910)).
- **Fixed main-thread crash when connecting/refreshing/disconnecting local MCP servers on Windows**: Dispatched `DesktopMcp` `connect`, `refresh`, `disconnect`, and `remove` onto the Tokio runtime with non-panicking join-error handling, fixing `there is no reactor running` panics when manually managing stdio MCP servers from Settings ([#911](https://github.com/AnalyseDeCircuit/oxideterm/issues/911)).
- **Fixed AI sidebar caret staying after `@` / `/` / `#` on autocomplete acceptance**: Both keyboard (`Enter`/`Tab`) and mouse autocomplete acceptance now advance the composer IME caret to the UTF-16 end of the inserted token and refresh caret visibility ([#920](https://github.com/AnalyseDeCircuit/oxideterm/issues/920)).
- **Fixed crash when clicking Run on Knowledge Base Markdown code blocks**: Released the `WorkspaceApp` handle before updating `KnowledgeWorkspaceView::open_runbook_command` so reading `run_targets(cx)` no longer triggers a re-entrant GPUI entity borrow panic, and added an `AbortOnDrop` guard to runbook tasks so stopping or closing the drawer cancels the Tokio task and child process immediately ([#873](https://github.com/AnalyseDeCircuit/oxideterm/discussions/873)).

#### ⚡ Memory Optimization & Performance HUD

- **Redesigned terminal debug bubble as a collapsible performance HUD with deduplicated memory accounting**: Replaced the terminal corner debug overlay with a collapsible floating HUD bubble supporting one-click diagnostics snapshot copy, grouped live metrics for session backend (Local / SSH / Mosh / ET / Telnet / Serial / BLE / Container), render tier (Boost / Normal / Idle), frame breakdown (Snapshot / Layout / Paint / Cache hit rate), input latency, scrollback lines, I/O drain & parse/lock-wait diagnostics, and deduplicated terminal memory usage across grid storage, graphics/image caches, search, and command folding.
- **Substantial terminal, GPU offscreen, and idle memory reductions**:
  - Explicitly release GPU atlas render caches on pane close and shrink terminal scrollback outer slot capacity on purge/limit reduction; keep uncompressed bundled fonts borrowed from read-only rodata; defer audit recording workers, command-history SQLite threads, and HTTP client initialization; tighten VTE buffers.
  - Split and immediately release GPUI Metal/wgpu offscreen filter and path textures so backdrop-only blurs (toasts/modals) allocate zero group textures and clean frames release offscreen targets instead of holding them indefinitely; lowered initial instance buffers from `2 MiB` to `256 KiB` with automatic shrinking after 4 quiet frames and bounded idle pooling.
  - Switched `oxideterm-i18n` to compile-time sorted static tables (0 B runtime heap); deferred 7.5 MB `MapleMono` decompression until the first terminal opens; persisted a 24-hour cooldown for automatic update checks so restarts within 24h do not wake TLS/root-CA stacks at 8s; lazy-started the Public MCP HTTP listener and delivery tasks when zero enabled clients exist; parked RAG idle cleanup until first access, released all three `BackgroundPreview` caches when leaving Appearance settings, and fixed a close/reap lock race so the audit recording ticker parks immediately when all sinks close.

#### 🖼️ Backgrounds, UI Polish & Linux LoongArch64 Compatibility

- **Fixed 4K background images (including static WebP) failing to load**: Lowered single-frame static WebP working-memory reservation from 12× to 4×, released decode/resize leases prior to blur, and scaled decode targets to the active cache byte limit so 4K stills load reliably within the 192 MiB budget.
- **Switched LoongArch64 packages to a Deepin 25 `crimson` (glibc 2.38) baseline**: Eliminated `GLIBC_2.39` `pidfd` symbol bindings and `libglib2.0-0t64` / `libasound2t64` dependency mismatches across Deepin 25 and Debian 13/Forky, and extended glibc 2.38 verification to all shipped CLI and update helper ELFs.
- **Fixed Browse key-file button appearing unresponsive on minimal Linux WMs (e.g. Fedora + i3)**: Extended `xdg-desktop-portal` fallback detection to cover missing `FileChooser` interfaces/backends (`UnknownMethod`, `UnknownInterface`, `UnknownObject`, `PortalError::NotFound`, `NoResponse`, and missing D-Bus addresses); replaced the unsupported `--ok-label` flag on `zenity --file-selection` with `--title` and continued across fallback pickers (`kdialog`, `yad`) on non-cancel failures; surfaced file-picker errors inline in the Connection Studio form instead of silently dropping them (and wired standalone SFTP secondary key/cert browse results) ([#917](https://github.com/AnalyseDeCircuit/oxideterm/issues/917)).
- **Dashboard topology canvas & UI polish**: Upgraded topology edges to 4-way smart anchor routing (top/bottom/left/right card handles with vertical and horizontal Bezier tangents), redesigned host cards with cleaner hierarchy, compact action strips, and rounded top status accents, and added on-demand soft wire pulse dots for focused/hovered nodes and active port forwards (zero idle repaints); cleaned up dashboard connection menus and standalone SFTP lifecycles; removed redundant background/accent description subtitles from application theme pickers and previews; reorganized the Settings → Appearance Theme and Background cards (preview on top, compact single-row light/dark preset toggle, inline icon-button theme actions, high-frequency background sliders promoted above collapsible Layout & Performance limits, and a true 4-column gallery with a 2-row compact preview, active-wallpaper surfacing when collapsed, a full-width Show all / Show less footer bar, and expanded All / Built-in / Custom filtering while preserving thumbnail badges).
- **Fixed native file dialogs defaulting to English across macOS, Linux, and Windows**: Declared all 11 supported languages in macOS `Info.plist` (`CFBundleLocalizations` + `CFBundleAllowMixedLocalizations`) so AppKit open/save panels and native menus follow the macOS system language; removed hardcoded English `"Open File"` / `"Open Folder"` / `"Save File"` titles from Linux portal and fallback pickers; replaced the hardcoded `"All files"` filter label in Windows save dialogs with neutral `"*.*"`.
- **Fixed `Ctrl+W` and rebound Close Tab shortcuts not closing terminal tabs on Windows/Linux**: Updated `app.closeTab` to `TerminalBehavior::Always` (consistent with `Ctrl+T` / `Ctrl+N` / `Ctrl+K`) and stopped action propagation on `CloseTab` to prevent double-closing ([#919](https://github.com/AnalyseDeCircuit/oxideterm/issues/919)).
- **Fixed overlapping Settings search result rows and mouse pass-through on left-sidebar SFTP context menus**: Added `flex_shrink_0()` to shared `entity_list_row` rows so multi-line search results inside scrollable lists no longer compress to `min_h` and collide vertically; moved the full-viewport SFTP context/bookmark menu backdrop into the same `deferred(anchored(...))` popover layer and added `.occlude()` to `overlay_content_boundary` and `context_menu_pointer_event_boundary` so pointer hover, scroll, and clicks cannot pass through embedded sidebar menus to sibling panes such as the terminal.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: Added reusable SSH login credentials (PR [#907](https://github.com/AnalyseDeCircuit/oxideterm/pull/907)) and External MCP open-terminal inspection and discovered-host connections (PR [#910](https://github.com/AnalyseDeCircuit/oxideterm/pull/910)).
- @Forest-Isle: Improved multi-key SSH agent authentication recovery when an agent closes its stream between requests (PR [#923](https://github.com/AnalyseDeCircuit/oxideterm/pull/923)).

## 2.5.1

### 中文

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

### English

OxideTerm 2.5.1 is a substantial update introducing full Eternal Terminal (ET) support alongside everyday Container and Kubernetes operations, smoother updates and Cloud Sync, Linux compatibility, power efficiency, and core stability. This release adds native Eternal Terminal persistent sessions and tunneling, Kubernetes namespaces, live logs, file transfers, ephemeral debug containers, and native Pod port forwarding, plus an official AtomGit update mirror, an in-app version history viewer, guided Cloud Sync setup, upgraded AI conversation compaction, and one-click shell code execution in Knowledge Base previews. On Linux, it adds official LoongArch64 (New World) and RISC-V 64 release packages (`.deb`, `.rpm`, and portable `.tar.gz`), introduces Safe Render Mode (explicit Vulkan/OpenGL/Software and Wayland/X11 controls), lowers the glibc baseline to 2.31, and fixes duplicate titlebars on DDE and other server-decorated desktops. It also ships Offline Mode and local plugin archive import, a default hybrid dual-slot local credential vault, event-driven idle and background throttling improvements, redacted local flight-recorder diagnostics, on-demand remote agent plugin distribution with slimmer release binaries, an upgraded `russh 0.66.1` SSH stack, and targeted fixes for SSH timeouts and reconnects, VNC compatibility, Windows MCP launches, and startup stalls.

#### 🔌 Eternal Terminal (ET) Support

- **SSH-bootstrapped persistent encrypted sessions**: Added native Eternal Terminal transport and session management (powered on-demand by the marketplace `et` plugin across all 8 desktop targets including LoongArch64 and RISC-V 64). Bootstraps `etterminal` over SSH with credentials passed strictly on stdin, uses libsodium-compatible SecretBox encryption with classic v6 handshakes and authenticated epoch resets, and automatically reconnects with sequence-numbered catchup replay across network drops, roaming, or sleep/wake.
- **Built-in TCP and Unix socket tunneling**: Supports local TCP, reverse TCP, and Unix domain socket forwarding (including IPv6 endpoints and half-close preservation) that survive session reconnects.
- **Full workspace & tooling integration**: Added a dedicated Eternal Terminal profile form in Connection Studio, full integration with terminal panes, Quick Commands, triggers, encrypted `.oxide` import/export, Cloud Sync (including credentials and tombstones), CLI & `et://` URI launches, and AI / Public MCP tools.

#### 🐳 Container and Kubernetes Workflows

- **Kubernetes namespaces, live logs, and container file browsing**: Added a namespace selector (including All Namespaces) to the container surface, read-only live container/Pod log streaming, and Container/Pod file browsing and transfers powered by the SFTP workspace.
- **Ephemeral debug containers, Pod port forwarding, and expanded runtime discovery**: Added Kubernetes ephemeral debug container launches and window-owned native Pod TCP port forwarding with inline copyable endpoints; added exec user/working-directory options and one-click Start for stopped Docker/Podman containers, plus broader automatic discovery for Rancher Desktop, Lima, Podman Machine, Colima, and Windows named pipes.

#### ☁️ Cloud Sync, App Updates, and Tab Navigation

- **AtomGit mirror download source and update controls**: Added an update download source selector in **Settings → Help & Updates** to switch between GitHub and the official AtomGit mirror (both verified with Minisign signatures and SHA-256), alongside an auto-check toggle, skip-version support, streaming verification, and macOS install-directory writability checks.
- **In-app version history viewer**: Added a Version History dialog in **Settings → Help & Updates** to browse paginated Markdown release notes across GitHub and AtomGit release sources.
- **Guided Cloud Sync setup and file-backed rollback backups**: Added guided setup for Cloud Sync, bulk conflict resolution actions, and file-backed local rollback backups for safer onboarding and multi-device recovery.
- **Stop tab cycling at first and last tab**: Added a setting under **Settings → General → Window Behavior** to disable wrapping around when cycling past the first or last tab (PR [#894](https://github.com/AnalyseDeCircuit/oxideterm/pull/894)).

#### 🤖 AI Compaction, Transcript Tools, and MCP Compatibility

- **Progressive context compaction with configurable policy**: Upgraded the AI compaction pipeline with a new **Context Compaction** section under **Settings → AI**, allowing users to toggle auto-compaction, tune the context-window threshold, and enable progressive pruning of older large tool outputs while preserving summaries, evidence, and recent tool turns; supports in-turn auto-compaction recovery with inline compacted/pruned indicators and a one-click **View Summary** action.
- **Compacted transcript recall and cross-conversation messaging**: Added three built-in AI tools — `read_conversation_transcript` (search/paginate pre-compaction source messages in the current chat), `read_other_conversation` (list, search, and read other conversations), and `send_conversation_message` (enqueue a turn or leave a cross-conversation note in an existing or newly created chat) — complete with source-conversation/note badges in the transcript UI and granular toggles in the AI tool policy settings.
- **Run shell code blocks directly from Knowledge Base previews**: Added a **Run** button next to Copy on shell code blocks in Knowledge Base Markdown previews; clicking it opens a collapsible runner drawer where you can pick Local Shell, a connected SSH node, or a saved SSH host to capture stdout/stderr and exit codes (with cancellation) or hand off to an interactive terminal tab ([#873](https://github.com/AnalyseDeCircuit/oxideterm/discussions/873)).
- **Fixed Windows stdio MCP server launches**: Resolved Windows `PATHEXT` executables (such as `.cmd` and `.bat`) and preserved base environment variables for stdio MCP and ACP subprocesses, fixing local `npx` and script-backed MCP servers on Windows ([#898](https://github.com/AnalyseDeCircuit/oxideterm/issues/898)).

#### 🖥️ Remote Desktop, SSH, and Terminal Fixes

- **Per-connection VNC Extended Clipboard toggle and preserved failure state**: Added a per-connection option to disable VNC Extended Clipboard for compatibility with older or incompatible servers; fixed trailing `Disconnected` events overwriting earlier remote desktop connection errors, hid pending capability indicators while inactive, and added failure logging ([#897](https://github.com/AnalyseDeCircuit/oxideterm/issues/897)).
- **Bounded SSH auth/tunnel timeouts and cancelling connecting nodes**: Applied network timeouts across RSA algorithm negotiation, public-key/certificate/agent auth, chained keyboard-interactive startup (paused during interactive signer approval), and jump-host `direct-tcpip` opens; exposed Disconnect on connecting SSH nodes in Active Sessions to cancel queued attempts and prevent `CHAIN_LOCK_BUSY` stalls ([#851](https://github.com/AnalyseDeCircuit/oxideterm/issues/851)).
- **SSH post-connect commands on reconnect and invalid RSA host key reporting**: Fixed automatic and manual SSH terminal reconnects skipping configured post-connect commands ([#895](https://github.com/AnalyseDeCircuit/oxideterm/issues/895)); reported invalid server RSA host key lengths directly instead of misreporting `Wrong server signature` ([#900](https://github.com/AnalyseDeCircuit/oxideterm/issues/900)).
- **Upgraded SSH stack to `russh 0.66.1` (security fixes & post-quantum algorithms)**: Pulls in upstream certificate role enforcement (`GHSA-x27v-4rm5-89m6`) and agent lock/unlock throttling (`GHSA-x28r-6p66-v6mv`), per-direction cipher negotiation, `ssh-mldsa44-ed25519` / `ssh-mldsa87-p384` post-quantum hybrid host keys, and opt-in RFC 10042 `mlkem768nistp256-sha256` / `mlkem1024nistp384-sha384` key exchange exposed in Connection Studio's SSH Algorithms editor and `diagnose` capability report.
- **Opt-in `ssh-dss` (DSA) support for legacy switches**: Added `ssh-dss` host key verification and direct OpenSSH DSA private-key authentication in Legacy SSH Compatibility Mode and explicit algorithm selection while keeping default offers unchanged, improving compatibility with older network switches and appliances.
- **Repair Xshell-exported Ed25519 private keys on managed-key import**: Automatically detect, validate, and normalize unencrypted OpenSSH Ed25519 private keys exported by Xshell (which omit the empty comment field) during managed SSH key import (PR [#906](https://github.com/AnalyseDeCircuit/oxideterm/pull/906)).
- **Fixed remote Bash integration breaking Debian/GDM POSIX `/bin/sh` logins**: Bumped remote shell integration to v8, guarded the Bash startup reference in `~/.profile` with `BASH_VERSION`, split `bash.sh` into a strictly POSIX `/bin/sh`-parseable guard plus `bash-hooks.bash`, and ensured upgrades also rewrite legacy unguarded blocks left in `~/.profile` so `dash` / `/etc/gdm3/Xsession` never hits Bash array syntax errors ([#904](https://github.com/AnalyseDeCircuit/oxideterm/issues/904)).
- **Clear stale terminal selection highlights on overwritten text**: Automatically drop terminal selection highlights when output overwrites, combines, or re-wraps text inside the selection while preserving style-only repaints and untouched rows (PR [#902](https://github.com/AnalyseDeCircuit/oxideterm/pull/902)).
- **Off-thread local shell discovery at startup**: Moved local shell discovery off the UI startup thread and bounded WSL probes to prevent startup freezes on Windows and WSL systems ([#899](https://github.com/AnalyseDeCircuit/oxideterm/issues/899)).

#### 🐧 Linux Compatibility, Safe Rendering, and Power Efficiency

- **Official Linux LoongArch64 (New World) and RISC-V 64 release packages & marketplace plugins**: Added `loongarch64-unknown-linux-gnu` and `riscv64gc-unknown-linux-gnu` release builds shipping `.deb`, `.rpm`, and portable `.tar.gz` packages (with serial port support) alongside `x86_64` and `aarch64`; updated the plugin marketplace to publish native LoongArch64 and RISC-V 64 packages for RDP / VNC / SPICE / Mosh / ET, MQTT, SQLite / Certificate / Binary previews, Tailscale / Ansible host sources, Workspace Dashboard, and all 9 ACP agent plugins.
- **Opt-in openEuler Guomi SSH suite (SM2 / SM3 / SM4)**: Added native ShangMi SSH support (`sm2-sm3` KEX, `sm2` host and user public-key auth, `sm4-ctr` / `sm4-cbc` ciphers, `hmac-sm3` / `hmac-sm3-etm@openssh.com` MACs, `id_sm2` discovery, and OpenSSH / PKCS#8 / SEC1 PEM key decoding) with a Guomi suite switch alongside Legacy SSH Compatibility Mode under SSH Options in Connection Studio while keeping default offers unchanged.
- **Safe Render Mode, graphics/display controls, and glibc 2.31 baseline**: Added `--safe-render`, `--gpu-backend` (`auto` / `vulkan` / `opengl` / `software`), and `--display-protocol` (`auto` / `wayland` / `x11`) CLI flags and matching environment variables, Linux-only Graphics Backend and Display Protocol selectors under **Settings → Appearance**, and a `.desktop` right-click action ("Launch in Safe Render Mode (OpenGL / X11)") to recover from black screens or startup crashes on domestic GPUs and problematic compositors; relaxed Linux package dependencies, lowered the glibc baseline to 2.31 (broadening compatibility with UOS, Kylin, and LTS distros), and replaced `ring` with `aws-lc-rs`.
- **Offline Mode, local plugin archive import, and cross-platform theme export**: Added an Offline Mode toggle under **Settings → General** (plus `--offline` and `OXIDETERM_OFFLINE=1` startup overrides) to block update checks, version history, and online plugin marketplace requests without affecting local or intranet connections; added local `.zip` / `.tar.gz` / `.tgz` plugin archive inspection and confirmation in Plugin Manager; added cross-platform JSON export for custom and built-in themes under **Settings → Appearance**.
- **Linux file-picker and CJK UI font fallbacks**: Automatically fell back sequentially to `zenity`, `kdialog`, and `yad` when `xdg-desktop-portal` is missing or unavailable on Linux (while respecting user cancellation); expanded GPUI and default Linux UI font fallback stacks with `Liberation Sans`, `Noto Sans CJK SC`, `Source Han Sans CN / SC`, `WenQuanYi Micro Hei / Zen Hei`, and `Droid Sans Fallback`.
- **Fixed AppImage `libstdc++` and host GPU library conflicts on newer Linux distros**: Excluded `libstdc++`, `libgcc_s`, and host GPU/display libraries (Vulkan, Mesa/OpenGL/EGL, DRM, Wayland, X11, `libxkbcommon`) from AppImage `usr/lib` bundling with post-package verification, fixing `No GPU adapters found` crashes on newer distributions such as Ubuntu 26.04 where host Vulkan ICDs require newer `GLIBCXX_*` symbols ([#908](https://github.com/AnalyseDeCircuit/oxideterm/issues/908)).
- **Fixed double titlebars on DDE and server-decorated Linux desktops**: Automatically suppressed client-side titlebar chrome and duplicate caption buttons on Linux when the window manager or Wayland compositor provides server-side decorations (such as Deepin/UOS DDE, XFCE, or SSD Wayland compositors), and refreshed the window immediately on asynchronous decoration mode changes.
- **Default hybrid dual-slot local credential vault**: Added a hybrid dual-slot encrypted local credential vault as the default credential store (under `security/`) and pruned stale audit lock files for reliable storage even on desktops without a system keyring.
- **Event-driven idle wakeups, background throttling, and cursor blink pause**: Replaced fixed polling loops for terminal CWD updates, native plugin delivery, and SSH latency/health probes with event-driven wakeups and demand-driven timers; paused background monitor/Host Tools sampling across platforms when hidden, occluded, minimized, or locked (with 3x throttling while unfocused); stopped 500ms cursor/caret blink redraws whenever the window is unfocused, hidden, or locked.

#### 🩺 Diagnostics Logging and Binary Size

- **Redacted local logging, flight recorder, and end-to-end spans**: Upgraded `oxideterm-native.log` with local millisecond timestamps, complete non-sensitive runtime environment headers, global line-buffered credential redaction, and an always-on 256-entry in-memory flight recorder that flushes pre-failure breadcrumbs on panic, Debug toggle, or opening the logs folder; bridged remote desktop and native plugin helper `stderr` and added correlation spans and detailed error chains across SSH, terminal, SFTP, forwarding, remote desktop, AI, and container crates (all logs remain strictly local with zero telemetry).
- **Smaller release binaries**: Enabled size optimization for cold dependencies and restored dependency-level `codegen-units = 1` while keeping terminal emulation, rendering, and async runtime hot paths at `-O3`, significantly reducing release binary and installer sizes.
- **On-demand remote agent plugin distribution**: Desktop packages no longer bundle Linux `oxideterm-agent` binaries; instead, remote agents are distributed as non-executed `manifest-only` plugin packages (verified as Linux ELF with SHA-256 at install and prior to SSH upload), further slimming installers and allowing independent agent updates.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @yma-het: Added a setting to stop tab cycling at the first and last tab (PR [#894](https://github.com/AnalyseDeCircuit/oxideterm/pull/894)) and fixed stale terminal selection highlights when output overwrites selected text (PR [#902](https://github.com/AnalyseDeCircuit/oxideterm/pull/902)).
- @closehandle: Repaired Xshell-exported unencrypted OpenSSH Ed25519 private keys on managed SSH key import (PR [#906](https://github.com/AnalyseDeCircuit/oxideterm/pull/906)).

## 2.5.0

### 中文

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

### English

OxideTerm 2.5.0 introduces SPICE remote desktop support alongside major RDP and VNC upgrades, adds plugin-driven dynamic host discovery, direct Docker/Podman/Kubernetes container terminals, and nerdctl support, expands IDE and terminal workflows, and adds Public MCP approval suspension and remote desktop gestures.

#### ⚠️ Upgrade Notes

- **Update installed RDP and VNC plugins**: This release updates the remote desktop helper protocol and capability set. After upgrading from 2.4.2 or earlier, open **Plugin Manager → Marketplace** and update **RDP** to `0.3.0` or later (latest `0.3.5`) and **VNC** to `0.2.0` or later (latest `0.2.4`). Older plugin versions (RDP `<= 0.2.1`, VNC `<= 0.1.1`) only support OxideTerm `<= 2.4.2` and are flagged as incompatible on startup.
- **Install the SPICE plugin on demand**: To connect to QEMU/KVM or Proxmox SPICE consoles, install the **SPICE** plugin (`0.1.6` or later) from the Plugin Marketplace.

#### 🖥️ Remote Desktop and Audio

- **SPICE connections and `.vv` import**: Added full SPICE connection forms, native session viewer UI, CLI integration, and 11-locale translations. Paired with the SPICE plugin (`0.1.6+`), it supports direct TCP, TLS certificate verification, HTTP proxy, SSH jump hosts, and importing virt-viewer / Proxmox `.vv` files.
- **SPICE shared folders, virtual USB CD-ROM, file upload, and bidirectional audio**: Supports WebDAV local folder sharing, runtime ISO mounting via virtual USB CD-ROM, file upload to guests, layout-origin multi-display cursor mapping, audio playback, and microphone capture.
- **Cross-platform relative pointer capture (Pointer Lock)**: Locks the local pointer and paces relative motion deltas when the remote session enters relative mouse mode, automatically releasing the pointer and held buttons on `Escape`, window blur, or disconnect. (Informed by PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891))
- **Stretch to fill, native cursor, and surface translucency**: Added **Stretch to fill** (scales local presentation with matching pointer coordinate mapping without changing remote resolution) and **Use native cursor** (renders only the OS cursor without overlaying the remote cursor) in the viewer menu; fixed inconsistent system cursor hiding across macOS, Windows, and Linux, and added background translucency to the remote desktop toolbar. (Informed by PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891))
- **macOS AirPods audio routing coordination**: Coordinated remote desktop helper audio playback through the desktop host's routing arbiter, default-output switching, and Now Playing state for smoother AirPods switching and audio quality on macOS.
- **RDP writable shared folders and `.rdp` launch options**: Added writable shared folder support, `.rdp` file import, and remote program/working directory launch options for RDP profiles.
- **VNC routing options and frame pipeline optimization**: Added VNC route and color depth options, and optimized single-pass binary frame encoding and host frame queues across RDP, VNC, and SPICE for faster resize recovery and cleaner toast feedback.

#### 🐳 Containers and Dynamic Host Discovery

- **Direct container terminals (Docker, Podman, Kubernetes)**: Open interactive terminals directly into Docker, Podman, and Kubernetes containers without manually attaching from a host shell, with hardened launch identity, cancellation, proxy routing, and stream error handling. (PR [#879](https://github.com/AnalyseDeCircuit/oxideterm/pull/879))
- **`nerdctl` support in Host Tools**: Added `nerdctl` detection, container stats, lifecycle actions, optional command probing, and explicit rejection of unsupported TLS endpoints. (PR [#884](https://github.com/AnalyseDeCircuit/oxideterm/pull/884))
- **Plugin-driven dynamic host discovery**: Integrated discovery providers into the session tree and command palette with source-grouped entries and direct session launch. (PR [#872](https://github.com/AnalyseDeCircuit/oxideterm/pull/872))
- **In-place reconnect for discovered sessions**: Reopening or reconnecting a discovered terminal now restores it in the original pane while preserving broadcast and trigger bindings. (PR [#885](https://github.com/AnalyseDeCircuit/oxideterm/pull/885))

#### 🔌 Connection Migration and Cloud Sync

- **MobaXterm `.mobaconf` import with saved passwords**: Third-party import now supports `.mobaconf` and `MobaXterm.ini`, importing saved credentials into secure local storage.
- **Secret-free OpenSSH `ssh_config` export**: Export saved SSH connections to a standalone OpenSSH config file without writing passwords or private keys, ready to use with `ssh -F`.
- **Field-level Cloud Sync preview diffs**: Cloud Sync previews now display field-level diffs for Remote Desktop and Container configurations before applying changes.
- **Cloud Sync reliability fixes**: Added the missing `User-Agent` header for GitHub sync, preserved stored secrets when blurring an empty secret field, avoided re-entrant portal reads in confirmation dialogs, and localized decryption errors. (GitHub sync fix: PR [#888](https://github.com/AnalyseDeCircuit/oxideterm/pull/888))

#### 📝 IDE Workspace

- **Unified single-file upload and download**: Upload or download individual files directly from the IDE tree across SFTP, pure-shell, and Agent backends while keeping open buffers intact if a transfer refresh fails. (PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))
- **One-click terminal-to-IDE conversion**: Convert an active terminal session directly into an IDE workspace rooted at its directory. (PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))
- **Quick open by name or path**: Press `Cmd+P` / `Ctrl+P` in the IDE to search and open files by filename or relative path. (PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))
- **Multi-cursor editing and initial highlight fix**: Added multi-cursor editing in the native editor, fixed missing syntax highlighting on initial IDE tab activation, and matched layout-produced symbols in modified editor shortcuts. (PR [#877](https://github.com/AnalyseDeCircuit/oxideterm/pull/877), PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))

#### ⚡ Terminal Experience and Performance

- **Clipboard image upload over SFTP**: Pasting an image from the clipboard into an SSH terminal uploads it via SFTP and inserts the remote file path.
- **Line-by-line terminal paste**: Added a line-by-line send mode to the paste dialog and focused the Paste button by default for fast keyboard confirmation. (PR [#876](https://github.com/AnalyseDeCircuit/oxideterm/pull/876))
- **Faster terminal parsing and rendering**: Accelerated UTF-8/ANSI parsing and direct history packing, merged wide-Han text runs, and eliminated per-cell `TextRun` clones during paint.
- **10,000-line default scrollback**: Raised the default terminal scrollback buffer to 10,000 lines and expanded the configurable upper bound.
- **Full command output copy without 400-line truncation**: Removed the hardcoded 400-line / 24,000-byte cap from the Copy command output button so it copies the full command output retained in the terminal's configured scrollback ([#892](https://github.com/AnalyseDeCircuit/oxideterm/issues/892)).
- **Visual bell and UI polish**: Rendered a soft-flash visual bell above the terminal surface, added smooth terminal scrolling and staggered disclosure motion, and stabilized the tab close strip.

**OxideTerm 2.5.0 benchmark:** each workload processes **16 MiB**, with **1 warm-up and 3 measured runs**. The table reports the median elapsed time and median throughput. Run time: **2026-12-02 08:49:04 UTC**.

| Workload | Median elapsed time (ms) | Median throughput (MiB/s) |
| --- | ---: | ---: |
| Plain text (`plain`) | 68.854 | 232.375 |
| ANSI (`ansi`) | 97.616 | 163.908 |
| Unicode (`unicode`) | 114.149 | 140.168 |
| Long CSI (`long-csi`) | 86.144 | 185.736 |

The chart places these results alongside the previously recorded benchmarks, with 2.5.0 highlighted in deep blue. These measurements cover process-to-PTY throughput, not frame rate or GPU presentation.

![OxideTerm terminal throughput comparison through 2.5.0](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.5.0-comparison.png)

#### 🤖 AI and Public MCP

- **Public MCP approval suspension**: High-risk calls from external MCP clients now suspend while awaiting interactive desktop approval before execution.
- **Public MCP remote desktop frames and gestures**: External MCP clients can open saved remote desktops, capture frames, and send mouse/keyboard gestures with immediate local input takeover.
- **AI image lightbox and collapsible messages**: Added an image lightbox viewer and inline collapse/expand toggles for user messages in the AI sidebar, and fixed image corner clipping.

#### 🛠️ Fixes, Documentation, and Packaging

- **SSH and non-POSIX shell fixes**: Upgraded bundled `russh` to `0.65.4`, fixed Fish and other non-POSIX login shells across probes, sampling, and Host Tools, and added `ETXTBSY` retry on plugin process spawn.
- **Input, copy, and scroll fixes**: Prevented explicit `terminal.copy` bindings from falling back to Smart Copy `Ctrl+C`, fixed copying revealed secret inputs so plaintext is copied instead of mask bullets, deferred Windows modifier reset on `WM_ACTIVATE`, chained nested vertical scroll events at bounds in Settings, and allowed concurrent audit writers to finish database initialization.
- **Bilingual user and development documentation**: Rebuilt and expanded bilingual user and development guides, added a dedicated AI & MCP guide, translated all 25 development docs to Simplified Chinese, and audited all 48 bilingual Mermaid architecture diagram pairs.
- **Installer size and build improvements**: Excluded duplicate and mobile icon assets from desktop packages, optimized non-hot-path heavy crates for smaller binaries, and moved macOS x64 packaging to cross-compilation on `macos-15`.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: plugin-driven dynamic host discovery and in-place reconnect, IDE unified single-file transfer / terminal-to-IDE / quick open / multi-cursor editing, IDE initial syntax highlight fix, and line-by-line terminal paste (PR [#872](https://github.com/AnalyseDeCircuit/oxideterm/pull/872), PR [#876](https://github.com/AnalyseDeCircuit/oxideterm/pull/876), PR [#877](https://github.com/AnalyseDeCircuit/oxideterm/pull/877), PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878), PR [#885](https://github.com/AnalyseDeCircuit/oxideterm/pull/885)).
- @allegrox: direct container terminals for Docker, Podman, and Kubernetes (PR [#879](https://github.com/AnalyseDeCircuit/oxideterm/pull/879)).
- @moro-s: `nerdctl` support in Host Tools, plus relative pointer capture, stretch-to-fill, native cursor, microphone audio capture, and SPICE plugin improvements (PR [#884](https://github.com/AnalyseDeCircuit/oxideterm/pull/884), PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891)).
- @yma-het: fix missing `User-Agent` header in GitHub Cloud Sync (PR [#888](https://github.com/AnalyseDeCircuit/oxideterm/pull/888)).

## 2.4.2

### 中文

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

### English

OxideTerm 2.4.2 adds container management (Docker, Podman, WSL) and a Redis tool to Host Tools, strengthens weak-network SSH keepalive and legacy appliance compatibility, introduces AI Auto safety mode and local-path large file transfers in Public MCP, and refines the multiline command bar, terminal link menu, tab menus, and connection forms.

#### 🐳 Host Tools and Monitoring

- **Container management and Redis tool**: Host Tools now includes unified container management with detection across Docker, Podman, and WSL container engines covering containers, images, volumes, networks, and pods, along with lifecycle actions, log following, exec/attach, structured image run, pull/push/build/search, and disk usage. A new Redis tool provides endpoint discovery, per-database key trees with search and TTL filtering, text and JSON value views, rename, TTL editing, and an inline editor that verifies values before writing while keeping passwords and values on stdin rather than argv or logs. (PR [#854](https://github.com/AnalyseDeCircuit/oxideterm/pull/854))
- **Non-POSIX remote shell compatibility**: Unix Host Tools probes and action scripts now run via `/bin/sh -c`, fixing parse failures on hosts whose default login shell is non-POSIX such as Fish.

#### 🔌 Connections, SSH, and SFTP

- **Weak-network resilience and per-connection keepalive**: SSH liveness checks now use peer-confirmed global requests alongside OS-level `TCP_KEEPALIVE`, wider weak-network and RTT-adaptive probe budgets, and coalesced probes on system wake and network interface changes. Connection forms expose per-connection keepalive interval and retry limits, and SSH config import preserves `ServerAliveInterval`, `ServerAliveCountMax`, and `Compression`.
- **Legacy SSH compatibility**: Legacy mode now prefers fixed-group KEX (`group14-sha1` / `group1-sha1`) ahead of dynamic DH-GEX to avoid 1024-bit prime rejections on older appliances, adds `3des-cbc`, relaxes explicit `diffie-hellman-group-exchange-sha256` group bounds, uses RFC 4254 2 MiB windows / 32 KiB max packet size in legacy mode, and tries `ssh-rsa` first when servers omit RFC 8308 `server-sig-algs`.
- **Connection forms and Session Manager**: Redesigned connection studio forms with responsive summary navigation, split endpoint fields (user / host / port), a three-column terminal options grid, and unified disclosure layout for standalone SFTP. Fixed Session Manager search so matches inside collapsed groups are revealed in Tree view, and included target endpoint and protocol in proxy TCP dial errors. (Search fix: PR [#861](https://github.com/AnalyseDeCircuit/oxideterm/pull/861))
- **SFTP interaction fixes**: Prevented re-entrant view update panics when focusing or dragging SFTP filter, path, or dialog inputs; focused the remote path prompt for quick SCP downloads; and stopped path-bar padding clicks from resetting active path edits.

#### 🤖 AI and MCP

- **AI Auto safety mode**: Added Auto safety mode, fast-pathing known read-only shell commands while routing grey-area execute, write, and interactive tool calls through a cache-isolated, fail-closed classifier. Tool settings now act as explicit enable/disable switches, and Bypass skips approval for all enabled non-credential tools.
- **Public MCP local-path large file and directory transfers**: `transfers_start` now accepts an optional absolute `local_path` for both uploads and downloads, streaming arbitrarily large files and directories (using streaming tar pack/unpack with recursive SFTP fallback) without hitting MCP JSON-RPC or 64 MiB artifact limits while preserving SFTP root/symlink boundaries and approval checks.

#### ⚡ Terminal, Tabs, and UI

- **Auto-expanding multiline command bar**: Inserting, appending, or pasting multiline commands into the compact command bar—or pressing `Shift+Enter` there—now promotes automatically to the multiline command editor with all lines intact for editing before send.
- **Open link from terminal context menu**: Right-clicking a URL or openable path in terminal output now offers an Open link action.
- **Tabs and detached windows**: Added Edit connection to the tab context menu and grouped tab merge actions into cascading submenus. Detached windows now route shared IME text-editing shortcuts, delete/navigation keys, settings input handling, and blur/drag cleanup consistently with the main window.
- **Appearance, plugins, and platform foundations**: Added surface opacity control for background media and unified translucent surface scrims across tabs, sidebars, and terminal. Aligned Cloud Sync card headers with Settings cards and flattened the Knowledge Base source/preview switcher into icon buttons. Language plugins can now provide SHA-256-verified dark and light custom SVG file icons ahead of built-in icons. Extracted the shared `oxideterm-gpui-shell` layer, established `wasm32` browser-preview foundations, and improved native release build speed and installer compression.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @idxdy: container management (Docker, Podman, WSL) and Redis tools in Host Tools (PR [#854](https://github.com/AnalyseDeCircuit/oxideterm/pull/854)).
- @heinhtetag-dev: reveal Session Manager search matches inside collapsed groups (PR [#861](https://github.com/AnalyseDeCircuit/oxideterm/pull/861)).

## 2.4.1

### 中文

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

### English

OxideTerm 2.4.1 rebuilds the new-connection form, improves AI multi-turn tool calls and prompt caching, and adds multi-select batch removal in Active Sessions and the session manager sidebar.

#### 🔌 Connections and Session Manager

- **Rebuilt new-connection form**: A protocol rail at the top with single-open category drawers, basic fields aligned as name/group and host/port/user rows, and test actions and feedback in a footer. Tunnel, SFTP, and FTP forms share the layout, and the SSH tunnel form is redesigned with the connection modal axes swapped. SSH and BLE progress shows on a staged signal track, SSH algorithms are edited on a dedicated page, and standalone SFTP endpoints and routes are grouped in the form.
- **Batch add and jump hosts**: The batch add modal is redesigned, batch previews stay local, and jump-host editing is easier. Forms no longer truncate in any language.
- **Multi-select batch removal**: Active Sessions and the session manager sidebar support click, Ctrl-toggle, and Shift-range selection. Batch removal disconnects live nodes first and reports how many were skipped; hidden members of collapsed groups are not included in a Shift range. The terminal tab context menu offers SSH node actions. (PR [#821](https://github.com/AnalyseDeCircuit/oxideterm/pull/821), [#848](https://github.com/AnalyseDeCircuit/oxideterm/pull/848))
- **Closed-session cleanup and idle connection retirement**: Closed sessions are cleaned up under a retention policy and idle SSH connections are retired. (PR [#843](https://github.com/AnalyseDeCircuit/oxideterm/pull/843))
- **SSH reconnects**: Reconnecting split panes on several servers no longer waits on the global multi-hop lock, closed or stale connection handles are not reused, and transport loss is reported when a shell exits on a closed physical transport. Jump chains are built one at a time, conflicting reconnects are deferred, and MCP waits for the jump chain before leasing its target.
- **RDP and VNC**: Explicit empty passwords can be saved and synced, and Windows clipboard file lists are published and repeated copies recognized.
- **Tabs**: Terminal title and icon are restored when detaching or collapsing merged tabs.

#### 🤖 AI

- **Tool-call context is preserved**: Multi-turn tool calls replay exactly as sent to the provider, and OpenAI-compatible, Anthropic, and Gemini requests keep their tool turns. Child agents and summary turns share the same tool definitions, permissions are checked at execution, and no tools run during a summary.
- **More stable prompt caching**: Provider prompt prefixes stay stable, and duplicated system prompt and tool descriptions were removed, so requests are shorter and caches hit more often.
- **Cache usage is visible**: The context popover has a new Prompt Cache section with the hit rate (cache reads / input tokens) for the last request and the session total, plus cache writes. The next-input estimate is anchored to the last actual usage, and reserved output now shows tokens.
- **Crash fix**: The settings page no longer crashes when refreshing the model list.

#### ⚡ Terminal

- **Rendering**: Improved terminal rendering and semantic coloring with pixel-snapped line height; Metal dark-background glyph edge compensation on macOS; OpenType tabular numerals for numeric readouts; optional OLED bloom and CRT effects across GPU backends; vector bounds in the Windows and wgpu composite shaders; and recovery after Windows loses a DirectX renderer.
- **Bell and tabs**: Visual bells can be configured per connection, and background tabs can be highlighted.
- **Interaction fixes**: A drag selection ends when the pointer leaves the window. Right-clicking inside command output makes “Previous command” jump to the command that owns it. Windows and Linux emoji fonts join the fallback chain, `df`/`free` output is colored by column without shell integration, and each local shell's command history is bound to the file it uses. (Emoji, drag selection, and coloring: PR [#840](https://github.com/AnalyseDeCircuit/oxideterm/pull/840))
- **Zen Mode**: The tab bar can stay visible, and the exit button no longer overlaps tabs. (PR [#839](https://github.com/AnalyseDeCircuit/oxideterm/pull/839))

#### 🛠️ Settings and more

- **Settings**: Search results and the query stay visible after opening a match.
- **Layout**: Menus, segmented controls, and selects size to each language's text. Compact host-tool tables no longer truncate primary labels, and quick-command editor fields no longer overflow, with translations completed and leading and trailing spaces in commands preserved.
- **Markdown**: Improved document layout, code highlighting, and CJK diagrams.
- **Desktop**: Respects the window-button layout, clarifies macOS login items, records release-build panics, and reloads desktop log filters.
- **Dependencies and build**: Removed unused dependencies and updated locked versions for RustSec advisories, changed how macOS Metal shader sources are resolved, and listed Windows portable archives in the release notes. (PR [#819](https://github.com/AnalyseDeCircuit/oxideterm/pull/819), [#820](https://github.com/AnalyseDeCircuit/oxideterm/pull/820))

#### 👥 Contributors

Thank you to the external contributors to this release:

- @allegrox: local multi-select and batch removal in the Active Sessions sidebar (PR [#848](https://github.com/AnalyseDeCircuit/oxideterm/pull/848)).
- @BilityLeu: closed-session retention with idle SSH connection cleanup, and an optional tab bar in Zen Mode (PR [#843](https://github.com/AnalyseDeCircuit/oxideterm/pull/843), [#839](https://github.com/AnalyseDeCircuit/oxideterm/pull/839)).
- @backkoom: drag-selection cleanup, `df`/`free` coloring, and emoji font fallbacks (PR [#840](https://github.com/AnalyseDeCircuit/oxideterm/pull/840)).
- @moro-s: batch removal of session nodes and multi-select in the sidebar (PR [#821](https://github.com/AnalyseDeCircuit/oxideterm/pull/821)).
- @HarpeLm: removed unused dependencies and updated dependencies for RustSec advisories (PR [#819](https://github.com/AnalyseDeCircuit/oxideterm/pull/819), [#820](https://github.com/AnalyseDeCircuit/oxideterm/pull/820)).

## 2.4.0

### 中文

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

### English

OxideTerm 2.4.0 adds pre-connect commands and SSH connection import from XTerminal, restores completion in the bottom command bar, and updates the lock screen, terminal typography, and session group counts.

#### 🔌 Connections and Session Manager

- **Pre-connect commands**: Run a local command before a saved connection, for example to start a VPN or wake a host. A failure or timeout stops the attempt. Opening another terminal on an already connected node does not run the command again. (PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817))
- **SSH import from XTerminal**: Passwords and key passphrases in the export go to protected credential storage and stay out of the preview. Select the original private key file to copy it; jump chains and non-SSH connections are not imported.
- **Correct group totals**: Parent groups count saved connections in every descendant group. Searching, expanding, or collapsing the tree leaves those totals unchanged.
- **BLE adapter fixes**: Saved connections use the selected adapter, and duplicate connection attempts to the same device are blocked. (PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807))

#### ⚡ Terminal and command bar

- **Command completion restored**: The bottom command bar offers built-in and custom completions. Commands such as `docker ` show suggestions without history, custom specs take effect on save, and history suggestions still work.
- **Three right-click actions**: Choose Open Menu, Paste in Shell, or Always Paste. Paste in Shell passes right-clicks to apps that track the mouse; Shift+right-click always opens the OxideTerm menu.
- **Focus handoff**: Delete reaches the terminal or command bar after leaving the host-tools search field, without clearing the search query.
- **Typography and scrolling**: Added character spacing, based line height on native font metrics, and converted saved line heights on upgrade. Scrollbars no longer take up content width, search highlights and semantic colors on soft-wrapped lines stay stable while scrolling, and heavy output causes less terminal grid lock contention. (PR [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802), [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809))
- **Startup and fullscreen**: The first SSH frame uses the selected palette without automatically opening the sidebar. On macOS, fullscreen and display scaling changes no longer render an old-size frame. (PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801))

#### 🖥️ Workspace, plugins, and installation

- **New lock screen and first-run setup**: The lock screen has a two-panel layout and animated padlock that respects reduced motion. First-run setup is shorter, with Code Light and GitHub Dark as defaults for new profiles.
- **Command palette**: Keyboard navigation skips unavailable entries and makes the active session and recent items easier to identify.
- **Plugins and AI**: Fixed Windows process plugins that use `.cmd` or `.bat` launchers; ordinary `.exe` entries still launch as before. Also fixed some AI providers losing context across tool-call turns. (Windows plugin fix: PR [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813))
- **Kitty file-transfer approval**: Approval is revoked when the terminal session ends. Old dialogs cannot authorize a new session, and late notifications no longer clear requests received after reconnection. (PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803))
- **macOS installers**: Signed with Developer ID and notarized by Apple.
- **Internal organization**: Split settings, connections, SFTP, file management, cloud sync, and Public MCP into independent modules.

#### 👥 Contributors

- Thanks to @alkaid-ops for pre-connect commands (PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)).
- Thanks to @allegrox for fixing multi-adapter BLE connections and Windows process plugin startup (PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807), [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)).
- Thanks to @BilityLeu for the terminal startup, macOS fullscreen, scrollbar, and semantic-color fixes (PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801), [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802), [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)).
- Thanks to @m00nLi for fixing the session boundary for Kitty file-transfer approval (PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)).

## 2.3.3

### 中文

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

### English

OxideTerm 2.3.3 moves Session Manager into the sidebar and redesigns Host Monitoring with a compact layout, while adding template-driven batch SSH creation, BLE plugin host APIs, Trusted Hosts management, editable multiline paste protection, terminal resize and streaming responsiveness gains, and cross-platform GPUI and IME fixes.

#### 🗂️ Session Manager, Workbench, and Navigation

- **Sidebar Session Manager**: Render Session Manager directly in the sidebar with mutual exclusion against the dedicated Session Manager tab while keeping SFTP docked below; supports local search (cleared and closed on `Esc`), whole-row drag-and-drop, Ctrl/Cmd and Shift multiselect, and context-menu batch deletion across active selections. (PR [#796](https://github.com/AnalyseDeCircuit/oxideterm/pull/796))
- **Group Badge Count Fix**: Saved BLE connection profiles are now included in Session Manager group totals. (PR [#793](https://github.com/AnalyseDeCircuit/oxideterm/pull/793))
- **Batch SSH Connection Creation**: Create up to 2,000 SSH connections at once from Session Manager or the CLI (`oxideterm connections batch-create`) using an OpenSSH-style `Host` template with `{host}`, `{profile}`, `{user}`, `{port}`, `{name}`, and `{group}` placeholders and one connection per line. Previews classify additions, in-place updates, skips, and invalid rows with all-or-nothing transactional writes; saved templates live in the system credential store or encrypted portable vault and strictly preserve `ProxyCommand` argument boundaries. (PR [#773](https://github.com/AnalyseDeCircuit/oxideterm/pull/773))
- **Compact Host Monitoring Sidebar**: Rebuilt the Host Monitoring panel into a denser stacked view showing CPU utilization and trend sparklines, expandable per-core usage grids when supported, memory and swap capacity, uptime and system identity, disk usage and I/O rates, network RX/TX sparklines, and RTT status.
- **Streamlined Active Sessions Tree**: Removed the redundant Focus View and drill-down breadcrumbs from Active Sessions in favor of unified Tree View and Host View modes, cleaner node and `Terminal #N` labels, tree guide rails, and direct inline controls.
- **Welcome Workbench, Tab Scope, and Settings Polish**: Refined the Welcome page layout, added a titlebar Tab Scope selector to filter tabs with inline clear, and streamlined Settings card shells, inline rule editors, and the terminal command sender bar.

#### ⚡ Terminal, Paste, and Encoding

- **Editable Multiline Paste Preview**: When multiline paste protection is enabled, pasted drafts open ready to edit with `Enter` for newlines, `Esc` to cancel, Undo/Redo, and an explicit action to strip Markdown code fences; unmodified drafts pass through normal paste handling with original line endings intact.
- **Zen Mode Top-Edge Exit Control**: Move the pointer to the top edge of the window in Zen mode to reveal an exit button without relying solely on keyboard shortcuts, while isolating the control from terminal focus and input capture. (PR [#799](https://github.com/AnalyseDeCircuit/oxideterm/pull/799))
- **Resize Redraws and Streaming Responsiveness**: Fixed resized terminal grids flashing blank and prompts redrawing incompletely; moved local UI resizes off blocking parser work and cut repeated snapshot, style-hash, highlight, and streaming link-detection allocations during heavy output while bounding combining-character input. (PR [#784](https://github.com/AnalyseDeCircuit/oxideterm/pull/784))
- **Legacy Encoding and Split UTF-8 Fixes**: Unrepresentable characters in legacy encodings (GBK, Big5, Shift_JIS, EUC-JP, EUC-KR, Windows-1252, and Telnet usernames) now send `?` instead of HTML numeric character entities, and valid UTF-8 sequences split across serial, Telnet, or BLE reads no longer trigger false encoding-mismatch warnings. (PR [#776](https://github.com/AnalyseDeCircuit/oxideterm/pull/776), [#777](https://github.com/AnalyseDeCircuit/oxideterm/pull/777))

#### 🔐 SSH, Host Keys, and Shell Integration

- **Trusted Hosts Management in Settings**: Added a **Trusted hosts** section in Connection Settings to search saved keys by host, port, or fingerprint, copy fingerprints, delete entries, or open the trust file; when a remote host key changes, the confirmation prompt offers **Replace key and connect**, replacing only the entry matching the reviewed host, port, key type, and expected fingerprint.
- **ProxyJump Route Reuse and Hop Identity**: Separated jump-hop identity from route ownership so restored multihop SSH routes preserve per-hop connection settings and upstream proxy policies.
- **Remote Shell Integration v7**: Gates OSC 133 command markers and private OSC adapters behind verified SSH session markers (`OXIDETERM_PRIVATE_OSC=1`) while keeping OSC 7 working-directory tracking active even if servers strip `LC_OXIDETERM_SESSION`; existing v6 scripts upgrade automatically.
- **SFTP and Modal Scrolling Fixes**: Restored advanced fields and vertical scrolling in the standalone SFTP form, aligned the SSH tunnel modal backdrop with connection dialogs, and restored scrolling in multiline fields and key-import modals.

#### 🔌 Plugins, BLE, and MCP

- **BLE Plugin Host APIs, Toolbars, and Floating Overlays**: Added `ble.read` and `ble.write` capabilities alongside `ble.sessions`, `ble.describe`, `ble.read`, `ble.write`, `ble.onNotification`, and `ble.offNotification`, plus manifest-declared terminal toolbar chips and pane-bound floating overlays with automatic focus handover. GATT payloads never enter logs or error messages; because reconnect assigns a new BLE terminal session ID, plugins must re-query `ble.sessions` and re-subscribe after reconnect. (PR [#775](https://github.com/AnalyseDeCircuit/oxideterm/pull/775))
- **MCP Viewport-Independent Terminal History**: Added the `terminals_history` MCP tool so AI clients can paginate through scrollback or screen contents using snapshot slots and `next_cursor` without losing their place when the user scrolls the terminal. (PR [#790](https://github.com/AnalyseDeCircuit/oxideterm/pull/790))

#### 🖥️ UI Chrome, Input Methods, and Platform Compatibility

- **Dark Theme Contrast and Unified Menus**: Improved luminance separation between sidebars/titlebars and workspace surfaces on dark themes (including One Dark) with crisp collapsed activity-bar borders, and unified borders, icon rows, shortcut alignment, hover highlights, and separators across terminal, editor, IDE, SFTP, file manager, tab, Session Manager, and SSH algorithm menus.
- **Toolbar Feedback and Knowledge Dialog Keyboard Handling**: Preserved per-button hover tints on filled toolbar controls and consistent hover alpha on destructive buttons; in the new knowledge-document dialog, `Enter` submits from the title field and `Tab` cycles focus strictly inside the modal until dismissed. (PR [#781](https://github.com/AnalyseDeCircuit/oxideterm/pull/781), [#783](https://github.com/AnalyseDeCircuit/oxideterm/pull/783), [#785](https://github.com/AnalyseDeCircuit/oxideterm/pull/785), [#786](https://github.com/AnalyseDeCircuit/oxideterm/pull/786))
- **Tab-Bar Trackpad Scroll and Editor IME Caret Fixes**: Tab-bar trackpad scrolling locks to the dominant axis to reduce diagonal jitter, and the built-in editor now keeps IME caret position, visibility, buffer selection isolation, and wrapped preedit anchors accurate during composition. (PR [#780](https://github.com/AnalyseDeCircuit/oxideterm/pull/780), [#782](https://github.com/AnalyseDeCircuit/oxideterm/pull/782))
- **GPUI 0.3.12 Upgrade and Native Platform Fixes**: Upgraded patched GPUI to recover malformed compound text in Linux XIM sessions, fix segmented font run kerning under Windows DirectWrite, handle native Windows paths in local project probing, and isolate macOS Core Graphics fallback glyph tables when distinct faces share a PostScript name.

#### 👥 Contributors

Thanks to @idxdy (PR [#773](https://github.com/AnalyseDeCircuit/oxideterm/pull/773)), @allegrox (PR [#775](https://github.com/AnalyseDeCircuit/oxideterm/pull/775), [#793](https://github.com/AnalyseDeCircuit/oxideterm/pull/793), [#796](https://github.com/AnalyseDeCircuit/oxideterm/pull/796)), @HarpeLm (PR [#776](https://github.com/AnalyseDeCircuit/oxideterm/pull/776), [#777](https://github.com/AnalyseDeCircuit/oxideterm/pull/777)), @BilityLeu (PR [#782](https://github.com/AnalyseDeCircuit/oxideterm/pull/782), [#784](https://github.com/AnalyseDeCircuit/oxideterm/pull/784), [#790](https://github.com/AnalyseDeCircuit/oxideterm/pull/790)), @m00nLi (PR [#780](https://github.com/AnalyseDeCircuit/oxideterm/pull/780), [#781](https://github.com/AnalyseDeCircuit/oxideterm/pull/781), [#783](https://github.com/AnalyseDeCircuit/oxideterm/pull/783), [#785](https://github.com/AnalyseDeCircuit/oxideterm/pull/785), [#786](https://github.com/AnalyseDeCircuit/oxideterm/pull/786), [#799](https://github.com/AnalyseDeCircuit/oxideterm/pull/799)) for contributing to this release!

## 2.3.2

### 中文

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

### English

OxideTerm 2.3.2 expanded macOS Host Tools and Herdr session management, added command-line launches into a chosen directory, and improved reconnection to saved BLE devices. It also fixed terminal history loss during resizing, input loss when clearing the screen, connection import conflicts, and remote file saves.

#### 🧰 Host Tools and macOS monitoring

- Herdr loads workspaces, tabs and panes per session, with agent status and restore errors. You can create sessions and workspaces, rename objects, split panes, run commands, read recent output, and attach to a session or an unlinked agent. (PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753))
- Stopping a Herdr session, deleting a stopped session, and closing a workspace, tab or pane require confirmation. The panel distinguishes a missing installation, a stopped server and a failed query instead of showing them all as empty lists. (PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753))
- macOS hosts gained Apple GPU utilization and used unified-memory readings. The memory reading shows actual usage rather than a dedicated VRAM capacity; per-process GPU usage is currently unavailable.
- Local macOS monitoring gained per-core CPU readings, and macOS host monitoring gained disk read and write rates.
- Fixed disk capacity appearing as roughly 2 GB with 100% usage on some Linux hosts. Disk samples no longer hit the integer-format limit in older mawk versions.
- Homebrew inventory distinguishes formulae and casks, shows installed versions and available updates, and supports inspection, upgrades and uninstallation.
- macOS services and scheduled tasks show their system or user domain, running state and enabled state. Services support start, stop and restart. Scheduled tasks can be enabled or disabled, and loaded tasks can run immediately. System logs retain timestamps and levels, with errors reported when a query fails.
- Docker reports when its daemon is stopped or unreachable. Passwordless elevation is attempted only for permission errors, and the original error is retained if that retry fails.

#### ⚡ Terminal and workspace

- Narrowing a terminal no longer discards existing history during reflow, and subsequent height changes preserve that content. New output still reclaims history beyond the configured limit, preventing unbounded growth after repeated resizing. (PR [#766](https://github.com/AnalyseDeCircuit/oxideterm/pull/766))
- Clearing the screen preserves the current prompt, input and cursor position, including wrapped input extending offscreen, so typing can continue the same command. (PR [#759](https://github.com/AnalyseDeCircuit/oxideterm/pull/759))
- Holding a dragged tab at either edge keeps the tab strip scrolling, letting you reorder beyond the visible area. The insertion marker follows the scroll position.
- Sidebar content refreshes no longer replay the entrance animation.
- After installing the CLI companion, use `oxideterm terminal --cwd ~/project` to open a chosen directory, optionally adding a program and its arguments after `--`. OxideTerm starts if needed or opens a tab in the existing instance. Arguments are passed literally; shell expressions require an explicit shell. This command uses the application's active data directory and does not accept `--config-dir` or `--profile`.

#### 🔗 Connections and file transfers

- Saved BLE connections try a direct reconnect using the device identity before scanning. If a system or adapter restart clears the OS cache, discovery finds the matching device again. (PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757))
- BLE sessions reuse the verified device link, with bounded retries after notification subscription failures and stale-link cleanup on Linux. Late connection results cannot reopen a terminal after cancellation or session closure. (PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757))
- Accepted redundant zero padding in ECDSA host signatures from some older SSH devices. Connections explicitly using legacy SSH compatibility or SHA-1 group exchange can use 2048-bit groups; ordinary connections retain their existing algorithm and group limits.
- Connection imports match conflicts by name and group while retaining connection-ID matching. Moves and replacements also reserve their destinations, preventing duplicate names within a group during a batch import. Ungrouped aliases follow the same normalization as stored connections. (PR [#769](https://github.com/AnalyseDeCircuit/oxideterm/pull/769))
- SFTP editor saves check whether the remote file changed and report a conflict instead of overwriting it. Saves replace the target through a temporary file. When atomic rename is unavailable, the original is backed up before replacement rather than truncated for a direct write.
- SFTP operations preserve the original identity of non-UTF-8 filenames, preventing distinct files with identical display labels from being confused. Path handling and IDE file mapping use the same identity.
- XMODEM and YMODEM uploads tolerate boot text before negotiation and retry data blocks or transfer completion within a fixed retry limit when acknowledgements time out.
- Terminal takeover waits for a complete tmux control-mode confirmation. Similar control sequences in ordinary output no longer trigger tmux commands directly.

#### 🖥️ Platform compatibility and documentation

- Linux graphics initialization now reads wgpu environment settings. Set `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` to explicitly allow an adapter without conformance certification, as needed in some PanVK environments. Default behavior is unchanged when the variable is unset. (PR [#765](https://github.com/AnalyseDeCircuit/oxideterm/pull/765))
- Updated the feature overview and screenshots across README translations, added a mixed-workspace example and WeChat community links, and documented CLI terminal launches and multiplexer controls.

#### 👥 Contributors

- @idxdy expanded Herdr session, workspace and pane management. (PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753))
- @allegrox improved direct reconnection and link recovery for saved BLE devices. (PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757))
- @HarpeLm fixed input preservation on clear, history preservation during resizing, and group-aware import conflicts. (PR [#759](https://github.com/AnalyseDeCircuit/oxideterm/pull/759), [#766](https://github.com/AnalyseDeCircuit/oxideterm/pull/766), [#769](https://github.com/AnalyseDeCircuit/oxideterm/pull/769))
- @alkaid-ops fixed Linux graphics initialization ignoring wgpu adapter environment settings. (PR [#765](https://github.com/AnalyseDeCircuit/oxideterm/pull/765))

## 2.3.1

### 中文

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

### English

OxideTerm 2.3.1 brought Host Tools to the local machine: inspect ports, processes and containers without opening an SSH connection. You can also tile terminals that are already running and start several saved tunnels without leaving Session Manager.

#### 🖥️ Local and remote Host Tools

- Select the local machine or an SSH connection to inspect processes, ports, services, logs, filesystems, containers and packages, and run the actions available on that platform. Windows gained winget inspection, upgrade and uninstall by package ID. Windows host actions stay on Windows even when the preferred terminal is WSL. Cancelled or timed-out local captures clean up their process trees. (PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750))
- The terminal multiplexer panel now supports tmux, Zellij and Herdr. Expand a session to inspect tabs and panes, plus workspaces in Herdr. Attach on the selected host, or focus, create, split and close panes where the multiplexer supports it. (PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750))
- Monitoring requests fewer unused Docker, system, log and AMD/Intel GPU fields. Oversized Docker samples are reported as incomplete rather than shown as empty lists. Container state is also available with Docker CLI versions before 20.10.

#### ⚡ Terminal rendering and layout

- Streaming output and scrolling reuse unchanged glyphs and text layouts. In a Windows x64 drawing benchmark rerun, plain streaming text fell from 1,108 to 773 microseconds and mixed Unicode from 1,133 to 824 microseconds. These timings cover the drawing workload, excluding SSH transport. [Benchmark setup and results](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.3.1/docs/development/performance-and-benchmarking.md#incremental-terminal-drawing-2026-11-03)
- OSC payloads such as titles and hyperlinks are scanned in batches. UTF-8-encoded C1 controls now work across input chunk boundaries, and transparent Powerline separators render correctly over custom backgrounds.
- Tile 2 to 16 open terminals in one tab without reconnecting. Double-click a pane header to enlarge it and restore the original layout, or extract a pane into its own tab.
- Command suggestions recover after shell history navigation. Replacement and execution recheck the current input, so delayed echo cannot overwrite a newer command. Previous and next suggestion shortcuts are configurable and retain their existing defaults.

#### 🔗 SSH, tunnels and file transfers

- The SSH terminal toolbar can show request round-trip time for the active connection. Tabs sharing a connection share its probe. The default interval is 10 seconds; you can change it or disable the display. Timeouts are shown separately from valid readings.
- Starting a tunnel no longer takes you out of Session Manager. Batch starts authenticate once per saved host and start its rules in sequence. Errors identify affected tunnels by name, and the forwarding table shows their saved names.
- The command palette can find and open all saved connection types. SFTP rows and buttons follow the UI font size; hover over a modification date to see local time down to the second.
- Reconnecting a saved BLE device on Linux no longer matches offline devices from the BlueZ cache. (PR [#749](https://github.com/AnalyseDeCircuit/oxideterm/pull/749))

#### 🎛️ Appearance and shortcuts

- Choose standard rounded corners or continuous curves in Appearance. On macOS, you can also rebind the shortcuts for hiding the app and minimizing the window.

#### 👥 Contributors

- @idxdy brought Host Tools to the local machine, added winget actions and improved Windows sampling. (PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750))
- @allegrox fixed offline device matching during Linux BLE reconnects. (PR [#749](https://github.com/AnalyseDeCircuit/oxideterm/pull/749))

## 2.3.0

### 中文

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

### English

Terminal memory is the main change in OxideTerm 2.3.0: redesigned history storage, fewer temporary search allocations, and reclamation of idle caches in background tabs and images. This release also expands Kitty and Sixel graphics support, adds BLE terminals, and improves large-file editing, Markdown previews, and SFTP workflows.

#### ⚡ Substantially lower terminal memory use

##### 20,000 full history rows: from 196.47 MB to 15.50 MB

![Memory for 20,000 history rows at 400 columns: full ASCII falls from 196.47 MB to 15.50 MB; ten color runs per line fall from 196.47 MB to 21.26 MB](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/v2.3.0/.github/release-notes/assets/terminal-memory-2.3.0-comparison.png)

Previously, each character in a full history row stored a full copy of its colors and attributes. Ordinary history rows now store text separately from styles, letting adjacent text share them. This saves memory even when every character is different and every column is filled.

With the same workload of **20,000 history rows × 400 columns, plus 40 screen rows**:

| Full-line text workload | Full-cell baseline | Compact history in this release | Reduction |
| --- | ---: | ---: | ---: |
| Ordinary ASCII text | 196.47 MB | **15.50 MB** | **92.1%** |
| Ten color runs per line | 196.47 MB | **21.26 MB** | **89.2%** |

These figures come from the staged benchmarks for this work; the full-cell baseline already included tail compression. They measure terminal/parser heap allocations in decimal MB. The [terminal benchmark record](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/docs/development/performance-and-benchmarking.md#text-run-history-and-sequential-reads-2026-10-26) documents the environment and each stage.

Repeated tails remain compressed. Rows with frequent style changes use eight-byte compact cells or full cells according to their storage cost. Wide characters, combining marks, hyperlinks, and colors are preserved. Search and copy read compact history directly instead of expanding the entire history to access its contents.

##### Fewer search copies and smaller background-tab caches

- Search shares text snapshots and uses smaller position records for complex Unicode and cross-line matches. In the CJK-and-combining-character regex-hit benchmark, the position-mapping optimization reduced extra peak heap from **119.79 MiB to 74.13 MiB**.
- Hidden terminal tabs release glyph, paint, highlighting, and link-layout caches, rebuilding them when shown. Sessions, selections, scroll positions, and search state remain intact. In the eight-terminal benchmark with seven tabs hidden, additional heap allocations fell from **60.02 MiB to 35.25 MiB**.
- Static terminal images share pixels across placements. Eviction releases the image data held by the backend, and hidden terminals release derived rendering caches. Animations continue to reuse complete frames rather than repeatedly decoding them to shrink the cache.

#### ✨ Graphics and device support

##### Kitty and Sixel: images follow text, animations reuse cached frames

- Kitty now supports Unicode placeholders, virtual placements, and relative positioning. Images can follow placeholder text or a parent image, with placement updates across main/alternate screen switches, partial scrolling, reflow, and history trimming.
- Kitty animations support frame composition, partial updates, transparency, loop counts, pause/resume, loading waits, and frame deletion. Playback reuses complete decoded frames and redraws when the next frame is due.
- Sixel images follow text through scrolling, reflow, and cleanup. Text overwrite or erasure clears only the affected image area; character insertion and deletion move the corresponding image strips. Images keep their native size inside tmux panes and stay within pane boundaries.
- Fixed oversized, clipped, or incorrectly offset images on Retina and other high-DPI displays. Kitty images reaching the bottom of the screen no longer cover subsequent prompts.

##### New BLE terminal connections

With operating-system Bluetooth permission, you can scan adapters and nearby devices, inspect GATT services, and connect to Nordic UART Service or custom services with compatible notification/write characteristics. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))

- Send and display text or hexadecimal data, set input/output line endings separately, and configure local echo, MTU, and write mode. Connections can be saved, edited, reconnected, cloud-synced, and included in encrypted `.oxide` imports and exports. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))
- Choose a group when creating a BLE connection or move an existing profile between groups in Session Manager. (PR [#735](https://github.com/AnalyseDeCircuit/oxideterm/pull/735))
- Improved device identity matching, with a notice when device names are ambiguous. Canceled discovery or connection attempts cannot reopen a session through stale results, and closing a connection cleans up notifications and the device link. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))

#### 🛠️ Changes and fixes

##### Terminal interaction fixes

- Local terminals answer cursor, color, and window-size queries on the background worker without waiting for the UI, fixing programs waiting for replies and replies appearing as Shell input. SSH terminals also answer pixel-size queries. (Issue [#733](https://github.com/AnalyseDeCircuit/oxideterm/issues/733))
- Serial text mode correctly parses valid OSC sequences such as Shell markers and working-directory reports instead of printing them. Handling for malformed startup output remains in place. (Issue [#732](https://github.com/AnalyseDeCircuit/oxideterm/issues/732))

##### Large-file editing and Markdown reading

- Editing, undo, saving, and syntax analysis share chunked text to avoid full-file copies. Batched edits update the text structure once, and large deletions reuse the existing storage for undo.
- Search runs in the background, keeping scans off the UI thread and storing match ranges compactly. Additional heap use in the million-match benchmark fell from **16.00 MiB to 4.78 MiB**.
- Added horizontal viewport segmentation for very long lines and compact wrap/fold maps. Background editors release layout, highlighting, and syntax-tree caches while keeping unsaved text, undo history, and scroll position.
- IDE `.md` files open in preview, with a one-click switch to source. Preview supports mouse selection, copying across paragraphs, and Select All, producing the rendered reading text. Returning to editing preserves focus, unsaved content, and undo history. (PR [#726](https://github.com/AnalyseDeCircuit/oxideterm/pull/726))
- Markdown previews share parsed trees and locate visible content through a height index, reducing repeated traversal when scrolling long documents. IDE, local-file, and SFTP previews reuse parsing for unchanged content and release unused caches after mode changes or close.

Additional layout memory for 10,000 Markdown paragraphs fell from **6.26 MiB to 0.31 MiB**, excluding the original text, parsed tree, glyphs, and images. The [editor memory report](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/docs/development/native-editor-memory.md) documents the editor and Markdown comparison conditions.

##### Image transfers and resource limits

- Kitty supports chunked uploads, compressed payloads, image identifiers, multiple placements, cropping, pixel offsets, layers, and additional deletion selectors. Placements of the same image share data.
- Kitty file and shared-memory transfers can access local resources after per-session authorization, without a private transfer directory. Allow access from the terminal menu beforehand, or grant it after a blocked request and retry. **Remote programs in the session receive this permission too.** It expires on close or reconnect; direct image-data transfers do not need it.
- Sixel decoding checks the complete canvas and memory budget before allocating the required space once. It supports pixel aspect ratios, color registers, transparency, capability and geometry queries, and both fixed-display and text-scrolling modes.
- The default quality profile's per-terminal image retention budget is now **256 MiB**, used as images arrive. Terminal images, decode/upload buffers, and backgrounds share a **512 MiB CPU image budget**; GPU storage is separate. Per-frame and pixel-count limits still apply, with smaller budgets in low-power and compatibility profiles.

##### Images, knowledge, and background memory

- Images decode at their displayed size and load sharper versions after zooming or moving to a higher-DPI display. Updated PNG, JPEG, background-image, and rotated-preview decoding to reduce peak memory when opening large images.
- The default image cache reclaims idle entries by byte usage, and closing an SFTP preview releases its resources. CPU/upload paths keep fewer duplicate pixel buffers, and idle UI memory pools release excess capacity.
- Animated images decode and cache complete frames on load, then reuse them during playback. Visible animations reuse uploaded frames; hidden views stop unnecessary redraws and release their textures.
- Chat history, knowledge storage, and transfer progress use smaller database page-cache budgets. Background knowledge views release rebuildable caches, and statistics no longer scan vectors on every render. Vector-index construction makes fewer copies; saving and loading use streaming I/O with bounded decompression.
- WSL graphical desktops keep one fewer full CPU-frame copy, reducing resident memory at high resolutions.

##### SFTP and session management

- The SFTP sidebar switches between list and tree views, loads subdirectories on demand, and remembers the view preference. The tree handles symbolic-link cycles, and context-menu actions use the selected entry's full path. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Send the selected SFTP directory to its terminal, with a notice if the terminal is busy. Files dropped onto an SSH terminal can upload to its current directory through the corresponding connection. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Path bookmarks save paired local/remote directories, with rename, delete, and per-connection organization. Remote-to-remote tabs do not offer path bookmarks. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Upload and file-picker workflows check for changes to the target connection or directory, preventing uploads to an old destination after navigation. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Active SSH sessions are grouped by host and user, show saved connection names, and distinguish ports and jump-host routes so sessions on the same host are easier to identify. (PR [#727](https://github.com/AnalyseDeCircuit/oxideterm/pull/727))

##### SSH, cloud sync, and configuration

- Upgraded the SSH protocol dependency to russh 0.65.0, keeping OxideTerm's existing patches and updating the dependency lock and Nix source configuration.
- SSH `ProxyCommand` helpers no longer open an extra console window on Windows. (PR [#730](https://github.com/AnalyseDeCircuit/oxideterm/pull/730))
- Fixed Alibaba Cloud OSS addressing through its S3-compatible API, supporting official S3 endpoints, native OSS endpoints, and endpoints already qualified with the same bucket name. Setup guidance now covers regions, permissions, and STS Session Tokens. (PR [#725](https://github.com/AnalyseDeCircuit/oxideterm/pull/725))
- Standalone-profile sync respects selected deletion records in both previews and transfers, including upload, download, and `.oxide` import/export. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))

##### Window behavior and everyday interactions

- Fixed startup focus and unified closing and exit behavior for main and detached windows. macOS fullscreen hiding can recover from failure, and attempting to quit a locked application shows a clear notice. (PR [#721](https://github.com/AnalyseDeCircuit/oxideterm/pull/721))
- Command-palette search prioritizes names, reduces irrelevant matches from descriptions, and preserves search sources and correct text highlighting. (PR [#722](https://github.com/AnalyseDeCircuit/oxideterm/pull/722))
- Checkbox animations are independent, so toggling one no longer removes another control's checkmark.
- The terminal scrollbar and its hit area are both 8 px wide. Dashboard cards align with the header, and the fixed “capacity 128” readout has been removed because it did not represent an enforced limit.

#### 👥 Contributors

- @BilityLeu: Workspace focus, window closing, and command-palette search improvements (PR [#721](https://github.com/AnalyseDeCircuit/oxideterm/pull/721), [#722](https://github.com/AnalyseDeCircuit/oxideterm/pull/722)).
- @livy: Default Markdown preview and Alibaba Cloud OSS compatibility (PR [#725](https://github.com/AnalyseDeCircuit/oxideterm/pull/725), [#726](https://github.com/AnalyseDeCircuit/oxideterm/pull/726)).
- @idxdy: Active-session grouping, SFTP directory and transfer workflows, and the Windows `ProxyCommand` console fix (PR [#727](https://github.com/AnalyseDeCircuit/oxideterm/pull/727), [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729), [#730](https://github.com/AnalyseDeCircuit/oxideterm/pull/730)).
- @allegrox: BLE terminal connections and BLE profile grouping (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731), [#735](https://github.com/AnalyseDeCircuit/oxideterm/pull/735)).

Full change range: [v2.2.6…v2.3.0](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.6...v2.3.0).

## 2.2.6

### 中文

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

### English

OxideTerm 2.2.6 fixes Shell integration line endings in Windows builds and improves updating and verifying damaged installations. It includes all changes from 2.2.5: connection-scoped tabs, quick-command group filtering and icon colors, standalone SSH tunnels, and optional command-output folding. It unifies terminal and editor search and supports opening the remote IDE in the current terminal environment. The release also improves interface motion, privilege authentication, light/dark appearance schemes, plugin connection sync, and RDP display layouts, while fixing CJK selections, file links, SSH Agent handling, and file access on restricted servers.


#### 🛠️ Shell integration fixes

- Fixed Windows builds embedding CRLF line endings in bundled Shell scripts, causing syntax errors when remote Bash loaded them. The fix also covers local Shell integration, WSL launch scripts, and editor adapter scripts. (Issue [#720](https://github.com/AnalyseDeCircuit/oxideterm/issues/720))
- Existing older integrations can be rewritten through Update; mismatched contents or missing files at the current version can be restored through Repair. Only OxideTerm's bundled files and marked startup references are replaced, and unchanged startup files are not rewritten.
- Installation, updates, and repairs now read back and verify the complete contents. Write failures or verification mismatches remain retryable, and success is reported only after verification.

#### 🗂️ Workspace and tabs

- The title-bar scope selector shows all tabs, global pages, local terminals, or tabs for one connection, remembering the selected page in each scope. Filtered scopes show visible and total counts and a Show All action; clearing the filter preserves the current page.
- Scope names are centered in the title bar. Tab widths account for titles and controls, improving long titles, close buttons, and horizontal scrolling.
- Added compact workspace actions and a background-task summary to the title bar, with navigation to the associated work. Tooltips transition more smoothly when moving, switching, or disappearing, and Zen-mode hints reflect configured shortcuts.
- Moved the assistant and host tools to the right activity rail, grouped tools by purpose, and clarified their icons. Overflow appears only when the rail runs out of space.

#### ⚡ Quick commands

- Added a fixed group selector with search to the left of the quick bar while commands scroll independently on the right. The selection persists across restarts independently of management-panel filtering; deleting a group returns to All Groups, and empty groups remain switchable. (Issue [#717](https://github.com/AnalyseDeCircuit/oxideterm/issues/717))
- Group icons support custom colors, validation, and resetting to the theme color. Commands inherit their group's color, which is preserved in saved data, import/export, and cloud sync.
- Long command names use an ellipsis, with the full name and command preview available on hover. Long previews have line and character limits to avoid covering the terminal; ordering remains in the management panel.

#### 🔎 Search and remote IDE

- Unified search controls across terminals, the IDE, and SFTP editors, including case sensitivity, regular expressions, and multiline input. Editors support capture-group replacement and Replace All. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Terminal search starts near the current viewport and reanchors navigation after manual scrolling. Matches update during ongoing output, and CJK highlight ranges use the correct cell widths. Editors can scroll the final line into view and coordinate horizontal scrolling with cursor and search navigation. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Improved newline entry in multiline find/replace, search focus in detached windows, and automatic scrolling when dragging a text selection to editor edges.
- Remote IDE access can use SFTP or SSH; SSH supports pure Shell access or an agent installed or reused on demand. Convert to IDE from an existing terminal preserves its current user, container, and directory and supports returning to the original terminal. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- Agent installation shows progress, file reads detect binary content early, and saves are serialized per file while retaining conflict checks. Pure Shell search has bounded results and execution, and remote save temporaries use restricted permissions. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- The IDE file-tree divider is draggable. File-access choices use themed application dialogs with keyboard support.

#### ⌨️ Terminal and Shell integration

- Added opt-in command-output folding. Completed output can be collapsed while retaining a summary, exit status, and an expand action. Fold ranges survive window resizing, with clearer gutter markers.
- Terminal triggers support click actions, menu entries, and hover hints for matched text, with matched content and named captures available in text and addresses.
- Shell integration reports the working directory, command boundaries, and exit status, coordinating native and injected Shell markers. Remote integration distinguishes installation, updates, and repairs and supports deferring an update; changes take effect in new terminals.
- Hovering Unix timestamps shows local time. Clicking supported archive paths generates an extraction command for the current Shell and available tools, with a preview before inserting it into the command bar.
- Fixed translucent selection backgrounds being painted twice over wide CJK characters and applied theme selection colors and opacity correctly. Windows file links now handle drive letters, network shares, Unicode, and special characters.
- Configured middle/right-click paste takes precedence over application mouse tracking. Fixed Kitty images disappearing during synchronized redraws and improved monospace font fallback and unavailable-font notices.
- Local Shell executables can be overridden per device or restored to automatic detection. These paths are excluded from cross-device settings exports.
- Deleting saved Telnet, Mosh, or serial profiles removes their associated command history, and asynchronous restoration cannot bring deleted history back. Empty retirement prefixes no longer risk clearing all history. (PR [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712))

#### 🔌 SSH, tunnels, and device connections

- Added standalone SSH tunnel profiles for local, remote, and dynamic SOCKS5 forwarding, with Save and Start and optional application-startup activation. Tunnels can run without a terminal pane; profiles support cloud sync and encrypted `.oxide` import/export. Exiting the application stops the tunnels.
- SSH Agent authentication tries all identities before RSA algorithm retries, avoiding premature exhaustion of the server's authentication budget. Multiple Shell channels on one physical connection reuse accepted Agent forwarding.
- SFTP reuses available channels when the server limits SSH sessions, reducing failures caused by opening additional sessions.
- Host tools support servers that reject exec or require Shell/PTY access and correctly handle echoed probe commands. Commands whose results are unknown after submission are not automatically replayed. (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701))
- Telnet send and receive line endings are configurable independently. XMODEM upload blocks can use 128 or 1024 bytes.

#### 🔑 Privilege credentials and authentication

- Common SSH privilege credentials support host wildcards, with connection-specific credentials taking precedence over host matches and generic defaults. A unique match can optionally be filled and submitted automatically. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Prompt types and response modes are configured independently: password only, password followed by a separate TOTP response, or a combined password-and-TOTP response. Two-stage verification supports separate prompt matching and user hints; repeated second-factor requests fall back to manual input. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Encrypted connection exports include only common privilege credentials matching the connection's host and the TOTP credentials they reference. Imported copies remain scoped to the connection. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Metadata-only credential imports retain existing keychain references when identity, type, and connection scope match. Replacements clean up old secrets, and deferred cleanup preserves references still in use. (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703))
- Credential save failures retain the original persistence error. Failed cleanup is queued for retry rather than masking the save failure. (PR [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706))

#### 🎨 Appearance and AI

- Choose fixed light, fixed dark, or system-following appearance, configure application and terminal themes independently for each scheme, and assign the current appearance to a scheme.
- Unified transitions across sidebars, selection highlights, dialogs, notifications, and button feedback. Rapid changes and reversals continue smoothly from the current state instead of restarting and jumping.
- Interface motion consistently follows the Normal, Fast, Reduced, and Off profiles. Reduced removes movement and rotation while retaining subtle fades; Off updates the interface immediately without waiting for animations.
- The Knowledge workspace's Notes header now matches the navigation sidebar's translucent theme background for clearer structure over background media.
- Network requests use the operating system's certificate trust store, including installed corporate or proxy CAs. Model-refresh failures show clearer errors. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Nix packages preserve explicit certificate environment overrides and prefer host certificates. Model-refresh notifications avoid exposing raw server error bodies or credentials. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Fixed model-list discovery for custom OpenAI-compatible endpoints. Conversation images now appear above the text bubble.

#### 🧩 Plugin connections and remote desktops

- Plugins can provide live workbenches and persistent connection types that can be opened, edited, and deleted in Session Manager.
- Plugin connection profiles and credentials support cloud sync and encrypted `.oxide` import/export, including previews, change merging, and sensitive-data selection.
- Unified RDP single- and multi-monitor sizing: single-monitor resolution follows the window, while multi-monitor sessions use the active display layout and window resizing changes only local scaling. Improved layout updates when the internal display is disabled, external displays change, or sessions reconnect, preventing window dimensions from overriding multi-monitor layouts.
- macOS release packages use a newer SDK to align the system-control styling baseline. Intel and Apple Silicon builds explicitly target macOS 13.0 as the minimum, fixing build-version verification failures for Intel packages.

#### 👥 Contributors

- @BilityLeu: Shell-only SSH host-tool compatibility, remote IDE access in the terminal environment, and terminal/editor search improvements (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701), [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716), [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)).
- @m00nLi: Privilege-credential persistence and cleanup, and command-history deletion/restoration consistency (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703), [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706), [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)).
- @idxdy: Host matching, automatic filling, two-stage privilege authentication, and system certificate trust (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708), [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)).

#### 📌 Usage and upgrade notes

- If remote Shell integration was installed using 2.2.5, update the application, run integration Update or Repair for affected hosts, and open a new terminal after success. Updating the application alone does not immediately rewrite every remote host. Automatic integration updates during the checks for a new remote terminal; Ask mode requires confirmation. Local integration scripts are regenerated when a new local terminal is opened.

- The RDP display and resize-renegotiation fixes require RDP plugin 0.2.0, which requires OxideTerm 2.2.5 or later.
- Before converting the current terminal to IDE mode, return to an idle Shell prompt and handle any pending input. Terminal input is paused during conversion. Pure Shell file access requires Linux with GNU find, stat, grep, and coreutils; agent mode installs or reuses an agent in the selected environment.
- Automatic privilege filling is opt-in. A common SSH credential with the host pattern `*` applies to every host; configure patterns for the intended scope.
- Full changelog: [v2.2.4…v2.2.6](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.4...v2.2.6).


## 2.2.5

### 中文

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

### English

OxideTerm 2.2.5 adds connection-scoped tabs, quick-command group filtering and icon colors, standalone SSH tunnels, and optional command-output folding. It unifies terminal and editor search and supports opening the remote IDE in the current terminal environment. The release also improves interface motion, privilege authentication, light/dark appearance schemes, plugin connection sync, and RDP display layouts, while fixing CJK selections, file links, SSH Agent handling, and file access on restricted servers.

#### 🗂️ Workspace and tabs

- The title-bar scope selector shows all tabs, global pages, local terminals, or tabs for one connection, remembering the selected page in each scope. Filtered scopes show visible and total counts and a Show All action; clearing the filter preserves the current page.
- Scope names are centered in the title bar. Tab widths account for titles and controls, improving long titles, close buttons, and horizontal scrolling.
- Added compact workspace actions and a background-task summary to the title bar, with navigation to the associated work. Tooltips transition more smoothly when moving, switching, or disappearing, and Zen-mode hints reflect configured shortcuts.
- Moved the assistant and host tools to the right activity rail, grouped tools by purpose, and clarified their icons. Overflow appears only when the rail runs out of space.

#### ⚡ Quick commands

- Added a fixed group selector with search to the left of the quick bar while commands scroll independently on the right. The selection persists across restarts independently of management-panel filtering; deleting a group returns to All Groups, and empty groups remain switchable. (Issue [#717](https://github.com/AnalyseDeCircuit/oxideterm/issues/717))
- Group icons support custom colors, validation, and resetting to the theme color. Commands inherit their group's color, which is preserved in saved data, import/export, and cloud sync.
- Long command names use an ellipsis, with the full name and command preview available on hover. Long previews have line and character limits to avoid covering the terminal; ordering remains in the management panel.

#### 🔎 Search and remote IDE

- Unified search controls across terminals, the IDE, and SFTP editors, including case sensitivity, regular expressions, and multiline input. Editors support capture-group replacement and Replace All. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Terminal search starts near the current viewport and reanchors navigation after manual scrolling. Matches update during ongoing output, and CJK highlight ranges use the correct cell widths. Editors can scroll the final line into view and coordinate horizontal scrolling with cursor and search navigation. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Improved newline entry in multiline find/replace, search focus in detached windows, and automatic scrolling when dragging a text selection to editor edges.
- Remote IDE access can use SFTP or SSH; SSH supports pure Shell access or an agent installed or reused on demand. Convert to IDE from an existing terminal preserves its current user, container, and directory and supports returning to the original terminal. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- Agent installation shows progress, file reads detect binary content early, and saves are serialized per file while retaining conflict checks. Pure Shell search has bounded results and execution, and remote save temporaries use restricted permissions. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- The IDE file-tree divider is draggable. File-access choices use themed application dialogs with keyboard support.

#### ⌨️ Terminal and Shell integration

- Added opt-in command-output folding. Completed output can be collapsed while retaining a summary, exit status, and an expand action. Fold ranges survive window resizing, with clearer gutter markers.
- Terminal triggers support click actions, menu entries, and hover hints for matched text, with matched content and named captures available in text and addresses.
- Shell integration reports the working directory, command boundaries, and exit status, coordinating native and injected Shell markers. Remote integration distinguishes installation, updates, and repairs and supports deferring an update; changes take effect in new terminals.
- Hovering Unix timestamps shows local time. Clicking supported archive paths generates an extraction command for the current Shell and available tools, with a preview before inserting it into the command bar.
- Fixed translucent selection backgrounds being painted twice over wide CJK characters and applied theme selection colors and opacity correctly. Windows file links now handle drive letters, network shares, Unicode, and special characters.
- Configured middle/right-click paste takes precedence over application mouse tracking. Fixed Kitty images disappearing during synchronized redraws and improved monospace font fallback and unavailable-font notices.
- Local Shell executables can be overridden per device or restored to automatic detection. These paths are excluded from cross-device settings exports.
- Deleting saved Telnet, Mosh, or serial profiles removes their associated command history, and asynchronous restoration cannot bring deleted history back. Empty retirement prefixes no longer risk clearing all history. (PR [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712))

#### 🔌 SSH, tunnels, and device connections

- Added standalone SSH tunnel profiles for local, remote, and dynamic SOCKS5 forwarding, with Save and Start and optional application-startup activation. Tunnels can run without a terminal pane; profiles support cloud sync and encrypted `.oxide` import/export. Exiting the application stops the tunnels.
- SSH Agent authentication tries all identities before RSA algorithm retries, avoiding premature exhaustion of the server's authentication budget. Multiple Shell channels on one physical connection reuse accepted Agent forwarding.
- SFTP reuses available channels when the server limits SSH sessions, reducing failures caused by opening additional sessions.
- Host tools support servers that reject exec or require Shell/PTY access and correctly handle echoed probe commands. Commands whose results are unknown after submission are not automatically replayed. (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701))
- Telnet send and receive line endings are configurable independently. XMODEM upload blocks can use 128 or 1024 bytes.

#### 🔑 Privilege credentials and authentication

- Common SSH privilege credentials support host wildcards, with connection-specific credentials taking precedence over host matches and generic defaults. A unique match can optionally be filled and submitted automatically. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Prompt types and response modes are configured independently: password only, password followed by a separate TOTP response, or a combined password-and-TOTP response. Two-stage verification supports separate prompt matching and user hints; repeated second-factor requests fall back to manual input. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Encrypted connection exports include only common privilege credentials matching the connection's host and the TOTP credentials they reference. Imported copies remain scoped to the connection. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Metadata-only credential imports retain existing keychain references when identity, type, and connection scope match. Replacements clean up old secrets, and deferred cleanup preserves references still in use. (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703))
- Credential save failures retain the original persistence error. Failed cleanup is queued for retry rather than masking the save failure. (PR [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706))

#### 🎨 Appearance and AI

- Choose fixed light, fixed dark, or system-following appearance, configure application and terminal themes independently for each scheme, and assign the current appearance to a scheme.
- Unified transitions across sidebars, selection highlights, dialogs, notifications, and button feedback. Rapid changes and reversals continue smoothly from the current state instead of restarting and jumping.
- Interface motion consistently follows the Normal, Fast, Reduced, and Off profiles. Reduced removes movement and rotation while retaining subtle fades; Off updates the interface immediately without waiting for animations.
- The Knowledge workspace's Notes header now matches the navigation sidebar's translucent theme background for clearer structure over background media.
- Network requests use the operating system's certificate trust store, including installed corporate or proxy CAs. Model-refresh failures show clearer errors. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Nix packages preserve explicit certificate environment overrides and prefer host certificates. Model-refresh notifications avoid exposing raw server error bodies or credentials. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Fixed model-list discovery for custom OpenAI-compatible endpoints. Conversation images now appear above the text bubble.

#### 🧩 Plugin connections and remote desktops

- Plugins can provide live workbenches and persistent connection types that can be opened, edited, and deleted in Session Manager.
- Plugin connection profiles and credentials support cloud sync and encrypted `.oxide` import/export, including previews, change merging, and sensitive-data selection.
- Unified RDP single- and multi-monitor sizing: single-monitor resolution follows the window, while multi-monitor sessions use the active display layout and window resizing changes only local scaling. Improved layout updates when the internal display is disabled, external displays change, or sessions reconnect, preventing window dimensions from overriding multi-monitor layouts.
- macOS release packages use a newer SDK to align the system-control styling baseline. Intel and Apple Silicon builds explicitly target macOS 13.0 as the minimum, fixing build-version verification failures for Intel packages.

#### 👥 Contributors

- @BilityLeu: Shell-only SSH host-tool compatibility, remote IDE access in the terminal environment, and terminal/editor search improvements (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701), [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716), [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)).
- @m00nLi: Privilege-credential persistence and cleanup, and command-history deletion/restoration consistency (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703), [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706), [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)).
- @idxdy: Host matching, automatic filling, two-stage privilege authentication, and system certificate trust (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708), [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)).

#### 📌 Usage and upgrade notes

- The RDP display and resize-renegotiation fixes require RDP plugin 0.2.0, which requires OxideTerm 2.2.5 or later.
- Before converting the current terminal to IDE mode, return to an idle Shell prompt and handle any pending input. Terminal input is paused during conversion. Pure Shell file access requires Linux with GNU find, stat, grep, and coreutils; agent mode installs or reuses an agent in the selected environment.
- Automatic privilege filling is opt-in. A common SSH credential with the host pattern `*` applies to every host; configure patterns for the intended scope.
- Full changelog: [v2.2.4…v2.2.5](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.4...v2.2.5).

## 2.2.4

### 中文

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

### English

OxideTerm 2.2.4 adds image input, tool-result images, Xiaomi MiMo, and independently configured DeepSeek web search and page reading to OxideSens. It also improves SSH privilege credentials, command history, file navigation, and offline forwarding management, reorganizes settings and onboarding, and fixes cloud-sync initialization, host monitoring, and SSH reconnection.

#### 🖼️ AI image input and tool-result images

- Conversations accept pasted images and image files, with removable thumbnails in the composer. Sent attachments are saved with the conversation and remain available when reopening history.
- Image input supports OpenAI Chat Completions, Responses, Anthropic, and Gemini interfaces. Images undergo format, size, and request-budget checks and are resized before sending. Context budgeting includes estimated image tokens; unspecified pricing rules remain provisional, and provider-reported usage is authoritative.
- Corrected model capability detection: models known to lack image support show an error when adding attachments, while unknown custom models are no longer treated as text-only. Image capability can still be specified in settings.
- Switching to a text-only model with images in the conversation context asks whether to retain the images in history and continue with text only, rather than deleting the attachments.
- Tool-result images now flow through tool messages, model requests, and conversation storage, including MCP image results and ACP host-tool replies. Attachments remain separate from ordinary tool text output.
- Added Xiaomi MiMo provider configuration, with image-capability and reasoning-setting support for its models.

#### 🌐 Independent web tools and global subagent settings

- Added DeepSeek web search and page-reading tools with a search account configured separately from the chat model. Global AI settings can use a saved official DeepSeek configuration so other chat models can access the search service through tools.
- Search and page-reading results show source links and distinguish authentication errors, insufficient balance, rate limits, unavailable pages, and request failures. Page reading accepts supported public HTTP/HTTPS URLs.
- Subagent enablement, default model, and concurrency limits are now global. Conversations share the concurrency limit, and waiting tasks release their running slots. Disabling subagents prevents new subtasks while allowing running tasks to finish.
- Tool settings distinguish tool availability from automatic approval. Unchecked entries in the automatic-approval list can still run after confirmation; disabled tools cannot run. Subagents retain their parent task's allowed tools and approval rules.

#### 🔑 SSH privilege credentials and one-time passwords

- Added a common SSH privilege-credential scope for sudo, su, and custom password prompts. Connection-specific matches take priority, and local terminals retain a separate scope.
- At a password prompt, Enter fills a single matching credential. Multiple matches open a chooser showing name, type, and source, with arrow-key, Enter, mouse, and Esc support. Manual input or switching terminals closes the chooser.
- Full connection sync includes common SSH credentials when sensitive-credential sync is enabled; syncing selected connections leaves the common scope unchanged. Encrypted connection exports that include passwords carry connection-scoped copies, which do not become global defaults on import.
- Shared TOTP credentials now support editing connection bindings in settings, with replacements applied on save. CLI connection creation and editing can select an existing TOTP credential by name or ID, or remove its binding.

#### ⌨️ Command history and quick commands

- Saved SSH, Telnet, Mosh, and serial connections can optionally retain command history on this device across restarts. Restored history suggestions for Telnet, Mosh, and serial text consoles.
- History supports current-connection and all-connection scopes, pausing recording for a connection, deleting individual entries, and clearing history. Retention is configurable, with up to 10,000 entries across saved connections.
- Quick-command rules can match host addresses, connection names, or all fields, using wildcards and comma-separated patterns.
- Simplified the history scope selector and coordinated wallpaper-backed surfaces in the terminal input bar, quick-command panel, and command sender.

#### 📁 File navigation and port forwarding

- Added Go to Terminal Directory in SFTP, using the current or most recently used terminal on the same server, including detached SFTP windows. The customizable default shortcut is `⌘⇧G` on macOS and `Ctrl+Shift+G` on Windows/Linux. Terminal navigation does not automatically move the file browser.
- Local File Manager favorites can be reordered by dragging, and the favorites sidebar can be resized or reset by double-clicking its edge. Order and width are saved; system folders and drives keep their positions.
- Saved forwarding rules remain visible and editable while disconnected and can be saved or deleted offline. Save and Start uses the existing SSH connection flow without opening an extra terminal. (Issue [#694](https://github.com/AnalyseDeCircuit/oxideterm/issues/694))
- Stopping a forward retains its rule and disables automatic startup. Manually stopped rules remain stopped after reconnection; interrupted forwards retain their identity, and cleanup from an old connection does not affect its replacement.

#### 🎨 Settings, skills, and onboarding

- Unified setting labels, descriptions, control alignment, and narrow-window wrapping, while retaining suitable layouts for paths, proxy forms, numeric fields with units, and background previews.
- Skill management now offers name and description search, scope filtering, enabled counts, expandable details, and diagnostics for invalid, unreadable, or overridden skills, plus an Open Containing Folder action. Disabling a skill preserves its files.
- Reorganized AI provider and context pages to distinguish the current chat configuration, search-service configuration, and advanced context-capacity settings, with clearer tool-approval and subagent scope descriptions.
- External MCP controls separate the endpoint, listening port, pending approvals, and client permissions. Fine-grained permissions are grouped by function, with tool access and approval mode configured separately and existing permission semantics preserved.
- Coordinated wallpaper-backed tabs, cards, input controls, and terminal panels, limited accumulated opacity in nested surfaces, and softened sidebar separators. Text, accents, and media retain their own rendering rules.
- Refined the five-page onboarding flow with consistent widths and spacing, side-by-side connection steps and feature introductions, and expandable additional features. AI switches appear earlier, the background gallery has a bounded height, and the final page uses compact actions without duplicate shortcuts.

#### 🛠️ Connections, monitoring, and sync fixes

- SSH connection failures now reset only panes still waiting for a connection, preserving reconnects already starting a shell and preventing duplicate attempts. (PR [#682](https://github.com/AnalyseDeCircuit/oxideterm/pull/682))
- Fixed loss of temporary-node cleanup state when a reconnect and a new terminal open share a node and the reconnect pane is closed. (PR [#685](https://github.com/AnalyseDeCircuit/oxideterm/pull/685))
- X11 forwarding reports per-terminal negotiation success, missing local display or authorization, server rejection, and timeouts. Windows guidance now explains the local X server requirement; the SSH server assigns the remote `DISPLAY`.
- Remote platform detection explicitly uses a POSIX shell and supports SSH servers that accept interactive shell requests but reject exec requests. Unsupported shells no longer trigger repeated automatic integration-check notices.
- Host monitoring samples immediately on opening and retains existing data during refresh until replacements arrive. It distinguishes environment detection, unknown systems, and sampling failures, with a retry action. Fixed tooltip state leaking between list rows.
- Disconnected or failed VNC viewers remain stopped until an explicit reconnect instead of restarting during a redraw.
- Fixed first-sync initialization against WebDAV servers that return 409 when a sync directory's ancestor is missing. Failed or canceled initial sync attempts allow password setup to be retried, while existing encrypted data continues to use the password-rotation flow.
- Corrected scheduling of workspace startup and lifecycle timers for more consistent notification, background-state, and UI updates.

#### 📦 Build environments

- The Nix development shell now exposes graphics runtime-library paths and includes `libdrm` and Mesa, allowing `cargo run` inside `nix develop` to locate the required libraries. This fixes the development environment; reported packaged-app startup failures still require separate investigation. (PR [#688](https://github.com/AnalyseDeCircuit/oxideterm/pull/688))
- macOS builds locate the installed Metal toolchain through Xcode instead of relying solely on the default tool path. Metal Toolchain must still be installed locally.

#### 👥 Contributors

- @m00nLi: SSH reconnect-state and temporary-node cleanup fixes (PR [#682](https://github.com/AnalyseDeCircuit/oxideterm/pull/682), [#685](https://github.com/AnalyseDeCircuit/oxideterm/pull/685)).
- @sincerely-hello-world: Nix development-shell graphics runtime configuration (PR [#688](https://github.com/AnalyseDeCircuit/oxideterm/pull/688)).

#### 📌 Usage and upgrade notes

- Saving command history locally is off by default. When enabled, complete commands are written to an unencrypted local file, including any passwords or tokens in arguments. Recording begins when enabled; the default retention is 90 days, and 0 retains history indefinitely.
- Web tools require tool calling and an official DeepSeek account. Search queries and page URLs are sent to DeepSeek, and search and page-reading requests are billed separately.
- Image support depends on the actual model and endpoint. Estimated image tokens do not replace the provider's billing data.
- Full changelog: [v2.2.3…v2.2.4](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.3...v2.2.4).

## 2.2.3

### 中文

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

### English

OxideTerm 2.2.3 adds animated backgrounds, composable visual effects, and on-demand background packs, with complete appearance profiles for the system's light and dark modes and a redesigned first-run guide. It also makes cloud download, merge, and upload directions explicit and fixes SSH session reconnection, Linux paste editing, macOS remote desktop file clipboard synchronization, and update handling for installed and portable builds.

#### 🎨 Complete light and dark appearances and background editing

- Follow System Appearance now supports separate light and dark profiles, each containing an application theme, terminal theme, and background. System appearance changes update the interface, existing terminals, and background together without reconnecting sessions.
- Background settings separate image or video media, overlay effects, and interactions. Generated effects can stand alone or be layered over images, animations, and videos.
- Added nine-point alignment to control which part of a background remains visible after cropping. Media opacity, blur, a readability overlay, background scope, and enabled pages can be configured separately.
- Theme and editor previews show the background, transparency, and crop together. Theme editing uses a separate draft; cancellation restores the previous appearance.
- Media cards show their file format at the top left, retain deletion at the top right, and identify the active item. Fixed missing thumbnails for some videos and imported images.
- Controls now reflect the selected media and effect, hiding irrelevant playback-speed controls for static content. Fixed pointer offsets in new sliders and settings scroll jumps after changing options.

#### ✨ Generated effects and background interactions

- Added subtle texture, fog glow, light tides, combined tides and particles, meteors, depth particles, and water caustics. Effects expose applicable strength, color, size, speed, direction, roughness, sheen, or density controls, with default colors derived from the current theme.
- Effect strength and media opacity are independent. Strength behaves consistently with or without media, improving overlays that were too faint on images, videos, and animations.
- Added an optional Pause Effects While Typing setting. Animated media and effects pause during continuous input and resume approximately one second after typing stops.
- Added background parallax for static images and effect layers. Depth-particle layers move by different amounts while terminal text stays fixed.
- Added slow camera motion for static images, with pan, zoom-in, and zoom-out options, adjustable amount and speed, and edge coverage throughout the repeating motion.
- Added all-day lighting that gradually changes background light and color with local time, with morning, afternoon, evening, and night previews. Application and terminal themes continue to follow their configured light and dark profiles.
- Background changes now transition smoothly. Playback pauses when the window is inactive, hidden, or minimized and follows the existing reduced-motion settings.

#### 🎬 Native video playback and on-demand background packs

- Video backgrounds use macOS system media decoding, Windows Media Foundation, and Linux GStreamer. Native video buffers or textures can enter the corresponding graphics backend to reduce CPU copies and repeated uploads where supported.
- Software decoding and pixel-upload paths remain available. Automatic mode adjusts playback dimensions and frame rate under sustained processing load while preserving manually configured limits. Hardware acceleration depends on the device, driver, and video format.
- Backgrounds and previews share media processing results, schedule presentation by video time, and bound decode-ahead work and buffering. Supported paths perform scaling, cropping, and blur in the graphics backend.
- Fixed missing Windows video thumbnails and backgrounds when decoded buffers omit their row stride. Fixed color and opacity handling for opaque videos resized at 4K through the software path.
- Linux packages now include media decoding components and locate the bundled plugin scanner so packaged applications can discover their decoder support.
- Added a Background Media marketplace category and a Get More Backgrounds entry in the media library. Videos are distributed independently as optional packs; the application retains its existing static backgrounds.
- Installing a pack imports its declared media into the current configuration's library, including the portable data directory. Installation leaves the current theme and background unchanged. Imported media remains after uninstalling the pack and can be deleted separately from the library.
- The published OxideTerm Backgrounds 1.0.0 pack provides two original 3840 × 2160, 24 fps, 16-second loops, Dawn Mist and Night Flow, for light and dark appearances. Installation requires this host release or a later version.

#### 🧭 First-run guide and interface experience

- Reorganized onboarding into five pages: Welcome and Notices, Appearance, Connections and Operations, AI and Command Line, and Getting Started. Wide windows use columns; narrow windows adapt the layout, and the content area follows the window size.
- The first page uses a separate application mark and title, retaining language selection and essential information. Theme preview is concentrated on Appearance, and the final page focuses on opening a terminal, creating a connection, and importing connections.
- Centered step navigation and page numbering, reused existing entry and switching animations, made button colors follow the theme, and rewrote guidance more directly.
- New users see onboarding without the old-version migration introduction. Completion is saved before closing to avoid showing the guide again after restart; a failed save keeps the guide open with a message. (Issue [#666](https://github.com/AnalyseDeCircuit/oxideterm/issues/666))
- Translucent panels and sidebar regions now have softer edge definition that follows the theme and opacity, improving abrupt separators over backgrounds. Background and media rendering retain rounded clipping.
- Connection forms use installed-plugin state instead of repeatedly probing external programs during rendering. SSH agent discovery also avoids blocking probes, improving responsiveness when opening forms and switching remote desktop pages on Windows.
- Updated Windows background and interface rendering to reduce repeated graphics work. Fixed overlay dismissal states that depended on wall-clock time so they use the interface animation clock consistently.

#### ☁️ Cloud sync direction and first-device downloads

- Added a read-only View Cloud Configuration entry to inspect remote configuration before applying it.
- Sync previews explicitly offer Use Cloud Configuration, Merge Local and Cloud, and Update Cloud from This Device, with matching explanations and confirmation buttons.
- A new device discovering existing cloud configuration defaults to previewing Use Cloud Configuration. Confirmation downloads and applies it, establishes a sync baseline, and does not upload local defaults. Initial automatic sync also requires explicit confirmation. (Discussion [#663](https://github.com/AnalyseDeCircuit/oxideterm/discussions/663))
- Local preview edits remain in the plan; cancellation does not advance the saved sync baseline. Merging re-reads current local configuration to include edits made during the preview. All directions preserve excluded scope, and downloads require choices for conflicts already present in the cloud.
- Download completion records the correct cloud state and download history, retaining existing recovery and sync-password-change flows.

#### 🔌 Terminal, SSH, SFTP, and remote desktop fixes

- After a remote SSH shell exits, its reconnect button or Enter restores the session in the original pane, preserving pane identity and scrollback. SFTP, forwarding, and other consumers retain their ownership of the shared connection. (Issue [#669](https://github.com/AnalyseDeCircuit/oxideterm/issues/669))
- Remote shell integration failures now explain the cause, including unavailable SFTP, unsupported shells, read/write permissions, and incomplete installation, and clarify whether the SSH terminal remains usable. (Issue [#664](https://github.com/AnalyseDeCircuit/oxideterm/issues/664))
- Fixed the Linux multiline paste editor accepting Backspace and Delete but not typed characters. Text reaches the existing editor, editing keys are not forwarded to the background terminal, and content is sent only after confirming the paste. (Issue [#677](https://github.com/AnalyseDeCircuit/oxideterm/issues/677))
- Fixed SFTP mouse release clearing drag state before completing a drop, restoring upload, download, and conflict handling across panes.
- Fixed macOS RDP file clipboard synchronization. Connecting or returning to the window advertises locally copied files so the remote menu can recognize available files without a preceding paste shortcut, while avoiding echoing remote-origin files. (Issue [#670](https://github.com/AnalyseDeCircuit/oxideterm/issues/670))
- Fixed workspace reentry when closing a Linux window through its client-side titlebar.

#### 📦 Updates and portable builds

- Update completion releases the current workspace update before saving history and quitting, fixing the macOS old process reporting a crash during update shutdown.
- Windows in-app updates now launch the helper from the application, wait for the old process to exit, replace files, and start the new version, avoiding duplicate helper launches from the installer that interfered with automatic restart.
- Portable storage preserves the running package's update format: macOS application bundles, Linux AppImages, and extracted portable builds each select their corresponding package.
- macOS application replacement preserves bundle-local portable markers, configuration, and data directories, with rollback if replacement or data restoration fails.

#### 📌 Upgrade notes

- Background effects, typing pauses, parallax, camera motion, and all-day lighting are optional. Disable them for a static appearance. Playback performance and acceleration depend on hardware, drivers, and media formats; resolution and frame rate can be set manually instead of using automatic mode.
- Video packs are installed on demand from the marketplace and are not bundled with the application. Imported videos occupy space in the current configuration's data directory; uninstalling a plugin does not automatically delete imported media.
- Update shutdown, installation, and restart fixes are performed by the new client. The first upgrade from an older version still uses that older client's update logic.
- Full release range: [v2.2.2…v2.2.3](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.2...v2.2.3).

## 2.2.2

### 中文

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

### English

OxideTerm 2.2.2 moves ACP adapters, RDP/VNC engines, and Mosh transport into independently updated plugins, adds FIDO security-key authentication, and introduces the extensible v2 marketplace. Plugins can now declare language associations and embedded grammars dynamically, alongside improvements to plugin installation, AI conversations, file previews, and connection interactions.

#### 🧩 Marketplace and independent updates

- Switched the marketplace to v2: plugin summaries load first, with individual version histories fetched and verified on demand. The client continues to select the highest release compatible with the application and platform.
- Added sorting by name, recently updated, and newly listed, with the selection saved. Sorting applies to the complete filtered result before pagination; changing it returns to the first page while preserving search and category filters.
- Added an installation queue with individual installing, queued, retry, and cancel-queued states. Search, filters, pagination, and additional installation requests remain available during installation.
- Expanded marketplace and installed-plugin details display the license, with links to license text and third-party notices when provided by the plugin.
- Missing, disabled, or incompatible ACP, RDP, VNC, and Mosh plugins now show explicit guidance and a plugin-management entry, replacing ambiguous provider-unavailable messages after upgrades.

#### 🔌 ACP and remote connection plugins

- Codex and Claude Code ACP adapters, plus RDP, VNC, and Mosh executables, now load from marketplace plugins and update independently. The application retains its native chat, remote desktop, terminal, connection profiles, and authentication flows.
- ACP agents communicate directly with the application using standard ACP; RDP/VNC and Mosh use their dedicated protocols. Disabling, updating, or uninstalling a plugin stops its associated processes and sessions.
- Removed the ACP settings page. Installing and enabling an ACP plugin automatically creates its agent configuration without a startup-command form. Working directory, additional arguments, and environment variables remain optional settings.
- Added launchers for locally installed OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code, and Kimi CLI. These plugins discover and start the program; users must install and sign in to the corresponding official CLI first.
- Integrated Cursor question selection and plan confirmation, including single choice, multiple choice, approval, rejection, and cancellation, so agents can complete these interactions.
- Aligned the RDP/VNC footer with the workspace status bar and the SSH session expansion arrow with other connection types. Nix packaging also stops bundling the extracted remote desktop executables.

#### 🔐 FIDO security-key authentication

- Added integration with the FIDO Security Key plugin for SSH authentication using existing `ed25519-sk` and `ecdsa-sk` private-key files, with native PIN, touch, and cancellation prompts.
- Starts the signing provider on demand through private pipes, verifies protocol versions and signatures, and stops and reaps it on cancellation, timeout, or plugin retirement. PINs and credential handles are excluded from settings and logs, and temporary buffers are cleared after use.
- The plugin does not enroll keys, export device private keys, or cache PINs. Generate keys with FIDO-capable OpenSSH and configure the public key on the server first. Protocol and software-signing paths have been verified; real-device touch, PIN, and SSH login still need hardware validation.

#### 🎨 Dynamic language support

- Language plugins can declare language names, extensions, and exact filenames. The host discovers these associations and installation entries dynamically, allowing future languages without adding each one to a host-side list.
- Open editors and local or SFTP code previews refresh language support when plugins are installed, enabled, disabled, or updated.
- Plugins can include embedded grammars so mixed-language files such as Vue and Svelte highlight scripts, styles, and markup separately.
- Added marketplace plugins for XML, DTD, INI, Kotlin, Dart, Nix, Julia, Vue, Svelte, Slint, AWK, jq, Justfile, Groovy, Clojure/ClojureScript, Erlang, OCaml, OCaml Interface, and Typst. Lua, TOML, and YAML remain built in.

#### 💬 AI and workspace experience

- Replaced individual AI tool cards with compact flat activity lists that group related calls, show status, count, and duration, and expand to reveal calls and results.
- ACP context usage now uses agent-reported data instead of ordinary model-history estimates, avoiding premature context-limit warnings.
- Placed changing runtime observations after the stable prompt prefix, retaining current targets, state, and timestamps while reducing changes to the fixed prompt.
- Unified the start page's connection, terminal, import, and management entries as buttons, retaining recent connections and shortcut entries.
- Raised the local PDF preview limit to 100 MiB. Local audio and video play from the original files. Other local previews retain their existing limits, and SFTP preview limits are unchanged.

#### 🛠️ Connection and input fixes

- Enter in local and SFTP path bars now opens the typed path by default. A completion is opened only after explicit arrow-key selection; Tab still accepts completion, so suggestion timing no longer changes navigation. (Issue [#659](https://github.com/AnalyseDeCircuit/oxideterm/issues/659))
- Terminal context menus use their rendered size for positioning and correctly adjust at window edges, including scaled displays and plugin menus. (Issue [#658](https://github.com/AnalyseDeCircuit/oxideterm/issues/658))
- SSH interactive-authentication dialogs now use an opaque overlay and pause connection animations while awaiting input, reducing graphical work triggered by cursor and countdown redraws. (Issue [#612](https://github.com/AnalyseDeCircuit/oxideterm/issues/612))

#### 📌 Upgrade notes

- After upgrading, install and enable the ACP, RDP, VNC, or Mosh plugins you need from the marketplace. Existing connection profiles remain usable; consult plugin details for platform support and external-program requirements.
- FIDO integration and the new dynamic-language capabilities require OxideTerm 2.2.2 or later. Native process plugins still require approval to run local code.
- Marketplace v1 is permanently frozen, with its original URL, index contents, and packages retained. Future plugins and releases are published only to v2; older clients must upgrade the application to receive them.

## 2.2.1

### 中文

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

### English

OxideTerm 2.2.1 improves the plugin marketplace, on-demand language support, and file previews, with native plugin capabilities for workspace summaries, host discovery, and text tools. This release also upgrades cloud-sync merging and recovery, separates application and terminal themes, and fixes shared SSH disconnects during SFTP directory uploads, IDE multiselection, terminal input, and Windows console behavior.

#### 🧩 Plugin marketplace and on-demand languages

- The marketplace and installed-plugin pages use compact rows with descriptions, versions, status, and actions. Expanded details remove repeated descriptions and nested containers. Categories come from the catalog and also filter installed plugins.
- Both lists support pagination, defaulting to 10 entries per page, with a custom page size and direct page navigation. Page-size controls appear below the list, and enable/disable notifications use plugin names.
- Fixed focused search and pagination fields in the plugin manager not accepting text input.
- Refreshing the plugin list or enabling, disabling, or uninstalling another plugin preserves unchanged running plugins' navigation entries and views, fixing undeclared-tab errors in plugins such as Toolbox.
- Plugin navigation entries are grouped below built-in tools with a separator. Plugin sidebar panels now honor their declared bottom position. Plugin tabs reuse the application's page headers, native controls, and themes.
- Moved syntax support for 21 languages into independent plugins: C, C++, C#, CSS, Common Lisp, Elixir, Go, HTML, Java, JavaScript, Objective-C, Perl, PHP, R, Ruby, Rust, Scala, Swift, TypeScript, TSX, and Zig. Added file recognition and plugin entry points for Nginx, Terraform/HCL, and Protobuf.
- Kept 15 languages built in: Bash, Zsh, Fish, PowerShell, JSON, YAML, TOML, Markdown, Dockerfile, Make, CMake, Diff, Python, Lua, and SQL. Files remain editable when an external language plugin is missing, with a prompt to install syntax support.
- The marketplace selects the highest plugin version compatible with the host and platform, distinguishing available updates from newer releases that require an application upgrade. Installed plugins are checked again at startup after upgrades or downgrades; incompatible plugins retain their files and settings.

#### 🔎 Native file previews and plugin workspaces

- Local file-manager and SFTP previews can use installed PDF, SQLite, certificate, and binary-inspection plugins through the existing preview entry point.
- Local code previews also offer installation of missing language support. Read-only previews use the native editor and update highlighting after a language plugin is installed.
- PDF previews support page navigation. SQLite previews provide read-only native tables with table selection and pagination. Remote databases with nonempty WAL or rollback journals, or changes during download, are rejected to avoid displaying an incomplete copy.
- Certificate previews browse multiple certificates in one file and show validity dates separately from trust or revocation verification. Binary inspection displays format, architecture, and sections, with offset navigation through the existing hexadecimal preview.
- Closing a preview cancels its background work and releases remote temporary files without disconnecting other consumers of the shared SSH connection. Process plugins retain the existing enable-time approval for trusted local code.
- Added workspace summaries and navigation for Workspace Dashboard, supporting recent connections, active tabs, recording states, connection and plugin issues, and links back to application pages. Summaries exclude terminal content and diagnostic text.
- Host-source plugins such as Tailscale and Ansible can open the native connection form with discovered host metadata for users to review, configure authentication, and then save or connect.
- Text tools such as Toolbox can use multiline input, read-only results, copying, and chained operations. Terminal context-menu actions capture the selection at click time, preserve it across tab changes, and never send results back to the terminal automatically.

#### ☁️ Cloud-sync merging and recovery

- Cloud sync now combines independent encrypted snapshots from participating devices, automatically merging nonconflicting edits and retaining concurrent candidates for explicit resolution. Excluding a resource from sync does not delete it remotely.
- Added recovery records for interrupted application of connection, forwarding, settings, Quick Command, plugin, and credential changes. Upload retries reuse prepared data, while edits made during upload remain pending for the next sync.
- Desktop, CLI, and MCP share the synchronization flow, with CLI support for previewing merges before applying them. Legacy cloud data can be imported into the new mechanism without deleting the original objects, and older `.oxide` files remain readable.
- Fixed application-theme preservation when upgrading legacy backups and cloud-sync data.

#### 🎨 Themes and workspaces

- Application and terminal themes can be selected independently and viewed together in a workspace preview. Opacity offers finer adjustment near the opaque end of the slider. (PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650))
- Terminal color and appearance queries use the active palette. SSH palette updates are queued to avoid blocking the interface. (PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650))
- Workspace pages can share split-tab layouts. The IDE file tree supports modifier-key multiselection, range selection, and related batch actions, with a bottom bar aligned to other workspaces.
- The command palette finds saved local-terminal and WSL profiles. Launch failures surface in the workspace, and hovered list rows refresh correctly. (PR [#649](https://github.com/AnalyseDeCircuit/oxideterm/pull/649))

#### 🛠️ Connection, transfer, and terminal fixes

- Fixed shared SSH transport shutdown during SFTP directory uploads, which could also disconnect the terminal, with improvements to channel flow control and disconnect diagnostics.
- Restored saved authentication choices and persisted confirmed credentials only after successful authentication, against the connection that actually authenticated. (PR [#647](https://github.com/AnalyseDeCircuit/oxideterm/pull/647))
- Fixed TOTP autofill for echoed verification prompts such as JumpServer's, and SSH configuration discovery from the wrong directory in portable mode.
- trzsz and ZMODEM downloads honor the requested overwrite behavior.
- Fixed wide-glyph placement in bidirectional rows, IME caret positioning and preedit colors, touchpad scroll accumulation, and newline preservation in bracketed paste. (PR [#651](https://github.com/AnalyseDeCircuit/oxideterm/pull/651))
- Bundled a pinned ConPTY runtime on Windows and fixed pipe readiness, empty reads, Ctrl+J identity, and key-release pairing with delivered key presses. (PR [#648](https://github.com/AnalyseDeCircuit/oxideterm/pull/648))
- Fixed unchanged terminal rows receiving new timestamps when the window or timestamp gutter changes width, while preserving detection of meaningful styled-blank changes. (PR [#655](https://github.com/AnalyseDeCircuit/oxideterm/pull/655))
- Updated native UI dependencies and platform integration, and reverted tab hover changes that could trigger a duplicate-hover-style assertion.

#### 👥 Contributors

- @stabey contributed independent application and terminal themes, saved local and WSL profile discovery, SSH authentication restoration, terminal input fixes, and Windows console fixes. (PR [#647](https://github.com/AnalyseDeCircuit/oxideterm/pull/647), PR [#648](https://github.com/AnalyseDeCircuit/oxideterm/pull/648), PR [#649](https://github.com/AnalyseDeCircuit/oxideterm/pull/649), PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650), PR [#651](https://github.com/AnalyseDeCircuit/oxideterm/pull/651))
- @m00nLi fixed terminal row timestamps changing when the grid width changes. (PR [#655](https://github.com/AnalyseDeCircuit/oxideterm/pull/655))

#### 📌 Upgrade notes

- External language plugins and plugins using the new host capabilities require OxideTerm 2.2.1 or later and are installed separately through the marketplace. Consult each plugin's details for supported platforms and runtime dependencies.
- Upgrade all participating devices for multi-device sync. After importing legacy cloud data, the new client uses the new synchronization mechanism and does not write back to the legacy one. Self-hosted HTTP JSON backends must support the new object-listing and deletion endpoints.
- RDP and VNC remain bundled in this release; plugin migration is planned for a later version.

## 2.2.0

### 中文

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

### English

OxideTerm 2.2.0 introduces a Notification & Audit workspace, encrypted session recordings, and reusable TOTP credentials, bringing connection history, commands, file operations, and automated tasks into one place. This release also adds editing before terminal paste, improves local session management and quick-command groups, introduces Linux Nix packaging, and fixes cloud-sync crashes, Windows terminal output, and Linux recording recovery.

#### 📋 Notification & Audit Workspace

- Expanded the notification center into Notification & Audit, with views for notifications, audit records, session summaries, and session recordings. The audit switch is visible at the top of the page and is **off by default**. Enabling it captures subsequent operations; existing records remain readable after it is turned off.
- Added filtering by time, category, severity, source, and outcome, plus searches for content, connections, sessions, local accounts, and remote accounts. Record details show operation history, duration, the basis for an outcome, and exit codes or transferred bytes when available.
- Added session summaries with command, file-operation, other-operation, and connection counts. Open a session's related records or follow parent and child operations to trace the work triggered by a request.
- Distinguished user actions, the command bar, quick commands, broadcasts, AI, MCP, plugins, CLI commands, and system activity. Outcomes distinguish sent, succeeded, failed, cancelled, partially completed, interrupted, and unknown, with their supporting protocol response, exit code, or lifecycle event.
- Set default operation retention to **90 days and 512 MiB**. Days and capacity accept direct numeric input, from 1–3650 days and 1 MiB–64 GiB. Records are pruned according to these limits and can also be cleared manually.
- Added JSON and CSV summary export for the current filters. A separate protected-details export includes commands, paths, accounts, and endpoints in a plaintext file after confirmation.

To use it, open Notification & Audit from the sidebar, enable auditing at the top, and use filters or session summaries to review activity. Audit data stays on the device, with sensitive details stored encrypted.

#### 🔎 Connection, File, and Automation Coverage

- Added SSH auditing for host-key verification, authentication attempts, interactive authentication, connection state, shared-connection consumers, and reconnect stages. Terminals and file browsers sharing a connection retain their own session, channel, and physical-connection identities.
- Added connection and exit records for local terminals, Telnet, Mosh, serial sessions, and remote desktops, along with serial controls, Telnet controls, and remote-desktop clipboard and file transfers.
- Traced terminal commands, quick commands, broadcasts, and tmux operations back to their entry point. Command completion uses available shell integration or exit-code evidence; sending input alone retains a sent outcome.
- Covered local and remote file browsing, search, preview, opening, directory creation, copying, moving, renaming, deletion, uploads, downloads, and editor saves. Records also include transfer pause, resume, cancellation, interruption, and file-conflict decisions.
- Added auditing for port-forward creation, start, stop, suspension, restoration, and rule changes, plus host-panel operations involving processes, services, containers, scheduled tasks, and log queries.
- Added records for settings, connection profiles, keys and credentials, cloud sync, backup and restore, app lock, the portable vault, updates, and support reports. Credential management records actions and outcomes while omitting passwords, private keys, and tokens.
- Associated AI tool calls, background tasks, MCP requests and permission changes, plugin operations, and knowledge-base management with their originating requests. Authorization, denial, cancellation, and execution outcomes retain distinct states.

#### 🎞️ Encrypted Session Recording and Playback

- Added audit recordings for local terminals, SSH, Telnet, Mosh, and serial sessions, capturing displayed terminal output and size changes. **Output recording is off by default** and requires a separate confirmation when enabled.
- Stored recordings locally with encryption and excluded them from cloud sync. Keyboard input and terminal file-transfer payloads are not captured. Sensitive information displayed in terminal output can appear in recordings, as explained when recording is enabled.
- Added play, pause, restart, seeking, and playback-speed controls, with active, finished, interrupted, partial, and expired states. Playback reads content as needed instead of loading an entire long recording at once.
- Used bounded recording queues and background writes. Slow storage applies backpressure to terminal reads while input, cancellation, and closure continue to be serviced. Output and resize events retain their order, and capture gaps are identified explicitly.
- Fixed Linux PTY reads remaining disabled after recording capacity became available again, which could leave sustained output stalled.
- Set default recording retention to **7 days and 2 GiB**, configurable independently of operation-record retention.

To use it, enable auditing, open Session Recordings, and enable Record Terminal Output. Open a recorded session from the list to review it.

#### 🔐 Reusable TOTP Credentials

- Brought privilege credentials and TOTP credentials together under Settings → Credentials. TOTP accepts Base32 secrets and `otpauth://` URIs, with SHA-1, SHA-256, SHA-512, six or eight digits, and a configurable period.
- Allowed multiple SSH connections to share one TOTP credential, with an explicit selection for the target host and each jump host. TOTP works alongside existing password, key, or interactive authentication.
- Limited autofill to SSH authentication prompts. Defaults recognize prompts such as `MFA CODE`, `Verification code`, and `OTP`; custom regular expressions are supported. Autofill requires exactly one matching hidden input.
- Collected manual answers to other questions before generating a current code. Each authentication attempt submits a code automatically once, then uses manual input for further challenges. Concurrent manual authentication prompts are queued.
- Stored secrets in protected storage and kept credential references in connection profiles. Credentials can be edited, disabled, and shared, with deletion blocked while a saved connection still uses them.
- Preserved credential bindings in encrypted connection archives and cloud sync. Secrets are included only when sensitive credentials are selected and are restored into the receiving device's protected storage. Metadata-only synchronization does not reuse an old seed as though it were a newly rotated one.

To use it, add a TOTP credential under Settings → Credentials, then select it when editing an SSH connection or jump host.

#### ✍️ Edit Before Terminal Paste

- Added Edit Before Paste using the existing editor, with multiline editing, selection, and undo. The multiline paste-confirmation flow can also open the editor; content is sent only after confirmation.
- Added an explicit code-fence removal action for code copied from Markdown documents or conversations. Surrounding fences are removed only when that action is selected.
- Preserved original clipboard content and line endings when no edits remain, including after undoing all changes. Edited content retains the source's CRLF convention.

#### 💻 Local Sessions and Remote Terminal Management

- Gave saved local terminal profiles persistent sidebar session entries that group their running terminals, support expand and collapse, and can open additional terminals with the same startup configuration. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- Focused a running terminal when selecting its local session. Removing a session closes that profile's terminals and remembers its hidden sidebar state; reopening the profile from the session manager restores visibility and focus. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- Fixed Windows treating a temporarily empty PTY read as end-of-file, which prevented later terminal output from appearing. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- Kept SSH, Telnet, Mosh, and serial terminal panes and their output available after a session ends, making final errors and exit messages readable. Local shells retain their existing automatic close-on-exit behavior.
- Preserved the chosen sidebar visibility when opening sessions and restored that choice when leaving Zen mode.

#### 🗂️ Quick-Command Groups

- Allowed removal of preset groups such as System, Network, Files, and Docker. Their commands move into Custom, which remains the default destination group.
- Added drag handles for reordering groups in the quick-command manager, with the order retained after restart.
- Applied deletion and reordering only after saving succeeds. A failed save preserves the previous groups and commands.

#### 🛠️ Interface, Input, and Sync Fixes

- Fixed a state-borrow conflict while rendering cloud-sync previews that could crash related synchronization and local-export flows.
- Cancelled obsolete terminal resize requests when the viewport returned to its original size, preventing sidebar animations and similar changes from leaving the terminal with incorrect dimensions.
- Fixed adjacent scroll areas sharing interaction state, keeping their scrolling independent.
- Dismissed terminal context menus and serial-transfer menus when focus leaves the pane, and focused the relevant serial pane before opening its transfer menu.
- Consolidated manual X/Y/ZMODEM actions under Binary Transfer in the serial toolbar. SSH and other terminals continue to prompt for files or directories after detecting a remote transfer program. Failure notices now distinguish timeouts, protocol errors, file I/O, and oversized files.
- Fixed first-character caret positioning when replacing saved passwords, and extra session-log lines caused by repeated or chunk-split carriage returns.
- Added custom Chinese/CJK font names to both terminal and IDE settings. Restored an opaque notes background when no background image is configured.
- Made audit-event, session, and recording rows and separators fill the available width, and used the existing input controls for audit search and retention settings.
- Explicitly encoded Windows installer scripts as UTF-8 to preserve localized prompts across system code pages.

#### 🐧 Linux Nix Support and Documentation

- Added a Linux x86_64 and aarch64 Nix flake with application packages, a CLI entry point, a development shell, an overlay, and a NixOS module. Use `nix build .#oxideterm`, `nix run .#oxideterm`, or `nix develop`. (PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623))
- Recognized Nix installations and delegated updates to Nix. Packages include runtime resources, helpers, and desktop integration, with improved Linux video-preview dependency handling. (PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623))
- Updated the Nix SSH dependency hash, added package verification, and documented Nix builds, development, and dependency maintenance. (PR [#632](https://github.com/AnalyseDeCircuit/oxideterm/pull/632))
- Moved Nix validation into a dedicated workflow triggered by relevant file changes or manual dispatch.
- Added contributor walls and idle-memory comparisons to the localized READMEs and updated related user guides.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @dzzzc: Improved saved local-session sidebar management, removal, and focus, and fixed missing Windows PTY output after an empty read. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- @sgnay: Introduced Linux Nix packaging, NixOS integration, and Nix update detection, then improved dependency hashes, package verification, and maintenance documentation. (PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623), PR [#632](https://github.com/AnalyseDeCircuit/oxideterm/pull/632))

#### 📌 Usage and Upgrade Notes

- Auditing and session-output recording require explicit activation. Operation records and recordings have separate retention settings; turning auditing off preserves existing records.
- Audit records describe operations and outcomes observable by OxideTerm. The local account identifies the operating-system session, and command completion depends on information available from the protocol or shell integration.
- Exporting protected details creates a plaintext file. Session recordings remain encrypted on the device and are excluded from cloud sync.
- Update Nix installations through Nix. Other installations continue to use their platform packages or the in-app updater.

## 2.1.0

### 中文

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

### English

OxideTerm 2.1.0 expands the workspace with mixed panes across hosts, reusable local terminal profiles, richer theme previews, and collapsible serial and tmux control bars. It also improves sustained terminal output processing, AI message editing, and native window behavior. Happy Mid-Autumn Festival! Thank you for making OxideTerm part of your everyday work.

#### 🪟 Mixed Workspaces Across Hosts and Windows

- Added mixed workspaces with up to four panes in one tab. Local, SSH, and Mosh terminals can sit alongside SFTP, IDE, and port-forwarding pages, including pages connected to different hosts. A local development shell, a remote shell, remote files, and an editor can now share one working layout.
- Added edge-based tab placement. Drag a tab into another tab's content and drop it near the left, right, top, or bottom edge to place it beside the destination pane. A placement preview shows where it will land, and existing split dividers remain adjustable.
- Allowed a combined workspace to move into a separate native window and return to the main window while retaining its live sessions and split layout. Moving a page preserves its session and page identity rather than creating another connection.
- Kept file browsing, transfer dialogs, forwarding controls, keyboard focus, and input routing associated with their originating pane and window. Multiple SFTP or forwarding pages can retain their own working state, and a delayed action from a closed page does not fall through to another page.
- Updated pane-aware commands, file actions, and AI context to follow the focused content page within a mixed workspace. Multi-terminal context distinguishes each pane's session, target, and environment.
- Serial terminals remain separate tabs because their device access is exclusive. Mixed workspaces support the terminal and page types listed above; this release does not turn every application page into a splittable pane.

To try it: open the terminals or tool pages you need, drag one tab to an edge of another page, then repeat until the layout contains the desired panes. Move the combined tab to a new window when you want that workspace on another display.

#### 💻 Reusable Local Terminal Profiles

- Added saved local terminal profiles alongside saved remote connections. Profiles retain a name, command-line environment, starting directory, group, icon, foreground color, and icon background, making frequently used projects easier to reopen.
- Added connect-only, save-only, and save-and-connect flows. Saving a profile does not require its selected environment or directory to exist on the current machine; opening it validates the launch target and reports an unavailable environment or directory before registering a failed session.
- Integrated local profiles with session-manager search, groups, editing, deletion, and batch group operations. Opening a saved profile also records its usage through the existing profile store.
- Included local profiles in cloud-sync selection and previews, including field-level changes, conflict merging, and deletion records. A synchronized profile remains a launch configuration; the required command-line environment and directory must be available on the machine that opens it.
- Made new local splits inherit the source terminal's launch environment and use its known current directory when available. WSL starting directories are passed through the WSL launch arguments, including paths containing spaces.
- Grouped running local terminals under one Local Terminal entry in the active-session sidebar. The count reflects running local sessions, each child keeps its own title and icon, and New Terminal appears below the existing terminals.

To create a reusable entry, choose Local Terminal in the connection form, select the environment and working directory, give it a name, and save it. Open it later from the session manager like other saved configurations.

#### 🎨 Theme Discovery and Connection Icons

- Added palette swatches to the theme selector and a live terminal preview. Hovering a theme previews its colors without applying it to the workspace; clicking or confirming the selection applies it.
- Added keyboard preview navigation with Up, Down, Home, and End. Enter or Space confirms the previewed theme; Escape or Tab closes the selector without applying the preview. Opening the selector brings the current selection into view.
- Made custom-theme previews use their configured background, foreground, cursor, and displayed ANSI colors. Preview labels and guidance now follow the selected application language.
- Added color-preserving Linux distribution icons for Ubuntu, Debian, Arch Linux, Linux Mint, Gentoo, Rocky Linux, and NixOS. SSH sessions can select an icon from the detected remote distribution, while an explicitly chosen custom icon takes precedence.
- Clarified Automatic and Custom icon choices in SSH connection properties. Selecting either mode closes the icon picker, and the automatic mode explains how the remote system determines the icon. Distribution artwork attribution and licenses are included in packaged builds.

#### 🎛️ Clearer Serial and tmux Control Bars

- Replaced the dense capsule-button presentation with lightweight text controls and short vertical separators, matching the terminal command bar's visual style. Active settings, sessions, and windows use the theme's accent color; unavailable operations remain visually disabled.
- Split each toolbar into two rows. Serial connection details, device parameters, connection state, and port presence appear above the send/display modes, line-ending settings, local echo, refresh, Break, DTR, and RTS controls. In tmux control mode, sessions, windows, and status appear above rename, command, navigation, creation, split, resize, close, and detach actions.
- Added a fixed disclosure arrow at the far left of the information row. It hides or restores the lower action row while keeping connection information visible. Each pane retains its own expanded state during its lifetime, and the terminal viewport grows or shrinks with the toolbar.
- Gave the two rows independent horizontal scrolling, with the disclosure arrow staying reachable. Updated the terminal's content bounds and tmux message placement to account for the current toolbar height.
- Aligned child-terminal selection and hover backgrounds with their parent row's right edge across connection types, retaining the left tree indentation at narrow and wide sidebar sizes.

#### ⚡ Terminal Output and Snapshot Performance

- Batched long CSI parameter sequences, DEC line-drawing character runs, and OSC payload collection to reduce repeated per-byte work.
- Added bounded PTY read-ahead on macOS for sustained output, and reused contrast-adjusted styles and shared metadata when building terminal snapshots.
- Fixed an SSH rendering stall caused by reading tmux state while the parser was busy. Deferred output continues to schedule a redraw so the final received output can appear without waiting for another packet.

**OxideTerm 2.1.0 benchmark:** each workload processes **16 MiB**, with **1 warm-up and 3 measured runs**. The table reports the median elapsed time and median throughput. Run time: **2026-09-25 17:35:10 UTC**.

| Workload | Median elapsed time (ms) | Median throughput (MiB/s) |
| --- | ---: | ---: |
| Plain text (`plain`) | 111.104 | 144.009 |
| ANSI (`ansi`) | 131.939 | 121.268 |
| Unicode (`unicode`) | 146.536 | 109.188 |
| Long CSI (`long-csi`) | 124.260 | 128.763 |

The chart places these results alongside the previously published benchmarks, with 2.1.0 highlighted in gold. These measurements cover process-to-PTY throughput, not frame rate or GPU presentation.

![OxideTerm terminal throughput across releases — Mid-Autumn edition](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/34657ab9a2ffc0975660283c72f6a9618ab4ef42/.github/release-notes/assets/terminal-performance-2.1.0-comparison.png)

#### 🤖 AI Message Editing and Input

- Added multiline editing for historical messages, including explicit newlines, visual wrapping, and a bounded vertical editing area. Long edits keep the caret visible instead of being squeezed into a single-line field.
- Aligned mouse placement, selection, vertical caret navigation, and IME candidate positioning with the displayed text rows. Unicode text, empty lines, and both soft-wrap and explicit-newline boundaries are covered by focused checks.
- Corrected the AI sidebar composer's hit testing to use its visual wrapped lines. In mixed workspaces, AI context and tool targeting follow the active content page and identify individual terminal environments.

#### 🛠️ Native Window and Installer Fixes

- Preserved valid saved window dimensions when display information is not yet available during startup, including the Wayland startup path. A temporary bootstrap size no longer prematurely clips the saved size; known-display constraints and first-launch defaults remain in place.
- Updated Windows tray restoration to restore only minimized windows. A hidden maximized or fullscreen window keeps its existing size and state when shown again.
- Added a Windows installer preflight for applications holding files in the selected installation directory. The installer asks before requesting a normal shutdown, verifies that files are released before overwriting, offers retry when needed, and stops on cancellation or a silent-mode conflict. The staged automatic-update path remains unchanged.
- Localized the installer prompts and all new application labels across the existing 11 languages.

#### 🧪 Validation and Platform Scope

- Development validation covered terminal parsing, grid behavior, real local PTY replies and shutdown, SSH output rendering, tmux interaction, toolbar collapse/restore, theme preview data, and sidebar row geometry. The final terminal-view suite passed 221 tests with one manual test excluded; application all-target checks passed. Earlier performance validation also passed the terminal and grid suites, VTE all-feature and fixed-buffer configurations, and the native application build.
- The reported performance measurements were collected on macOS with an Apple M5. Native Windows execution and Ubuntu Wayland runtime validation for the platform-specific fixes remain pending. Automated and headless checks do not replace those platform checks.

## 2.0.31

### English

OxideTerm 2.0.31 adds independent terminal sync groups and standalone FTP/explicit FTPS connections, moves quick commands into a resizable bottom panel, and improves terminal history, AI interaction, and native window behavior.

#### ⌨️ Terminal Sync Groups and Commands

- Replaced global interactive broadcasting with groups of individual terminal panes. Multiple groups can run or pause independently, and input from a pane outside an enabled group no longer broadcasts to that group's members. Separate terminals connected to the same host can belong to different groups; each pane belongs to at most one group.
- Added per-pane isolation and resume controls, with the group name and syncing, paused, or isolated state shown above member terminals, including detached windows. Isolation stops both outgoing and incoming synchronized input without removing membership or replaying input afterward.
- Kept saved connection groups as templates for initial pane selection. Selecting a template does not start synchronization; new panes are not automatically recruited into an initialized group. Reconnected panes retain their group but remain isolated until manually resumed, and closing the last member disables the group.
- Routed quick commands through the invoking pane's active sync group while retaining per-target parameter expansion. The batch sender keeps its explicit target selection; its saved connection groups still select matching terminals independently of interactive isolation, with an explanatory hint in the interface.
- Moved quick commands from a floating card into a resizable panel below the terminal toolbar. Preserved categories, search, management, pinning, and parameter entry while keeping the terminal visible above; quick commands and the batch sender retain separate panel state.
- Added fuzzy history suggestions, match highlighting, a scrollable candidate list, and visible navigation hints. Selecting candidates keeps them in view; clicking fills the command line without executing, and accepting a fuzzy match replaces the query while handling Unicode input.
- Isolated terminal search state and focus per pane so searches in split or detached terminals do not share the wrong query or input target.

#### 📁 FTP, FTPS, and File Transfers

- Added standalone FTP and explicit FTPS connection creation, saving, editing, and opening through the existing file-transfer interface. Supported directory browsing, file and directory upload/download, file preview and editing, directory creation, renaming, and deletion.
- Added direct, global-proxy, and custom-proxy routing for FTP control and passive data connections. Used EPSV with a supported-server fallback to PASV, and kept data connections directed to the configured host. This release supports plain FTP and explicit TLS, not implicit FTPS or active-mode transfers.
- Validated FTPS certificates against system trust. Saved passwords use the existing credential store; FTP profiles and selected credentials participate in cloud synchronization and encrypted `.oxide` import/export under file-transfer connections.
- Added cancellation and timeout handling for FTP operations. Uploads use temporary remote files before renaming, downloads stage local data before replacement, and a failed remote rename does not delete the existing destination.
- Updated the SFTP dependency to `russh-sftp` 3.0.0 while retaining OxideTerm's maintained transport patches.

#### 🤖 OxideSens and AI Interaction

- Made the AI sidebar honor the configured AI submit shortcut, including custom modifier bindings. Plain Enter remains available for newlines when another send binding is selected; composition and visible completion selection do not accidentally submit a message.
- Added a sticky question header with a “Back to question” action while reading long conversations. Expanding or collapsing reasoning and tool details preserves the reading position; chat, model-selection, and tool-call controls received more consistent spacing and styling.
- Made command approval previews readable and clarified execution guidance to continue authorized work while respecting requests for diagnosis only and the existing approval policy.
- Bounded each visible-terminal observation to 30 seconds so missing completion signals no longer hold a single observation open for an extended period. Returning a shell prompt or captured output is distinguished from a confirmed command exit; observation does not interrupt the running command.
- Distinguished the local application's operating system from the selected terminal's environment, including SSH, Mosh, Telnet, and serial targets, to avoid treating remote devices as the local machine.

#### 🪟 Navigation and Native Interface

- Added command-palette searches using multiple keywords in any order, with matching across connection details. Widened the palette as space permits and added a full connection preview for identifying similar entries.
- Refined active-session navigation, session-manager search and actions, the welcome screen and shortcut hints, and plugin-manager spacing. Simplified batch-sender controls and improved panel transitions.
- Unified floating surfaces and added theme-aware transitions for sidebars, disclosures, menus, tooltips, and segmented controls, respecting reduced-motion settings. Kept connection forms opaque for readability over background images and rendered Markdown blockquotes as one rounded surface.
- Fixed detached-window input and window styling, including routing RDP/VNC keyboard and clipboard shortcuts to the window's own session. Fixed an entity re-entry failure while detaching tabs.
- Fixed scrolling in the terminal-trigger connection picker.

#### 🛠️ Platform Fixes and Validation

- Fixed Wayland startup sizing to preserve restored floating-window dimensions while respecting compositor-controlled maximized, fullscreen, and tiled states; state changes are recorded even when pixel dimensions stay the same.
- Stopped macOS frame callbacks during window teardown to avoid late rendering against a closed window.
- Compressed bundled MapleMono fonts with Zstd and reused application font assets for SVG rendering. Improved missing-character fallback and reduced diagnostics for successful font fallback.
- Updated affected interface text across all 11 supported languages. The maintainer ran the GUI before approving release. Before the version bump, application tests passed 775 cases with 7 ignored, and terminal tests passed 218 with 1 ignored; formatting, locale consistency, application checks, and the build also passed. These checks do not establish a complete cross-platform or multi-host runtime matrix.

### 中文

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

### English

OxideTerm 2.0.30 adds a native notes workspace with synchronized Markdown source and preview, expands document rendering, and brings proxy support to Telnet. This release also improves host monitoring, session management, configuration transfers, and terminal input behavior.

#### 📝 Notes and AI Knowledge

- Added a native notes workspace with notebooks, title-and-body search, file import, and note creation, renaming, moving, copying, cutting, pasting, and deletion. Compact file rows, a collapsible navigator, and notebook controls follow the application's existing theme and animation settings.
- Added Markdown source, read-only preview, and side-by-side source/preview modes. The split view updates while editing, supports dragging the divider between 20% and 80%, and synchronizes vertical scrolling in both directions using source positions, including virtualized preview content.
- Kept the same editor buffer, selection, cursor, and undo history when switching modes. Added Markdown formatting controls, autosave, explicit save, and unsaved-change handling when navigating or closing notes; conflicting saves retain the draft instead of silently overwriting stored content.
- Saved the last Markdown mode and split ratio as device-local preferences. They are excluded from cloud synchronization and `.oxide` exports, and importing settings preserves the receiving device's values.
- Integrated notes with the existing knowledge store and AI indexing actions. Unchanged chunks can retain embeddings; edited or removed content invalidates stale vectors. Save state and AI index state are shown separately, with clearer feedback when embedding configuration is missing or generation fails.

#### 📖 Markdown Rendering and Reading

- Preserved nested lists, multiple paragraphs within list items, and mixed Markdown/HTML structure. Added native handling for supported HTML blocks and inline formatting, collapsible `details` sections, image dimensions and alignment, and linked images. HTML support remains a limited native rendering subset; scripts, event handlers, and embedded active content are not executed.
- Improved mixed text, links, and inline formulas, including formula baseline alignment and formulas inside tables. Adjusted heading weights and sizes, paragraph spacing, table text, and code-block spacing for more consistent reading.
- Added preview text selection and copying, heading and footnote navigation, and relative document/image resolution. Wide tables and code content can scroll horizontally; source and preview views expose scrollbars for overflowing content.
- Replaced the previous Mermaid engine with background rendering through `mermaid-rs-renderer`, and connected diagram enlargement and localized feedback to note previews.
- Fixed missing images, incomplete scrolling to the document bottom, excessive overscroll, and blank preview frames during fast synchronized scrolling. Preview surfaces respect image-background transparency without imposing a fixed maximum reading width.

#### ⌨️ Terminal and Editor Interaction

- Added configurable previous-word and next-word terminal shortcuts to shortcut settings: Option+Left/Right on macOS and Alt+B/F on Windows and Linux by default. Bindings can be changed or disabled.
- Restored shell handling of Ctrl+L on macOS. The default host-side clear-screen shortcut is now Ctrl+Shift+L on all platforms; explicit custom bindings remain configurable.
- Suppressed shell-history suggestions while a TUI owns terminal input, including inline applications that report their working directory. Submitting commands through history navigation or completion also leaves shell-prompt input tracking, and TUI input is excluded from command-history recording.
- Added semantic coloring for UUIDs and complete hexadecimal MD5/SHA digests, plus short Git object IDs and container IDs in their corresponding command output. Existing ANSI colors and higher-priority URLs, paths, and quoted strings remain intact.
- Fixed terminal search refreshes pulling the viewport away from a manually selected scroll position, and focused the command-palette search field immediately when opening it.
- Improved the shared text editor's wrapping and scroll geometry using rendered font metrics, kept the caret visible while typing beyond the viewport, and fixed clipping of the final line. Multi-line selections highlight the selected rows while retaining the cursor line's distinct gutter highlight.
- Replaced the quick-command body field with the shared multiline editor and stabilized its form scrolling and overflow behavior.

#### 🔗 Connections, Sessions, and Transfers

- Added Telnet proxy choices for global settings, direct connection, and custom proxy configuration, reusing proxy authentication, remote DNS, and bypass-list behavior. Proxy settings survive saving and reconnecting and participate in cloud synchronization and `.oxide` import/export; sensitive credentials follow the existing encrypted transfer options. Older Telnet profiles continue to connect directly by default.
- Added session search and persistent active-session sorting by name or connected state. SSH algorithm lists can be reordered in the connection editor.
- Ran configured post-connect commands when opening another terminal from an existing active SSH session, using the current saved connection settings.
- Fixed missing-password prompting while preserving explicitly selected empty-password authentication, including saved connections and portable transfers. Temporary SSH connections now use the host-key confirmation flow before connecting.
- Fixed Windows command-line connection requests failing to reach an already-running application because of platform-specific instance-lock error handling.
- Unified local encrypted configuration archives with cloud synchronization's scope selection, item selection, and preview flow. Fixed WebDAV folder creation to build missing child folders beneath the configured endpoint without attempting to create the service root.
- Aligned connection-note fields with the basic-information section across connection forms.

#### 📊 Monitoring, Appearance, and Responsiveness

- Added theme-aware usage indicators and trend charts to Host Tools monitoring while retaining detailed system, storage, network, and latency values.
- Bounded pending monitoring notifications and retained sample history so a slow interface cannot accumulate an unbounded queue of samples. Stopping monitoring releases its retained history.
- Adopted Material file and folder icons across file-list surfaces, including language-specific icons, and included the icon theme's license in packaged distributions.
- Reduced repeated session-tree and sorting work, moved local directory listing off the UI thread, coalesced frequent serial-output updates, and reduced fitted background-image memory and repeated decoding.
- Fixed native menu language selection at startup and after language changes. AI command approvals now show temporary command previews, and pending AI history is flushed on exit even when no Tokio runtime is active on the calling thread.

#### 🧰 Maintenance and Validation

- Added bounded retries for macOS DMG creation when `hdiutil` reports a transient resource-busy error; other creation errors still stop packaging immediately.
- Moved the maintained `russh` dependency to a separate repository pinned to a specific revision, and applied the workspace's Clippy policy across application crates.
- Updated affected interface text across all 11 supported languages. The maintainer completed GUI validation before approving this release. The latest identifier-coloring changes passed 44 classification tests, 11 rendering tests, and the application build; Windows CLI handoff still needs Windows-specific runtime confirmation.

### 中文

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

### English

OxideTerm 2.0.29 expands OxideSens with more AI providers, resumable task execution, complete persistent history, and conversation archiving. It also improves terminal responsiveness and command observation, reduces editor memory and background work, and adds independent IDE typography settings.

#### 🤖 AI Providers and Task Execution

- Added OpenAI Responses API support with stateless history replay, including restoration of the conversation context needed for subsequent requests.
- Added a native xAI Grok provider with model discovery and model capability settings.
- Updated the recommended DeepSeek Flash model to `deepseek-flash`, with matching context-window and reasoning-level support. Existing Flash aliases remain recognized, and `deepseek-v4-pro` keeps its current name; saved custom model lists are not rewritten.
- Added task checkpoints and resumable execution, bounded condition waits, dependency-aware read scheduling, and classified recovery for interrupted or failed operations.
- Replaced manual context and response limits with automatic budgeting, and improved handling of follow-up instructions during running tasks.
- Added clarification questions during execution. An agent can present a question, wait for the user's answer, and continue the task.

#### 💬 Complete Chat History and Archiving

- Removed the conversation message-count cap. Persistent history retains messages, tool activity, subagent history, and alternative branches rather than discarding older messages at a fixed limit.
- Reworked history storage around incremental writes, separately stored metadata, chunked content, and on-demand message loading. Large conversations no longer require all message bodies to be loaded for browsing the conversation list.
- Added conversation archiving, an archived-conversation list, and restore actions. Archiving hides a conversation from the normal list while retaining its history; archiving alone does not cancel running work.
- Added separate indexed pagination for active and archived conversations. Startup loads the first 50 active conversations; archived conversations load when their list is opened, with additional pages available on demand. Clearing all conversations still includes histories outside the loaded pages.
- Fixed loading failures involving older history metadata. Existing history is migrated to the new store while the original database is retained. Conversations written after migration are stored in the new database and are not copied back to the old version's database.
- Added regression coverage for archive and restore persistence, metadata pagination, message preservation, and conversation switching without losing drafts.

#### 🖱️ Chat Display and Scrolling

- Added a chat scrollbar and improved scroll-position preservation when reading earlier messages, reducing jumps back to the current screen during content updates.
- Fixed a list-rendering borrow conflict that could crash the application during tool activity and history loading.
- Simplified tool activity presentation, removing internal activity navigation, JSON-path controls, and redundant “more content” rows. Messages display their complete activity content automatically.
- Fixed stopped or historical tool calls remaining in a spinning state, preventing continued animation and unnecessary redraws after the operation ended.
- Adjusted conversation-list heading typography and selected-row corners so the highlight follows the list's actual boundaries.

#### 🛠️ AI and Terminal Command Handling

- Removed the recurring manual terminal-control handback gate. Tool request ownership is released when the request ends, while stale requests cannot release ownership belonging to a newer operation.
- Improved command completion, cancellation, and owned-process cleanup. Stopping observation does not claim that an already-issued remote command has stopped.
- Improved output capture on shells without integration events. Stable output can be returned as a captured snapshot without being reported as a confirmed command exit.
- Kept AI command tracking functional when visual command marks are disabled.
- Kept privilege-authentication input local to the running command and improved isolation from ordinary terminal input handling.

#### ⚡ Terminal, Connections, and Remote Desktop

- Moved SSH terminal parsing to an owned background worker, reduced output copies, and bounded batch-flush latency to reduce UI work during continuous output.
- Fixed switching away from a terminal incorrectly marking already-displayed output as unread, including the first switch after opening a terminal.
- Fixed the command sender retaining keyboard focus after clicking a terminal pane.
- Improved RDP text pasting through acknowledged clipboard transfers.
- Added default connection names when editing unnamed saved connections.
- Fixed detached-tab cleanup after native window closure on Windows.

#### ✍️ IDE Mini and Editor Performance

- Added independent IDE font-family, Chinese/CJK fallback-font, and font-weight settings alongside the existing font-size and line-height controls. Editor settings can continue to follow the terminal defaults or use explicit overrides.
- Shared immutable document text across editor snapshots and save requests, and reclaimed unused text storage to reduce retained memory.
- Moved cancellable syntax work off the UI thread and avoided redundant queued work for superseded document versions.
- Reused syntax blocks, updated presentation indexes locally, and reduced temporary highlight copies and repeated derived calculations.
- Fixed editor callback ownership cycles and made caret-blink scheduling cancel correctly when the editor loses focus or is released.

#### ⌨️ Shortcuts and Validation

- Exposed context-specific and plugin shortcuts in settings, and fixed old shortcuts remaining registered after runtime updates.
- Expanded mixed-language terminal benchmark coverage and recorded SSH background-parsing measurements.
- Fixed CI formatting and asynchronous scheduler issues, and adjusted large-storage test timeout guards without reducing their data-preservation assertions.
- Updated affected interface text across all 11 supported languages. Focused archive, pagination, draft-preservation, and storage regression checks passed; the maintainer completed GUI validation before approving this release.

### 中文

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

### English

OxideTerm 2.0.28 adds AI message queues and optional subagent collaboration, expands encrypted credential sync and RDP proxy support, raises the IDE editing limit to 100 MiB with encoding preservation, and improves terminal interaction, session recovery, and settings navigation.

#### 💬 OxideSens Conversations and Subagents

- Added queued follow-up messages while a response is running, with editing, deletion, reordering, and send-now actions. Normal completion sends the next queued message; stopping or a failed turn keeps pending messages available for explicit continuation. Each message retains its originating conversation, model, and prepared context.
- Added separate steering and interrupt-and-send actions. Steering supplies additional instructions to a native run without replacing its model or permissions; interrupt-and-send cancels the current turn and submits the replacement before queued messages. Drafts and pending queues remain in memory and are not replayed after restarting the workspace.
- Added optional subagent collaboration for native AI conversations, disabled by default per conversation. Child tasks can inherit the parent model or use another configured model, with one to four runnable subagents across the application and a default of two. ACP sessions are not subagent backends.
- Added task-group progress, individual and group stopping, follow-up instructions, expandable task details, and parent/child token-usage reporting. Completed child history stays with its parent conversation; unfinished historical runs reopen as interrupted.
- Scoped delegated terminal, SFTP, and IDE access to the resources assigned to each task. User terminal input takes priority over queued AI work. Stopping an agent does not guarantee that an already-issued remote command has ended; unresolved terminal control requires explicit handling.

#### 🖱️ Terminal Input, Selection, and Display

- Added a setting to disable terminal command suggestions while preserving the current draft. Windows local PowerShell suggestions now read PSReadLine history.
- Added independent horizontal and vertical terminal padding, both defaulting to 1 px. Selection at the content edges no longer accidentally consumes input, and Shift-click can extend an existing selection.
- Added optional highlighting of other occurrences of selected text, with global and per-session controls in the existing highlighting interface. This feature is off by default.
- Kept selections attached to their original content during scrolling and scrollback eviction. Stabilized timestamp row identity, and restored free-type mouse positioning after leaving history search.
- Improved cell-aligned box, block, and other terminal graphics, and preserved the actual DirectWrite fallback font face on Windows to avoid incorrect glyph rendering.
- Fixed IME candidate positioning in alternate-screen applications such as Vim and tmux, including switching back from another terminal. Regression checks cover the terminal input-handler path; native Windows Chinese-input-method behavior still needs confirmation.

#### ⚡ Terminal Output and File Transfers

- Reduced repeated scanning and copying of ordinary terminal output while retaining the stateful detection paths for terminal control strings, graphics, triggers, and transfer protocols.
- Made local terminal snapshots defer a busy parser lock with bounded retries, reducing UI waits during continuous output without indefinitely postponing a fresh snapshot.
- Fixed long or truncated command-like output being mistaken for XMODEM/YMODEM transfer commands. Complete subsequent transfer commands remain detectable, including across input chunks.
- Made trzsz wait for complete handshake lines before starting a transfer, avoiding premature detection when protocol markers are split across reads.

Local benchmark results for OxideTerm 2.0.28, recorded on 2026-09-10 at 09:00:29 UTC using the [repository benchmark](https://github.com/AnalyseDeCircuit/oxideterm/tree/v2.0.28/benchmark): 16 MiB per workload, one warm-up and three measured runs. The table reports medians.

| Workload | Median time (ms) | Median throughput (MiB/s) |
|---|---:|---:|
| plain | 133.606 | 119.755 |
| ansi | 159.822 | 100.111 |
| unicode | 165.883 | 96.454 |
| long-csi | 153.803 | 104.029 |

These results measure process-to-PTY throughput, not completed rendering or input latency.

#### 🔌 Connections, Recovery, and Encrypted Sync

- Added restart recovery for standalone serial, Telnet, Mosh, RDP, and VNC session entries, including temporary sessions. Entries return disconnected; temporary credentials are not persisted and must be supplied again when reconnecting. This restores session entries, not past terminal output.
- Added SOCKS5 routing for RDP, including authentication, session-manager editing, and synchronization of its saved configuration. When an SSH gateway is selected, the gateway's own proxy settings take precedence; RDP's SOCKS5 settings apply when no SSH gateway is used.
- Extended the separately selectable encrypted credential-sync scope to standalone SFTP and Mosh authentication, RDP/VNC passwords, and supported SOCKS5/HTTP upstream proxy credentials. Restored secrets use protected storage on the receiving device rather than copied device-local keychain references.
- Preserved explicitly configured SSH algorithms during host-key preflight as well as connection setup. Improved SSH terminal-channel cleanup and retention of startup failures, and cleared expired keyboard-interactive authentication prompts.
- Restored revealing saved SSH passwords without replacing the saved credential, and preserved saved serial profile names in active sessions.
- Updated IronRDP to handle additional Font Map messages from RDP servers.

#### 📂 SFTP, IDE, and Knowledge

- Made the SFTP sidebar follow the active SSH terminal, with a pin action to keep a chosen server. Pending file selections are retired when the destination changes, preventing uploads to an unintended server. Reopening SFTP from session management preserves an existing full-tab view.
- Raised the IDE editing limit to 100 MiB independently of the file-preview limit, across local, SFTP, and remote-agent file access. Large-file mode disables syntax processing and wrapping to limit editing overhead.
- Preserved file encoding, BOM, and line endings when opening and saving. Added encoding and line-ending controls to the IDE status bar, including reopening with a specified encoding and choosing the save format. Text is normalized internally, and saving rejects characters that the selected encoding cannot represent.
- Added knowledge-document pagination beyond the first 100 documents, with page navigation and recovery when the final page becomes empty. Embedding configuration now has its own card and remains available before a collection is created.

#### ⚙️ Settings Organization

- Renamed the connection and network pages to clarify their scope, reorganized cards across General, Terminal, Appearance, Connections, SFTP, and IDE, and restored missing card descriptions. Terminal input now separates clipboard, mouse/link, and keyboard/suggestion controls.
- Moved external connection-link handling to Network & External Access and the terminal performance overlay to Help & About → Diagnostics. Clarified the two MCP directions, placed pending external MCP approvals before client management, and made client permissions expandable.
- Separated current-conversation subagent options from global tool concurrency. Corrected missing and misplaced search entries, removed unavailable targets, and expanded matching collapsed AI settings when navigating from search. Updated all 11 languages and platform-specific labels.

#### 🖥️ Desktop Interaction

- Fixed Windows animation-frame scheduling that could starve input and quit messages.
- Made connection tabs select on mouse press so fullscreen input-event ordering cannot clear a pending switch before release.
- Restored a consistently visible close button on non-blocking connection progress cards.

### 中文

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

### English

OxideTerm 2.0.27 expands terminal semantic highlighting, adds merging existing terminal tabs into split panes and more flexible session logs, and improves serial output, connection prompts, AI streaming, and desktop compatibility.

#### 🎨 Terminal Highlighting and Display

- Expanded command-aware highlighting for compiler diagnostics, Git status and diffs, systemd services and journals, test results, and Docker/Kubernetes resource states. Classification follows the command context rather than treating every matching word as a status.
- Added structured highlighting for `ls`, `stat`, `getfacl`, `df`, `free`, `ip`, `ss`, and `ping`, including file metadata, capacity, interface and socket states, and packet loss. File-listing parsing accounts for omitted owner/group columns and common GNU/BSD output differences.
- Added distinct colors for Unix read, write, execute, and special permission bits. Weekday and month names also use separate colors, including in ordinary output.
- Added nested bracket colors and subtle background bands for explicit error and warning lines. Semantic coloring continues to respect explicit terminal colors and manual foreground highlights; detected URLs no longer overwrite colors supplied by the shell.
- Added horizontal scrolling to reveal terminal columns obscured when timestamps are enabled, without changing the terminal's column count.
- Improved custom font-stack parsing so quoted family names and fallback fonts are handled correctly.

#### 🪟 Terminal Tabs and Session Logs

- Added horizontal and vertical merge actions to terminal tab context menus. Existing sessions of the same terminal type can be moved into the active tab as split panes without opening replacement connections.
- Added a configurable session-log root directory and relative subdirectory templates, such as `{session}/{date}`, for organizing logs by session and date.
- Added an unlimited log-file size option by setting the maximum size to `0`. Positive limits remain available; unlimited logging can consume additional disk space.

#### 🔌 Serial and Connection Reliability

- Added independent transmit and receive line-ending controls for serial sessions. Receive normalization handles CRLF split across input chunks; saved line-ending choices are retained in connection profiles and included in cloud sync.
- Fixed ordinary terminal output being held indefinitely when its trailing bytes resemble the beginning of a modem-transfer handshake. Incomplete ambiguous prefixes are released when their wait expires or the stream ends.
- Made connection and reconnection progress cards non-blocking. Dismissed cards remain dismissed across retries, and progress cards yield to keyboard-interactive authentication dialogs instead of covering the prompt.
- Preserved explicitly configured legacy SSH algorithm preferences when creating sessions from saved connections.

#### 🖥️ Desktop Compatibility and Credentials

- Fixed tab clicks near the top edge of macOS fullscreen windows and adjusted traffic-light controls to native sizing.
- Fixed macOS Keychain reads that could alter saved password text, including values that resemble hexadecimal data. Existing affected entries are read through the native Keychain path and migrated; macOS may request access during that migration.
- Normalized Windows ConPTY environment blocks to avoid conflicting case variants of environment-variable names.
- Removed duplicate entries from Linux local-shell discovery and improved checkbox visibility across the interface.

#### 💬 AI Chat

- Reduced repeated connection setup for AI chat and tool rounds by reusing the application's HTTP connection pool while keeping authentication request-scoped.
- Fixed streamed chat events being lost during window updates, improving continuity of incremental responses and tool activity.

#### ⚡ Terminal Performance and Contributor Documentation

- Fixed command marks retaining obsolete coordinates after scrollback eviction. New output is no longer mistaken for an old command, and retained output remains associated with its running command. A macOS Apple M5 synthetic renderer workload with 2,000 previous commands improved from approximately 4.5–4.8 ms/frame to 0.58–0.66 ms/frame; this is a workload-specific result, not a cross-platform throughput claim.
- Reused the current frame's logical-line index for semantic classification, avoiding repeated scans of wrapped lines without adding a persistent cache.
- Added development documentation covering crate responsibilities, platform setup, verification, runtime ownership, GPUI CE maintenance, debugging, sensitive data, settings, localization, benchmarking, and releases.

### 中文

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

### English

OxideTerm 2.0.26 adds configurable terminal font weight and multiline Quick Command editing, improves native drag-and-drop and input handling across all three desktop platforms, and repairs macOS Keychain compatibility without reintroducing duplicate startup authentication.

#### ✨ Terminal Display and Quick Commands

- Added a terminal font-weight setting from 100 to 900. Regular text uses the selected weight, bold terminal cells remain at least bold, and fonts without an exact face may select their nearest available weight.
- Replaced the Quick Command body field with a multiline editor. Enter and pasted line breaks are preserved so shell continuations, heredocs, and other structured commands can be stored without flattening them into one line.
- Limited Quick Command template expansion to the explicit `{{param.*}}` and `{{ctx.*}}` namespaces. Other double-brace syntax, including Docker Go templates such as `{{.LogPath}}`, now remains literal.
- Added deletion for every custom Quick Command group. A confirmation explains the operation, and commands in the removed group move to the built-in default group instead of being deleted.

#### 🖥️ Desktop Input and Drag Reliability

- Added macOS file and folder drag-and-drop for local terminal panes. Dropped paths are inserted as POSIX-quoted shell words with a trailing space and are never executed automatically; remote and non-terminal sessions do not accept this drop path.
- Fixed Linux text input for XIM methods that send `COMPOUND_TEXT`; malformed or unsupported input is rejected safely instead of being accepted as invalid text.
- Fixed a Windows redraw loop that could occur while editing SFTP and local file-manager address fields.
- Fixed Windows tab dragging that could remain active after the mouse button was released and interfere with later clicks.

#### 🔐 macOS Keychain and Managed SSH Keys

- Preserved multiline managed SSH private keys when reading from newer macOS Keychain implementations, and added a guarded recovery path for entries previously stored as hexadecimal text. Unencrypted recovery is persisted only after the public-key fingerprint matches the saved metadata; encrypted recovery is not rewritten before it can be validated with its passphrase.
- Restored opening encrypted connection data with a single Touch ID request instead of a password prompt followed by Touch ID, while retaining correct multiline managed-key reads.

#### 🧰 Package Compatibility

- Moved Linux arm64 release builds to the Ubuntu 22.04 runner and added an ELF symbol-version check that rejects binaries requiring newer than glibc 2.35, matching the existing Linux compatibility baseline for distributions such as Kylin V11.
- Added complete Windows installer file properties, including the package version, application description, and copyright metadata.

### 中文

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

### English

OxideTerm 2.0.25 refreshes the native GPUI desktop runtime, adds shared and independently authenticated SSH terminal splitting, aligns reconnect behavior across standalone protocols, improves session and SFTP organization, and resolves several Windows pointer, text-selection, editor-font, and native-window regressions while further increasing terminal throughput.

#### ⚡ Terminal Performance and Pane Workflows

- Retained physical terminal rows across scroll damage, reused generation-aware glyph data, batched native rendering work, and reduced repeated snapshot and paint preparation while preserving the existing fast path when no extra projection is needed.
- In the current reproducible 16 MiB benchmark, median process-to-PTY throughput reached 89.959 MiB/s for plain text, 94.358 MiB/s for ANSI output, 77.642 MiB/s for Unicode output, and 100.820 MiB/s for long CSI sequences. Compared with the published 2.0.24 release results, these are further gains of 8.6%, 3.0%, 10.9%, and 1.2% respectively.
- The benchmark used one warm-up and the median of three measured runs. It measures process-to-PTY throughput rather than completed rendering or input latency.
- Added the normal split controls to eligible SSH terminals, removed the distracting active-pane background highlight, and made split dividers visible at 3 px when idle, 4 px on hover, and 5 px while dragging without enlarging the layout footprint.
- Preserved tmux split dimensions, restored the cursor to the home position after clearing the buffer, kept `Ctrl+L` shell clearing intact, and stopped OxideTerm history suggestions from consuming Up/Down when the shell's own completion UI should handle them.

#### 🔗 Shared Connections and Reconnect

- Added multiple SSH terminals on one registry-owned physical transport. Closing one pane no longer disconnects sibling terminals, SFTP, port forwards, or monitoring consumers that still hold the node.
- Added an SSH profile option for independently authenticated new terminals while retaining the same split workflow and stable saved-connection identity. Shared and dedicated channels now use explicit consumer leases and clean up failed consumers without transferring node ownership to a pane.
- Reworked Serial, Telnet, Mosh, RDP, and VNC session records so disconnected sessions retain their original profile identity and can use the same explicit reconnect model instead of being replaced by another target.
- Coalesced repeated reconnect requests, cancelled stale retries cleanly, and prevented restored SSH node identifiers from colliding with live nodes. Serial device-open failures are now surfaced instead of leaving an apparently connected but unusable session.

#### 🗂️ Session and File Management

- Added drag-and-drop organization for saved connections and groups, including nested folders, group-wide drop regions, explicit child-group creation, rename and delete actions, and context menus located beside the group being changed.
- Simplified the Session Manager toolbar to one top-level **New Group** action; group-specific maintenance remains in each folder's context and overflow menus, while the shared editor continues to handle creation and renaming consistently.
- Optimized recursive SFTP deletion and transfer progress delivery with bounded scheduling, less per-entry coordination, cancellable work, and coalesced progress updates; restored keyboard focus for SFTP file-row navigation.
- Reordered connection forms so transport and endpoint fields appear before optional name, group, and notes metadata, and removed the retired standalone connection-monitor and macOS Launchpad entries from the application chrome.

#### 🖥️ Native Desktop and Editor Reliability

- Updated the vendored GPUI runtime and completed the application migration across macOS, Linux, and Windows, including refreshed text, scene, input, accessibility, scheduling, and native-window integration.
- Linux client titlebars now respect the desktop button side and order, hide unsupported minimize or maximize controls, maximize on double-click, open the compositor window menu on right-click, activate buttons on completed clicks, and route Close through the normal close-request flow.
- Repaired Windows pointer-capture and cursor reconciliation when mouse-up or capture-loss messages are missing, restored scenes after window blur, completed edge and corner resize hit testing, and cleared stale caption-button state. This prevents the persistent I-beam cursor and application-wide click lock seen after interacting with selectable text and controls.
- Constrained selectable text to measured glyph hitboxes, stopped zero-length selections from swallowing unrelated clicks, and prevented page headers, empty states, and controls from entering read-only text-selection ownership.
- Restored the configured terminal/code font in the editor on Windows, bundled the code-font resources needed by the refreshed runtime, and retained UI-font fallback for non-Latin glyphs. Static AI tool-call names are now localized consistently across all 11 supported languages.

#### 🔒 Security, Sync, and Portable Runtime

- Sandboxed Kitty local-file transmission behind an explicit per-session approval. Approved sessions receive a private transfer directory whose path is copied only after confirmation; the permission and directory lifetime end with the terminal session.
- Restored Cloud Sync and encrypted `.oxide` compatibility for authenticated archives created before SSH algorithm-preference fields were added, while continuing to reject payloads whose protected connection data was actually modified.
- Added opt-in portable automatic unlock using the current device's system credential manager. The portable password remains required after moving the folder to another device, and stale device credentials are removed before falling back to normal password entry.
- The maintainer completed GUI validation for this release; localization catalogs, registered tool-name coverage, release metadata, and composed bilingual notes are validated by the release preparation checks.

### 中文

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

### English

OxideTerm 2.0.24 adds native tmux control-mode sessions, parameterized Quick Commands, configurable session logging, named broadcast groups, cross-platform Kerberos authentication, richer remote-desktop workflows, and scoped terminal history while further improving terminal throughput and saved-connection routing correctness.

#### ⚡ Further Terminal Performance

- Reduced repeated work across PTY draining, snapshot conversion, text layout, link preparation, and rendering; compacted snapshot-cell storage and reused unchanged terminal data more aggressively; and batched common ASCII parsing and grid writes in the vendored terminal stack.
- In OxideTerm's reproducible 16 MiB release-build benchmark, median process-to-PTY throughput increased from 69.031 to 82.864 MiB/s for plain text, from 88.384 to 91.609 MiB/s for ANSI output, from 68.711 to 69.988 MiB/s for Unicode output, and from 96.685 to 99.644 MiB/s for long CSI sequences. These are further gains of 20.0%, 3.6%, 1.9%, and 3.1% over 2.0.23 respectively.
- Across both optimization rounds, 2.0.24 reaches 26.36×, 12.50×, 15.93×, and 9.78× the original baseline throughput for plain text, ANSI output, Unicode output, and long CSI sequences respectively.
- The comparison used the same fixture size, one warm-up, and the median of three measured runs. It measures process-to-PTY throughput rather than completed rendering or input latency.
- Corrected precise touchpad smooth scrolling so a new gesture preserves its fractional visual position and consumes the first pixel delta instead of briefly snapping in the opposite direction.

#### ✨ Native tmux, Session Logs, Broadcast Groups, and History

- Added native tmux `-CC` control-mode sessions with session, window, and pane actions, synchronized pane layouts, draggable dividers, rename and command prompts, and explicit detach or close controls inside the terminal workspace.
- Added configurable terminal session logging with global and per-connection policies, file-name and line templates, unique, append, or overwrite modes, optional ANSI control sequences, retention and size limits, and start, pause, resume, stop, and open-file actions. Automatic logging remains disabled by default because terminal output may contain sensitive data.
- Added named broadcast groups alongside temporary target selection. Group membership remains explicit, closed targets are not silently replaced, and the command sender continues to skip unavailable members instead of widening the target set.
- Restored compact Rich Input as a single-line text field with scoped ghost-text completion and an Up/Down history menu. Terminal history suggestions remain in process memory, are scoped to the relevant local session or SSH node, and are not stored in the operating-system credential store.

#### 🧩 Parameterized Quick Commands

- Added text, choice, and secret parameters plus target-context tokens for host, username, port, current directory, connection, group, and selection. Templates support explicit POSIX shell quoting and are expanded independently for each selected target.
- Added protocol and host-pattern availability, per-target previews, unavailable-target reporting, bounded expansion, and per-command confirmation policies. Commands approved by the user are frozen before dispatch so later target or input changes cannot alter the authorized payload.
- Secret parameter values use short-lived protected buffers, stay out of stored Quick Command definitions and diagnostic output, and hide expanded previews that would expose them. Risk classification and confirmation are applied to the final expanded command.
- Expanded Quick Command management across the desktop UI, CLI, plugins, Public MCP, terminal triggers, Cloud Sync, and `.oxide` transfer. Categories and commands now support explicit ordering, and desktop exports use atomic snapshot replacement.

#### 🤖 AI Provider Compatibility

- Aligned OpenAI-compatible model discovery, selector readiness, and chat execution. Local and private endpoints now reuse optional stored credentials and the same `/v1` fallback during readiness checks, while compatible keyless gateways remain selectable.

#### 🔐 SSH, Kerberos, and Connection Identity

- Added Kerberos-preferred SSH authentication on macOS, Linux, and Windows through the operating system's current credentials, with conventional fallback authentication, optional server identity, credential-availability feedback, and an explicit delegation warning and control.
- Added editable SSH negotiation order for key exchange, host-key, cipher, MAC, and compression categories, together with stage-aware connection progress, redacted connection traces, and progress cards that can be dismissed without cancelling the connection.
- Added operating-system connection handlers and an opt-in setting for external `ssh://`, `telnet://`, `mosh://`, `rdp://`, and `vnc://` links, including safe delivery from a second application launch into the existing workspace.
- Corrected Saved Connection reuse so route endpoints, complete proxy paths, runtime ownership, and workspace ownership must all match before an existing logical node or terminal can be focused. Profiles that share a host, username, and port remain logically isolated, while different ports are also distinct physical connection identities.
- Preserved local authentication material when synchronized connection metadata adds or changes Kerberos settings, so a metadata update cannot discard device-local passwords or passphrases.

#### 🖥️ Remote Desktop and SFTP

- Expanded remote-desktop file transfer with remote browsing, root and parent navigation, downloads, progress and cancellation, destination selection, and overwrite, rename, or skip conflict policies.
- Expanded VNC security compatibility with VeNCrypt Plain and SASL authentication over TLS, including verified X.509 variants, credential-aware subtype selection, bounded protocol exchanges, and protected handling of usernames and passwords.
- Added RDP network-quality profiles for automatic detection, local networks, broadband, and low-bandwidth links so visual effects and bandwidth hints can match the connection.
- Improved SFTP upload buffering, hardened streamed archive transfers with bounded errors, idle timeouts, cancellation, cleanup, and unpacked-byte progress, and stopped slow terminal working-directory discovery from prematurely failing otherwise healthy SFTP workflows.

#### ☁️ Backup and Sync Workflows

- Moved local encrypted `.oxide` import and export into the Cloud Hub so local backups and cloud synchronization live in one place while remaining available without configuring a cloud provider.
- Extended synchronized Quick Command and SSH metadata while keeping device-local secret values outside portable snapshots and preserving them across compatible updates.

### 中文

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

### English

OxideTerm 2.0.23 adds terminal-output triggers, substantially improves terminal throughput, strengthens cross-device Cloud Sync conflict handling, and fixes several SSH, Quick Command, semantic-highlighting, editor, and native-window workflows.

#### ✨ Terminal Triggers and Toolbar Workflows

- Added a global trigger rule library with per-session temporary toggles. Rules can be managed from Terminal settings and opened directly from the terminal toolbar, context menu, or Command Palette without losing the source pane.
- Added literal and regular-expression matching with case sensitivity, whole-word matching, named captures, immediate or next-line execution, optional delay, and a per-rule cooldown to prevent echo loops and repeated bursts.
- Added trigger actions for sending text to the matching terminal, running an existing Quick Command, and launching a local program. Direct-program arguments preserve argument boundaries, while Shell execution requires a separate explicit authorization and warning.
- Added scopes for all terminals, local terminals, or selected saved SSH, Telnet, Mosh, and Serial connections. Delayed and confirmed actions remain attached to the pane that produced the match and are cancelled if the pane, session, or rule is no longer valid.
- Kept trigger scanning incremental and bounded across fragmented UTF-8, ANSI control sequences, line rewrites, and chunk boundaries. Sessions without active rules retain a dedicated no-op path and do not enable full terminal-output events.
- Consolidated **Record Session** and **Open Recording** into one terminal-toolbar control with a compact action popover.

#### ⚡ Terminal Performance

- Optimized terminal output processing and high-density scrolling by eliminating repeated scanning, copying, scheduling, layout, and rendering work while preserving protocol detection and terminal compatibility.
- In OxideTerm's reproducible 16 MiB release-build benchmark, median process-to-PTY throughput increased from 3.144 to 69.031 MiB/s for plain text, from 7.330 to 88.384 MiB/s for ANSI output, from 4.393 to 68.711 MiB/s for Unicode output, and from 10.191 to 96.685 MiB/s for long CSI sequences. These results correspond to speedups of 21.96×, 12.06×, 15.64×, and 9.49× respectively.
- The comparison used the same fixture size, one warm-up, and the median of three measured runs. It measures process-to-PTY throughput rather than completed rendering or input latency.

#### ☁️ Cloud Sync Reliability

- Corrected structured synchronization when another device publishes an empty section, so deletions and empty baselines are applied instead of being skipped and later reported as false conflicts.
- Repaired conflict preview selection for empty connection, Quick Command, forwarding, profile, credential, application-setting, and plugin-setting sections.
- Kept **Pull & Preview** available when a real conflict needs inspection, and added a separately confirmed **Force Upload** choice for users who intentionally want the local state to replace the remote state.

#### 🔐 SSH and Connection Workflows

- Imported OpenSSH `RemoteCommand` into the existing post-connect command field, including supported token expansion and source-aware refresh behavior when `~/.ssh/config` changes.
- Fixed editing saved password authentication: typing or pasting now replaces the keychain-backed value without loading it into the form, while clearing an unfinished replacement restores the protected saved-password placeholder.
- Preserved jump-host and proxy-chain routes when saved connections are edited, synchronized, imported, exported, or opened through supported public connection workflows.
- Reorganized advanced SSH explanations into the existing information popovers for connection timeout, per-terminal authentication, agent forwarding, X11 forwarding, and legacy-server compatibility, reducing permanent form text without removing guidance.

#### 🛠️ Terminal, Editor, and Window Fixes

- Preserved semantic highlighting across wide and multi-column characters, including complete localized dates such as `6月22` instead of styling only part of the value.
- Restored scrollable Quick Command category lists and the confirmation view for commands that require approval, including long commands that exceed the visible panel height.
- Restored persisted normal, maximized, and full-screen window state after Wayland and macOS window-state transitions.
- Painted editor selections across empty lines and clipped horizontally scrolled editor content at the gutter boundary.

#### 🧰 Linux Build Maintenance

- Removed obsolete GTK, JavaScriptCoreGTK, Soup, and WebKitGTK development packages from the Linux dependency installer while retaining the DBus development files required by system-keyring integration. OxideTerm's native GPUI interface continues to render directly to the GPU and does not require a WebView runtime.

### 中文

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

### English

OxideTerm 2.0.22 is a feature-heavy update with several subsystem-level additions. It introduces independent and remote-to-remote SFTP workflows, a complete configurable terminal semantic-coloring system, richer saved connection profiles, and broad terminal, remote-desktop, editor, and native-window improvements while intentionally remaining on the 2.0 release line.

#### ✨ Standalone SFTP and Connection Workflows

- Added standalone SFTP profiles for cases where an SFTP endpoint must not reuse a saved SSH host, including servers with different SSH and SFTP ports or credentials.
- Added both local-to-remote and remote-to-remote transfer modes. Remote-to-remote profiles expose two independently authenticated endpoints, each with its own host, port, username, authentication method, initial directory, timeout, `ProxyCommand`, and upstream proxy settings.
- Added a dedicated advanced SFTP workspace that reuses the dual-pane file-transfer experience, keeps endpoint settings visually separated, and supports creating, saving, reopening, and editing standalone profiles.
- Added application-managed relays between two remote SFTP endpoints with bounded buffering and concurrency, so large transfers do not require loading an entire file or directory into memory.
- Added persisted restart recovery for single-file remote relays. Resume validates the profile, both endpoints, source identity, partial destination, and staging metadata before continuing; directory relays retain bounded in-session scheduling but do not yet resume after an application restart.
- Integrated standalone SFTP profiles with the Session Manager and connection-opening flows and preserved them through `.oxide` import and export, Cloud Sync, and the shared connection data model.
- Added a compact editable path field to the SFTP sidebar with remote directory completion, keyboard navigation, direct path submission, and synchronization with normal folder navigation without using the wider breadcrumb component.
- Added optional multiline notes to every saved connection type except local terminals. Notes survive editing, import and export, Cloud Sync, and public or command-line connection data paths, with a clear warning not to store passwords, private keys, or other credentials.
- Added SSH `ProxyCommand` configuration and persistence, and reorganized connection forms so transport selection precedes the endpoint-specific fields it controls.

#### 🎨 Terminal Semantic Coloring and Highlighting

- Added a semantic-coloring engine for otherwise unstyled terminal text while preserving explicit ANSI foreground colors, backgrounds, and text attributes emitted by terminal applications.
- Added distinct semantic classes and colors for commands, keywords, options, operators, strings, variables, comments, links, paths, network addresses, timestamps, numbers, errors, warnings, successes, and informational values instead of routing unrelated matches through one accent color.
- Expanded structured recognition for IPv4 and IPv6 addresses, MAC addresses, UUIDs, POSIX and Windows paths, URLs, localized dates, 12-hour and 24-hour times, elapsed and long-duration values, assignments, `key=value` fields, and common log status expressions.
- Added command syntax recognition for Bash, Zsh, Fish, and PowerShell and a specialized `ps` output parser that distinguishes process identifiers, resource values, states, dates, elapsed times, options, assignments, commands, and paths by column and context.
- Added punctuation and operator styling for pipes, assignment signs, separators, asterisks, and related shell symbols, including separate punctuation inside structured values such as the colon in a time.
- Added balanced multi-level bracket coloring for parentheses, square brackets, braces, and supported full-width pairs. Nested levels cycle through distinct colors, and unmatched delimiters are handled without recursively scanning the terminal buffer.
- Added built-in balanced and conservative schemes plus user-managed custom semantic schemes with per-class colors and create, import, export, select, and delete workflows.
- Added transient command-context highlighting that extracts literal query terms from `grep` and `rg`, limits each term to the corresponding command output block, and automatically expires it for later commands instead of creating a persistent rule.
- Reorganized the terminal highlight menu into semantic coloring, persistent keyword or regular-expression rules, and `grep` or `rg` command-context highlighting. Each layer can be controlled independently and overridden for the active session.
- Semantic coloring is disabled by default and remains available as an explicit global or per-session choice from the terminal highlight controls.
- Updated terminal row timestamps with clearer bracketed presentation while keeping timestamp display separate from text semantic coloring.

#### ⚙️ Compatibility, Performance, and Reliability

- Reduced redundant terminal scheduling, layout, and rendering work; bounded output draining and byte-aware backpressure; and reused scroll snapshots, rows, and layout results more effectively during high-output sessions.
- Kept semantic analysis limited to relevant visible logical lines, reused compiled schemes and cached layouts, and skipped semantic work entirely when the feature is disabled or the terminal is in an alternate-screen application.
- Added an RDP graphics-pipeline compatibility option for servers that render Progressive RemoteFX incorrectly, allowing those profiles to fall back to bitmap updates without changing the endpoint itself.
- Compactly reorganized remote-desktop session feature controls while retaining saved RDP and VNC behavior.
- Rebuilt stale GPU scenes after graphics-device recovery, stabilized Windows fallback-font identity, and applied the configured system-font fallback consistently.
- Restored native Linux client-window edge resizing and added a horizontal overflow scrollbar to the editor for long lines and wide content.
- Restored printable terminal input when the active shell remains visible but Workspace temporarily owns keyboard focus, matching the existing Enter, Tab, navigation, and protocol-key fallback without intercepting shortcuts or IME composition.
- Preserved shifted text correctly in Kitty keyboard mode, kept long Quick Commands editable, and prevented forwarding statistics events from feeding back into repeated updates.
- Preserved stored terminal options when command-line connection specifications are cloned.
- Preserved backslashes in Windows drive-letter and UNC private-key paths imported from SSH configuration files.
- Added copyable external MCP stdio JSON configuration so supported external clients can be connected without manually reconstructing the launch configuration.
- Refined the local-terminal form and editor selection behavior for consistency with the other connection workflows.

#### 🧰 Release Maintenance

- Consolidated redundant and low-value tests, replaced repeated setup with shared defaults or builders, and moved runtime-dependent PTY, network, thread, and platform behavior into integration coverage while retaining security, credential, persistence, migration, protocol-compatibility, and data-loss protection.
- Restored standalone SFTP synchronization snapshots and localization completeness checks across supported languages.
- Made stable release notes bilingual, with aligned English and Chinese sections for each new release.

### 中文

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

## 2.0.21

OxideTerm 2.0.21 adds controlled external MCP access, expands ACP and plugin interoperability, and improves SFTP, remote-desktop, Cloud Sync, and native window workflows.

### ✨ Highlights

- Added authenticated External MCP Control for editors, command-line agents, and other clients, with loopback HTTP and stdio access to explicitly granted connection, terminal, SFTP, transfer, forwarding, remote-desktop, recording, IDE workspace, Quick Command, addon, Cloud Sync, and Host Tools workflows.
- Added ACP presets for Gemini CLI and OpenCode, and allowed the built-in Codex and Claude Code adapters to consume session-scoped HTTP MCP servers without placing authorization values in process arguments.
- Added a searchable native plugin marketplace with compatibility, platform, checksum, installation, and update checks, and moved the complete Host Tools Dashboard example into the official plugin catalog.
- Added an embedded SFTP sidebar browser with a remembered sidebar, tab, or ask-each-time presentation preference while keeping transfers and shared SSH connections owned independently from the visible surface.
- Added SSH jump and proxy-chain support to saved RDP and VNC connections, direct CLI opening of saved SSH connections, and complete Telnet profile coverage in `.oxide` import, export, and Cloud Sync.

### 🛠️ Fixes

- Restored the main window's normal bounds, maximized state, and full-screen state across launches, retained valid secondary-display placement, and recentered windows that would otherwise reopen off screen.
- Initialized the OneDrive application folder before creating nested Cloud Sync objects, reused existing parents, and recovered cleanly when another client created the same folder concurrently.
- Preserved every saved connection profile type during structured synchronization and kept background MCP mutations, cancellations, revocations, and dependent refreshes aligned with their committed application state.
- Removed the unintended divider above installed plugins and retired the obsolete downloadable Wasm runtime installer from builds that do not include Wasm plugin support.

### 🔒 Security

- Kept external MCP credentials digest-only and device-local, required explicit tool-group grants, retained in-app approval for elevated access requests, and cancelled active work and released capabilities immediately when access is revoked.

## 2.0.20

OxideTerm 2.0.20 adds native Mosh and local-terminal workflows, refreshes session and start-page management, improves remote-desktop and Cloud Sync reliability, and expands terminal feedback and SSH controls.

### ✨ Highlights

- Added native Mosh sessions with SSH bootstrap, adaptive prediction, saved-profile editing, Session Manager and sidebar integration, `.xoide` import and export, and Cloud Sync support.
- Redesigned the start page around recent connections, local terminals, imports, Session Manager, and Cloud Sync, with responsive layouts for narrow workspaces and a clearer view of standalone active connections.
- Expanded Session Manager selection and batch group operations to saved serial, Telnet, Mosh, and remote-desktop profiles, and added complete in-place editing for serial and Telnet settings without disturbing active sessions.
- Added millisecond terminal timestamps, richer matched-text or logical-line highlight controls, and an optional accent for background tabs with unread terminal output.
- Added direct local-terminal launch from the connection flow, refined the terminal Git workflow with inline commit messages and clearer action grouping, and updated DeepSeek v4 reasoning support.
- Redesigned the connection runtime overview around pool usage, consumers, health attention, and refresh status, and allowed approved OxideSens tools to update non-secret Cloud Sync configuration.

### 🛠️ Fixes

- Improved RDP automatic reconnect and frame uploads, preserved sparse update regions through presentation, and reduced RDP and VNC work for incremental framebuffer changes.
- Repaired HTTP JSON Cloud Sync revision baselines, preserved configuration drafts across provider changes, reused snapshot encryption keys within one operation, and batched macOS credential authorization during imports.
- Made SSH connection timeouts configurable across saved connections, SSH config import, `.xoide` transfer, Cloud Sync, and CLI specifications while preserving imported timeout values.
- Preserved serial and Telnet profile identity and automatic-open metadata when editing, and ensured Telnet changes mark Cloud Sync state dirty.

## 2.0.19

OxideTerm 2.0.19 improves native window and terminal behavior, repairs Windows PowerShell and OneDrive compatibility, and simplifies supported update channels.

### ✨ Highlights

- Added native full-screen shortcuts with F11 on Windows and Linux and Control-Command-F on macOS, exposed the action in shortcut settings, and made macOS title-bar double-clicks follow the system preference.

### 🛠️ Fixes

- Prevented Windows PowerShell 5.1 from displaying OSC 7 directory-reporting bytes as visible `e]7;...` text in local and remote Shell integration.
- Made detached tab windows movable through native Windows caption handling, and made closing a detached window close its tab and local terminal instead of leaving the terminal active in the background; shared SSH node connections remain independently owned.
- Kept typed keys and pasted text flowing to selected broadcast terminals without re-entering the GPUI workspace entity during synchronous input delivery.
- Repaired OneDrive app-folder hierarchy creation by sending Microsoft Graph conflict behavior through the supported request URL annotation.

### 🧰 Release Maintenance

- Retired the GPUI Preview channel from runtime settings, updater selection, help content, and plugin compatibility while preserving Stable and Beta updates and safely migrating older saved channel settings.

## 2.0.18

OxideTerm 2.0.18 makes remote Shell integration safer across terminal clients, restores terminal and SSH interaction workflows, and repairs Windows Cloud Sync and OneDrive behavior.

### ✨ Highlights

- Migrated remote SSH directory reporting to standard OSC 7 while retaining legacy protocol parsing and in-place upgrades for existing integration packages; private editor enhancements now activate only for marked OxideTerm channels and safely remain unavailable when the server rejects the optional marker.
- Added complete editing for saved SSH proxy chains, preserving unchanged hop credentials, copying credentials into independent owners when needed, and resolving saved proxy authentication when connecting.

### 🛠️ Fixes

- Restored terminal input broadcasting for typed text, protocol keys, and paste operations without rebroadcast loops or widening AI and credential input scope.
- Prevented Tab Rename input from reaching the terminal behind its dialog, restored pane focus after the dialog closes, and stopped UTF-8 prompt glyphs such as `❯` from being mistaken for terminal control bytes.
- Preserved terminal-driven SFTP directory navigation when shared-session readiness or an older listing completes after a newer path request.
- Recovered valid Windows credentials when malformed chunk metadata exists, allowed damaged metadata to be replaced or deleted, and retained safe platform error context for Cloud Sync diagnosis.
- Repaired OneDrive app-folder uploads with supported create-conflict semantics, more precise permission and conflict classification, and actionable operation and request identifiers.

### 🔒 Security

- Suppressed private editor OSC messages in tmux, GNU screen, and Zellij shared panes, removed private OSC clipboard payloads from terminal recordings across fragmented and oversized messages, and zeroized captured payload buffers after use.

## 2.0.17

OxideTerm 2.0.17 strengthens Windows SSH, SFTP, and RDP workflows, adds terminal tab naming and optional SSH close-confirmation suppression, and improves AI provider compatibility and settings polish.

### ✨ Highlights

- Added terminal tab renaming from attached or detached windows while preserving the existing pane and session.
- Added direct custom model ID entry for AI providers and consolidated system monitoring into the Host Tools sidebar instead of a duplicate full-page health view.
- Added an opt-out checkbox to SSH close and disconnect confirmations, persisting the preference only after the user confirms the action.

### 🛠️ Fixes

- Preserved credentials entered during SSH connection tests when saving a connection, allowed unavailable X11 forwarding to fall back to a normal shell, and applied saved X11 policy changes to subsequent shells without restarting the application.
- Made RDP display resizing recover through a controlled reconnect with stale-frame isolation instead of leaving the remote view stalled or incorrectly sized.
- Prevented SFTP downloads from silently overwriting local files, strengthened collision and resume validation, and restored text-editor keyboard input on Windows.
- Stored oversized Windows Credential Manager values, including long OneDrive tokens, in bounded chunks and restored them transparently.
- Kept AI model chips visible in narrow provider cards, showed successful SSH connection tests with the success color, and stopped broad conversational wording from forcing unnecessary AI tool calls.

### 🧰 Release Maintenance

- Added an artifact-repair workflow that can republish successfully built native packages without rebuilding unaffected platforms.
- Updated issue intake to close reports from superseded major versions with a bilingual upgrade notice while retaining reminders for older stable patch releases.

## 2.0.16

OxideTerm 2.0.16 adds searchable settings, contextual nested session groups, and secure SSH X11 forwarding while improving terminal startup, remote previews, remote-desktop compatibility, and modem transfers.

### ✨ Highlights

- Added localized settings search with ranked results and direct navigation to matching sections and controls.
- Expanded Session Manager group management with contextual creation, child-group creation without typing full paths, rename and delete actions, and made the tree layout the default and first view option.
- Added persistent trusted and untrusted X11 forwarding for SSH connections, including OpenSSH configuration import and synchronization, local display and xauth preparation, spoofed-cookie handling, forwarding timeouts, and connection-owned channel routing.
- Allowed user-configured MCP server commands without a built-in executable allowlist while retaining structural validation and explicit settings ownership.

### 🛠️ Fixes

- Restored output-independent terminal polling so first and subsequent SSH terminal panes no longer wait for remote output or the deferred PTY timeout before applying their real viewport size.
- Kept terminal processing bounded under heavy output with incremental snapshots, asynchronous search and image preparation, render caches, and byte-aware backpressure while preserving responsive startup scheduling.
- Reused the full text editor for SFTP text and Markdown previews, restoring consistent keyboard, selection, scrolling, and rendering behavior.
- Accepted RDP progressive graphics updates that legitimately omit an optional context and launched local Zsh sessions as non-login shells to avoid duplicate login initialization.
- Strengthened X/Y/ZMODEM transfers with transactional downloads, collision-safe file persistence, stricter frame validation, peer cancellation, resume handling, and safer filename processing.

## 2.0.15

OxideTerm 2.0.15 substantially expands OxideSens with application-aware tools, background tasks, Agent Skills, and modern MCP interoperability while improving AI context accuracy, terminal efficiency, and remote-session reliability.

### ✨ Highlights

- Expanded OxideSens tools across interactive terminal control, prompt and command completion waits, RDP, VNC, serial and Telnet sessions, Host Tools, forwarding, plugins, Cloud Sync, credentials, and scoped memory, with the same capabilities available to ACP backends through the application bridge.
- Added cancellable one-shot, interval, and condition-based background tasks owned by each conversation, including visible task state and bounded execution rules.
- Added bounded Agent Skills discovery, explicit skill and resource loading, chat completion, settings visibility, and a portable `skills` directory that is preserved across application updates.
- Added dual-era MCP negotiation that discovers modern servers first and falls back to legacy initialization, with protocol-specific tool and resource handling for compatibility across server generations.

### 🛠️ Fixes

- Corrected AI context accounting across system instructions, tool definitions, skills, ACP handoff, compaction, and continuation turns, and changed conversation history badges to report logical user turns instead of raw stored message rows.
- Improved the AI input surface with correctly layered skill and mention completion, clearer context-capacity feedback, responsive status controls, stable IME composition, and multiline placeholders that no longer interfere with editing.
- Added terminal control and navigation keys, TUI-aware output waits, and tracked command completion and exit status so AI workflows can operate interactive programs without relying on blind text submission.
- Reduced terminal memory and high-output pressure by loading the optional CJK font only when required, coalescing redundant wakeups, and bounding layout caching.
- Restored authentication for additional SSH terminal sessions, SFTP editor keyboard ownership, and Cloud Sync form focus, and updated the remote-desktop codec dependency for broader progressive-codec compatibility.

### 🔒 Security

- Added a read-only AI safety mode and category-level tool policy controls, keeping observation separate from mutating, destructive, credential, and interactive operations while preserving explicit approval boundaries.

## 2.0.14

OxideTerm 2.0.14 unifies ACP and ordinary AI conversations, makes long chats and privilege prompts more reliable, and improves portable credentials, SSH Agent routing, terminal input, and remote compatibility.

### ✨ Highlights

- Integrated ACP agents into the existing OxideSens chat surface, allowing ordinary models and ACP backends to alternate within one conversation while preserving message ownership, incremental handoff, cancellation, and session lifecycle.
- Added an authoritative, capability-scoped AI runtime context so approved terminal, SFTP, IDE, connection, and workspace state is projected consistently without exposing internal runtime handles or unredacted secret-bearing data.
- Added configurable custom SSH Agent endpoints to new and edited SSH connections, including imported `IdentityAgent` values, while preserving automatic system Agent discovery when no override is selected.

### 🛠️ Fixes

- Rebuilt sudo and su password-prompt detection at the decoded local and SSH session boundary, so the first prompt is available immediately even for shell-history commands, split output, localized prompts, and retry flows without leaking full terminal output into the UI event path.
- Virtualized long AI conversation rendering, preserved per-message backend attribution, and limited tool-result progress indicators to the tool call that is actually being summarized.
- Migrated portable Vault credentials to stable account identifiers, allowing managed SSH keys, connection passwords, private-key passphrases, and privilege credentials to remain accessible after moving the portable directory to another machine or operating-system account.
- Restored clipboard editing in managed SSH key dialogs and added an optional right-click terminal paste setting alongside the existing middle-click behavior.
- Restored the compact command input layout and cursor behavior, cleared submitted commands correctly, and kept QuickBar commands on a single horizontal row.
- Updated the RDP ClearCodec dependency to decode valid short vertical-band regions that previously failed during compatible remote-desktop sessions.

### 🔒 Security

- Kept privilege-prompt classification independent from credential retrieval: terminal sessions emit only bounded semantic prompt events, while scoped secret lookup, confirmation, zeroization, and direct PTY writes remain owned by the application boundary.

## 2.0.13

OxideTerm 2.0.13 introduces an advanced terminal command sender, completes portable-mode updates and storage, and substantially strengthens native workspace ownership while resolving important Windows, remote-desktop, font, and AI compatibility issues.

### ✨ Highlights

- Added a unified terminal command sender with compact and expanded layouts, multiline text and hexadecimal input, line or character pacing, configurable intervals and repeat counts, multiple sender documents, progress and cancellation, and current, all, or explicitly selected terminal targets.
- Added per-connection terminal behavior overrides for text encoding and Backspace and Delete sequences, with persistence, import, cloud synchronization, and editing support while retaining application defaults when no override is selected.
- Enabled automatic updates for portable Windows builds and completed portable initialization for application data, secrets, plugins, logs, update staging, and runtime paths without writing those resources into installed-mode locations.
- Reworked native workspace ownership across terminals, tabs, settings, Host Tools, plugins, forwarding, AI, remote desktop, connection monitoring, and updates so background work is actively delivered and cancelled by its owning GPUI entity instead of being polled from the root renderer.

### 🛠️ Fixes

- Fixed Windows Server 2022 RDP sessions that failed while decoding valid single-color ClearCodec RLEX regions, and preserved the original protocol error instead of replacing it with a later closed-pipe message.
- Fixed Windows local file navigation when switching drives and kept keyboard path-completion selection visible as it moves beyond the current popup viewport.
- Corrected bundled JetBrains Mono family resolution and glyph metrics across native text backends, preventing abnormal terminal spacing when the built-in font is selected.
- Preserved Gemini signed tool-call parts across streaming and continuation turns, preventing valid tool workflows from losing provider-required metadata.
- Added AI conversation renaming, Enter-to-confirm editing, dated conversation and message timestamps, and multiline editing for memory and system prompts.
- Restored toggle behavior for active sidebar sections, preserved the previous sidebar state when opening Settings, centered compact command input, and moved the terminal performance overlay to the upper-right corner.
- Applied the OxideTerm application icon to the Windows installer and uninstaller interfaces as well as installed-app registration.

### 🧰 Release Maintenance

- Made terminal playback, SSH keepalive, and reconnect timers explicitly owned and cancelled by their GPUI entities, eliminating timing-dependent cross-test scheduler failures seen in parallel CI.
- Added the missing localized generic error status used by remote Shell integration and expanded packaging regression coverage for Windows installer icons and portable updates.

## 2.0.12

OxideTerm 2.0.12 substantially expands native remote desktop and SSH Agent workflows, adds richer asset and first-run appearance controls, and fixes several terminal, connection, and cloud-sync interactions.

### ✨ Highlights

- Expanded native RDP and VNC support with persisted session options, negotiated capability reporting, stronger VNC security policies, improved display and input handling, audio redirection, and richer clipboard interoperability.
- Added saved RDP and VNC assets to the session manager, including editing, selection, custom icons with independent foreground and background colors, and cloud synchronization alongside existing connection resources.
- Completed SSH Agent authentication and forwarding across supported endpoint types, including OpenSSH certificate identities, `ForwardAgent` and `IdentityAgent` imports, macOS Agent discovery, Windows named-pipe discovery, connection-pool isolation, and visible forwarding rejection errors.
- Expanded first-run appearance setup with bundled and custom terminal fonts, light and dark themes, background guidance, animation controls, and a continuous corner-radius slider.
- Added built-in light palettes and made password and private-key passphrase fields revealable while users enter or edit their own credentials.

### 🛠️ Fixes

- Fixed abnormal character spacing when the bundled JetBrains Mono font is selected on macOS by aligning embedded font metadata with the runtime family name.
- Preserved SSH Agent authentication and asset appearance settings when editing saved connections and other managed resources.
- Kept file-manager path completion navigation intact and added a terminal setting for recognizing local file paths as clickable links.
- Made keybindings explicitly removable without forcing a replacement shortcut.
- Corrected the cloud-sync automatic-upload toggle so the form reflects and saves the selected behavior consistently.

### 🧰 Release Maintenance

- Hardened GPUI draw lifetimes and platform dispatch behavior, expanded platform-focused checks, and documented the maintained GPUI-CE patch set.
- Added recoverable issue-maintenance automation and refined contribution and issue templates around the repository's current support policy.

## 2.0.11

OxideTerm 2.0.11 adds resilient SCP fallback and editor-aware Free Type Mode, improves IDE and terminal reliability, and avoids eager Metal memory allocation on macOS.

### ✨ Highlights

- Added legacy SCP as a compatibility transfer protocol for POSIX hosts, with an Auto mode that continues to prefer SFTP, explicit protocol settings, file and directory transfers, progress and cancellation, restart-aware retry behavior, and capability-gated plugin APIs.
- Expanded Free Type Mode with configurable Copy, Cut, and Paste actions, matched-bracket selection, true movement or copying of command selections, and insertion from command history while keeping the remote line editor authoritative.
- Validated ordinary, Emacs, and Vi command editing against real PTY-backed Bash, Zsh, and Fish sessions, and added opt-in Vim, Neovim, and Emacs adapters that expose bounded editor state without weakening alternate-screen or mouse-tracking protections.

### 🛠️ Fixes

- Prevented Sixel, Kitty graphics, iTerm image, and other terminal control-string payloads from being mistaken for ZMODEM, XMODEM, or YMODEM transfers, while preserving detection immediately after the control string ends.
- Completed the IDE folder path field with focus, IME composition, selection, clipboard actions, grapheme-safe deletion, and pointer positioning; aligned editor cursors and selections with shaped CJK and emoji text and made conflict overwrite reliably bypass stale version preconditions.
- Preserved Ctrl+B as the tmux prefix on Windows and Linux by moving the default broadcast shortcut to Ctrl+Shift+B.
- Made compact Host Tools monitoring responsive at narrow widths, kept network rates structured and readable, and reduced horizontal padding to 12 pixels at every sidebar width.
- Added operating-system name and version, architecture, boot time, and uptime to Host Tools system information.
- Fixed AI conversation titles collapsing to an ellipsis, prevented completed tool messages from retaining an active loading indicator, and kept streaming conversations pinned to the newest content unless the user scrolls upward.
- Allocated Metal path, scene, blur, and filter-group textures only when a frame needs them, avoiding full-window intermediate texture reservation for ordinary idle scenes and invalidating old resources without eager recreation after resize.

### 🧰 Release Maintenance

- Documented the Metal intermediate-texture lifecycle in the GPUI-CE vendor patch ledger and added regression coverage for ordinary scenes, independent path and filter allocation, and resize invalidation.
- Aligned every localized README with the main product overview, native-runtime comparison, CLI examples, technology stack, and host-key security guidance.
- Normalized the leading release-summary paragraph during note composition so source wrapping cannot create artificial line breaks in the GitHub Release editor.
- Made macOS DMG packaging track and detach the root disk-image device so APFS volume teardown cannot race the final compression step.

## 2.0.10

OxideTerm 2.0.10 opens a substantially broader native plugin platform, expands connection migration, and improves terminal, SFTP, and IDE workflows across the app.

### ✨ Highlights

- Expanded the native plugin API with useful redacted data by default plus capability-gated access to connection lifecycle, terminals, Host Tools, notifications, quick commands, complete theme tokens, IDE and AI operations, cloud sync, transfers, and other product controls.
- Added versioned, host-rendered plugin UI components together with plugin tabs, sidebar panels, activity-bar actions, bundled icons, and a complete Host Tools Dashboard example that demonstrates approved custom monitors.
- Added connection import for SecureCRT XML exports, Electerm JSON bookmarks, and FinalShell data folders, with a reviewable preview that excludes passwords and other secret material.
- Promoted Free Type Mode for ordinary shell command lines, including mouse cursor placement, selection replacement, drag editing, a configurable shortcut, and explicit Backspace and Delete sequence settings.
- Added a cross-platform window-opacity slider with persisted settings.
- Added authenticated application-owned Host Tools for ACP agents so approved tools can target explicit OxideTerm terminal sessions without exposing internal runtime handles.

### 🛠️ Fixes

- Added local and remote path completion to SFTP and local file-manager address bars, kept long breadcrumbs horizontally reachable, and prevented completion popups from leaking clicks or wheel input to the file list behind them.
- Made the SFTP local/remote split and transfer-queue height draggable, preserved independent pane sizing, documented the left/right transfer shortcuts in the queue, and refreshed local files without disturbing the remote session.
- Reworked IDE project search around native text input with focus, IME, selection, clipboard, and Unicode-safe deletion; reopening an existing IDE tab no longer asks for a folder again.
- Fixed IDE folder-picker cancellation, added missing toolbar hints and file-tree scrolling, and kept overflowing editor tabs horizontally scrollable with a visible draggable scrollbar.
- Corrected editor cursor, selection, and wrapping calculations for CJK text, emoji, and combining characters; added a visible document scrollbar and consistent monospace fallbacks.
- Aligned syntax-block guide lines with their closing braces instead of shifting them one indentation level into the block.
- Preserved legacy SSH compatibility fields while editing saved connections and improved session-manager selection, tab closing, and stale-action handling.
- Kept the right companion sidebar resizable against the actual maximized viewport after live Host Tool updates.
- Persisted welcome-flow legal acceptance, blocked click-through to the workspace behind the welcome layer, and added a direct entry for importing connections from other applications.

### 🧰 Release Maintenance

- Added policy coverage so manually reopened maintainer issues remain open instead of being closed again by the quality workflow.
- Added release-version consistency checks and expanded focused coverage for plugin permissions, connection imports, SFTP navigation, editor input, and Host Tools.

## 2.0.9

OxideTerm 2.0.9 adds multi-vendor GPU and NPU monitoring, expands native Markdown
compatibility, and improves reliability across sidebars, remote editing, and terminals.

### ✨ Highlights

- Added a GPU / NPU Host Tool with available per-device utilization, memory, temperature, power, health, and process visibility for NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA, and Cambricon accelerators.
- Added safe native rendering for common inline and block HTML in Markdown, including headings, tables, lists, links, details, alignment, highlighting, and subscript or superscript content without executing active HTML.

### 🛠️ Fixes

- Kept the right companion sidebar freely resizable after live Host Tool refreshes and removed the visible seam between the main workspace and sidebar.
- Stopped high-frequency accelerator polling after a host proves that no supported device is available, while retaining manual refresh for re-detection.
- Rebuilt IDE rename input around the shared text-input contract so the existing name, base-name selection, IME input, clipboard actions, validation, and localized errors behave consistently.
- Preserved CRLF line endings when opening, editing, and saving remote text files through the SFTP editor.
- Returned scrolled terminals to live output when the user types, without changing the viewport for terminal-owned protocol traffic.
- Restored the OxideTerm icon in Windows installed-app and uninstall surfaces.

### 🧰 Release Maintenance

- Split accelerator sampling into provider-owned adapters with focused parsing coverage for each supported vendor family.
- Added a standalone CC BY 4.0 license alongside the bundled background resources.

## 2.0.8

OxideTerm 2.0.8 unifies application proxy routing, strengthens SSH forwarding and
SFTP transfer ownership, and makes network configuration easier to understand.

### ✨ Highlights

- Reorganized Network & Proxy settings around one reusable upstream proxy and explicit routing choices for SSH connections, application requests, and update checks.
- Added system, direct, and shared-proxy routing for application HTTP traffic, covering OxideSens, cloud sync, plugin services, and runtime downloads.

### 🛠️ Fixes

- Preserved explicitly requested remote-forwarding ports when SSH servers return an empty allocation field, while continuing to use server-assigned ports for dynamic allocation.
- Kept local, dynamic, and remote forwarding work owned by their rules so stopping a forward also cancels its listeners, handshakes, bridges, and server registration cleanly.
- Corrected remote-forward health checks to validate the local target and restored uploads to virtual SFTP gateways that reject temporary sibling files.
- Preserved active SFTP transfer ownership across session replacement and reconnects, including paused, cancelled, and resumable transfer state.
- Corrected the disabled OxideSens prompt so it points to Settings → OxideSens instead of the former AI settings label.

### 🧰 Release Maintenance

- Moved proxy policy, settings conversion, credential hydration, and HTTP client construction into a dedicated network-proxy crate with focused security and compatibility tests.
- Moved local directory, project probing, and plugin-settings persistence rules out of the GPUI application layer into their owning domain crates.
- Added end-to-end SSH forwarding coverage for explicit remote ports and shutdown behavior.

## 2.0.7

OxideTerm 2.0.7 expands SSH configuration interoperability and startup controls,
fixes cross-platform terminal rendering defects, and improves workspace reliability.

### ✨ Highlights

- Added automatic SSH Config synchronization that imports new hosts and updates previously imported connections without overwriting same-name manual connections or user-managed metadata.
- Expanded imported SSH routes with recursive `ProxyJump` resolution and opt-in direct `ProxyCommand` execution; shell operators remain rejected and command values stay out of persistence and diagnostics.
- Added launch-at-login controls for Windows and Linux, with a direct link to the system Login Items settings for ad-hoc signed macOS builds.

### 🛠️ Fixes

- Prevented Vim terminal queries from being misclassified as Sixel images, eliminating the repeated black artifact blocks they could leave across supported platforms.
- Preserved a full-screen terminal application's hidden-cursor state instead of replacing it with the configured visible cursor shape.
- Fixed Windows DirectWrite text corruption caused by mutable shaping buffers being reused after their callback lifetime ended.
- Kept all four welcome-screen shortcut hints on one row in standard Windows layouts while preserving wrapping in narrow windows.
- Restored Host Tools when OxideSens AI is disabled and corrected saved-connection search focus so hidden inputs no longer intercept terminal keys.
- Fixed keyboard and IME input routing in portable connection-transfer dialogs.
- Preserved ACP agent context across tool-call continuations and restored the configured default-key fallback when agent authentication is unavailable.
- Added the complete ANSI palette to asciicast v2 recordings for compatibility with conforming players.
- Reported stale saved-connection actions explicitly instead of silently operating on missing entries.

### 🧰 Release Maintenance

- Made issue-quality checks recoverable and covered their policy decisions with focused tests.
- Published repository-owned release, SSH session-ownership, and secret-handling skills for contributors and coding agents.
- Simplified stable release notes so the GitHub Release title is not repeated in the body and change details appear before download links.

## 2.0.6

OxideTerm 2.0.6 improves terminal input and command-mark reliability, adds
customizable settings navigation, and expands Linux window-manager integration.

### Highlights

- Added drag-and-drop settings navigation so pages and groups can be reordered, regrouped, saved, or restored to the default layout.
- Added a Linux-only option to hide the application titlebar for tiling compositors while leaving macOS and Windows behavior unchanged.

### Fixes

- Prevented the terminal command bar from crashing when IME composition creates overflow inside its compact input surface.
- Restored the blinking caret before the placeholder when an empty terminal command bar is focused.
- Reset visual command marks when saved history is cleared or terminal resizing reflows the grid, while preserving completed command facts.
- Improved Fish Shell command capture and command-line placement when shell integration events arrive without the usual prompt-start event.

### Release Maintenance

- Refreshed the terminal, SFTP, port-forwarding, and Mini IDE documentation screenshots.

## 2.0.5

OxideTerm 2.0.5 restores several native interface details and improves terminal
selection, glyph rendering, appearance controls, and packaging reliability.

### Fixes

- Fixed custom-drawn Powerline separators and related terminal glyph geometry across supported shapes and cell sizes.
- Fixed copying terminal selections that span multiple wrapped or visible pages.
- Restored the proven grayscale text path on Windows to prevent overlapping or duplicated glyphs.
- Restored onboarding step content that could collapse to zero height in the GPUI layout.
- Refined select-menu hover and selected surfaces, and added localized tooltips to icon-only terminal actions.
- Expanded the managed appearance gallery to three protected bundled backgrounds and extended background opacity control to the full supported range.
- Corrected the introduction page to describe the current WASM plugin system instead of the legacy ESM runtime.

### Release Maintenance

- Made macOS DMG packaging recover from transient busy-volume detach failures.
- Shipped provenance and CC BY 4.0 licensing for bundled background artwork, and limited remote-agent CI to relevant agent changes.

## 2.0.4

OxideTerm 2.0.4 refreshes the native GPUI runtime, improves Linux and virtualized
graphics compatibility, and polishes remote desktop, transfers, scrolling, and
desktop integration.

### Highlights

- Migrated the native desktop layer to a pinned, vendored GPUI-CE baseline while preserving OxideTerm's platform integration across macOS, Windows, and Linux.
- Improved Linux and virtual-machine graphics startup with deterministic Vulkan/OpenGL adapter selection, virtual-GPU handling, recoverable WGPU device resets, and actionable failure diagnostics.
- Updated remote desktop rendering to reuse a stable dynamic texture, apply incremental framebuffer updates, restore content after renderer resets, and hide the local pointer when displaying a remote cursor.

### Fixes

- Fell back from Wayland to X11 when the selected compositor is missing required capabilities, including affected WSLg environments, and reported both backend failures when neither can start.
- Prevented one trackpad or mouse-wheel gesture from scrolling nested inner and outer surfaces at the same time.
- Improved title-bar window controls and wrapped long graphics-startup diagnostics so they remain readable.
- Enlarged the small Windows taskbar and Linux desktop-panel icon artwork without changing macOS application icons or larger launcher assets.
- Recovered interrupted active SFTP transfers as paused work after restart and removed stale completed or cancelled progress records.
- Limited native application logs to one bounded 10 MiB file while retaining the most recent complete entries.
- Refined cloud-sync metadata layout, background-scope selection motion, and localized remote-agent size information.

### Release Maintenance

- Added a pinned GPUI-CE provenance ledger, vendored-source verification, refreshed third-party notices, and packaged license validation.

## 2.0.3

OxideTerm 2.0.3 improves terminal input compatibility, remote directory awareness,
Linux desktop integration, and interface scaling across the native workspace.

### Highlights

- Added user-controlled remote Shell integration for exact SSH working-directory awareness, with inspectable hook files, ask/always/disabled deployment policies, and explicit install, repair, and removal actions.
- Added an application-wide UI font-size setting and a temporary on-screen indicator when terminal font-size shortcuts are used.
- Added a terminal link activation preference that requires Ctrl + click by default on Linux and Windows, or Command + click on macOS, while retaining direct-click activation as an option.

### Fixes

- Restored Ctrl + Insert and Shift + Insert clipboard shortcuts in terminal panes.
- Fixed Linux window identification so the running application matches the stable desktop entry in Ubuntu Dock and other desktop shells.
- Fixed terminal mouse hit testing during fractional smooth scrolling so selections and command blocks align with the painted rows.
- Kept terminal-grid completion owned by the active Shell or TUI application by limiting OxideTerm ghost text to privilege prompts.
- Prevented edited saved connections and jump-host routes from reusing stale SSH nodes that point to an earlier endpoint.

## 2.0.2

OxideTerm 2.0.2 improves application privacy controls, terminal session ownership,
and visual consistency across the native workspace.

### Highlights

- Added application locking with macOS Touch ID and Windows Hello unlock support, plus a setting to hide the lock action from the activity bar.
- Improved terminal, pane, tab, and SSH node ownership so independent consumers keep shared sessions alive and terminal endpoints remain traceable.
- Added animated authentication selection while preserving the existing connection form appearance and reduced-motion behavior.

### Fixes

- Fixed modal backdrops so confirmations dim the complete application window instead of only the current content surface.
- Refined plugin manager typography, selected connection styling, sidebar selection motion, and other native workspace details.
- Improved terminal graphics cache ownership, rendering state, session cleanup, and transfer integration.
- Fixed local terminal background lifecycle handling and several tab, split-pane, SFTP, forwarding, cloud-sync, and plugin host edge cases.

## 2.0.1

OxideTerm 2.0.1 is a maintenance release focused on Linux startup reliability,
cross-version updater compatibility, and settings navigation consistency.

### Fixes

- Fixed a Linux startup panic caused by a Rust/WGSL backdrop-blur structure name mismatch in the Blade renderer.
- Kept stable updater manifests compatible with 1.x clients, including the gzip-compressed macOS application archives and installer-specific platform keys expected by the legacy Tauri updater.
- Fixed settings navigation selection and hover surfaces stretching vertically when the window had spare height.

### Release Maintenance

- Stable releases now become GitHub's Latest release automatically, while prereleases remain excluded from Latest promotion.
- Added release-time validation for the legacy updater package contract so future 2.x releases remain reachable from 1.x installations.
- Removed obsolete preview-status messaging from the localized READMEs and refreshed third-party notices.

## 2.0.0

OxideTerm 2.0 is the largest release in the project's history. The desktop application has been rebuilt around Rust and GPUI, replacing the bundled WebView application shell with a GPU-rendered workspace while preserving OxideTerm's local-first approach to remote operations.

This release brings terminals, saved connections, SFTP, remote editing, port forwarding, Host Tools, RDP/VNC, serial devices, cloud sync, plugins, the `oxideterm` CLI, and OxideSens AI into one shared workspace and runtime model.

### Highlights

- A new GPUI desktop workspace for macOS, Windows, and Linux, with no Electron or bundled browser runtime.
- Replaced the Tauri WebView and xterm.js terminal path with a direct Rust implementation built around `alacritty_terminal`, `portable-pty`, and `russh`, rendered by GPUI.
- Reduced measured idle memory from roughly 300 MB in 1.x to just over 100 MB in the current 2.0 build.
- One SSH node can now serve terminals, SFTP, remote editing, port forwarding, Host Tools, and downstream connections without tying their lifetime to one terminal tab.
- Grace Period reconnect can preserve an existing SSH runtime across short network interruptions when the original connection recovers in time.
- Host Tools add monitoring, processes, services, logs, ports, scheduled tasks, disks, packages, containers, and tmux workflows beside the active connection.
- Built-in RDP and VNC sessions, plus a Windows WSL Graphics connection flow.
- OxideSens now operates inside the native workspace with BYOK providers, MCP, local knowledge retrieval, risk-aware tools, and user-controlled action policy.
- A new native plugin model supports manifest-only, Wasm, and external process runtimes with capability-scoped host APIs.
- Oxide cloud sync is now a built-in workspace feature with multiple user-owned storage backends, conflict preview, history, and rollback.
- The old `oxt` desktop RPC client is replaced by a standalone `oxideterm` CLI for configuration, automation, diagnostics, migration, and recovery.

### Desktop Workspace

- Rebuilt the activity bar, saved-session sidebar, tab strip, auxiliary sidebar, dialogs, overlays, command palette, and settings surfaces in GPUI.
- Added a Session Manager for searching, sorting, grouping, importing, exporting, and editing saved connections.
- Separated saved connections, active SSH nodes, terminal panes, SFTP sessions, forwarding rules, IDE workspaces, and Host Tools so closing one view does not implicitly destroy unrelated runtime owners.
- Added connection topology and runtime views for jump-host relationships, downstream nodes, active consumers, reconnect state, and connection capabilities.
- Added split terminal panes with draggable dividers, pane focus, pane close behavior, and layout restoration.
- Added horizontal tab overflow with wheel-to-horizontal mapping, a visible scrollbar, pointer dragging, and automatic reveal of the active tab.
- Added matching overflow behavior to Host Tools and other compact tool strips.
- Added resizable and persistent sidebars, including resize behavior that remains available after virtualized content loads.
- Added page, dialog, tab-close, sidebar, toast, and popover motion with Normal, Fast, Reduced, and Off profiles.
- Added Zen mode, workspace restore, notification center, connection-status surfaces, diagnostics, and command-palette navigation.
- Added single-instance application handling and responsive system-tray behavior on Windows.
- Restored reopening from the Dock after the last window closes on macOS.

### Terminal and Local Shell

- Replaced the WebView/xterm.js terminal path with a Rust terminal model rendered directly by GPUI.
- Added local and SSH terminals with shared selection, search, scrollback, hyperlink, context-menu, clipboard, and encoding behavior.
- Added terminal search, command marks, shell integration, scrollback viewing, command playback metadata, and clickable links.
- Added Kitty, Sixel, and iTerm-style terminal graphics infrastructure.
- Added IME composition, Unicode bidirectional text handling, CJK font fallback, selectable terminal encodings, and improved wide-character layout.
- Added configurable cursor shape and blink behavior, terminal fonts, separate CJK fonts, font preview, and an opt-in font-ligatures setting.
- Added smooth scrolling, draggable scrollbars, double-click word selection, shift selection, and native terminal context menus.
- Added a multiline command bar with command history, path suggestions, Quick Commands, completion specifications, and risk-aware execution.
- Added terminal-aware current-directory controls and hooks for Git and project context.
- Added optional `sudo` and `su` credential helpers with scoped prompt detection.
- Added in-band trzsz transfers and modem transfer paths for X/Y/ZMODEM workflows.
- Added configurable automatic pane close after the underlying terminal exits.
- Added local shell discovery and configuration for common Unix shells, Command Prompt, Windows PowerShell, PowerShell Core, Git Bash, and Nushell.
- Added shell integration for Bash, Zsh, Fish, Nushell, and PowerShell so local and remote working-directory metadata does not depend on prompt parsing.
- Suppressed background console windows for local shell discovery and helper commands on Windows.

### SSH, Authentication, and Connection Management

- Moved desktop SSH transport to the Rust `russh` stack with `ring` cryptography and no OpenSSL/libssh2 dependency in the SSH implementation.
- Added password, private-key, OpenSSH certificate, managed-key, SSH Agent, and Keyboard-Interactive authentication flows.
- Added support for keyboard-interactive prompts used by common one-time-password, hardware-token, and challenge-response systems.
- Added managed SSH keys that can be imported or pasted, referenced by saved connections, and optionally moved through encrypted `.oxide` bundles.
- Added SSH Agent forwarding.
- Added multi-hop connection trees with independent host, port, username, and authentication settings at each hop.
- Added reuse of saved connections as jump hosts and next-hop nodes.
- Added HTTP CONNECT and SOCKS5 upstream proxies with global, per-connection, and force-direct policies.
- Added strict host-key confirmation, saved host-key removal, and clearer host-key mismatch handling.
- Added a per-connection legacy SSH compatibility option for servers that cannot negotiate the default algorithms.
- Added more specific algorithm-negotiation and authentication diagnostics without including credential values.
- Added optional post-connect commands.
- Improved OpenSSH config parsing for `Match` blocks and multiple aliases in one `Host` declaration.
- Added import flows for OpenSSH config and supported third-party connection managers, including import preview, unsupported-field warnings, duplicate handling, and source groups.
- Added temporary SSH connections that do not need to be saved first.

### Grace Period Reconnect and Runtime Ownership

- Added a node-level Grace Period reconnect pipeline.
- When a supported SSH connection appears lost, OxideTerm probes the original connection for up to 30 seconds before replacing it.
- If the original connection recovers during the grace period, existing terminal programs can continue on that runtime.
- If replacement is required, OxideTerm updates the node runtime and lets supported consumers reacquire the new transport.
- SFTP and remote editing retain their node identity while reacquiring SSH-backed capabilities.
- Saved and active forwarding rules can be restored after a node reconnect, subject to local port availability, permissions, and remote bind acceptance.
- Downstream nodes now observe jump-host link loss and enter the corresponding disconnected or reconnecting state.
- Added clearer runtime and connection-monitor status for connecting, active, idle, link-down, and reconnecting states.
- Removed duplicate reconnect messages from terminal output.

### Directory, Git, and Project Awareness

- Added current-working-directory awareness for local and SSH terminals.
- Added remote shell integration that reports directory, host, Git, and project metadata without scraping the visible prompt.
- Preserved SSH login banners, MOTD output, and last-login text while staging shell integration outside the visible interactive input stream.
- Added current-directory navigation, parent and child browsing, path insertion, and workspace search entry points.
- Added local and remote Git repository detection, branch or detached-HEAD identity, upstream state, ahead/behind counts, staged changes, modifications, untracked files, and conflicts.
- Added time-bounded remote Git status scans that return repository identity before slower working-tree details.
- Added branches, worktrees, changes, staging, history, references, sync, and conflict-oriented Git views.
- Added detection of merge, rebase, cherry-pick, and revert operations in progress.
- Added project-root and project-type detection, project task discovery, task search, and task execution.
- Isolated Git and project snapshots by host, terminal runtime, and working directory to prevent state from leaking between sessions.

### SFTP, Files, and Remote Editing

- Rebuilt SFTP as a node-level capability rather than a terminal-session attachment.
- Added remote navigation, path editing, refresh, selection, bookmarks, and independently opened SFTP views.
- Added single-file and directory upload/download with background queues, parallelism controls, speed limits, progress, throughput, and ETA.
- Added pause, resume, retry, and cancellation for supported transfer stages.
- Added archive-based directory transfer for suitable workloads with fallback to ordinary recursive transfer.
- Added remote archive extraction.
- Added overwrite, skip, rename, and apply-to-all conflict strategies.
- Improved directory progress accounting, remote modification-time handling, short-read recovery, symlink classification, and Windows/POSIX path normalization.
- Made SFTP paths selectable and copyable.
- Added local file management with navigation, drives, sorting, filtering, favorites, creation, copy, cut, paste, rename, delete, drag-and-drop, and context-menu actions.
- Added previews for supported text, source code, Markdown, images, audio, video, hexadecimal data, and fonts.
- Added font specimen and glyph coverage views for code fonts, CJK fonts, and Nerd Font symbols.
- Added a lightweight local and remote editor with project trees, multiple tabs, syntax highlighting, line wrapping, dirty-buffer tracking, save conflicts, safe writes, and workspace state.
- Added symbol indexing and completion support to remote-agent-backed project workflows.

### Port Forwarding and Network Tools

- Added local (`-L`), remote (`-R`), and dynamic SOCKS5 (`-D`) forwarding in the native runtime.
- Bound forwarding ownership to SSH nodes and exposed running, failed, stopped, paused, and restoring states.
- Added saved forwarding rules, optional connection-time startup, pause/resume, reconnect-aware restore, and actionable failure details.
- Added remote listening-port discovery and connection-topology entry points.
- Improved IPv4, IPv6, host-and-port normalization, local port conflict reporting, permission errors, and remote bind diagnostics.
- Added X11 forwarding infrastructure with DISPLAY allocation, Xauthority management, and remote `xauth` setup.
- Added update and SSH proxy settings without exposing proxy credentials in ordinary diagnostics.

### Telnet and Serial

- Added native Telnet sessions with option negotiation, binary mode, echo, terminal type, and window-size negotiation.
- Added local serial terminals with device enumeration or manual device paths, configurable baud rate, data bits, stop bits, parity, and flow control.
- Added saved, editable, importable, and exportable serial profiles with classified device, permission, busy-port, parameter, and disconnect errors.

### Host Tools and Runtime Views

- Added node-scoped Host Tools that remain available independently of any one terminal pane.
- Added CPU, memory, swap, disk, load, network, mount, interface, process, GPU-when-available, and RTT monitoring.
- Added process search, filtering, sorting, TERM/KILL, stop/continue, and nice-value actions where the remote platform permits them.
- Added service discovery and supported lifecycle operations for systemd, launchd, BSD services, and Windows services.
- Added Docker container status, metadata, ports, start, stop, restart, and log actions.
- Added host logs with presets, snapshots, and follow mode.
- Added tmux session, window, and pane discovery with create, attach, rename, close, and send-command operations.
- Added listening-port inspection with process association and public-exposure hints.
- Added filesystem and mount views with capacity, usage, read-only state, and low-space indicators.
- Added scheduled-task discovery and supported run, enable, disable, and log operations across Linux, macOS, and Windows.
- Added remote package-manager discovery, package lists, status, and package detail views.
- Isolated samplers and parsers by capability so one unsupported tool does not mark the SSH node itself as disconnected.
- Added responsive and virtualized tables that prioritize entity names at narrow sidebar widths.
- Host Tools degrade to partial or unavailable states when the remote operating system, command-line utilities, or privileges do not provide a capability.

### Remote Desktop and Graphics

- Added built-in RDP and VNC workspace sessions with separate helper-process boundaries.
- Added keyboard, mouse, clipboard, scaling, reconnect, and viewport-aware rendering paths.
- Added dynamic remote resolution handling for supported RDP sessions.
- Added VNC decoding for Raw, CopyRect, Hextile, and ZRLE server updates.
- Added a Windows WSL Graphics connection flow for discovering and opening WSLg graphical sessions.
- Added workspace graphics surfaces for terminal-owned images and supported remote graphical workflows.

### OxideSens AI

- Moved OxideSens into the Rust workspace with access to user-selected terminal, file, connection, and workspace context.
- Kept the BYOK model with OpenAI, Anthropic, Gemini, DeepSeek, Ollama, and custom OpenAI-compatible providers.
- Added a unified workspace tool layer for target selection, terminal observation, command execution, file operations, transfers, navigation, and preference changes.
- Added risk classes for read, write, execute, interactive, destructive, and credential-related operations.
- Added command-policy detection for destructive filesystem operations, formatting, reboot, privilege escalation, container deletion, and Kubernetes resource deletion.
- Read-only tools may execute directly; other actions follow the user's configured approval and safety policy.
- Added streaming output, conversation persistence, message branching, follow-up suggestions, tool-result compaction, and context-window budgeting.
- Added ACP agent integration with configurable external processes and presets for supported coding-agent CLIs.
- Added provider-bound context redaction for common private keys, authorization headers, database URLs, tokens, and credential-like values as a defense-in-depth measure.

### MCP and Knowledge

- Added native MCP transports for local stdio, Streamable HTTP, and Legacy SSE servers.
- Added MCP tool discovery and invocation, resource listing and reading, authentication headers, custom headers, environment variables, retry, and runtime status.
- Redacted MCP authentication values, headers, and environment secrets from ordinary debug output.
- Added document collections, document editing, scopes, index rebuilds, and knowledge search.
- Added BM25 and persistent HNSW vector retrieval with Reciprocal Rank Fusion and duplicate-reduction ranking.
- Added BM25 fallback when no embedding provider is available.
- Added character-bigram tokenization for Chinese, Japanese, and Korean retrieval.

### Plugins

- Introduced the 2.0 plugin model with manifest-only, Wasm, and external process runtimes.
- Bundled the Wasm executor in standard desktop packages.
- Added manifest contributions for custom tabs, sidebars, settings, terminal hooks, connection hooks, AI tools, and scoped host API access.
- Added host-rendered declarative plugin UI instead of loading plugin React, CSS, or WebView pages.
- Added capability and namespace checks for terminal, SFTP, forwarding, IDE, settings, sync, application state, and plugin-secret APIs.
- Added plugin discovery, install, enable, disable, update, settings, compatibility, health, and runtime status flows.
- Added protocol, guest ABI, WASI profile, host channel, host version, platform target, and checksum compatibility checks for Wasm runtimes.
- Added stable, validated keychain account identifiers for plugin secrets.
- Legacy Tauri/Web plugins can be discovered for information or removal, but their JavaScript entry points do not execute in 2.0.

### Oxide Cloud Sync

- Moved cloud sync from an optional 1.x plugin into the built-in 2.0 workspace.
- Added WebDAV, HTTP JSON, Dropbox, OneDrive, Google Drive, GitHub Gist, S3, and Git backends.
- Added manual upload, remote inspection, pull preview, conflict handling, automatic upload, history, and rollback backups.
- Added independent sync scopes for connections, forwards, Quick Commands, serial profiles, application settings, and plugin settings.
- Sensitive credentials and local-terminal environment variables remain excluded by default and require explicit opt-in.
- Added partition revisions, baselines, and tombstones for incremental updates and deletion tracking.
- Added pre-apply checkpoints and best-effort whole-operation rollback when connection, setting, forwarding, or plugin-setting writes fail.
- Added local rollback retention and bounded sync history.
- Fixed managed SSH keys blocking GitHub Gist upload preflight.
- Tightened upload, pull, conflict, tombstone, delivery-state, and rollback transitions.

### Encrypted `.oxide` Bundles and Portable Workflows

- Expanded and rebuilt `.oxide` import/export for connections, forwarding rules, application settings, Quick Commands, serial profiles, plugin settings, managed SSH keys, and optional portable secrets.
- Added content preview and per-resource selection before import.
- Added rename, skip, replace, and merge conflict policies, with rename as the conservative default.
- Added managed-key fingerprint reuse and explicit choices for restoring managed keys and passphrases.
- Kept saved server passwords, portable secrets, and managed-key passphrases out of ordinary exports unless the user explicitly includes them.
- Added validation and storage checkpoints before applying imports, with rollback when later stages fail.
- Continued ChaCha20-Poly1305 payload encryption and added the current Argon2id KDF profile while retaining support for older `.oxide` KDF files.
- Added portable profile locking, status, keystore, and recovery workflows.

### Standalone `oxideterm` CLI

- Replaced the 1.x `oxt` desktop JSON-RPC client with the standalone `oxideterm` command.
- The new CLI links directly to Rust domain modules and does not require the desktop app to be running.
- Added commands for settings, connections, temporary SSH, forwarding, Quick Commands, plugins, portable profiles, secrets, `.oxide`, cloud sync, paths, diagnostics, doctor checks, backups, batches, reports, completion, and error lookup.
- Added structured JSON output and machine-readable error codes for scripts and CI.
- Added dry-run plans and `--yes` guards to state-changing and high-impact operations where supported.
- Added redacted diagnostic reports and support bundles.
- Added shell completion for Bash, Zsh, Fish, PowerShell, and Elvish.

### Security and Secret Handling

- Unified passwords, key passphrases, AI keys, cloud credentials, plugin secrets, and portable secrets behind the OS keychain or portable keystore boundaries.
- Added encrypted local storage for saved connection metadata, with the local encryption key protected by the platform credential store.
- Added `SecretString`, `Zeroizing`, and redacted `Debug` handling across major secret-owning Rust boundaries.
- Kept credential values out of connection diagnostics, plugin status, cloud-sync summaries, CLI reports, and structured logs.
- Added standard-input and environment-based CLI secret input so scripts do not need to place secrets in process arguments.
- Continued strict SSH host-key verification with rejection of unexpected key changes.
- Added risk-aware AI tools and command-policy checks while keeping approval behavior user-configurable.

### Appearance, Settings, and Internationalization

- Rebuilt settings with native controls, categorized navigation, virtualized long pages, validation, and search-oriented organization.
- Added custom theme editing, interface fonts, terminal fonts, separate CJK font selection, application icon selection, and terminal highlight rules.
- Added background image libraries, opacity, blur, fit modes, per-surface selection, and content-only or full-window background scope.
- Added platform visual-material settings where supported.
- Added configurable shortcuts and native keybinding recording.
- Added update proxy, SSH proxy, SFTP, reconnect, terminal, AI, plugin, cloud-sync, and privacy-oriented settings surfaces.
- Added 11 shipped interface languages across the major 2.0 workflows.
- Added reduced and disabled animation modes; disabling motion removes transition delays instead of scheduling zero-duration exits.

### Packaging, Installation, and Updates

- Added six release targets: macOS arm64/x64, Windows arm64/x64, and Linux arm64/x64.
- Added macOS DMG, app archive, and portable archive outputs.
- Added Windows NSIS installers and portable ZIP outputs.
- Added Linux AppImage, DEB, RPM, and portable archive outputs.
- Added signed updater metadata and SHA-256 release checksums.
- Added Windows installer options for Start Menu and optional desktop shortcuts.
- Added a dedicated Windows update helper that stages the installer, waits for OxideTerm to exit, uses Restart Manager on a best-effort basis, keeps an `old` rollback directory, and completes replacement outside the running app.
- Added no-window process creation for Windows shell discovery, Git helpers, PowerShell, updater helpers, and other background commands.
- Added stable, beta, and GPUI Preview update-channel boundaries.
- Stable 2.0 updates use the GitHub Latest manifest; the old Preview-facing stable manifest remains frozen to prevent unintended cross-channel replacement.

### Important Fixes Since the GPUI Previews

- Restored Ubuntu MOTD, login banners, and last-login output during SSH shell integration startup.
- Fixed initial remote directory metadata reporting `~` instead of the actual directory.
- Fixed remote directory awareness becoming unavailable after the next prompt.
- Fixed remote Git and project detection ordering and bounded slow status scans.
- Fixed Host Tools showing counts while rows remained empty.
- Fixed Host Tools becoming impossible to resize after monitoring or process data arrived.
- Fixed tab and Host Tools scrollbars that were visible but could not be dragged.
- Fixed Windows background shell and Git discovery repeatedly opening console windows.
- Fixed Windows auto-update uninstall/reinstall sequencing with the dedicated update helper.
- Fixed Windows system-tray interaction after minimizing the app.
- Fixed saved connections failing to switch from key or Agent authentication to a newly entered password.
- Fixed keychain-backed passwords being read before the user explicitly requested to reveal them.
- Fixed SFTP path selection, Windows home-directory handling, remote extraction, transfer short reads, and several progress-state stalls.
- Fixed terminal IME focus, text-selection drag, Windows editing shortcuts, duplicate paste handling, pane-close cleanup, and duplicate reconnect output.
- Fixed remote desktop frame updates, sizing, clipboard, and reconnect edge cases.
- Fixed plugin runtime packaging so standard builds include Wasm execution again.
- Fixed cloud-sync managed-key preflight, conflict accounting, tombstone handling, and rollback state.
- Fixed multiple modal, toolbar, dropdown, toast, sidebar, and narrow-window interaction regressions across the GPUI workspace.

### Breaking Changes

- **CLI:** `oxt`, its JSON-RPC protocol, Unix socket, Windows named pipe, and old command syntax are not compatible with 2.0. Automation must move to the standalone `oxideterm` subcommands.
- **CLI scope:** the new CLI focuses on configuration, automation, diagnostics, migration, and recovery; not every live desktop-session RPC operation from `oxt` has a direct replacement.
- **Plugins:** Tauri/Web plugins that depend on `main.js`, React components, CSS injection, WebView APIs, or arbitrary Tauri commands do not execute in 2.0.
- **Plugin migration:** plugins must move to the 2.0 manifest, declarative UI, Wasm, or process protocol and request explicit host capabilities.
- **Cloud sync:** cloud sync is now built in; the old cloud-sync plugin is no longer the feature owner.
- **Preview updates:** GPUI Preview builds do not update directly to Stable 2.0 through the Stable channel.

### Upgrading to 2.0

#### Before You Upgrade

- Close active terminals, transfers, port forwards, Host Tools actions, and remote desktop sessions before installing the update. Active runtimes and in-progress operations do not survive the required application restart.
- Keep a current backup or encrypted export of important connections and settings.
- On first launch, OxideTerm creates a one-time snapshot of the existing data directory before loading and migrating mutable settings and connection data.
- The migration snapshot is a recovery copy, not an automatic rollback mechanism.
- OxideTerm continues to use the existing default data directory and honors a custom data directory selected through `bootstrap.json`.

#### From OxideTerm 1.x Stable

- Installed macOS releases can use the Stable update after 2.0 is promoted, using a compatibility archive understood by the 1.x updater.
- Current-user Windows installations can use the Stable update; the 2.0 installer detects the existing per-user installation and upgrades it in place.
- Linux AppImage installations can use the application update path, which replaces the AppImage after OxideTerm exits.
- Linux DEB or RPM users should install the matching 2.0 package manually. OxideTerm 2.0 publishes both package formats alongside AppImage and portable archives.
- Portable installations do not update themselves. Extract the 2.0 portable package separately and preserve the existing portable data directory before replacing files.
- If a GPUI Preview is installed alongside 1.x, verify that the 1.x stable application is the one performing an automatic Stable upgrade.
- Existing connection and settings data is migrated into the 2.0 storage model where supported, but review connections, authentication, cloud sync, plugins, and AI provider settings after first launch.
- Legacy keychain entries may be migrated to protected 2.0 entries on first read; the operating system may display a one-time credential access prompt.
- Existing keychain passwords remain unloaded in edit forms until the user explicitly reveals them.
- Strict host-key verification remains active after upgrade.
- Third-party connection imports may report fields that cannot be represented exactly; review the import preview before applying it.
- Data written by 2.0 is not guaranteed to remain fully understandable to a subsequently launched 1.x application.

#### From a GPUI Preview

- GPUI Preview cannot update directly to Stable 2.0 through the Stable update channel.
- Install the final 2.0 package manually from the stable GitHub Release, or use an installed 1.x stable build as the supported automatic-upgrade origin.
- Older Preview builds use a frozen `updater-stable` manifest and will not receive 2.0 Stable in place.
- Preview and Stable use separate application identities and can remain installed side by side while Stable is verified, but they share the same OxideTerm data directory.
- After confirming that Stable opens the existing data correctly, the GPUI Preview application can be removed.

### Compatibility and Known Boundaries

- Release packages are provided for macOS, Windows, and Linux on x64 and arm64.
- The optional remote project agent is packaged only for Linux x86_64 and Linux aarch64. OxideTerm asks before deployment; other remote architectures require a separately built agent or SFTP-compatible fallback behavior.
- Host Tools depend on the remote operating system, installed command-line tools, service manager, and privileges. Unsupported capabilities are shown as partial or unavailable.
- Grace Period reconnect is best-effort and depends on the original SSH runtime recovering or supported consumers successfully acquiring a replacement transport; it is not a guarantee of lossless recovery for every network failure.
- Unsaved editor buffers still require an explicit save, reload, or discard decision and should not be treated as remotely persisted state.
- Port-forward restore can fail when local ports are occupied, privileges are insufficient, or the remote server rejects binding.
- RDP and VNC support common interactive workflows but do not claim parity with every platform-specific enterprise client or extension.
- VNC uses the server framebuffer and scales it into the local viewport; dynamic remote resolution behavior primarily applies to supported RDP sessions.
- File preview supports selected text, code, Markdown, image, audio, video, hexadecimal, and font formats. PDF preview is not included in 2.0.
- Configurable keyboard shortcuts are included; vi-mode is not a 2.0 feature.
- Shell directory, Git, and project awareness is available through supported shell integration or explicit probing. Restricted shells, unusual startup files, or custom environments may reduce available metadata.
- Wasm plugins run inside Wasmtime; external process plugins are separate executables and should not be described as OS-sandboxed.
- Sensitive cloud-sync sections are disabled by default but can be explicitly included by the user in the encrypted sync payload.
- `.oxide` payload content is encrypted, but non-secret file metadata used to identify and describe a bundle is not a secret-storage boundary.
- OxideSens context redaction is defense in depth, not a formal guarantee that arbitrary user content can never contain an undiscovered secret pattern.
- AI conversation persistence is application-wide in 2.0; it is not guaranteed to remain semantically bound to the lifetime of an individual tab or workspace surface.
