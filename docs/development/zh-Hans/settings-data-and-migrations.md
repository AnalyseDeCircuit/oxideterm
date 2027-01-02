# 设置、数据与迁移

[English](../settings-data-and-migrations.md)

新增设置字段前，先明确它只属于当前窗口、只属于当前设备，还是要由运行已发布版本的其他设备读取。生命周期决定由谁写入，以及需要履行哪些兼容约定。

## 找到负责的存储

| 数据 | 所有者 | 边界 |
| --- | --- | --- |
| 桌面端偏好设置 | [`SettingsStore`](../../../crates/settings/oxideterm-settings/src/store.rs)、[持久化模型](../../../crates/settings/oxideterm-settings/src/model.rs)与共享的[设置类型](../../../crates/settings/oxideterm-settings-model/src/lib.rs) | 通过存储规范化并写入。[设置工作区与视图](../../../crates/settings/oxideterm-gpui-settings-view/src/entity.rs)负责 UI 状态；[应用桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/settings/surface_mount.rs)提供宿主操作。 |
| 已保存的配置、拓扑、转发与快捷命令 | [连接存储](../../../crates/connection/oxideterm-connections/src/store.rs)、[拓扑](../../../crates/connection/oxideterm-topology)、[转发](../../../crates/connection/oxideterm-forwarding)与[快捷命令存储](../../../crates/terminal/oxideterm-quick-commands/src/store.rs) | 稳定标识与配置不依赖活动传输或窗格 ID。通过记录所属的领域写入。 |
| 凭据与密钥 | 通过领域适配器访问[原生机密存储](../../../crates/security/oxideterm-secret-store/src/lib.rs)或[便携密钥库](../../../crates/app/oxideterm-portable-runtime/src/keystore.rs) | 配置元数据只保留安全引用；[敏感值走独立路径](secrets-and-sensitive-data.md)。 |
| 浏览器显示偏好和目录 | [浏览器偏好设置](../../../crates/app/oxideterm-gpui-web/src/preferences.rs)与 [IndexedDB 目录适配器](../../../crates/app/oxideterm-gpui-web/src/connections/storage.rs) | 存储按源隔离；目录使用不同的 Demo 和浏览器键。只持久化安全元数据，不保存活动会话、凭据或设备授权。 |
| 窗口与会话状态 | 所属功能或运行时实体 | [标签页宿主](../../../crates/ui/oxideterm-gpui-shell/src/tabs/model.rs)管理当前范围及每个范围上次激活的标签页。[远程桌面查看器状态](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs)负责拉伸填满、本地光标与协商得到的指针状态；这些并非已保存的配置字段。 |
| 启动工作区布局 | [布局持久化](../../../crates/foundation/oxideterm-workspace/src/layout_persistence.rs)与[工作区布局桥接](../../../crates/app/oxideterm-gpui-app/src/workspace/workspace_layout.rs) | 通过 `oxideterm_atomic_file::durable_write` 将非敏感布局元数据（标签页顺序、分屏树与比例、活动标签页、环境配色、本地工作目录以及连接引用，不含任何凭据）原子写入 `workspaces/last_layout.json`。受 [`model/terminal.rs`](../../../crates/settings/oxideterm-settings/src/model/terminal.rs) 中的 `general.startupWorkspaceRestore`（`off`、`layout_only`（默认）或 `restore_and_reconnect`）控制；本地标签页直接重新打开，远程标签页按策略恢复为占位页或发起非交互自动重连。 |

通过设置存储中的 `default_settings_path` 和 `data_directory_info` 查找桌面端当前使用的目录。便携模式、`bootstrap.json` 指定的自定义路径及平台默认路径有不同的管理归属和重启行为。设置自定义目录时只验证目录并写入启动选择，不复制旧配置档案的内容。便携模式自行管理路径。

## 修改或诊断桌面端持久化

存储接受受支持的旧版扁平结构和当前带版本的封装格式。写入当前格式前，先[规范化](../../../crates/settings/oxideterm-settings/src/normalize.rs)有效输入。遇到无法读取或版本过新的封装时，加载逻辑返回默认值和警告，保留原文件，并阻止该实例后续保存。只需检查且不得改写或初始化配置档案时，请使用 CLI 的[只读设置加载器](../../../crates/app/oxideterm-cli/src/settings.rs)。

设置存储串行处理更新，并原子替换文件。常规偏好设置写入会保留当前文件中的发现来源。修改来源应使用针对发现来源的更新；[发现来源的凭据事务](../../../crates/settings/oxideterm-settings/src/store/discovery_secrets.rs)先暂存新的受保护值，再提交引用，最后移除旧值。保存较早的 UI 快照时，不得恢复已经删除的来源，也不得引用缺失的凭据。

修改字段时：

1. 列出承载该字段的已发布文件和受支持的外部格式：设置封装、分区快照、归档、云端副本、CLI JSON 或插件载荷。未发布的表示形式可直接修改。
2. 明确所有者，并规定缺失、格式错误和旧版值的语义。同步更新模型、规范化逻辑、负责的存储及受影响的消费者。对于外观设置，固定浅色、固定深色和跟随系统共用按配色方案分别保存的应用和终端主题选项。
3. 明确决定该字段是否属于[便携设置分区](../../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs)，还是仅保留在当前设备。以下设备本地边界不得进入快照、`.oxide` 导出和云同步：
   - **本地 Shell 路径覆盖：**Shell ID 可以在设备间传递，但 `localTerminal.shellPaths` 仅属于当前设备。
   - **设备主机工具覆盖：**`local_host_tools` 保留在本地，而采样偏好（`host_tools`）可随设置便携同步。
   - **SSH 登录动作：**`options.login_actions` 仅保留在当前设备（在 [`export.rs`](../../../crates/connection/oxideterm-connections/src/oxide_file/transfer/export.rs) 中导出 `.oxide` 时剔除、导入时保留本地配置），因为步骤中可能引用本地提权凭据。
   - **启动工作区布局：**`workspaces/last_layout.json` 保存设备本地的标签页、分屏比例和本地工作目录。

   快捷命令分组的图标和颜色属于可移植的分组数据；命令栏所选分组保存为 [`quick_bar_category`](../../../crates/settings/oxideterm-settings/src/model/terminal.rs)，与快捷命令管理界面中的筛选分开。桌面端持久化的界面与文件预览偏好保存在 `settings.json` 各自所属的结构体中：自定义工具栏可见性与右侧主机工具栏分组（[`SidebarUiState`](../../../crates/settings/oxideterm-settings/src/model/ui_connection.rs) 中的 `hidden_toolbar_items`、`group_host_tools`、`pinned_host_tools` 和 `host_tools_layout`），以及可配置的 SFTP/本地文件预览大小上限（[`SftpSettings`](../../../crates/settings/oxideterm-settings/src/model/misc.rs) 中的 `preview_max_size_mb` 和 `local_preview_max_size_mb`，范围限制在 `1–512 MB`，默认 `10 MB`）。
4. 使用合成的临时配置档案。检查当前格式、需要迁移的已发布输入结构，以及相关无效输入。通过负责的存储重新加载，断言生效值，或断言拒绝之后原始字节保持不变。变更会影响 CLI 或 GPUI 消费者的行为时，验证其实际装配路径。

修改旧路径时请注意 v2.7.0 的设置与内置资源整合：知识库设置已合并至**设置 → OxideSens**（旧版 `"knowledge"` 导航在 [`types.rs`](../../../crates/settings/oxideterm-settings-model/src/types.rs) 中解析为 `SettingsTab::Ai`）；旧版 1.x → 2.0 迁移向导已移除；[内置终端字体](../../../crates/app/oxideterm-gpui-app/src/bundled_fonts.rs)现随 Zstd 压缩的 Maple Mono NF CN 一同内置 `JetBrainsMono NF`（[`model/base.rs`](../../../crates/settings/oxideterm-settings/src/model/base.rs) 中的 `JETBRAINS_MONO_SUBSET_FAMILY`），而 `FontFamily::Meslo` 不再随包内置，改为从系统已安装字体中解析。

如果改动看起来没有保存，先确认当前目录和配置档案，再检查是否发生了写入拒绝，以及字段是否包含在相应分区。浏览器偏好、桌面端默认值、被便携分区排除的值，处理方式各不相同。

## 区分快照、归档、备份与同步

| 格式 | 要保留的行为 |
| --- | --- |
| 设置分区 JSON | 选择分区、合并到当前偏好设置、剔除设备凭据引用。见[快照导入和导出](../../../crates/settings/oxideterm-settings/src/oxide_snapshot.rs)。 |
| 加密 `.oxide` 归档 | [传输模块](../../../crates/connection/oxideterm-connections/src/oxide_file/transfer)负责归档内容的选择、预览、受管密钥或其他凭据的纳入，以及跳过、重命名和替换。导入会更改本地领域记录，不会沿用远端写入方身份。 |
| CLI 备份 | [CLI 备份](../../../crates/app/oxideterm-cli/src/backup.rs)负责自身格式和恢复路径；[写入守卫](../../../crates/app/oxideterm-cli/src/write_guard.rs)为可能改动现有数据的命令处理确认和写入前备份。 |
| 云同步 v3 | [因果合并](cloud-sync-v3.md)通过领域存储应用数据，并维护加密的基准与副本。它使用稳定的记录标识，不依赖时间戳或运行时窗格是否存在。 |

修改用户操作流程时，同时验证受影响的[云同步与备份](../../user-guide/zh-Hans/cloud-sync-and-backups.md)或[便携包](../../user-guide/zh-Hans/portable-oxide.md)行为。

## 让业务数据参与云同步

[`ConfigurationView`](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/mapping.rs)采集并重建可移植字段。只有 `values` 参与同步；`originals` 保留本地重建所需数据。字段与现有资源共用身份和生命周期时，扩展该资源。

1. 定义稳定标识和合并单位。连接的显示元数据与配置已分为两组；应用设置按叶子字段合并。生成同步视图时，剔除设备本地凭据引用、使用时间戳和运行时 ID。
2. 同步更新采集、重建、[`SyncScope` 与条目筛选](../../../crates/settings/oxideterm-cloud-sync/src/lib.rs)以及 `ConfigurationView::selected`。纳入实际依赖，例如所引用的快捷命令分组。将记录排除在外不得产生删除操作。
3. 凭据和终端环境变量继续使用现有的独立选择开关。新增凭据类型时更新对应的凭据适配器，不能借用普通设置字段或冲突标签存放值。
4. 通过负责的存储与共享[协调器](../../../crates/settings/oxideterm-cloud-sync/src/operation/synchronize.rs)应用数据。新增写入边界时，在[恢复日志](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/recovery.rs)中加入相应的检查点和回滚逻辑。桌面端、CLI 和 Public MCP 继续使用同一个协调器。
5. 新增任何可见类别时，更新范围控件、预览标签与[全部 16 种语言包](i18n-and-product-copy.md)。

扩展[映射与副本测试](../../../crates/settings/oxideterm-cloud-sync/src/sync_v3/tests.rs)以覆盖行为变化。断言独立编辑和冲突改动的预期值，包括冲突解决前的本地值和解决后选定的值。改动涉及范围选择、对当前存储的应用或恢复时，按需验证排除记录、准备期间发生编辑，或存储写入中断的场景。按[聚焦验证路径](verification.md)检查受影响的所有者。
