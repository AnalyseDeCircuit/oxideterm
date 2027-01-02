# 云同步 v3

[English](../cloud-sync-v3.md)

各领域存储负责当前生效的配置；同步副本记录哪些内容发生了变化、哪些版本存在分歧。合并、恢复或发布出现问题时，先看[共享协调器](../../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs)；如果传入的范围、方向或审批有误，则从调用方查起。用户操作流程见[云同步与备份](../../user-guide/zh-Hans/cloud-sync-and-backups.md)。

## 所有者与入口

| 边界 | 从这些代码入手 |
| --- | --- |
| 桌面端预览、冲突选择与操作生命周期 | [面板界面](../../../crates/settings/oxideterm-gpui-cloud-sync/src/panel/surface.rs)、[因果面板](../../../crates/settings/oxideterm-gpui-cloud-sync/src/panel/causal.rs)、[共享同步控件](../../../crates/settings/oxideterm-gpui-settings-view/src/cloud_sync.rs)和[因果同步运行时](../../../crates/settings/oxideterm-gpui-cloud-sync/src/runtime/causal.rs)；主应用[挂载该功能](../../../crates/app/oxideterm-gpui-app/src/workspace/cloud_sync/surface.rs)并提供当前使用的存储。面板通过 `tokens.is_modern_shell()` 同时适配 Classic 与 Modern（OxideSens）外壳样式。 |
| CLI 命令与配置所有权 | [`cloud_sync_write.rs`](../../../crates/app/oxideterm-cli/src/cloud_sync_write.rs)在操作期间持有桌面发布渠道的锁；便携模式下还会持有便携包的锁。[基于缓存的预览和差异比较](../../../crates/app/oxideterm-cli/src/cloud_sync_preview.rs)与重新从远端准备操作的用途不同。 |
| Public MCP | [`sync_protocol.rs`](../../../crates/ai/oxideterm-public-mcp-host/src/sync_protocol.rs)准备计划，并由桌面端的配置所有者应用。[计划和撤销句柄](../../../crates/ai/oxideterm-public-mcp-host/src/sync_handles.rs)数量有限，且会过期。应用前会检查当前设置与配置；只有检查点覆盖受影响范围时才可撤销。 |
| 共享映射、合并与状态 | [`ConfigurationView`](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/mapping.rs)、[`SyncReplica`](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/replica.rs)和 [`ReplicaStore`](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/storage.rs)。 |

CLI 的 `cloud-sync sync`、`push`、`pull` 和面向远端的 `apply --strategy merge` 都调用因果**合并**。不带 `--yes` 时，仅准备远端预览，不提交业务数据，也不发布。替换、重命名和跳过是归档策略，不能代替 v3 合并。`resolve --strategy local-wins` 选择本地候选值；要逐项选取远端候选值，请使用桌面端预览。

桌面端的**下载**在选定范围内应用远端值，不写入远端，且有未解决的下载冲突时拒绝应用。**合并**按因果关系整合变更。**上传**将选定的本地值与远端历史比较后，作为所选状态发布。这三种操作有各自的计划，使用的是同一套服务端协议。

## 合并范围

加密的本地副本保存上次实际写入各领域存储的基准状态。识别本地改动时使用这份基准，而非 Automerge 恰好最先显示的候选值。独立改动会合并；发生冲突时，现有本地值继续生效，直至明确解决冲突。若新记录存在冲突且本地没有完整记录，则不生成实际记录。将资源排除在同步范围之外不会产生删除写入。

映射涵盖已保存的 SSH 连接、本地终端、串口、Telnet、Mosh、BLE、插件连接、容器、独立 SFTP 和 FTP、远程桌面、转发规则、快捷命令及其分组、TOTP 元数据、应用设置与插件设置。显示元数据与连接配置分别合并；应用设置通过 [`oxide_snapshot.rs`](../../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs) 中的分组白名单（`general`、`terminalAppearance`、`terminalBehavior`、`appearance`、`connections`、`network`、`fileAndEditor`、`ai`、`localTerminal`、`nativePreferences`）按叶子字段合并。

仅属于本设备的状态刻意不进入同步发布内容：

- **原生凭据引用与运行时使用元数据**（`updatedAt`、`lastUsedAt`、钥匙串句柄）不会同步。凭据值与 `localTerminal.customEnvVars` 须单独选择是否纳入同步，接收设备也须分别选择是否应用。
- **有序 SSH 登录动作**（`options.login_actions`）严格保留在本设备；[`store/sync.rs`](../../../crates/connection/oxideterm-connections/src/store/sync.rs) 会在导出时剥离该字段，并在合并远端连接更新时保留本设备的步骤。
- **启动工作区布局元数据**（[`workspaces/last_layout.json`](../../../crates/foundation/oxideterm-workspace/src/layout_persistence.rs)）仅属本设备，从不进入 `ConfigurationView`。
- **本地 Shell 路径覆盖与单设备 UI 状态**：`localTerminal.shellPaths`（[`oxide_snapshot.rs`](../../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs)）、单设备主机工具可执行文件覆盖（[`model/misc.rs`](../../../crates/settings/oxideterm-settings/src/model/misc.rs)）、`windowUI` 分屏状态，以及本地 `sidebarUI` 几何尺寸与手动排序字段（[`model/ui_connection.rs`](../../../crates/settings/oxideterm-settings/src/model/ui_connection.rs) 中的 `catalog_manual_order`、`catalog_group_manual_order`、`session_manual_order`）均保留在本地；在 `connections` 下，`oxide_snapshot.rs` 仅放行 `sidebarUI.closedSessionRetentionSecs`。

Automerge 保存对值对象的引用。经授权的凭据值可以出现在这些对象中，并随副本和发布快照一起加密；不得把它们写入日志或预览标签。[配置档案适配器](../../../crates/settings/oxideterm-cloud-sync/src/credentials.rs)和[辅助凭据适配器](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/auxiliary_secrets.rs)处理受管 SSH 密钥、主连接及各跳点密码、密钥口令、代理与提权凭据、AI 密钥和插件密钥。插件密钥账户通过插件所有者的读取、检查、写入和删除路径纳入可发现范围；原生存储并不提供任意历史账户的清单。新增资源时，按[映射流程](settings-data-and-migrations.md#让业务数据参与云同步)处理。

## 应用、恢复与发布

1. **准备。** 读取本地存储，枚举每个写入方的最新发布对象，并生成预览；此时不写入领域存储，也不发布。计划及其操作许可应一并保留。
2. **应用。** 网络操作结束后重新读取当前存储，使期间发生的编辑仍作为并发改动处理。验证目标状态及其引用的所有者，在改动多个存储前写入加密的[恢复日志](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/recovery.rs)。创建新的受保护存储槽位之前先记录下来，等提交后再删除废弃槽位。由配置所有者提交业务数据、生效基准和副本。
3. **发布。** 先预留序列号，再持久化即将发送的确切密文字节，随后才写入远端。若响应丢失，重试时沿用同一路径和密文。[发布逻辑](../../../crates/settings/oxideterm-cloud-sync/src/backend/publications.rs)会从远端读回字节，再确认写入成功。基准在应用时采集，因此上传期间的编辑仍标为待同步。

V3 对象路径为 `sync-v3/<writer>/<sequence>-<digest>.oxide`。副本历史一旦包含可复用的 SSH 登录凭据、其秘密材料或引用它的配置，后续快照都使用版本 4 和后缀 `.oxide-v4`。两种格式共用写入方标识和递增序列号。V3 客户端只列举 `.oxide` 对象。新客户端列举两种后缀，校验文件名与加密内容中的版本，再合并每个写入方的最新快照。包括 HTTP JSON 在内的所有后端都应在原有前缀下返回两种后缀的对象。清理时保留当前写入方的最新五个对象、过去 24 小时内确认发布的对象及其最后一份 V3 对象。

未完成的日志会恢复先前的业务状态和受保护账户清单，并移除失败操作创建的槽位。日志已提交时，只继续清理，不撤销已应用的改动。桌面端[启动](../../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs)时先恢复，再挂载消费者；桌面端运行中的同步则由当前配置所有者执行恢复，使用其转发注册表并刷新消费者。恢复未完成时，[写入守卫](../../../crates/app/oxideterm-cli/src/write_guard.rs)会阻止其他 CLI 配置写入；只读和便携解锁操作仍可用。可以重新打开桌面端，或在关闭桌面端后运行经确认的 CLI 同步；请保留日志和受保护存储。

## 服务提供方与 HTTP JSON

WebDAV、S3、Dropbox、OneDrive、Google Drive、Gist、Git 和 HTTP JSON 都实现同一套发布流程。采用扁平结构的服务将命名空间编码到对象名中。首次创建 Gist 需要确认；在上传前保存私有 Gist ID，重试时复用同一目标。

- `GET /v1/namespaces/{namespace}/objects?prefix=sync-v3/&cursor={cursor}` 返回 `{"objects":[{"path":"sync-v3/<writer>/<sequence>-<digest>.oxide"}],"nextCursor":null}`。首次请求不传 `cursor`，之后跟进每个非空的 `nextCursor`。
- 新命名空间返回空的 `objects` 数组。列举请求返回 404、405 或 501，表示服务端需要实现列举 API，不代表同步空间为空。
- `GET /v1/namespaces/{namespace}/objects/{path}` 返回原样的对象字节或 404。`PUT` 存储对象；客户端在确认发布前会读回对象。
- 对同一路径执行 `DELETE` 会删除已被替代的对象。成功响应和 404 都按幂等成功处理。

列举结果必须覆盖所有匹配的对象。游标是不透明的，且必须推进。标识格式有误或游标重复均视为错误。如果客户端报告 `sync_protocol_upgrade_required`，请检查[列举与删除适配器](../../../crates/settings/oxideterm-cloud-sync/src/backend/http_json/publications.rs)，并部署同时提供这两个端点的服务端；单个对象可读写不代表支持 v3。

## 归档、升级与密码修改

[第 2 版容器](../../../crates/connection/oxideterm-connections/src/oxide_file/container.rs)验证头部、盐值和 nonce 的真实性，并将文档用途及元数据与载荷一同加密。归档和同步发布对象使用从密码派生的密钥；本地副本和恢复日志使用另一把受保护的本地密钥。已经发行的第 1 版归档仍可读取。还原归档会产生本地变更，不会恢复副本身份或发布历史。旧版云端对象可转换成因果快照，无须删除旧对象；本地只应用已选择的资源。

归档内嵌的 SSH 证书与私钥对通过受管认证和分阶段凭据恢复流程还原。复用要求指纹和证书均匹配；密钥口令会保留。证书与私钥不成对时，在应用前拒绝。

[密码修改操作](../../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize/password_change.rs)会创建新的命名空间，发布并验证快照，然后启用新配置。上传或启用失败时，原目标仍可用；轮换会保留旧快照和旧密码。其他设备用新密码加入新命名空间。CLI 的 `cloud-sync change-password --yes` 从标准输入读取新密码。本地文件归档有自己的密码。

## 诊断与验证受影响的边界

| 现象 | 先检查什么 | 回归验证 |
| --- | --- | --- |
| 字段缺失或取值错误 | 所选资源集、生效基准，以及 `ConfigurationView` 映射的叶子字段或字段组。 | [副本与映射测试](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/tests.rs)中的独立编辑、并发编辑与删除，以及排除资源场景。 |
| 本地数据已应用，但上传仍未完成 | 已暂存的路径与字节、从远端读回的结果，以及操作结果中的 `publication_pending` / `cleanup_pending`。 | 响应丢失后重试仍使用完全相同的字节；读回内容损坏时不确认发布。见[协调器测试](../../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs)和[后端测试夹具](../../../crates/settings/oxideterm-cloud-sync/src/backend.rs)。 |
| 操作中断后各存储状态不一致 | 日志是否已提交，当前打开的是否仍为同一所有者和受保护存储配置档案。 | 在两次真实存储修改之间注入故障，检查数据和受保护槽位是否都能恢复。 |
| 密码轮换失败 | 是否已验证新快照，以及实际启用的是哪份配置。 | 上传或启用失败时，旧命名空间仍可用。 |

使用合成记录和临时加密存储，并按[验证指南](verification.md)执行受影响 crate 的单包检查。原生钥匙串或实际服务端的检查结果应与测试夹具结果分开报告。
