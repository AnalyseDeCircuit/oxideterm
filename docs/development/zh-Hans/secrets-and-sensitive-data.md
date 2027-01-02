# 密钥与敏感数据

[English](../secrets-and-sensitive-data.md)

判断敏感性时看实际值，不看字段名。密码、私钥、密钥口令、MFA 应答、令牌、Cookie 和认证头都属于敏感信息。URI、命令、环境变量、剪贴板内容、终端片段或设置片段也可能携带同样的值。

## 沿所有权追踪敏感值

逐条梳理数据路径：当前由谁持有这个值、哪个消费者有权使用，以及所有者何时清除最后一份副本。自有缓冲区使用 `Zeroizing<T>`、`Zeroize` 或等效的释放时清零保护。只在消费者边界提供借用。若下游 API 需要复制，限制这份副本的存续范围，并在用完后清零。对于可能暴露实际值的类型，手动实现脱敏的 `Debug`，不要自动派生。

| 边界 | 从这里入手 | 保持的约定 |
| --- | --- | --- |
| 表单或交互式提示 | [`SecretString`](../../../crates/connection/oxideterm-connections/src/secret.rs)、[SSH 传输认证](../../../crates/connection/oxideterm-ssh/src/transport/auth.rs)、[认证回执](../../../crates/connection/oxideterm-gpui-connections/src/launch.rs)与[确认后凭据持久化](../../../crates/app/oxideterm-gpui-app/src/workspace/new_connection/password_prompt.rs) | 移交时转换由 UI 持有的输入。移交成功、取消、替换或销毁后清除旧草稿。键盘交互式应答和 MFA 的备用方式遵循与密码相同的生命周期规则。输入的 SSH 凭据须延迟到与匹配的已验证传输尝试绑定后再保存（`AuthReceipt::same_attempt` / `SavedAuthSaveTarget::persist_confirmed_auth`）。 |
| 启动或派生任务 | [共享启动参数解析器](../../../crates/connection/oxideterm-ssh-launch/src/lib.rs)与 [CLI URI 适配器](../../../crates/app/oxideterm-cli/src/uri.rs) | 在支持的 URI 中若明确提供了凭据，就用于对应连接。CLI 将 URI 保存在自动清零的缓冲区中，并对调试输出脱敏。不得回显带凭据的 URI，也不得留在应用历史中。异步任务只接管必要的敏感值，并由运行时所有者管理。 |
| CLI 凭据设置命令 | [`secrets` 参数](../../../crates/app/oxideterm-cli/src/args/secrets.rs)与[云同步凭据入口](../../../crates/app/oxideterm-cli/src/cloud_sync_secrets.rs) | 专用设置命令通过标准输入或明确支持的环境变量接收值；`argv` 中使用变量名，不放变量值。启动子进程时保留参数边界，绝不能在失败时改用 Shell 执行插值后的文本。 |
| 持久化凭据 | 通过领域所有者访问 [NativeSecretStore](../../../crates/security/oxideterm-secret-store/src/lib.rs)、[macOS 钥匙串认证](../../../crates/security/oxideterm-secret-store/src/macos_auth.rs)或[便携密钥库](../../../crates/app/oxideterm-portable-runtime/src/keystore.rs) | 受保护的值留在指定存储中。普通 JSON 只保存稳定的账户引用与安全配置；先准备新引用，再移除旧凭据。区分槽位不存在和存储不可用或被锁定。为 macOS 钥匙串提示设置时限（`120s` 超时）；Windows 凭据管理器按 1 KiB UTF-8 分块写入新代次，在更新清单前可回滚未发布分块；便携密钥库变更采用原子发布（`oxideterm_atomic_file`），不通过克隆整个密钥库实现回滚。 |
| AI 提供方自定义请求头 | [提供方请求头存储](../../../crates/ai/oxideterm-ai/src/provider_headers.rs)与[请求头运行时解析](../../../crates/ai/oxideterm-ai/src/provider_headers/runtime.rs) | 设置中仅持久化请求头名称；加密后的请求头值存放在本地密钥库中，并在对话、子代理、嵌入和模型发现等路径中按提供方严格隔离。 |
| 数据库插件（`db.*`）会话 | [宿主调用敏感度](../../../crates/plugin/oxideterm-plugin-protocol/src/sensitive.rs)与 [`PluginDatabaseBackend`](../../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs) | 将 `db.connect`（及自定义前缀的连接命令）归类为敏感操作，释放时通过 `zeroize_json_value` 清零嵌套 JSON 参数，并在连接失败时清零和清洗驱动错误文案，避免回显的 DSN 或凭据出现在界面或日志中。 |
| 凭据导入（WindTerm） | [WindTerm 导入器](../../../crates/connection/oxideterm-connections/src/connection_import/windterm.rs) | 在 `Zeroizing` 密钥材料和明文缓冲区内解密保存的用户名、密码和私钥口令（`PBKDF2-HMAC-SHA3-512` + `AES-256-CBC`）。导入的机密仅写入机密存储，不进入序列化 JSON 或 `Debug` 输出；受保护配置档案保持锁定时允许仅导入主机信息。 |
| 远端 PEM 文件预览 | [远端 IDE 预览加载器](../../../crates/editor/oxideterm-ide-fs/src/agent/preview.rs) | 将下载的候选 PEM 数据保留在 `Zeroizing<Vec<u8>>` 缓冲区中，仅提取证书块（`extract_pem_certificates_only`），在将内容交给预览插件前剥离私钥。 |
| 工作区锁 | [`AppLockStore`](../../../crates/security/oxideterm-app-lock/src/lib.rs) | 将 Argon2id 验证值保存在原生机密存储或便携密钥库中。通过元数据检查是否已配置，避免打开设置时弹出存储访问提示。 |
| SSH 安全密钥签名 | [FIDO 提供方客户端与协议](../../../crates/security/oxideterm-security-key/src/lib.rs) | 在内部签名路径中将 PIN 与密钥句柄放在自动清零的缓冲区内，不写入诊断信息。 |
| 导出或同步 | [归档传输](../../../crates/connection/oxideterm-connections/src/oxide_file/transfer)与[云同步 v3](cloud-sync-v3.md#合并范围) | 只让所选内容跨越加密边界。受管密钥、密钥口令和便携凭据有明确的纳入规则。归档、云同步与便携密钥库的密码各有所有者。 |

在 macOS 上，只有需要保留旧版文本或多行值的所有者才应选择对应的原生读取 API。遵循所有者的认证和迁移流程，不要在读取遭拒后换用另一个后端重试。

## 在每个输出边界脱敏

记录操作、安全标识和结果。不要记录令牌、带凭据的 URI、由敏感输入派生的命令、认证头、提示应答或原始终端文本。生成待发送载荷之前就要脱敏：AI 工具结果、导出的审计记录、支持包和追踪事件各有自己的输出边界。在[桌面日志](../../../crates/app/oxideterm-gpui-app/src/logging.rs)中，日志行、span 字段、飞行记录器条目和崩溃报告在进入有界异步写入队列**之前**就会通过 `oxideterm_audit::redact` / `redact_owned` 脱敏，超长行会安全丢弃，不会在凭据边界处截断拆分。可从 CLI [报告收集器](../../../crates/app/oxideterm-cli/src/report.rs)中的安全摘要和[审计集成](audit-integration.md)中的受保护录制策略入手；不要格式化整个请求对象，也不要把已加密的录制当作不含敏感信息。

## 三层隐私保护

桌面运行时隐私模式在凭据存储与输出脱敏之上叠加了展示层防护：

| 层级 | 实现 | 保护范围 |
| --- | --- | --- |
| 操作系统防截屏保护 | [`screen_capture.rs`](../../../crates/ui/oxideterm-gpui-platform/src/screen_capture.rs) | 在保持本地可见的同时将原生窗口排除出屏幕捕获：macOS 使用 `NSWindowSharingType::None`，Windows 使用 `SetWindowDisplayAffinity(..., WDA_EXCLUDEFROMCAPTURE)`；其他平台明确返回 `Unsupported`。 |
| 隐私幕布 | [工作区渲染](../../../crates/app/oxideterm-gpui-app/src/workspace/root/render.rs)与[标题栏胶囊](../../../crates/app/oxideterm-gpui-app/src/workspace/sidebar/titlebar.rs) | 支持悬停窥视的磨砂遮罩层，可通过常驻标题栏隐私胶囊或命令面板切换，并提供一键关闭所有已启用隐私层级的入口。 |
| 实时脱敏与工作区遮罩 | [`privacy.rs`](../../../crates/ui/oxideterm-gpui-ui/src/privacy.rs)、[终端行渲染](../../../crates/terminal/oxideterm-gpui-terminal-view/src/element/rows.rs)与[脱敏复制](../../../crates/terminal/oxideterm-gpui-terminal/src/app/interactions.rs) | 在不修改 PTY 字节流的前提下，对渲染后的终端行和脱敏复制中的机密、令牌及 IP/端点模式进行脱敏，并对动态 OSC 标题、轻提示、审计、主机工具、远程桌面、已知主机、AI 运行手册/审批卡片、数据库网格/检查器以及 SFTP/本地文件管理器路径中的敏感端点与文本进行遮罩。 |

隐私模式属于展示与复制边界的防护，不能替代机密清零、加密存储或入队前日志脱敏。

## Public MCP 凭据

凭据分为两类：

| 类别 | 所有者 | 公开返回值 |
| --- | --- | --- |
| MCP 客户端 Bearer 令牌 | [客户端注册表](../../../crates/ai/oxideterm-public-mcp/src/auth.rs) | 创建或轮换时返回明文；注册表保存摘要和访问配置。 |
| 已保存的连接凭据 | [连接适配器](../../../crates/ai/oxideterm-public-mcp-host/src/connections.rs)及对应的领域存储 | 经授权的请求可以检查槽位状态、设置值或删除凭据。工具返回元数据和操作结果，不返回凭据。 |

授权变更、审计输出和帧或剪贴板结果是不同的控制边界。允许工具使用或设置凭据，不等于允许在常规工具响应中披露它。

## 验证实际边界

在真实凭据入口填入易辨识的合成值。检查修改后的输出或序列化记录含有预期的安全元数据，且不含该值。认证生命周期变化时，要覆盖让所有者释放资源的失败、取消或超时路径，不能只凭成功路径的清理来判断。存储变化时，要区分原生读取受阻与凭据不存在；若变更可能留下孤立或过期的引用，分别验证提交前与提交后的行为。

修改代码时参考[敏感信息处理审查指南](../../../.agents/skills/oxideterm-secret-zeroize/SKILL.md)；面向用户的纳入规则见[便携包指南](../../user-guide/zh-Hans/portable-oxide.md)。
