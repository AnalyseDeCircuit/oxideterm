# 验证矩阵

[English](../verification.md)

在负责相关行为的目标上验证改动。crate 检查通过能说明代码可以编译；回归测试能验证实际执行的断言；原生运行可以看到窗口、渲染器或外部服务的真实行为。按改动选择所需证据，不必默认运行三类检查。

## 选择最小验证范围

1. 实现、调用方和相关测试都改完后，再开始验证。检查差异范围和空白问题。Rust 改动用 `cargo fmt -p <crate> --check` 检查相关包的格式。
2. 如果只改样式、间距、颜色或文案，且没有改逻辑，检查受影响的界面并运行 [`python3 scripts/quality/audit_ui.py`](../../../scripts/quality/audit_ui.py)（零编译 GPUI UI 静态检查）；确需校验类型时，对负责该功能的 crate 最多运行一次 `cargo check -p <crate>`。纯样式改动不加测试、不链接应用。
3. 行为、协议或持久化改动，在负责的 crate 中使用精确的测试筛选（`cargo test -p <crate> -- <filter>`）。底层检查无需构建桌面应用。应用自身的行为确需桌面测试时，完成改动后先运行 `cargo check -p oxideterm-gpui-app`，再针对 `--bin oxideterm-native` 运行一次精确筛选的测试。目标参数写法见[测试与夹具](testing-and-fixtures.md#运行对应的测试)。
4. 源码、依赖、配置和环境未变时，复用仍有效的检查结果。每条本地 Rust 验证命令始终用 `-p <crate>` 指定单个 crate；工作区检查（`--workspace`）、`--all-targets`、`--all-features` 以及完整的 Clippy 检查，留给 CI 或明确要求广泛验证的任务。

| 改动范围 | 重点验证内容 |
| --- | --- |
| 文档 | 检查相对路径和章节锚点，再对改过的文档运行 `git diff --check`。不编译 Rust。 |
| 翻译键或新增翻译调用 | 更新[全部 16 个语言包](../../../crates/foundation/oxideterm-i18n/locales/)（含必需的 CLDR 基数复数分类），再运行一次 [`python3 scripts/quality/audit_i18n.py`](../../../scripts/quality/audit_i18n.py)。文案、占位符或排版发生变化时，检查实际渲染的字符串。只校验语言包不需要构建 crate。 |
| GPUI 界面视图、弹窗、浮层或动效 | 阅读 [GPUI UI 审查技能](../../../.agents/skills/oxideterm-gpui-ui-review/SKILL.md)后，运行一次 [`python3 scripts/quality/audit_ui.py`](../../../scripts/quality/audit_ui.py)（零编译静态检查，覆盖系统原生弹窗禁用、圆角容器 `.overflow_hidden()` 与 `.clip_rounded()` 配对、弹窗最大宽度保护以及分隔线/背景遮罩规则）。 |
| 新增或修改 Rust 测试 | 运行一次 [`python3 scripts/quality/audit_tests.py`](../../../scripts/quality/audit_tests.py)（纯重构可使用 `--max-new-tests 0`），再运行相应测试或测试组，确认实际匹配到用例。 |
| 工作区清单或版本变更 | 运行 [`python3 scripts/quality/audit_crate_versions.py`](../../../scripts/quality/audit_crate_versions.py)，确认内部 `oxideterm-*` crate 保持在 `0.1.0`，仅发布入口（`oxideterm-cli`、`oxideterm-gpui-app`、`oxideterm-gpui-web`）继承工作区版本，且内部 crate 使用 `oxideterm_environment::app_version()` 而非 `CARGO_PKG_VERSION`。 |
| 功能界面、设置、IDE、数据库或主机工具 | 从负责该功能的 `oxideterm-gpui-*` crate 入手（数据库相关改动包括 `oxideterm-db-core`、`oxideterm-gpui-database` 和 `oxideterm-gpui-datagrid`），检查实际操作、选中项和结果。IDE 改动要操作受影响的本地、SFTP 或 Agent 文件后端。主机工具要确认操作绑定到选定的主机和运行时。只有桌面外壳的集成发生变化时才测试外壳。 |
| 终端行为或图形 | 视图布局、选区或绘制用 `oxideterm-gpui-terminal-view`；会话和传输集成用 `oxideterm-gpui-terminal`；字节语义用负责解析或模型的 crate。操作受影响的 Shell、TUI 或图形夹具。 |
| SSH、转发与重连 | 测试改动的注册表、路由或协议 crate。验证共享节点时，只关闭一个消费者，确认另一个依然可用。显式断开和重新连接要分别测试。 |
| 远程桌面与音频 | 协议和帧队列用 `oxideterm-remote-desktop`；会话、查看器或输入用 `oxideterm-gpui-remote-desktop`；PCM 路由用 `oxideterm-pcm-audio`。功能需要协商时，用原生查看器测试受影响的辅助插件和服务端。 |
| Public MCP 或插件 | 验证实际派发边界：Public MCP 要检查获准的请求和预期目标；插件要检查兼容包的发现或真实宿主能力。使用负责该行为的运行时或适配器测试，不要只重复测试辅助函数。 |
| 浏览器 / Wasm | `cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown`；按[本地浏览器环境配置](local-development.md#浏览器wasm)验证受影响的浏览器路径。原生构建不检查此目标。 |
| 框架或原生集成 | 在目标宿主上检查受影响的后端，见 [GPUI 维护](gpui.md)。修改 `crates/gpui/` 下的内置 GPUI 补丁、XIM 解析或第三方许可证时，另需运行 [`python3 scripts/quality/verify_gpui_vendor.py`](../../../scripts/quality/verify_gpui_vendor.py)。实际操作发生变化的原生窗口、输入、合成器或渲染器路径。 |
| 仓库脚本和打包 | 在 [`scripts/tests/`](../../../scripts/tests/) 或 [`scripts/quality/tests/`](../../../scripts/quality/tests/) 中运行对应测试；flake、Nix 或 Git 依赖改动按 [Nix 打包流程](../../../nix/README.md#package-verification)验证。 |

运行时性能改动要在同一机器、环境和负载下对比改动前后的结果。参见[性能与基准测试](performance-and-benchmarking.md)。

## 需要手动验证的场景

- **焦点与弹窗：**按需测试键入、粘贴、选择、Escape、Enter、Tab、Shift+Tab 和点击外部关闭。确认焦点回到原先的控件，弹窗后方的终端没有收到弹窗内的按键。对于输入法，测试组合输入、提交、取消和焦点变化。
- **标签页、搜索与动效：**在隐藏的工作仍在继续时，验证仅在可见项间导航、关闭与重排、混合窗格的归属、空范围及跨窗口移动。对于改动的文本操作，按需测试多行粘贴、显式换行、替换中的捕获组或独立撤销。验证动效的中断、反向以及关闭或减少动效时，将可控时钟测试与一次实际渲染结合。
- **终端：**按改动范围测试 UTF-8、长回滚历史、选区、备用屏幕和尺寸调整。使用受影响的 Shell 或 TUI 实际发出的字节，以区分解析、布局和绘制错误。
- **远程桌面：**区分本地拉伸、远端单显示器分辨率调整和远端多显示器拓扑。远端系统调整尺寸时，检查新的基准帧和按新几何尺寸映射的输入；检查按 Escape、失去焦点和本地接管时的指针捕获行为。显示配置变化时，记录外接显示器、缩放和合盖状态，对比本地与远端截图。音频或剪贴板等需要协商的通道，只在声明支持该功能的协议和服务端上验证。
- **窗口：**按住指针按键移出窗口，切换焦点，再返回并检查光标、捕获和拖动状态是否符合预期。Linux 上记录运行于 Wayland 还是 X11；其他宿主记录实际平台和后端。

## CI 对应关系

| 工作流 | 验证内容 |
| --- | --- |
| [CI](../../../.github/workflows/ci.yml) | 在 Ubuntu 22.04 上执行 Rust 工作区的编译检查、格式检查和测试（包括 Linux GPUI 后端，以及单独针对 XIM 回归的步骤）。轻量的 `i18n completeness` 任务运行 `audit_i18n.py`（16 个语言包与 CLDR 复数）、`audit_crate_versions.py` 以及原生打包和撤回辅助脚本测试（`test_package_native`、`test_verify_native_package`、`test_compose_release_notes`、`test_withdraw_release`）；仓库自动化策略在单独的 Node 测试任务中运行。 |
| [Native Platform Checks](../../../.github/workflows/platform-checks.yml) | 在对应的 Windows 和 macOS 宿主上检查 GPUI 后端和应用。Windows 还覆盖发布构建的着色器、帧与退出消息、DirectWrite、ACP 的标准输入输出、终端管道、键盘编码和实际的 ConPTY。 |
| [Remote Agent CI](../../../.github/workflows/agent-ci.yml) | 对独立的 `agent/Cargo.toml` 执行编译检查、格式检查和测试，构建随应用打包的 Linux musl 目标。 |
| [Background Media](../../../.github/workflows/background-media.yml) | 验证原生解码和背景界面，以及平台特定的媒体打包、GPU 上传和着色器路径。 |
| [Nix Package](../../../.github/workflows/nix-package.yml) | 对符合条件且已就绪的 PR 或手动触发执行 Nix 打包构建和 flake 求值。 |

仅改文档的 PR 标记为可审查后，**Rust workspace (check + fmt + test)** 会判断改动范围，但跳过 Rust 环境配置、缓存、依赖和编译。**i18n completeness** 和轻量的仓库策略检查仍会执行。[`rust-scope.cjs`](../../../scripts/ci/rust-scope.cjs) 将检出的 PR 合并提交与其第一父提交比较，纳入已删除的路径和重命名前后的路径。它识别 `docs/`、根目录 Markdown、GitHub Markdown，以及常规的 README/CHANGELOG/CONTRIBUTING/AGENTS Markdown。其他子目录的夹具仍保留 Rust 检查，避免漏测。

草稿 PR 跳过耗时任务；`ready_for_review` 事件启动这些任务，同一引用上的新事件会取代正在运行的旧工作流。主工作流对推送到 `main` 和 `experiment/rust-native-v2` 的改动按路径筛选，纯文档推送不会启动它。对于符合条件的推送，范围判断步骤以该推送事件之前的提交为基准，必要时获取该提交。新分支和手动请求会启用完整的 Rust 检查范围。表中其他工作流有各自的 PR 筛选和手动触发方式；直接推送时，只在确需对应覆盖的情况下手动触发相关工作流。
