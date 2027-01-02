# 发布流程

[English](../release-process.md)

通过 [Native Package](../../../.github/workflows/native-package.yml) 发布原生应用。插件包和插件目录元数据（包括语言语法插件、文件预览器、远程桌面辅助程序以及 `db.*` 数据库工作台驱动）通过独立的 [`oxideterm-plugins` 仓库](https://github.com/AnalyseDeCircuit/oxideterm-plugins)发布。新版插件不需要打桌面应用标签；只有插件依赖新的宿主 API 或运行时能力时，才需要同时发布宿主更新（例如旧版 `SQLite Preview` 插件在 v2.7.0 起受限于 `<2.7.0`，因为本地和 SFTP 的 SQLite 预览已迁移至内置只读工作台）。应用读取注册表条目，在发现和安装时判断兼容性；宿主和辅助程序的分工见[插件架构](gpui-product-ui.md)和[远程桌面](remote-desktop.md)。

## 选择发布渠道

| 应用渠道 | 版本与标签 | 基础发布说明 | 版本历史 |
| --- | --- | --- | --- |
| 稳定版 | `X.Y.Z` → `vX.Y.Z` | [`stable.md`](../../../.github/release-notes/stable.md) | [`stable-changelog.md`](../../../.github/release-notes/stable-changelog.md) · [`stable-changelog.zh.md`](../../../.github/release-notes/stable-changelog.zh.md) |
| Beta 版 | `X.Y.Z-beta.N` → `vX.Y.Z-beta.N` | [`beta.md`](../../../.github/release-notes/beta.md) | [`beta-changelog.md`](../../../.github/release-notes/beta-changelog.md) |
| GPUI 预览版 | `X.Y.Z-gpui-preview.N` → `gpui-vX.Y.Z-gpui-preview.N` | [`gpui-preview.md`](../../../.github/release-notes/gpui-preview.md) | [`gpui-preview-changelog.md`](../../../.github/release-notes/gpui-preview-changelog.md) |

稳定版和 Beta 版使用标准安装标识。Beta 在 GitHub 上标记为预发行版，因此不会取代 Latest。GPUI 预览版有独立的安装包标识，是历史预览渠道，不是当前的原生 Beta 渠道。其模板记录最终预览版和从 1.x 升级到稳定版的路径。

## 准备要打标签的源码和发布说明

1. 确认渠道、版本和发布仓库。检查拟发布的变更，获取标签后再选定版本。使用最新的 `main`；如果发布内容无法与无关改动分离、分支出现分叉，或目标标签已经存在，先停止发布。
2. 用[发布上下文脚本](../../../.agents/skills/oxideterm-release/scripts/release_context.py)确定发布范围，不要只看提交标题。在仓库根目录设置好 `channel` 和 `version` 后运行：

   ```sh
   python3 .agents/skills/oxideterm-release/scripts/release_context.py \
     --repo . --channel "$channel" --version "$version"
   ```

   使用同一渠道上一个可达标签。渠道首次发布可以用此前最新的发布标签作为基线。检查该范围实际交付的改动，包括其来源 PR；如果一个回归在本次发布范围内引入，也在同一范围内修复，就不需要单列一条修复说明。
3. 在 [`.github/release-notes/`](../../../.github/release-notes/) 下对应的版本历史中添加 `## <version>` 小节。稳定版分别将英文写入 `stable-changelog.md`、中文写入 `stable-changelog.zh.md`（无需再嵌套 `### 中文`/`### English` 标题）；Beta 与预览渠道仍在单文件内按顺序写完整的 `### 中文`、`### English` 两块。保持两种语言的结果、限制、升级要求和 PR 引用一致。贡献者署名应与实际引入改动的 PR 一一对应；署名和分叉仓库发布规则见[发布技能](../../../.agents/skills/oxideterm-release/SKILL.md)。
4. 通过 [`bump_version.py`](../../../scripts/release/bump_version.py)验证并应用版本号。试运行不会写文件或调用 Cargo；正常运行会更新工作区版本，并离线刷新 `Cargo.lock`。不必修改 README 的发布徽章。

   ```sh
   python3 scripts/release/bump_version.py "$version" --dry-run
   python3 scripts/release/bump_version.py "$version"
   git diff --check
   ```

5. 用 [`compose_release_notes.py`](../../../.github/scripts/compose_release_notes.py)生成正式发布正文。工作流在标签对应的源码上也使用同一脚本。将 `tag` 设为表中对应的发布格式：

   ```sh
   output="$(mktemp "${TMPDIR:-/tmp}/oxideterm-release-notes.XXXXXX")"
   python3 .github/scripts/compose_release_notes.py \
     --version "$version" --tag "$tag" \
     --base ".github/release-notes/$channel.md" \
     --changelog ".github/release-notes/$channel-changelog.md" \
     $([ "$channel" = "stable" ] && printf '%s' "--changelog-zh .github/release-notes/stable-changelog.zh.md") \
     --output "$output"
   ```

   检查输出：版本条目正确、双语跳转链接可用、两种语言内容一致。稳定版省略重复的版本标题，把按标签生成的下载表放在两个语言块之后。预览版保留必需的警告。发布分叉仓库的版本时，打标签前确认生成的下载地址、更新端点和产品署名都归预期发布方。

## 从 main 发布或试运行打包

发布需要维护者确认已运行 GUI 构建并同意发布。先推送验证过的发布提交，再推送其附注标签。仅推送标签不会发布。用现有标签从 `main` 手动触发工作流；工作流会确认该提交在 `main` 上，且规范化后的标签版本等于该提交中的工作区版本。构建矩阵从同一源码为 macOS、Linux 和 Windows 分别构建 x64 与 ARM64 版本。

每次触发时都显式选择 macOS 模式：`notarize_macos=true` 表示签名并提交 Apple 公证（公开发布时推荐），`false` 表示只签名。先选定值，再使用此命令：

```sh
gh workflow run native-package.yml \
  --repo AnalyseDeCircuit/oxideterm --ref main \
  -f release_tag="$tag" -f upload_release=true \
  -f notarize_macos="$NOTARIZE_MACOS"
```

如果只生成构建产物，选择源码引用，省略 `release_tag`，使用 `upload_release=false` 和已选的公证模式。可选的 `version` 输入仍须与检出源码的工作区版本一致，不能替换编译进程序的版本。平台资产生成失败时，用 [`package_native.py`](../../../scripts/release/package_native.py)和 [`verify_native_package.py`](../../../scripts/release/verify_native_package.py)排查。macOS 上要同时检查 Mach-O 和应用包的最低系统版本；打包脚本对两种架构均使用 13.0 的部署目标。

## 验证用户下载与应用更新

检查 GitHub Release 的渠道、标签、发布说明、六组平台与架构资产、校验和，以及 `latest.json` 中带签名的平台条目。Native Package 在上传后验证资产及校验和覆盖情况；生成清单后会移除签名辅助文件。为支持 1.x 升级，稳定版必须包含兼容 Tauri 的 macOS `.app.tar.gz` 资产和更新清单中对应的键。[Promote Native Stable](../../../.github/workflows/promote-native-stable.yml)可以验证已经发布的正式标签并将其标为 Latest，但不能构建或发布缺失的安装包。

GitHub Release 发布时（或手动 `workflow_dispatch` 触发），[Sync AtomGit Release](../../../.github/workflows/sync-atomgit.yml) 会运行 [`.github/scripts/sync_atomgit_release.py`](../../../.github/scripts/sync_atomgit_release.py)，将目标标签推送至 AtomGit（若镜像仓库为只读，则回退至 AtomGit 定时标签导入），上传全部发布安装包、校验和与 `latest.json`，按需更新 AtomGit 的 `updater-beta/latest.json` 别名，并在发生瞬时上传错误时于新 runner 上重试一次。为防止重新发布已撤回的构建，镜像脚本拒绝同步任何标有 `[WITHDRAWN]` 的版本。

[当前更新客户端](../../../crates/app/oxideterm-update/src/channel.rs)支持 GitHub 与 AtomGit 双源清单（[`download.rs`](../../../crates/app/oxideterm-update/src/download.rs) 中的 `UpdateSource::Auto`、`Github` 或 `Atomgit`）。在 GitHub 上从 Latest 读取稳定版、从 `updater-beta/latest.json` 读取 Beta 版；在 AtomGit 上通过 `/releases/latest` API 解析稳定版清单地址（`atomgit_manifest_url_from_latest_release`），从 AtomGit 的 `updater-beta/latest.json` 读取 Beta 版。正式版也可能成为 Beta 渠道的最新版本。旧 GPUI 预览版使用独立的 `updater-gpui-preview` 别名。

## 紧急撤回正式版

登录 GitHub CLI 后，运行 `just withdraw-release v2.6.1 v2.6.0 "启动异常"` 在 Actions 中预检。核对摘要后，在同一命令末尾加上 `--apply` 才会执行撤版。

1. 暂停发版、推广、资产修复和 AtomGit 同步。确认 GitHub 和 AtomGit 都有可用的旧正式版，且仓库已配置同步使用的 `ATOMGIT_TOKEN`。
2. 在 Actions → [Emergency Withdraw Release](../../../.github/workflows/emergency-withdraw-release.yml)（由 [`.github/scripts/withdraw_release.py`](../../../.github/scripts/withdraw_release.py) 驱动）选择 `main`，填写问题标签 `withdraw_tag`、更早的恢复标签 `restore_tag` 和会公开显示的单行 `reason`。例如从 `v2.6.1` 恢复到 `v2.6.0`。默认勾选 `dry_run`，只预检。
3. 核对摘要后，用相同参数取消勾选 `dry_run` 执行。每次运行都会检查当前没有冲突的发布或同步工作流（`native-package.yml`、`sync-atomgit.yml` 等）正在运行，按当前稳定版平台清单校验 GitHub 安装包的 SHA-256，用客户端公钥验证更新包的 Minisign 签名，并确认 AtomGit 的附件清单、校验和文件和更新清单与 GitHub 完全一致。无需签名私钥。
4. 确认摘要中两端的公开更新入口都验证成功。工作流将问题版本标为 `[WITHDRAWN]` 和预发布，保留原说明、安装包、标签和提交；两端 Latest 指回恢复版，只有仍分发问题版的 Beta 别名会改用恢复版清单，同时 [`sync_atomgit_release.py`](../../../.github/scripts/sync_atomgit_release.py) 中的防重放保护会阻止手动重放将已撤回标签重新同步到 AtomGit 或 `updater-beta`。

两端不能原子切换。出错时先检查两端 Latest 和 Beta；排除故障后用原标签重跑，已成功的步骤不会反向切回问题版。若出现第三个 Latest，先核对是否已有新版本发布。不要重发或重新镜像问题标签。撤版不会阻止手动下载，也不会让已安装的客户端降级；另行公告恢复办法，涉及数据迁移时优先发布修复版。

## 保持已发布标签不变并恢复发布

| 实际故障 | 恢复方式 |
| --- | --- |
| 工作流在创建 Release 之前取消，标签指向正确提交 | 使用同一标签和所选 macOS 模式再次触发 Native Package。 |
| 构建矩阵中的某个目标没有产物 | 重试失败的矩阵构建，或用同一源码再次触发。资产修复工作流不会构建产物。如果源码需要修复，重跑旧标签仍只会构建旧代码。 |
| Release 已存在，正确的安装包也已构建 | [Repair Release Assets](../../../.github/workflows/repair-release-assets.yml)接收 `v…` 标签及原 Native Package 的 `run_id`。确认运行和产物属于此次发布，修复上传后重新核对校验和、资产覆盖和更新分发。该工作流会重新签名并覆盖恢复的文件，不会生成发布说明或重新生成更新清单。 |
| 标签指向错误提交 | 检查附注标签对象及其最终指向的提交。如果已经发布任何内容，或内容可能已被更新器获取，保持标签不变，另发下一个补丁版本。只有在获准修复尚未发布的版本时，才按[同版本恢复流程](../../../.agents/skills/oxideterm-release/SKILL.md)处理；不要为腾出标签而删除远程标签。 |
