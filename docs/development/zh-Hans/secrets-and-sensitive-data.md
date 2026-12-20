# 密钥与敏感数据

[English](../secrets-and-sensitive-data.md)

判断敏感性时看实际值，不看字段名。密码、私钥、密钥口令、MFA 应答、令牌、Cookie 和认证头都属于敏感信息。URI、命令、环境变量、剪贴板内容、终端片段或设置片段也可能携带同样的值。

## 沿所有权追踪敏感值

逐条梳理数据路径：当前由谁持有这个值、哪个消费者有权使用，以及所有者何时清除最后一份副本。自有缓冲区使用 `Zeroizing<T>`、`Zeroize` 或等效的释放时清零保护。只在消费者边界提供借用。若下游 API 需要复制，限制这份副本的存续范围，并在用完后清零。对于可能暴露实际值的类型，手动实现脱敏的 `Debug`，不要自动派生。

| 边界 | 从这里入手 | 保持的约定 |
| --- | --- | --- |
| 表单或交互式提示 | [`SecretString`](../../../crates/connection/oxideterm-connections/src/secret.rs)与 [SSH 传输认证](../../../crates/connection/oxideterm-ssh/src/transport/auth.rs) | 移交时转换由 UI 持有的输入。移交成功、取消、替换或销毁后清除旧草稿。键盘交互式应答和 MFA 的备用方式遵循与密码相同的生命周期规则。 |
| 启动或派生任务 | [共享启动参数解析器](../../../crates/connection/oxideterm-ssh-launch/src/lib.rs)与 [CLI URI 适配器](../../../crates/app/oxideterm-cli/src/uri.rs) | 在支持的 URI 中若明确提供了凭据，就用于对应连接。CLI 将 URI 保存在自动清零的缓冲区中，并对调试输出脱敏。不得回显带凭据的 URI，也不得留在应用历史中。异步任务只接管必要的敏感值，并由运行时所有者管理。 |
| CLI 凭据设置命令 | [`secrets` 参数](../../../crates/app/oxideterm-cli/src/args/secrets.rs)与[云同步凭据入口](../../../crates/app/oxideterm-cli/src/cloud_sync_secrets.rs) | 专用设置命令通过标准输入或明确支持的环境变量接收值；`argv` 中使用变量名，不放变量值。启动子进程时保留参数边界，绝不能在失败时改用 Shell 执行插值后的文本。 |
| 持久化凭据 | 通过领域所有者访问 [NativeSecretStore](../../../crates/security/oxideterm-secret-store/src/lib.rs) 或[便携密钥库](../../../crates/app/oxideterm-portable-runtime/src/keystore.rs) | 受保护的值留在指定存储中。普通 JSON 只保存稳定的账户引用与安全配置；先准备新引用，再移除旧凭据。区分槽位不存在和存储不可用或被锁定。 |
| 工作区锁 | [`AppLockStore`](../../../crates/security/oxideterm-app-lock/src/lib.rs) | 将 Argon2id 验证值保存在原生机密存储或便携密钥库中。通过元数据检查是否已配置，避免打开设置时弹出存储访问提示。 |
| SSH 安全密钥签名 | [FIDO 提供方客户端与协议](../../../crates/security/oxideterm-security-key/src/lib.rs) | 在内部签名路径中将 PIN 与密钥句柄放在自动清零的缓冲区内，不写入诊断信息。 |
| 导出或同步 | [归档传输](../../../crates/connection/oxideterm-connections/src/oxide_file/transfer)与[云同步 v3](cloud-sync-v3.md#合并范围) | 只让所选内容跨越加密边界。受管密钥、密钥口令和便携凭据有明确的纳入规则。归档、云同步与便携密钥库的密码各有所有者。 |

在 macOS 上，只有需要保留旧版文本或多行值的所有者才应选择对应的原生读取 API。遵循所有者的认证和迁移流程，不要在读取遭拒后换用另一个后端重试。

## 在每个输出边界脱敏

记录操作、安全标识和结果。不要记录令牌、带凭据的 URI、由敏感输入派生的命令、认证头、提示应答或原始终端文本。生成待发送载荷之前就要脱敏：AI 工具结果、导出的审计记录、支持包和追踪事件各有自己的输出边界。可从 CLI [报告收集器](../../../crates/app/oxideterm-cli/src/report.rs)中的安全摘要和[审计集成](audit-integration.md)中的受保护录制策略入手；不要格式化整个请求对象，也不要把已加密的录制当作不含敏感信息。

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
