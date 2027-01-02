# 使用 GPUI 构建产品页面

[English](../gpui-product-ui.md)

状态、渲染和交互都放在负责该功能的 crate 中。桌面应用负责挂载功能，并接入窗口和共享运行时。扩展交互前，先读完最相近的现有实现；修改框架本身时，参阅 [GPUI 维护指南](gpui.md)。

## 写视图前先确定归属

| 职责 | 所属 crate | 示例 |
| --- | --- | --- |
| 协议、存储、校验或无界面的后台任务 | 不依赖 GPUI 的 `oxideterm-*` 领域 crate | [IDE 文件系统契约](../../../crates/editor/oxideterm-ide-core/src/filesystem.rs)、[IDE 后端](../../../crates/editor/oxideterm-ide-fs/src/lib.rs) |
| 功能面板、设置分区、编辑器或对话框 | `oxideterm-gpui-*` 功能 crate，负责状态实体、草稿、`impl Render`、持有的任务、列表状态及缓存 | [设置实体](../../../crates/settings/oxideterm-gpui-settings-view/src/entity.rs)、[设置视图](../../../crates/settings/oxideterm-gpui-settings-view/src/surface.rs)、[IDE 渲染](../../../crates/editor/oxideterm-gpui-ide/src/surface/render_root.rs) |
| 通用的视觉和输入基础组件 | [`oxideterm-gpui-ui`](../../../crates/ui/oxideterm-gpui-ui/src/lib.rs)及现有主题令牌 | [按钮](../../../crates/ui/oxideterm-gpui-ui/src/button.rs)、[表单字段](../../../crates/ui/oxideterm-gpui-ui/src/form_field.rs)、[复选框](../../../crates/ui/oxideterm-gpui-ui/src/checkbox.rs)、[界面容器](../../../crates/ui/oxideterm-gpui-ui/src/surface.rs) |
| 窗口外壳、标签页和窗格挂载、全局输入法和快捷键、活动节点和会话注册表、原生集成 | `oxideterm-gpui-app`，通过职责明确的宿主绑定或 `*WindowRequest` 处理器提供接口 | [设置宿主绑定](../../../crates/app/oxideterm-gpui-app/src/workspace/settings/surface_mount.rs)、[文件管理器的挂载和绑定](../../../crates/app/oxideterm-gpui-app/src/workspace/file_manager.rs) |

依赖从应用指向功能，再从功能指向其领域层。功能 crate 不得依赖应用。向视图传入只读的帧数据或环境数据；打开原生窗口、写入设置或启动运行时等操作，通过类型化请求分派。在功能句柄中收拢相关的对话框和视图实体，避免每个对话框都在 `WorkspaceApp` 里占一个字段。

让能够渲染变化的最小视图持有状态和订阅，并在该视图中调用 `cx.notify()`。不要在根视图中添加 `cx.observe(..., |_, _, cx| cx.notify())`，令局部事件、终端更新或流式结果重绘整个窗口。任务由所属实体持有并取消；投递结果时保留发起任务的输入、会话和代次，防止替换后的视图接收迟到结果。在 UI 线程上反复执行的工作，参照现有[结果投递预算](../../../crates/app/oxideterm-gpui-app/src/workspace/delivery.rs)。

## 从头到尾阅读一个现有交互

| 要改的交互 | 一起阅读这些实现 |
| --- | --- |
| 设置开关或字段 | [页面路由](../../../crates/settings/oxideterm-gpui-settings-view/src/surface/pages.rs)、[设置控件和请求](../../../crates/settings/oxideterm-gpui-settings-view/src/components/controls.rs)、[宿主绑定](../../../crates/app/oxideterm-gpui-app/src/workspace/settings/surface_mount.rs) |
| 草稿和校验 | [字段草稿状态](../../../crates/settings/oxideterm-gpui-settings-view/src/input/draft.rs)与 [TOTP 编辑器](../../../crates/settings/oxideterm-gpui-settings-view/src/credentials_page/totp.rs) |
| 可滚动设置页中的选择菜单 | [菜单触发和锚点分派](../../../crates/settings/oxideterm-gpui-settings-view/src/components/controls.rs)、[选择菜单渲染](../../../crates/settings/oxideterm-gpui-settings-view/src/select_menu/desktop.rs)、[工作区设置控件](../../../crates/app/oxideterm-gpui-app/src/workspace/settings/controls.rs) |
| 多行输入的模态框 | [终端粘贴编辑器](../../../crates/terminal/oxideterm-gpui-terminal/src/app/paste.rs)、[窗口模态框管理](../../../crates/app/oxideterm-gpui-app/src/workspace/root/modal_owner.rs) |
| 长列表 | [虚拟列表辅助函数](../../../crates/app/oxideterm-gpui-app/src/workspace/virtual_list.rs)、[共享滚动基础组件](../../../crates/ui/oxideterm-gpui-ui/src/scroll.rs) |

涉及持久化的设置，沿用所属模型的默认值和规范化规则，再跟踪现有编辑、保存流程，以及应用新值的消费方。仅改变复选框状态不会重新配置服务。未提交的文本和校验状态归视图管理。重新打开页面后检查结果；改动持久化时，还要重启应用再检查。参阅[设置与迁移](settings-data-and-migrations.md)。

用 `ThemeTokens` 设置语义颜色、间距、圆角和排版，焦点、错误、悬停、选中和禁用状态要与相邻控件一致。使用[动效辅助函数](../../../crates/ui/oxideterm-gpui-ui/src/motion.rs)：透明度与位移动画采用分离的弹簧物理参数——透明度过渡快于位移（通过 `opacity_phase_duration` 取对应档位时长的约 62%），使进入的界面在滑动结束前即可清晰可读，而位移弹簧（`phase_spatial_spring_config`）在进入时保持轻微欠阻尼、退出时保持临界阻尼。Reduced 保留淡入淡出，但不移动元素；Off 直接应用最终状态，不保留逐帧循环。过渡被打断时，从当前值继续。

## 外壳风格、毛玻璃材质、主题与基础组件

- **Modern 与 Classic 外壳。** [`ThemeTokens`](../../../crates/ui/oxideterm-theme/src/lib.rs) 暴露 `shell_style: UiShellStyle`（新配置默认使用 `Modern`；随时可在「设置 → 外观」或命令面板中切换回 `Classic`，首次引导切换提示位于 [`style_prompt.rs`](../../../crates/ui/oxideterm-gpui-shell/src/style_prompt.rs)）。Modern 外壳统一 `0–16px` 同心圆角、带活动标签页无缝开口的 `1px` 工作台顶边线、右侧工具栏面板集成以及细分割线（对话框内使用 `hairline_divider_color`，而不是裸写 `rgb(theme.border)`）。
- **跨平台窗口模糊与毛玻璃透明度预算。** [`oxideterm-gpui-platform::vibrancy`](../../../crates/ui/oxideterm-gpui-platform/src/vibrancy.rs) 协调各宿主的原生背景模糊（macOS 上使用透明 `NSWindow` 配合运行时解析的 `CGSSetWindowBackgroundBlurRadius`，不可用时回退至 `NSVisualEffectView`；Windows 上使用 DirectComposition Mica/Acrylic；Linux 上使用 Wayland/X11 合成器模糊）。窗口内部由 [`surface.rs`](../../../crates/ui/oxideterm-gpui-ui/src/surface.rs) 维护统一的跨页面毛玻璃透明度预算（`frosted_glass_page_surface`、`frosted_glass_context_budget`、`tab_canvas_surface`、`tab_surface`），让卡片层次清晰地浮于画布底色之上，避免叠加多余的整画布模糊通道或冲淡不透明交互控件（`opaque_control_surface`）。
- **圆角裁切。** GPUI 的 `.overflow_hidden()` 默认按直角矩形裁切。凡是调用了 `.overflow_hidden()` 的圆角容器——尤其是内部包含填充色或悬停态子元素的模态框、弹层、卡片、表格和 Markdown 区块——都必须搭配 `.clip_rounded()` 以防边角月牙形溢色，同时避免多层重复圆角与外层裁切冲突。
- **主题、界面字体与 HSV 取色器。** [`oxideterm-theme`](../../../crates/ui/oxideterm-theme/src/lib.rs) 内置 74 套主题（`BUILT_IN_THEMES`），支持独立配置应用与终端配色，并在跟随系统外观时分别保存浅色/深色槽位。默认界面字体使用 `.SystemUIFont` 并继承工作区配置的界面字体；不要硬编码 `"SF Pro Text"`，也不要让终端等宽字体泄漏到上下文菜单和弹层中。主题编辑、高亮规则、快捷命令分组和书签等场景的可视化取色统一复用 [`ColorPickerSwatch`](../../../crates/ui/oxideterm-gpui-ui/src/color_picker.rs)（GPU 加速 HSV 平面、色相条和 16 个预设色）。

## 数据库工作台与 DataGrid

- **工作台边界。** [`oxideterm-gpui-database`](../../../crates/database/oxideterm-gpui-database/src/lib.rs) 负责按标签页划分的数据库会话状态（`SqliteWorkbenchEntity` / `DatabaseWorkbenchEntity`）、`SqliteWorkbenchView`、对象树导航、SQL 编辑器集成、事务化单元格编辑、单元格检查器、ER 图、BI 图表和 DBA 视图，同时适配 Modern 和 Classic 外壳。[`oxideterm-gpui-app`](../../../crates/app/oxideterm-gpui-app/src/workspace/sqlite.rs) 负责接线宿主请求以及本地/SFTP SQLite 只读预览转交。
- **虚拟化 DataGrid。** [`oxideterm-gpui-datagrid`](../../../crates/ui/oxideterm-gpui-datagrid/src/lib.rs) 负责虚拟滚动、单元格选择、剪贴板顺序（`GridCopyTicket`）、列宽调整和渲染（`DataGridView`）。排序与单元格编辑作为类型化请求发往快照所有者，使 `oxideterm-gpui-database` 与插件声明式 `dataGrid` 界面共用一套网格引擎而不重复维护状态。

## 统一管理输入和弹层

[共享文本输入函数](../../../crates/ui/oxideterm-gpui-ui/src/text_input.rs)负责绘制文本、选区和插入光标，字段的编辑模型仍由所属控件管理。通过[工作区输入处理器](../../../crates/app/oxideterm-gpui-app/src/workspace/ime.rs)保留已提交文本、输入法组合文本、UTF-16 选区范围、鼠标选择、粘贴、撤销与重做以及焦点。绘制、命中测试和 IME 候选窗坐标使用同一个水平视口偏移。遮罩字段需在原始文本和显示文本的坐标间转换。撤销历史随字段标识保存；字段未获得焦点时，终端的 `Ctrl+Z` 仍须传给 shell。

沿用现有的[模态框](../../../crates/ui/oxideterm-gpui-ui/src/modal.rs)、[选择菜单](../../../crates/ui/oxideterm-gpui-ui/src/select.rs)和[上下文菜单](../../../crates/ui/oxideterm-gpui-ui/src/context_menu.rs)，交给所属功能的弹层管理器。触发控件留在可滚动行内；弹层根据触发控件的锚点和所在窗口标识绘制弹出内容。保留 Escape、外部点击、键盘导航和滚动关闭行为。在弹层内滚动时，不能带动下方的页面或终端。模态框取得焦点时，取消待执行的终端聚焦；关闭模态框时恢复焦点。模态框已消费的输入不得传给背后的界面。

## 按页面和窗口标识挂载

同一个视图可以独立显示、嵌入混合窗格树或拆到独立窗口。根据绑定确定操作涉及的页面和窗口，再走[运行时所有权](runtime-ownership.md)所述的共享挂载和关闭流程。标签页作用域以窗口为界；用页面绑定和混合窗格所含页面的并集确定成员。渲染、键盘导航、批量关闭、重排和滚动应使用同一组可见标签页。显式导航可以切换到页面所在作用域，后台任务完成时不得切换。

## IDE 文件工作流

- **项目和后端。** [`IdeSurface`](../../../crates/editor/oxideterm-gpui-ide/src/surface.rs)负责文件树、编辑器标签页、项目操作和进度。[IDE 核心](../../../crates/editor/oxideterm-ide-core/src/workspace.rs)负责项目模型；[桌面工作区集成层](../../../crates/app/oxideterm-gpui-app/src/workspace/ide.rs)按节点和标签页注册视图并恢复挂载。远程项目显式选择 SFTP 或 SSH 文件访问（命令或 agent），直接使用节点，无须先打开交互式终端。[节点 SFTP](../../../crates/editor/oxideterm-ide-fs/src/node_sftp.rs)与 [SSH 和限定作用域的 shell 绑定](../../../crates/editor/oxideterm-ide-fs/src/agent/binding.rs)实现文件访问；出错或重连时仍须保持明确的后端选择。
- **从终端切换到 IDE。** [shell 转换适配器](../../../crates/app/oxideterm-gpui-app/src/workspace/ide/shell_ide.rs)把当前终端的 shell 借给同一窗格内的 IDE。命令或 agent 使用该用户当前的目录和环境，包括容器内的环境。绑定到 shell 的文件操作不能回退到节点 SFTP 或另一个 exec 通道。切回终端时，先处理未保存的缓冲区和未完成的文件操作，再归还通道。断开连接后，不要把旧 shell 绑定当作新节点的绑定。
- **传输。** [IDE 文件树传输](../../../crates/editor/oxideterm-gpui-ide/src/surface/transfer.rs)通过[所选后端](../../../crates/editor/oxideterm-ide-fs/src/agent/transfer.rs)上传或下载单个文件。覆盖前请求确认，在状态栏显示进度，支持取消，并在处理完成结果前检查项目代次。下载先把文件写到目标旁的临时位置，再提交到目标位置。[远端 agent 传输处理器](../../../agent/src/transfer.rs)处理 agent 模式的请求；如果 agent 不具备 `single-file-transfer` 能力，应用会要求更新。上传完成后可以刷新已打开且没有改动的缓冲区，但不能替换未保存或在此期间又被编辑的缓冲区。
- **查找和编辑。** [快速打开](../../../crates/editor/oxideterm-gpui-ide/src/surface/quick_open.rs)在查询为空时显示已打开的文件，输入后按名称或项目相对路径搜索，区别于项目内容搜索。[共享编辑器](../../../crates/editor/oxideterm-gpui-editor/src/surface.rs)负责文本选择、多光标编辑及查找替换。IDE、本地文件管理器和 SFTP 共用它来编辑文本，但分别管理文件位置、预览与保存生命周期及传输。编辑器搜索支持多行查询，终端搜索默认保持单行。具体集成入口见[本地文件管理器](../../../crates/transfer/oxideterm-gpui-file-manager/src/view.rs)和 [SFTP 预览适配器](../../../crates/app/oxideterm-gpui-app/src/workspace/sftp/actions/preview_editor.rs)。
- **统一只读预览。** [IDE 文件预览](../../../crates/editor/oxideterm-gpui-ide/src/surface/file_preview.rs)支持内置图片、字体样张（TTF/OTF/WOFF）、归档目录（ZIP/TAR/TAR.GZ/TAR.ZST）、面向超大文件的分块流式文本/日志预览（`IdeTextStreamState`）、内置只读 SQLite 工作台转交，以及已安装的预览插件（如 PDF、二进制和证书查看器），覆盖全部远程 IDE 访问模式（Remote Agent、SSH 命令、Shell-IDE 和 SFTP），并使用私有临时目录权限。

## 插件发现与已安装插件的生命周期

先阅读[插件清单](../../../crates/plugin/oxideterm-plugin-manifest/src/lib.rs)、[已安装插件发现](../../../crates/plugin/oxideterm-plugin-registry/src/discovery.rs)、[兼容性检查](../../../crates/plugin/oxideterm-plugin-registry/src/compatibility.rs)和[运行时管理](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs)。磁盘上的插件包、目录中的候选版本和可激活实例是不同的对象。启动时，根据正在运行的宿主和缓存的兼容性修正重新检查已安装版本。不兼容的插件保留文件、设置和用户的启用偏好，但不会激活。市场更新选择最高的兼容版本，不会静默降级。替换或移除插件包前，先停用仍在运行的实例；ACP、Mosh 和[远程桌面辅助进程](remote-desktop.md)在常规插件监管器之外，由各模块分别管理生命周期。

[目录读取器](../../../crates/plugin/oxideterm-plugin-registry/src/catalog.rs)处理 v2 摘要及通过校验和绑定的版本历史。加载的历史只适用于对应的目录快照和市场页面。网络刷新失败时保留上次有效的缓存；冻结的 v1 目录供老版本宿主使用，不作为 v2 的在线回退。如果找不到某项插件贡献，先检查插件包是否安装，再检查兼容性、启用状态和权限审查，最后排查该贡献的运行时。

不要把以下两条动态查找路径改成硬编码列表：

- **连接发现。** [提供方注册表](../../../crates/plugin/oxideterm-plugin-registry/src/discovery_providers.rs)解析独立版本化的 `contributes.discoveryProviders`。它要求进程运行时、宿主版本范围和 `ui.write`，并且只暴露已安装且可激活的提供方。[工作区目录](../../../crates/app/oxideterm-gpui-app/src/workspace/discovery.rs)将提供方发现的目标接入会话导航。[提供方实例管理](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity/discovery.rs)在处理事件前核验运行时代次、来源、提供方和实例 ID。提供方停用时，会清理其待完成的打开请求和终端；宿主已建立并持有的 SSH 连接可以在提供方故障后继续使用。
- **编辑器语言。** [语法加载器](../../../crates/editor/oxideterm-editor-syntax/src/plugin.rs)和[语言解析器](../../../crates/editor/oxideterm-gpui-editor/src/languages.rs)优先采用已安装插件的语言清单，再考虑兼容目录中的提示。动态解析声明的扩展名和完整文件名，并保留已发布插件的旧关联。重新检测受影响的已打开文档，不要求重启，也不把新 ID 加入固定枚举。
- **声明式 UI 2.0 与数据库工作台。** [插件界面渲染](../../../crates/plugin/oxideterm-gpui-plugins/src/plugin_ui.rs)驱动声明式 UI 2.0 界面（结构化布局、菜单、弹层、原生图表、撑满高度的工作台以及由 `oxideterm-gpui-datagrid` 支撑的声明式 `dataGrid` 控件）。在 [`connection.rs`](../../../crates/plugin/oxideterm-plugin-manifest/src/connection.rs) 中，插件连接定义默认使用 `workbench: "declarative"`；选择 `workbench: "database"`（可选配置 `supportsSshTunnel` 和 `database`）后，会话会通过 [`PluginDatabaseBackend`](../../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs) 经 `db.*` 协议接入原生的 `oxideterm-gpui-database` 工作台。

改动发现、权限、加载或插件包历史时，使用[插件兼容性检查清单](../../../.agents/skills/oxideterm-plugin-compatibility/SKILL.md)。应用与插件市场的发布边界见[发布流程](release-process.md)。

## 验证改动后的交互

对所属 crate 执行[适用的检查](verification.md)，运行零编译界面静态审计（`python3 scripts/quality/audit_ui.py` —— [`audit_ui.py`](../../../scripts/quality/audit_ui.py) 会检查改动过的 GPUI 文件，拦截超大伪背景遮罩、系统原生弹窗调用、锚定弹层内的 `.w_full()`、缺失 `.occlude()`、未配 `.max_w_full()` 的固定宽度对话框、对话框内的裸边框分割线、缺失 `.clip_rounded()` 的圆角 `.overflow_hidden()` 容器以及覆盖在 `tab_surface` 上带内边距的 `linear_gradient` 包装）；如果新增或修改本地化文本，运行[语言资源审计](i18n-and-product-copy.md)。输入或弹层改动应在受影响的平台检查键入、输入法组合文本、选择、粘贴、Escape、Enter、Tab 和 Shift+Tab。打开弹层后滚动，检查窄的混合窗格和独立窗口，并确认模态框背后的终端不会收到输入。验证异步视图时，在任务仍在运行期间切换目标，或关闭后重新打开视图；确认过期结果既不会重绘新的所属视图，也不会改变活动窗口或作用域。
