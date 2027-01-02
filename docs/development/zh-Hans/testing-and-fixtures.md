# 测试与夹具

[English](../testing-and-fixtures.md)

在负责行为约定的模块中添加回归测试。例如，帧队列可以验证丢失基准帧后如何恢复；只有实际运行远程桌面会话，才能验证插件确实会提供新的基准帧，且原生查看器能将其呈现。根据自动测试和手动操作各自能提供的证据，选择验证方式。

## 在行为所属的边界测试

| 改动 | 对应测试位置 | 应验证的可观察行为 |
| --- | --- | --- |
| 节点路由、消费者租约与 SSH 传输 | [`oxideterm-ssh` 路由测试](../../../crates/connection/oxideterm-ssh/src/router/tests.rs)、[注册表](../../../crates/connection/oxideterm-ssh/src/connection_registry.rs)和[传输](../../../crates/connection/oxideterm-ssh/src/transport.rs) | 关闭或取消指定消费者，验证涉及的共享连接、仍在使用的消费者或资源清理是否符合预期。 |
| 终端视图、选区、布局与绘制 | [`oxideterm-gpui-terminal-view` 测试](../../../crates/terminal/oxideterm-gpui-terminal-view/src/tests)和[绘制测试](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint/tests.rs) | 执行用户可见的交互，检查选区内容、视口位置或绘制结果。 |
| 终端会话集成与 Windows 按键事件传递 | [`oxideterm-gpui-terminal` SSH 工作任务测试](../../../crates/terminal/oxideterm-gpui-terminal/src/app/ssh_worker_tests.rs)和[终端输入测试](../../../crates/terminal/oxideterm-gpui-terminal/src/terminal_view/tests/input_tests.rs) | 检查会话的输出、派发或编码后的输入；消息传递用真实的 ConPTY 夹具验证。 |
| 设置视图与工作区路由 | [设置实体所有权测试](../../../crates/settings/oxideterm-gpui-settings-view/src/entity.rs)和[工作区根视图测试](../../../crates/app/oxideterm-gpui-app/src/workspace/root/tests.rs) | 在功能自己的实体中检查功能状态。外壳层测试用于验证弹窗路由等真实集成，不要在外壳层再调用一次相同的功能辅助函数。 |
| 远程桌面协议与基准帧恢复 | [协议数据模型](../../../crates/desktop/oxideterm-remote-desktop/src/model.rs)和[帧队列](../../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs) | 验证协议编码值，或验证基准帧被接受、过期增量帧被拒绝且发出恢复请求。 |
| 数据库工作台与 `db.*` 插件协议 | [`oxideterm-db-core` 测试](../../../crates/database/oxideterm-db-core/src/tests.rs)与 [`PluginDatabaseBackend`](../../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs) | 断言结构化 `DbError` 错误码、事务与只读契约、凭据清零，以及连接失败时的错误清洗。 |
| 受限用户正则预算 | [`oxideterm-user-regex` 测试](../../../crates/foundation/oxideterm-user-regex/src/tests.rs) | 针对回溯次数、待匹配文本长度、求值次数和软截止时间上限验证环视与反向引用配置文件，而不是测试 `fancy-regex` 内部实现。 |
| 编辑器语法或媒体解码 | [编辑器夹具说明](../../../crates/editor/oxideterm-editor-syntax/tests/fixtures/README.md)和[媒体夹具说明](../../../crates/media/oxideterm-background-media/tests/fixtures/README.md) | 使用现有夹具类型，覆盖发生改动的语言、格式或解码器路径。 |

GPUI 测试可以触发焦点切换、弹窗按键路由和选区操作，并验证视图状态。原生输入法、AppKit/Win32 事件、Wayland/X11 行为和 GPU 呈现需要在实际宿主上运行。如果功能 crate 已有 GPUI 测试上下文，就使用它；不要用假的操作系统提示代替应用自己管理的对话框。即使共享辅助函数已有原生单元测试，浏览器验证仍需要 Wasm 目标。测试独立的远程 Agent 时使用 [`agent/Cargo.toml`](../../../agent/Cargo.toml)，不要用桌面程序代替。

仓库自动化测试位于 [`scripts/tests/`](../../../scripts/tests/)、[`scripts/quality/tests/`](../../../scripts/quality/tests/)和 [`scripts/automation/tests/`](../../../scripts/automation/tests/)。只改脚本时运行对应测试模块。

## 用能识别回归的夹具

添加用例前，先说清预期行为、可能出现的错误，以及错误发生时会失败的断言。优先扩展最贴近的测试，只有独立的集成、安全、协议或持久化约定需要覆盖时才增加用例。单独写明预期值，不要用被测实现算出唯一的预期值。测筛选时加入应该被排除的项；测排序时使用不同的排序键；测脱敏时，让一个真正会触发脱敏的合成秘密值通过被测边界。

测试断言应聚焦于可观察行为，避免绑定表层文案或重复冗余用例：

- **断言动作与状态，而非可翻译文案：**行为测试应断言动作目标、资源 ID、状态转换或副作用，而不是硬编码英文提示、轻提示文本或按钮标签。只有当产品文案或本地化本身是验收目标时，才校验具体措辞。
- **共享协议分支保留代表性覆盖：**当多种协议或插件执行同一共享代码路径时，每类独立行为保留一个代表用例即可，不必按协议逐套复制相同断言和夹具。协议特有的解析、权限和失败路径仍须保留专用测试。
- **避免空泛或恒真断言：**仅检查非空、`Ok` 或 `Some` 无法证明内容、顺序、身份或清理结果。安全默认值、持久化格式、协议边界与生命周期保证即使断言简短，也应保留聚焦覆盖。

使用小型、确定性的文件、临时目录和现有的夹具构造工具。测试协议时，优先使用可控服务器或现有测试工具，不要依赖公共服务、个人 SSH Agent 或实体安全硬件。真实凭据、主机名、提示词和终端记录不得进入夹具、输出和测试名。在并发用例中，等待足以证明条件成立的事件、任务完成信号，或让可控时钟推进到相应时点。测试过期结果时，必须等相关所有者或代次变化后再交付旧结果。在受影响的边界检查资源清理：即使操作返回了预期错误，留下监听器、子进程、租约或临时目录仍然算失败。

### Windows 控制台集成

默认忽略的 Ctrl+J/Enter 测试会启动隔离的控制台读取进程，验证原生 ConPTY。在 Windows x64 上，脚本会根据 Cargo 返回的测试程序路径，将运行时放在程序旁边。

```powershell
./scripts/ci/test-conpty.ps1
```

[平台工作流](../../../.github/workflows/platform-checks.yml)会运行模拟按键测试和这项控制台验证。

## 运行对应的测试

实现、调用方和测试都改完后，再运行聚焦测试。底层改动只检查对应 crate；确需桌面测试时，先检查应用的类型，再对指定二进制目标运行一次精确筛选的测试。例如：

```sh
cargo test -p oxideterm-remote-desktop --lib saturation_requests_one_base_frame_before_accepting_more_deltas
cargo test -p oxideterm-gpui-app --bin oxideterm-native <filter>
cargo test --manifest-path agent/Cargo.toml -p oxideterm-agent <filter>
```

只选适用的命令，不必运行整份列表。确认目标用例实际运行；匹配到零项不能验证改动。测试失败时，先检查断言和实际生产调用路径，再决定是否修改预期。已发布格式或公开行为仍是预期约定，除非明确决定变更。

新增或修改 `#[test]` 或 `#[gpui::test]` 时，编辑前阅读[测试审查技能](../../../.agents/skills/oxideterm-test-audit/SKILL.md)，交付时运行一次 [`python3 scripts/quality/audit_tests.py`](../../../scripts/quality/audit_tests.py)。默认审查当前改动与 HEAD 的差异；`--show-new-tests` 会列出新测试的位置；只迁移覆盖、不增加用例时，可使用 `--max-new-tests 0`。说明每个新测试要拦截的具体回归。静态审查和运行时证据作用不同，所需检查见[验证矩阵](verification.md)。
