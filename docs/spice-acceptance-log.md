# SPICE 集成验收日志（issue #788）

> 本文件是执行日志：按时间记录每个阶段做了什么、用什么命令验证、得到什么结果。
> 计划与各项验收状态以 [`docs/spice-integration-plan.md`](spice-integration-plan.md) 为准。
> 下面的 §0–§8 是 2026-11-19 的早期方案草稿，保留作历史参考，不要照着它执行。

---

# OxideTerm SPICE 集成实施方案（issue #788 / 草稿 PR #600）

> 目标：把「OxideSpice helper + 分支 `feat/spice-integration-v2`」对齐到当前主线并完成真实桌面验收，最终合入上游。
> 本文基于 2026-11-19 的仓库状态：`upstream/main` = `941190ce`，`upstream/feat/spice-integration-v2` = `03905db6`，共同 base = `e8fdd8b3`。
> 路线在 2026-11-19 二次修订：由"主干重建 + 3 段 PR"改为"**分支对齐主线（分桶处理）+ 2 段 PR**"。

---

## 0. 结论先行（TL;DR）

1. **先对齐主线、再继续开发，是对的**——issue 验收清单第 1 条就是「同步主线恢复三平台构建」，而且 `git merge` 的 3-way 信息对 17 个项目自有冲突文件确实省事（比在新分支上手工重写更不容易丢逻辑）。分支历史里已经有上一次同步的 merge commit `9b0d2c55`（合 `origin/main` @ `e8fdd8b3`），再加一次同步 merge 符合这个分支既有做法；**不要 rebase**（9 个提交会把同样的 33 处冲突重放 9 次）。
2. **但"对齐"必须分桶，不能整树 merge。** 33 处冲突里：
   - **7 处是 vendored GPUI 文件**（`crates/gpui-ce/**`）——主线对 gpui-ce 做了结构性刷新（`gpui_macos` 里的 Apple 共享代码拆出 `gpui_apple`、删掉/合并一批 micro-crate、renderer 拆分），补丁落点文件动辄 +300 ~ +1400 行；仓库自己的 `OXIDETERM_PATCHES.md` 明确写"line numbers are intentionally omitted because upstream refreshes move code"，要求按 **patch ledger + refresh 规程重新套补丁**。这几个文件应当**取主线版本**，捕获补丁在新树上一块块重写，而不是让 merge 去调和旧 vendor 代码。
   - **4 处是 modify/delete**（`rdp-helper` crate 已被主线删除、`app/.../remote_desktop/worker.rs` 被通用 worker 取代）——分支在这两处的改动**直接丢弃**。
   - 其余 22 处（17 个项目代码 + 2 个 Cargo 文件 + 3 个 CI/打包脚本）走正常 3-way，保留分支语义再适配新 API。
   - 另有 4 个"分支改过但主线已移动/删除、且不产生冲突"的文件（`form_state.rs` +157/−14、`form_modal.rs` +7、`ssh_flow/conversion.rs` +1、`remote_desktop/clipboard.rs` +1），merge 会**静默丢掉**这些改动，必须合并后手工搬到新位置。
3. **工作量与风险集中在两处**：① GPUI 相对鼠标捕获在新 vendor 树上重写（5 个平台后端，约 600 行）；② 真实 SPICE 桌面端到端验收（issue 明确"原生构建通过"≠ 真实桌面验证）。
4. **交付拆 2 个 PR**（修正上一版"3 个 PR"的说法）：PR-A = GPUI 相对捕获（独立、可先合）；PR-B = 对齐后的 SPICE 分支本体。P2/P3/P4 在编译上是不可分的原子，硬拆只会制造假绿。
5. 预估 **5–7 周**（单人、含 merge 红线期与测试环境搭建）；其中 merge 到"能编译"的**红线期约 3–6 天**。

---

## 1. 已核实的事实

### 1.1 issue #788

- 标题：`[Help wanted] 完成 SPICE 远程桌面集成：接续 OxideSpice 和草稿 PR #600`
- 状态：open；labels `enhancement` / `help wanted`；assignee **moro-s**；2026-11-13 创建、11-19 更新。
- 已完成（据 issue）：**OxideSpice** 独立 Rust 协议库（session/channel/display/input）、helper 进程 + 版本化 IPC、原生依赖；PR #600 已把 helper 通过 IPC 接进应用，含连接配置、凭据存储、SSH 网关、会话保存/同步、显示帧合成、剪贴板、音频、文件传输、SPICE 工具面板。
- PR 当前状态：head `03905db6`，CI run `35440191744`（2026-09-19）全绿：Rust workspace check+fmt+test、i18n completeness、repository automation policies、macOS native check、Windows native check。六平台 helper 产物签名/校验和/元数据已验证；macOS arm64 helper 启动→能力握手→退出已验证。
- **尚未完成（issue 原话）**：真实 SPICE 桌面上的完整联调；鼠标定位、捕获/释放、重连、关闭标签页。且"主线 GPUI 依赖已升级，旧分支构建通过不能算数"。
- 验收清单见第 5 节。

### 1.2 分支规模（`e8fdd8b3..03905db6`）

9 个提交（含 1 个旧同步 merge），**102 文件，+9284/−481**：15 新增、87 修改、0 删除。

| 区域 | 代表文件 | 规模 |
|---|---|---|
| 协议 crate | `crates/oxideterm-spice/src/{worker,frame,upload,audio,model,remote_desktop,helper_process,lib}.rs` | ~2.4k 行（worker 833、frame 572、upload 399、audio 307、model 211） |
| 应用接线 | `crates/oxideterm-gpui-app/src/workspace/remote_desktop/spice.rs` | 1460 行（新） |
| 远程桌面公共层 | `remote_desktop.rs` / `session.rs` / `view.rs` / `interaction.rs` | 740 / 492 / 692 / 222 行 |
| GPUI 补丁 | `crates/gpui-ce/*` + `OXIDETERM_PATCHES.md` | ~600 行（分布：`11df5ead` 主体、`efb3acf7` 修正、`dbe27499` 文档） |
| 表单/传输/存储 | `gpui-connections` 视图、`connection_transport.rs`、`store/{connection_store,helpers,sync,tests}.rs` | 434 / 280 / 212 行 |
| 打包 | `scripts/release/fetch_oxide_spice_helper.py`（288 行新）、`scripts/tests/test_fetch_oxide_spice_helper.py`、`scripts/release/oxide_spice_helper_release.json`（新）、`native-package.yml`（+58）、`package_native.py` | — |
| i18n | 12 种语言的 `common.json` + `modals.json` | 24 文件 |
| 音频 | `crates/oxideterm-pcm-audio/src/capture.rs`（新，243 行） | — |

技术要点：
- 依赖：`oxide-spice-helper-protocol` / `oxide-spice-protocol` 0.1.1（git rev `c590b29678a6fddcbddabe798cacedece21763da`）、`crossbeam-channel`、`tempfile`、`thiserror` 2.0.20、`zeroize`。
- helper：OxideSpice v0.1.1，IPC protocol v1，入口 `oxide-spice-helper`；发布 JSON 声明 6 target（linux gnu aarch64/x86_64、macos aarch64/x86_64、windows msvc aarch64/x86_64）、minisign 公钥、`requiredCapabilities` 22 项（core-session、tls、sasl-password、display-canvas、composite-pixman、audio-raw/opus、video-mjpeg/vp8/vp9/h264/h265、clipboard、file-transfer、web-dav、usb-redir、smartcard、multi-display、playback、record、port 等）。
- 安装：`fetch_oxide_spice_helper.py` 下载 → sha256 + minisign 校验 → `crates/oxideterm-gpui-app/resources/helpers/<target>/`；CI 的 `stage-spice-helpers` 把 6 个产物做成 artifact，打包 job 解到 `resources/helpers/${target}` 并设 `OXIDETERM_USE_STAGED_SPICE_HELPER=1`。
- store：`RemoteDesktopProfile.sasl_credential_ref`、keychain 条目 `remote_desktop_sasl_credential`、`upsert` 的 `clear_sasl_credential` 冲突校验，仅 SPICE 拥有 SASL 凭据。
- 许可证：OxideSpice 为 **Apache-2.0**，与本项目 GPL-3.0 兼容（README/NOTICE 标注即可）。

### 1.3 主线现状（对接目标）

- `crates/oxideterm-remote-desktop`：`RemoteDesktopProtocol` 只有 `Rdp`/`Vnc`（全仓 grep `spice` = 0 命中）；`RemoteDesktopConnectionProfile{id,label,protocol,endpoint,transport_endpoint,socks_proxy(#[serde(skip)]),username,domain,credential_ref,read_only,session_options,pre_connect_command}`；`RemoteDesktopSessionOptions{clipboard,audio,display,rdp,vnc}`；helper 统一走 **provider manifest**（`ProviderManifest{id,name,description,version,protocol,entry,capabilities,ui}`，内置 registry 只登记 Rdp/Vnc）+ `resolve_remote_desktop_helper_command` + `run_remote_desktop_worker`。
- UI/会话层已独立为 `crates/oxideterm-gpui-remote-desktop`（`state.rs` 82KB、`session.rs` 44KB、`view.rs`、`worker.rs`、`session/{clipboard,input,interaction,lifecycle,panel,certificate,…}.rs`）。分支里的 `app/workspace/remote_desktop/{session,view,interaction,clipboard,worker}.rs` 在主线已不存在。
- `crates/oxideterm-gpui-app/src/workspace/remote_desktop.rs` 现在只是 re-export 壳。
- 连接存储：`crates/oxideterm-connections/src/{connection_transport.rs, store/{connection_store,helpers,sync,types}.rs}`。
- GPUI：`crates/gpui-ce/{gpui,gpui_apple,gpui_linux,gpui_macos,gpui_wgpu,gpui_windows,xim-ctext,zed-xim}`；`UPSTREAM_BASELINE.toml` 记录 `gpui_pre_version 0.3.12`、`zed_commit d2a4fb6…`、`previous_zed_commit 0969b0d…`、toolchain 1.94.1。`OXIDETERM_PATCHES.md` 无 relative-capture 章节，代码 grep 不到 `capture_relative_mouse` / `relative_pointer`。
- 主线已删 `crates/oxideterm-rdp-helper`、`crates/oxideterm-vnc-helper`；`native-package.yml` 无 staged helper job，`scripts/release/` 无 helper 抓取脚本 → 打包逻辑要按新 provider 模型重写。
- 工具链：主线 `rust-version 1.97.0`，本机只有 1.95.0（首次构建触发 rustup 自动装 1.97.0）。
- 网络：`git@github.com` SSH、`api.github.com`、`codeload.github.com` 均可用；本机 `E:\workspace\oxideterm` 是 moro-s fork（`origin` https，已加 `upstream` SSH）。

---

## 2. 33 处冲突的分桶结果

`git merge-tree --write-tree upstream/main upstream/feat/spice-integration-v2` 实测：**29 内容冲突 + 4 modify/delete**。

### 桶 1：vendored GPUI（7 文件）→ 取主线，补丁稍后重写

| 文件（补丁落点） | 主线自 base 的改动 |
|---|---|
| `crates/gpui-ce/gpui_linux/src/linux/wayland/client.rs` | +805 / −321 |
| `crates/gpui-ce/gpui_macos/src/window.rs` | +1408 / −798 |
| `crates/gpui-ce/gpui_windows/src/window.rs` | +106 / −129 |
| `crates/gpui-ce/gpui_windows/src/events.rs` | +101 / −56 |
| `crates/gpui-ce/gpui_linux/src/linux/x11/client.rs` | +305 / −210 |
| `crates/gpui-ce/gpui/src/elements/div.rs` | +1010 / −134 |
| `crates/gpui-ce/gpui/UPSTREAM_BASELINE.toml` | +39 / −123 |

同批被补丁改过、但**不产生冲突**的核心文件同样语义已变，必须一起复核：`gpui/src/platform.rs`（+1108/−60，新增 trait 的位置可能被主线重构）、`gpui/src/window.rs`（+4197/−550）、`gpui/src/interactive.rs`（+67/−21）、`gpui/src/app/{test_app,test_context,visual_test_context}.rs`。

结构变化证据：主线把 `gpui_macos` 里的 Apple 共享代码拆成 `gpui_apple`（`metal_renderer` +1939/−877、`metal_atlas` +513/−155、`keychain/process_info/display_link` 新文件），并删除/合并了 `gpui_ce_util`、`gpui_collections`、`gpui_macros`、`gpui_media`、`gpui_path`、`gpui_platform`、`gpui_refineable`、`gpui_scheduler`、`gpui_shared_string`、`gpui_sum_tree`、`gpui_zed_util` 等 micro-crate。在这棵树上做 vendor 合并，等于把两次上游刷新拼在一起。

### 桶 2：modify/delete（4 文件）→ 丢弃分支改动

`crates/oxideterm-gpui-app/src/workspace/new_connection/form_state.rs`、`crates/oxideterm-gpui-app/src/workspace/remote_desktop/worker.rs`、`crates/oxideterm-rdp-helper/src/{client_session,config}.rs`。

### 桶 3：项目代码 3-way（17 文件）→ 保留分支语义、适配新 API

`crates/oxideterm-connections/src/connection_transport.rs`、`store/{connection_store,helpers,sync,tests}.rs`；`gpui-app/src/workspace/{ime.rs, new_connection/form_view.rs, new_connection/ssh_flow/save.rs, public_mcp/{connections,desktops}.rs, remote_desktop.rs, remote_desktop/{interaction,session,view}.rs, session_manager/actions.rs, standalone_connections/persistence/tests.rs}`；`gpui-connections/src/views/form/field_controls.rs`。

> 注意：`app/.../remote_desktop/{session,view,interaction}.rs` 在主线里是**空壳 + re-export**，合并后这三个文件的"内容"要迁移到 `crates/oxideterm-gpui-remote-desktop`，merge 结果只能当输入。

### 桶 4：构建/CI/打包（5 文件）→ 先取主线，再按新流水线重写

`Cargo.toml`、`Cargo.lock`、`.github/workflows/native-package.yml`、`scripts/release/package_native.py`、`scripts/tests/test_verify_native_package.py`。

### 桶 5（无冲突但会静默丢失）：已移动/删除文件上的分支改动

| 分支改过的旧路径 | 改动量 | 合并后应落到 |
|---|---|---|
| `crates/oxideterm-gpui-app/src/workspace/new_connection/form_state.rs` | +157/−14 | `crates/oxideterm-gpui-connections/src/views/form_state.rs` |
| `.../new_connection/form_view/form_modal.rs` | +7 | `crates/oxideterm-gpui-connections/src/views/form/form_modal.rs` |
| `.../new_connection/ssh_flow/conversion.rs` | +1 | `crates/oxideterm-gpui-connections/src/views/ssh_flow.rs` |
| `.../workspace/remote_desktop/clipboard.rs` | +1 | `crates/oxideterm-gpui-remote-desktop/src/session/clipboard.rs` |

---

## 3. 路线：先对齐（分桶），再开发；补丁走独立 PR

```
upstream/feat/spice-integration-v2 (03905db6)
   └─ [S0] merge upstream/main → 分桶解决 33 冲突 → 编译/测试转绿（chore(sync) 提交）
          │
          ├─ [PR-A] GPUI relative mouse capture 在新 vendor 树上重写（独立提交/PR）
          │
          └─ [S1..] SPICE 本体补完：spice crate 适配新 remote-desktop API
                   → 会话 UI 迁入 oxideterm-gpui-remote-desktop
                   → 工具面板/i18n/打包 re-base → 真实桌面验收（PR-B = 本分支）
```

为什么是"先对齐"而不是"新分支重建"：
- 22 个项目自有文件的 3-way 合并保留了分支作者已经做出的判断（哪些字段、哪些校验、哪些 UI 分支），比对着 diff 手工重写更不容易丢逻辑；
- 保住 PR #600 这个载体：CI 历史、maintainer 的关注、issue 的 assignee 关联都在；
- 验收清单第 1 条"同步主线恢复三平台构建"可以第一时间画掉，向 maintainer 交付可见进度；
- 代价是**红线期**：从 merge 到 `cargo check` 转绿预计 3–6 天，期间 PR 保持 draft、CI 红。这是可以接受的（比"新分支上重写 8 个文件的语义"更可控）。

为什么 GPUI 补丁必须独立：
- 它不依赖 SPICE 逻辑，单独 review/验收成本低；
- 放在 merge 里只能得到"旧 vendor + 新 vendor 拼出来的"结果，违反仓库 `OXIDETERM_PATCHES.md` 的 refresh 规程（"reference symbols rather than line numbers"、刷新时按 ledger 重新套补丁）；
- 先合入 PR-A 后，PR-B 的 diff 里只剩业务代码，维护者更容易看。

---

## 4. 分阶段实施计划

### S0 对齐主线（3–6 D，红线期）

1. `git fetch upstream --prune`；`git merge upstream/main --no-commit`。
2. 按第 2 节分桶解决：
   ```bash
   # 桶1：vendored GPUI 全取主线
   git checkout upstream/main -- crates/gpui-ce
   # 桶2：主线已删，接受删除
   git rm crates/oxideterm-gpui-app/src/workspace/new_connection/form_state.rs \
          crates/oxideterm-gpui-app/src/workspace/remote_desktop/worker.rs \
          crates/oxideterm-rdp-helper/src/client_session.rs crates/oxideterm-rdp-helper/src/config.rs
   git rm -r --cached crates/oxideterm-rdp-helper  # crate 已整体删除，避免残留
   # 桶4：构建/CI/打包先取主线，稍后重写
   git checkout upstream/main -- Cargo.toml Cargo.lock .github/workflows/native-package.yml \
          scripts/release/package_native.py scripts/tests/test_verify_native_package.py
   # 桶3：逐个 3-way 解决（保留分支逻辑，改 import/调用到新 crate）
   ```
3. 逐层修编译（顺序：`oxideterm-connections` → `oxideterm-remote-desktop` → `oxideterm-gpui-remote-desktop` → `gpui-connections` → `oxideterm-gpui-app`）：`cargo check -p <crate>` 循环，直到 `cargo check -p oxideterm-gpui-app` 通过。
4. 把桶 5 的 4 处改动搬到新位置（`form_state` 的 157 行是 SPICE 表单字段，别漏）。
5. `cargo fmt --all`、`cargo clippy`、`cargo test -p oxideterm-connections -p oxideterm-remote-desktop`；提交 `chore(sync): adopt mainline remote-desktop architecture`，PR 转 ready 前保持 draft。
6. 记录"同步后仍缺什么"清单（worker 通用化、spice crate API 适配、session UI 迁移），作为 S1 的输入。

### PR-A GPUI 相对鼠标捕获（3–5 D，与 S0 并行或紧随）

- 以分支 `git diff e8fdd8b3..03905db6 -- crates/gpui-ce` 为**参考**（不直接 apply），在新 vendor 树上重写：
  - 核心：`platform.rs` 的 `PlatformWindow::capture_relative_mouse` + `PlatformMouseCapture`；`MouseMoveEvent::relative_delta`；`window.rs` 包装；`div.rs`/`interactive.rs` 合成事件补字段；所有 test/visual/headless 构造器补 `None`。
  - 后端：Wayland（`wp_relative_pointer_v1` + `zwp_pointer_constraints_v1`，compositor 不支持时降级）、X11（XI2 raw motion + reserved grab）、Windows（Raw Input + `ClipCursor`，`WM_ACTIVATEAPP`/`WM_KILLFOCUS` 释放）、macOS（`CGAssociateMouseAndMouseCursorPosition(false)` + `NSEvent` delta，恢复 associate）。
  - 文档：`OXIDETERM_PATCHES.md` 增 "Relative Mouse Capture" 章节（参考符号而非行号）；`UPSTREAM_BASELINE.toml` 只应改 hash 类字段。
- 验收：示例窗口内 pointer lock；三平台手工；释放路径（Ctrl+Alt+Esc / 失焦 / 切窗口 / 关窗）；HiDPI/多显示器；Wayland 不回归绝对指针。

### S1 协议与数据模型（2–3 D）

- `RemoteDesktopProtocol` 加 `Spice`（`default_port = 5930`、`provider_id`、`from_scheme` 支持 `spice://`）；`RemoteDesktopSessionOptions` 加 `spice` 子结构（`#[serde(default)]` 保持旧配置可读）。
- 内置 provider registry 加 `spice` manifest（`entry = "oxide-spice-helper"`，capabilities 对齐 release JSON）。
- 表单/快速连接/凭据：新 `form_state` 字段、SASL 凭据 ref + keychain、export/sync 不含密钥、SSH 网关复用 `transport_endpoint`。
- 单测：旧 JSON 反序列化、`parse_quick_connect`、redaction。

### S2 helper 与会话数据面（3–5 D）

- 搬运 `crates/oxideterm-spice`（10 文件）+ `pcm-audio/capture.rs`；把分支里"复制了一份通用 worker"的部分改为复用 `helper_process`/`FrameQueue`/`request_writer`，只保留 SPICE 特有逻辑（`spice_monitors`、set1 scancode、mouse button bits、clipboard format 映射、SASL、上传）。
- 状态/事件映射：`HelperStatus → RemoteDesktopSessionStatus`、`frame.rs → RemoteDesktopFrameUpdateBatch`（多 surface/多显示器 → `SpiceDisplayLayout`）。
- 音频接入会话通道（默认关、需授权）；上传走既有文件传输接口。
- 用 `remote-desktop/src/fake.rs` 模式做协议无关单测 + 录制帧回放。

### S3 会话 UI 与工具面板（4–6 D）

- 把 `spice.rs`（1460 行）拆进 `crates/oxideterm-gpui-remote-desktop`（session entity、state、view、panel）。
- 键鼠三模式（client 绝对 / server 相对 / 捕获相对）、`ctrl+alt+del`、Ctrl+Alt+Esc、未捕获时不做指针操作。
- 工具面板：音量、发送特殊键、文件传输、端口转发、USB 重定向入口、剪贴板双向开关。
- i18n 12 语言；视觉回归。

### S4 打包与 CI（2–3 D）

- `fetch_oxide_spice_helper.py` + `oxide_spice_helper_release.json` 原样搬；`native-package.yml` 加 staged helper job（6 target、sha256+minisign）；`package_native.py`/`verify_native_package.py` 按新流水线重写；`scripts/tests/test_fetch_oxide_spice_helper.py` 入门禁。
- 三平台 CI 全绿（含 i18n completeness、automation policies、macOS/Windows native check）。

### S5 验收与回归（1–2 周）

按第 5 节矩阵执行并留证；RDP/VNC 回归；issue 里贴复现方法；PR 转 ready。

---

## 5. 验收矩阵（对应 issue 清单）

| # | 场景 | 操作 | 期望 | 证据 |
|---|---|---|---|---|
| 1 | 首帧/连接 | `spice://qemu-vm:5930`；SASL 与 TLS 各一次 | 局域网首帧 < 2s，无黑屏残影 | 截图+日志 |
| 2 | 客户端绝对 | guest 有 vdagent，单显示器 | 光标定位准确，HiDPI/缩放无漂移 | 录屏 |
| 3 | 服务器相对 | 捕获后移动、双显示器边界 | 无跳变、无累积漂移 | 录屏 |
| 4 | 捕获/释放 | Ctrl+Alt+Esc / 切窗口 / 失焦 / 关标签 | 立即释放，无卡键，未捕获时无指针操作 | 三平台录屏 |
| 5 | 显示回归 | 多显示器布局、窗口缩放、分辨率切换 | 布局跟随，重连恢复 | 截图对比 |
| 6 | 剪贴板 | 双向文本/图片，开关关闭时 | 按开关生效 | 交换测试 |
| 7 | 音频 | 播放音频 | 可选设备/静音/音量，默认不自动开 | 带声录屏 |
| 8 | 文件传输 | 拖放/上传目录/越权路径 | 正常传输，越权被拒 | 日志 |
| 9 | 重连/关闭 | 断网重连、关标签、多会话 | 状态干净，helper 无孤儿进程 | 进程表 |
| 10 | RDP/VNC 回归 | 各连一次 | 与合入前一致 | 对比录屏 |

---

## 6. 今天就能做的第一步

```bash
cd E:/workspace
git clone git@github.com:moro-s/oxideterm.git oxideterm-work   # 当前 E:\workspace\oxideterm 工作树为空
cd oxideterm-work
git remote add upstream git@github.com:AnalyseDeCircuit/oxideterm.git
git fetch upstream --prune

# 参考零件仓库（不参与合并）
git worktree add ../_ref-spice upstream/feat/spice-integration-v2

# S0：在分支上做同步 merge
git switch -c sync/main-into-spice upstream/feat/spice-integration-v2
git merge upstream/main --no-commit
git checkout upstream/main -- crates/gpui-ce
git checkout upstream/main -- Cargo.toml Cargo.lock .github/workflows/native-package.yml \
     scripts/release/package_native.py scripts/tests/test_verify_native_package.py
# 桶3 的 17 个文件逐个 `git checkout --merge <path>` 后手工适配新 crate
rustup toolchain install 1.97.0
cargo check -p oxideterm-gpui-app 2>&1 | tail -40   # 第一堵墙 = S1 任务清单
```

沟通动作：在 #788 回复"先同步主线恢复构建 → GPUI 捕获补丁单独 PR → SPICE 本体 PR"的节奏，确认没人并行做同一块。

---

## 7. 主要风险与缓解

| 风险 | 影响 | 缓解 |
|---|---|---|
| GPUI vendor 已结构性刷新（gpui_apple 拆分、micro-crate 合并） | 高，补丁几乎要重写 | 单独 PR-A；按 ledger 重套，不 merge 旧 vendor；保留"不支持平台返回 Err"降级路径 |
| 红线期过长（3–6 天不可编译） | 中，心理与协作成本 | 分 crate 推进、每天 push 进度；先把 merge 结果树提交一次 WIP，再逐 crate 修 |
| 桶 5 静默丢失（form_state 157 行等） | 中，功能回退但 CI 不报 | 合并后立刻 diff 对照这 4 个路径；验收矩阵第 1/2 条专门覆盖表单与 SASL |
| Wayland 指针约束在部分 compositor 不可用 | 中 | 检测 globals，缺失时降级并提示 |
| macOS 安全输入/CGAssociate 与焦点交互 | 中 | 真机验证；参考其它 SPICE 客户端 |
| Windows ClipCursor 在 UAC/前台切换失效 | 中 | `WM_ACTIVATEAPP`/`WM_KILLFOCUS` 释放 + 恢复 |
| 主线持续演进（PR 未合期间每天变化） | 中 | PR-A 先合；PR-B 每日 rebase/merge；缩短窗口 |
| SPICE 多 surface/H.264 与主线单 framebuffer 模型 | 中高 | S2 明确映射：多显示器 → 多 surface frame batch；解码在 helper |
| helper 供应链（第三方产物+签名） | 中 | issue 里先谈；本地 staged 可选，缺失时报错不阻塞构建 |
| 无三平台机器 | 高 | 先建 Linux+QEMU 环境；Win 本机；mac/Wayland 找社区验证 |

---

## 8. 需要确认的事项

1. **身份与节奏**：你是 assignee `moro-s` 吗？先在 #788 说明"同步主线 + PR-A/PR-B"的节奏，避免与 maintainer 或他人并行撞车。
2. **平台覆盖**：GPUI 捕获与鼠标验收需 Win/macOS/Linux X11/Wayland 手工验证，macOS/Wayland 有机器或愿意找社区验证吗？
3. **测试环境**：接受"Linux 宿主 + QEMU/SPICE + spice-vdagent"作基准场景吗？是否需要 virt-manager 版步骤？
4. **交付形态**：确认拆 2 个 PR（A：GPUI 捕获；B：SPICE 本体）？
5. **时间预算**：按 5–7 周排期？若要更快，可把音频/USB 降级到 v2，但 issue 验收项 4 要求这些能力按授权边界工作，不建议砍。

---

## 9. 执行记录

### 2026-11-20 同步 merge（已完成）

- 本地 `feat/spice-integration-v2` 已 merge `upstream/main`：merge commit `a8790f8f`，parents `03905db6`（原分支头）+ `941190ce`（main）。
- 冲突处理：33 个冲突全部取主线；同时把旧结构下的 SPICE 接线从工作树移除，避免留下不可达的半接线状态：
  - `crates/oxideterm-spice/`（9 个文件）、`scripts/release/fetch_oxide_spice_helper.py`、`scripts/release/oxide_spice_helper_release.json`、`scripts/tests/test_fetch_oxide_spice_helper.py`、`crates/oxideterm-gpui-app/resources/helpers/.gitignore`
  - `crates/oxideterm-gpui-app/src/workspace/remote_desktop/spice.rs`、`crates/oxideterm-pcm-audio/src/capture.rs`
  - `oxideterm-connections` / `oxideterm-remote-desktop` 里的 `Spice` 协议变体与 SASL 管道（含 11 个语言的 `common.json`/`modals.json` 文案）
- 这些代码仍在历史提交 `03905db6` 中，S2/S3 可按新结构用 `git show 03905db6:<path>` 取回重写；提交信息已注明。
- 结果：`git diff a8790f8f 941190ce` 为空，分支树 = 主线树。
- 验证（本地 Windows，rustc 1.97.0）：
  - `cargo check -p oxideterm-gpui-app --all-targets` 通过（2 个既有 warning，与本次无关）。
  - `cargo check --workspace --all-targets` 只剩 2 处 Windows 专属的既有主线失败，未新增：`crates/gpui-ce/gpui-pre/src/…/cached_line_paint.rs:311`（`TextSystem` 初始化缺 `pad` 字段，文件 `#[cfg(windows)]`）与 `crates/oxideterm-gpui-host-tools/src/exec.rs:426`（`base64` 未解析导入）。二者在主线 `941190ce` 上同样存在，属上游遗留。
- 构建环境备注：仓库 `rust-toolchain.toml` 锁 1.97.0（rustup 自动拉取）；Windows 需 NASM（`E:\workspace\tools\nasm-3.02\asm.exe`，构建 `openssl-sys`）与 CMake ≥3.20（`E:\workspace\tools\cmake-4.4.4-windows-x86_64\bin`，构建 `wasmtime`）。

### 下一步

1. PR-A：在 gpui-pre 0.3.12 / zed `d2a4fb6d` 基线上重写"相对鼠标捕获"补丁（`MacOS 关联光标 + 事件增量`、`Windows Raw Input + ClipCursor`、`Wayland relative-pointer + pointer-constraints`、`X11 XI2 raw motion`），同步 `UPSTREAM_BASELINE.toml` 指纹与 `OXIDETERM_PATCHES.md` 章节。
2. PR-B：按 S1→S5 把 SPICE 适配器（`oxideterm-spice`）重新落到 `oxideterm-gpui-remote-desktop` 的 provider/session 模型上，再接表单、凭据、面板与真实 QEMU 桌面验收。

### 2026-11-20 PR-A 相对鼠标捕获补丁（实现完成，待平台验证）

- 公开接口：`gpui::PlatformMouseCapture`（`is_active`）+ `PlatformWindow::capture_relative_mouse` 默认实现直接报错；`Window::capture_relative_mouse` 转发；`MouseMoveEvent` 新增 `relative_delta: Option<Point<Pixels>>`。
- 四个后端：
  - macOS：`CGAssociateMouseAndMouseCursorPosition(0)` + `CGDisplay::main().hide_cursor()`，`NSEvent` 的 dragged/moved 分支填 `deltaX/deltaY`；key-window 失去、`close_window`、`Drop` 均释放。
  - Windows：`WM_INPUT` Raw Input + `ClipCursor` 1px 区域，窗口失活/销毁释放；`gpui_windows/Cargo.toml` 新增 `Win32_UI_Input` feature。
  - Wayland：绑定 `zwp_relative_pointer_manager_v1` / `zwp_pointer_constraints_v1`，`RelativeMotion` 直接转 `MouseMoveEvent`；`wl_pointer::Leave` 与 compositor `Unlocked` 释放。
  - X11：`GrabPointer` 到 1px `INPUT_ONLY` 约束窗口 + XI2 `RawMotion`（root 上报，与受限指针位置解耦），焦点丢失、窗口销毁、capture drop 释放。
- 验证边界：`cargo check -p gpui-pre --lib`、`cargo check -p gpui-pre-windows --all-targets`、`cargo fmt --check` 通过；Linux/macOS 后端在本机无法编译（无交叉 SDK、WSL 缺 dev headers 且无 sudo），只做了语法与 API 静态核对，编译与真实注入由 CI + 平台手测确认——与 issue 中"native GUI capture 仍需平台验证"一致。
- 账本：`crates/gpui-ce/gpui/OXIDETERM_PATCHES.md` 新增 `Relative mouse capture for remote desktop` 章节；`verify_gpui_vendor.py` 只校验结构/许可/registry 校验和，不含源码指纹，因此 `UPSTREAM_BASELINE.toml` 无需改动。
- 已知既有失败（非本次引入，主线同样存在）：`crates/gpui-ce/gpui/tests/cached_line_paint.rs:311` 的 `pad` 字段、`crates/oxideterm-gpui-host-tools/src/exec.rs:426` 的 `base64` 导入。

*数据来源：`git merge-tree --write-tree upstream/main upstream/feat/spice-integration-v2`（33 冲突）、`git diff --numstat e8fdd8b3..upstream/main -- crates/gpui-ce`（vendor 改动量）、`git diff --stat e8fdd8b3..03905db6`（102 文件）、GitHub issue #788 / PR #600 API。写作时 main `941190ce`、分支 `03905db6`。*

### 2026-11-20 PR-B SPICE 重落地（代码完成，已提交 21af861a）

- 分支 `feat/spice-integration`（从 PR-A 提交 `fe7df0b8` 开出），提交 `21af861a`。
- 中线中立协议扩展：`RemoteDesktopProtocol::Spice`、`RemoteDesktopSpiceOptions`、`RemoteDesktopSessionOptions.spice`、`RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy }`。
- 第二段适配器 `crates/oxideterm-spice`：把中立 worker 契约翻译成 OxideSpice helper IPC（`--stdio` + JSON lines），自带 `[[bin]] oxideterm-spice-helper`，复用旧分支已验证的 `audio`/`frame`/`model`/`remote_desktop`/`upload`/`worker` 模块。
- 运行链路：GPUI → `run_remote_desktop_worker(Spice)` → `oxideterm-spice-helper`（bridge）→ `oxide-spice-helper`（签名二进制）→ SPICE 服务器。
- 表单/会话/凭据：`ConnectionTransport::Spice`、`StandaloneConnectionKind::Spice`、`WelcomeRecentKind::Spice`、`builtin-spice` provider（`oxideterm-spice-helper`，端口 5900）、SASL 凭据引用复用 `sasl_credential_ref`；12 语言包补 `remote_desktop.spice_preview_title` 与 `new_connection.transport_spice`。
- 验证（本地 Windows）：
  - `cargo check -p oxideterm-gpui-app --all-targets` 通过。
  - `cargo test -p oxideterm-remote-desktop -p oxideterm-spice -p oxideterm-gpui-remote-desktop` 全绿（54+48+7）。
  - `cargo fmt --all --check` 通过；`scripts/quality/audit_i18n.py` 通过。
  - 端到端（离线）：用 `fetch_oxide_spice_helper.py` 取到签名 helper（minisign 校验通过）后，bridge 对 `127.0.0.1:5931` 输出 `connecting` → `connectionFailure(network)` → `failed`，证明“中立契约 → OxideSpice helper → 真实连接错误分类”整条链路可用。

### 下一步

1. 真实 SPICE 桌面验收（issue 验收项 2/3）：起 QEMU `-spice port=5931,disable-ticketing=on -device qxl`，用 bridge 连上，确认首帧、绝对/相对指针、断线重连；把 QEMU/guest 版本与步骤写进 issue。
2. 三平台 native 构建（S1）：Windows 本地已验；Linux/macOS 走 CI（`native-package.yml` 需补 staged helper job）。
3. 音频/USB/文件传输等重定向按 issue 验收项 4 逐项过授权边界。

### 2026-11-20 端到端联调（真实 SPICE 服务器）

在 WSL 里装了 `qemu-system-x86_64 8.2.2`，用 QXL + SPICE 做服务器（`-spice port=5931,addr=0.0.0.0,disable-ticketing=on`），Windows 侧用签名 helper 直接跑桥：

```
OxideTerm: target/debug/oxideterm-spice-helper.exe
OxideSpice: oxide-spice-helper.exe --stdio
```

结果（三次不同 QEMU 配置）：

| QEMU 配置 | 桥输出 | helper stderr |
| --- | --- | --- |
| 纯 `-spice` | `connecting` → `connected` → `disconnected` | `SPICE host API failed: Agent channel is closed` |
| 加 `virtio-serial` + `spicevmc` vdagent 端口 | 同上 | `SPICE host API failed: Inputs channel is closed` |
| 再加 `agent-mouse=off` | 同上 | `Agent channel is closed` |

结论：TCP 握手、渠道（channel）协商、中立事件映射都走通了（否则不会出现 `connected`），但 **OxideSpice helper 要求 guest 侧有 spice-vdagent**，没有 guest agent 时它会主动断开。也就是说“首帧/键鼠”的验收必须有真正的 guest 系统。

最小复现环境（待跑）：

1. `qemu-system-x86_64 -m 1024 -spice port=5931,addr=0.0.0.0,disable-ticketing=on -device qxl-vga -device virtio-serial-pci -chardev spicevmc,name=vdagent,id=vdagent -device virtserialport,name=com.redhat.spice.0,chardev=vdagent disk.img`
2. guest 内装 `spice-vdagent`（Debian/Ubuntu: `apt install spice-vdagent`，Fedora 自带），重启后确认 `spice-vdagentd` 在跑。
3. Windows 侧 `$env:OXIDETERM_SPICE_HELPER=...oxide-spice-helper.exe`，跑桥输入 `startConnect`，观察 `frame` 事件与 `pointerMotion`。

### 当前提交

- `fe7df0b8` feat(gpui): capture relative mouse motion for remote desktop（PR-A）
- `21af861a` feat(spice): integrate the OxideSpice desktop client behind the neutral worker protocol
- `8c58fe6a` feat(spice): run the OxideSpice helper behind the neutral worker contract
- `2aebe36f` fix(spice): keep the staged helper binaries out of Git

分支：`feat/spice-integration`（基于 `feat/gpui-relative-mouse-capture` == PR-A）。

### 下一步（按 issue 验收顺序）

1. 起带 `spice-vdagent` 的 guest，跑通首帧 + 绝对/相对指针 + 断线重连，把 QEMU/guest/agent 版本和步骤写进 issue #788 验收项 2/3。
2. S1：`native-package.yml` 补 staged helper job（Linux/macOS 由 CI 验），三平台打包。
3. 音频/USB/文件传输按验收项 4 逐项核对授权边界。
## 10. S4 真实桌面验收记录（2026-11-20/21）

验证环境（WSL2 + QEMU，未提交）：

- QEMU 8.2.2（WSL apt），Debian 12 genericcloud 镜像 \E:\workspace\tools\debian-12-genericcloud-amd64.qcow2\，overlay + cloud-init seed，guest 内 \spice-vdagent\ + lightdm + Xorg(modesetting)。
- 启动脚本 \/tmp/start-qemu.sh\（WSL）：qxl-vga、vdagent virtio-serial、hostfwd 2222→22、SPICE 5931、monitor socket。
- 服务器健康度由 \emote-viewer spice://127.0.0.1:5931\（WSLg）证明：main/display/inputs/cursor 四通道可用、可见桌面。

结论（三条，均为实测）：

1. **发布版 helper v0.1.1 与 QEMU 8.2 不兼容**：握手成功、约 350 ms 后断开，stderr 为 \SPICE host API failed: Agent channel is closed\（\gent-mouse=off\ 时）或 \Inputs channel is closed\；用同一台服务器、同一条协议，\OxideSpice\ 源码 HEAD（\f4e4df\）编译的 helper 能稳定连接。属于上游发布物缺陷，不是本项目适配层问题。
2. **适配链路本身可用**：helper HEAD + 本地桥接 bin 能完成 hello → connect → display 通道建立，收到 \cursorHidden\ 与 1024×768 的 \rameBinary\（payload 恰好 1024×768×4、\ormat: rgba8\、\graphicsEpoch: 3\），说明协议翻译与帧长度校验路径正确。
3. **像素内容仍为空**：该帧 payload 全零，20 秒内只有这一帧；触发 guest 重绘也不产生新帧。原因是本机 helper 只能以 \--no-default-features\ 构建——默认的 \composite-pixman\ 需要系统 pixman + pkg-config（构建时报 \pixman-1 is required for SPICE Composite rendering\），缺少该能力时 QXL 图元无法合成，表面保持空白。要拿到真实像素，需要在有 pixman 的环境构建/运行全功能 helper，或等上游修复发布物。

因此验收项 2 目前是“链路通、像素待验”，验收项 3（指针/重连）依赖同一环境，尚未开始。
### 更新（2026-11-21 15:20）：上游发布 v0.1.2

OxideSpice 当日发了 0.1.2，发布说明正是 "Fixed QEMU SPICE sessions disconnecting when the server sent a notification"。已：

- scripts/release/oxide_spice_helper_release.json 升到 .1.2 / 0.1.2，六个平台 sha256 全部更新；
- etch_oxide_spice_helper.py --target x86_64-pc-windows-msvc 重新拉取并完成 sha256 + minisign 校验；
- 复测：v0.1.2 助手能稳定连接 QEMU 8.2（不再断开），能力集与 0.1.1 一致，\equiredCapabilities\ 无需调整。

仍未解决：连接建立后只收到 1 帧 1024×768 全零 RGBA。已用 QEMU monitor \screendump\ 证明 guest 画面非空（1024×768，xterm 白底占 152606 像素），因此问题在显示解码/合成路径（helper 或我们的 worker 映射），不是服务器或 guest。
### 首帧验收通过（2026-11-21 15:35）

零像素的根因在本地桥接层，不在 helper：RemoteDesktopFrameDeliverySlot 的 ready 通知是**闩锁**语义（mark_frame_ready_queued 用 swap(true)），桥接 bin 只 	ake() 不 complete_delivery()，于是第一帧之后的通知永远不再触发，后续帧堆在队列里无人写出。

修复：新增 drain_ready_frames（crates/oxideterm-spice/src/bin/oxideterm-spice-helper.rs），取空队列后调用 complete_delivery() 重新武装通知，若仍有排队帧则继续取；并补两个单元测试（draining_re_arms_the_ready_notice、draining_flushes_frames_queued_while_the_notice_was_latched）。

实测结果（v0.1.2 helper + QEMU 8.2 guest）：

- 连接稳定，30 秒内收到 8 帧；
- 首帧 1024×768，像素分布与 QEMU monitor screendump 完全一致（黑 633826 px + 白 152606 px），即 xterm 桌面完整呈现；
- 截图：E:\workspace\tools\spice-v012-frame.png。

issue #788 验收项 2 的“首帧”部分通过，剩余：指针模式/捕获释放、断线重连、关标签清理。

## 9. 2026-11-21 指针模式与「插件门」发现

- 验收项 3 的协议/会话层已落地（commit `ca782d0d`）：helper `PointerMode` → neutral `PointerMode` → `RemoteDesktopSessionEntity` 在相对模式下捕获指针、把 `MouseMoveEvent::relative_delta` 按缩放换算后发 `RelativeMouseMove`，失焦/关窗/断开释放。桥接层对两个 QEMU 服务器实测到 `pointerMode=absolute` / `pointerMode=relative`。
- GUI 端到端时发现主线架构变化：远程桌面 provider 只来自已安装插件（`plugin_entity.remote_desktop_providers()` ← `registry.remote_desktop_providers()`），`builtin_provider_registry()` 只服务于表单预览与测试；未安装插件时连接直接被拒（提示“尚未安装 SPICE 插件”）。
- 手工构造 `com.oxideterm.remote-desktop.spice` 开发插件（runtime.kind=helper + contributes.helper{feature:remote-desktop,protocol:oxideterm-remote-desktop,protocolVersion:1} + contributes.remoteDesktop{protocol:spice,protocolVersion:1}，entry 指向桥接二进制）可被插件管理器识别为"已启用"，但应用仍报"已安装的 SPICE 插件当前不可用"。
- 根因（2026-11-21 23:00 查明）：不是安装元数据，而是**宿主版本门禁**。已安装插件的 `plugin.json` 写死 `engines.oxideterm = ">2.4.0"`，而分支的 `[workspace.package] version` 仍是 `2.4.0`，`env!("CARGO_PKG_VERSION")` 自报 2.4.0 → `crates/oxideterm-plugin-registry/src/compatibility.rs::host_version_matches()` 不满足严格大于 → `crates/oxideterm-gpui-app/src/workspace/plugin_manager.rs::native_plugin_visible_error()` 渲染 `host_version_incompatible` 文案。宿主侧的 `NativePluginRuntimeKind::RemoteDesktop`、插件协议 1、spice provider 在该分支都已齐备，只差版本号。
- 修复与验证（同日）：工作区版本改为 `2.4.1-dev`（预发布宿主遇到无 pre 的 range 时按 base version 比较，`>2.4.0` 对 2.4.1 成立），重建 debug 后**保持插件包原样**即被接受；插件管理器显示「SPICE v0.1.0 运行中」，不再提示不可用。
- 结论：SPICE 要在应用里可用，必须按插件的形态交付；PR-B 的 app 侧分发接线只有在插件提供 provider 时才生效。需要决策：把插件打包进 `oxideterm-plugins` 仓（与 RDP/VNC 一致），或在应用内为内置 provider 增加回退。

## 10. 2026-11-22 指针链路实测与收尾

- 版本门禁的说明修正：`>2.4.0` 是本地手工测试插件（`%APPDATA%\OxideTerm\plugins\com.oxideterm.remote-desktop.spice\plugin.json`）写死的引擎要求；正式插件应按发布版本的满足范围声明，分支本身不为此抬高 `[workspace.package] version`。
- 输入不通的根因（已修，commit `8942b752`）：`worker.rs` 把 helper 上报的 `MouseMode` 只转给界面、没转给负责翻译的 adapter，adapter 因此一直停在 `None`；同时显示布局（`SpiceDisplayLayout`）从未下发，`pointer_target` 无目标可映射。两条都补齐后，绝对坐标恢复。
- 2026-11-22 的追加修复：
  - `23a58813` 相对移动在 request writer 内按 8ms 合并写出，避免高频 raw input 淹没 helper 输入队列造成卡顿；
  - `f9ca1373` 相对位移按窗口 `scale_factor` 换算，修掉 150% 缩放下远端指针移动速度偏慢；
  - `75f2aada` 桌面尺寸在能力探测未答复前继续尝试，只有明确 `Unsupported` 才放弃（SPICE 客人机只认 QXL 配置，不等 agent 回执）；
  - `feac0711` 捕获指针时在底栏显示 Esc 释放提示（11 个语言包同步）。
- 端到端证据（QEMU 8.2 + Debian 12 guest，`agent-mouse` 默认开启）：客人机内 `xdotool getmouselocation` 在客户端移动指针前后由 `(287,288)` 变为 `(516,374)`，证明绝对指针事件被服务器与客人机接受；键盘输入同样在 `input_event_key_qcode` trace 中可见。
- 已知未完成：相对指针模式只能等 helper 上报 `Server` 后才捕获（协议没有客户端切换请求），当前 QEMU 组合只会给出 `absolute`；剪贴板双向、断线重连、关标签清理、自绘指针叠层对齐仍需验收。

## 11. 2026-11-22 相对指针、键盘与剪贴板验收

环境：QEMU 8.2.2 + Debian 12 guest，`-spice port=5932,...,agent-mouse=off`（相对模式）与 `agent-mouse=on`（绝对模式）两套启动脚本，guest 内 `xdotool`/`xclip` 作为观测手段。

- 相对指针（通过）：服务器上报 `pointerMode=relative` 后，点击画面触发 `PlatformWindow::capture_relative_mouse`，Windows 后端建立 raw input + `ClipCursor` 捕获；注入相对位移后 guest `xdotool getmouselocation` 由 `(259,206)` 变为 `(406,300)`，证明 delta 经 `RelativeMouseMove` 到达服务器。按 Esc 后底栏提示消失、捕获释放，随后指针恢复为绝对定位。
- 键盘（通过）：捕获状态下按 `q`，QEMU `-trace input_event_*` 记录 `input_event_key_qcode ... key qcode q, down 1/0`；guest xterm 同屏出现字符。此前的“键盘不动”是 guest 内键盘焦点不在 xterm，而不是转发链路问题。
- 剪贴板（通过，本机→远端）：主机剪贴板写入 `echo CLIP_OK` 后，在会话内触发粘贴快捷键，guest `DISPLAY=:0 xclip -selection clipboard -o` 读回同一文本；反向（远端→本机）尚未单独验证。
- 黑屏根因（已修，commit `5d5d61dd`）：QXL 帧的 alpha 通道全为 0，合成后整幅透明，实际窗口只剩底色。修复在 `crates/oxideterm-spice/src/frame.rs` 把每帧 alpha 归一为不透明；同时记录一条验证经验：Win32 `PrintWindow` 截图会返回陈旧帧，判断“用户看到什么”必须用桌面屏幕截图。
- 分辨率调整（受限，非本仓 bug）：`适应当前窗口` 下发的 `updateDisplayLayout` 被服务器接受，但 guest `xrandr` 始终只有 `1024x768`；镜像里的 `spice-vdagent 0.22.1` 不带监视器配置能力，QXL 也没有该分辨率之外的 mode。需要在客人机侧增加分辨率，或改用支持 monitor-config 的 agent 才能验证这条路径。

## 12. 2026-11-22 晚：插件形态下的 helper 定位与实时同步验证

- **helper 定位修复（提交 `239b034d`）**：插件目录里 bridge 与 OxideSpice helper 是嵌套布局（`bin/oxideterm-spice-helper.exe` + `bin/helpers/<target>/oxide-spice-helper/bin/oxide-spice-helper.exe`）。`staged_helper_candidates()` 现在按 `<target>/<pkg>/` 与 `<target>/<pkg>/bin/` 两级探测，附带单测 `staged_helper_candidates_cover_release_package_layout`。
- **现场验证**：按插件形态安装（`%APPDATA%\OxideTerm\plugins\com.oxideterm.remote-desktop.spice`）后连接 `127.0.0.1:5932` 成功，进程表同时出现 bridge（`oxideterm-spice-helper`）与上游 helper（`oxide-spice-helper`）。把 guest 背景改为橙色（`DISPLAY=:0 xsetroot -solid "#ee8811"`）后 3 秒内，真实屏幕截图（`E:\workspace\tools\e2e-orange-sync.png`）显示应用画面同步为橙色，证明帧链路持续更新而非只出首帧。
- **QEMU 单客户端限制**：同一 SPICE 服务器同时只接受一个客户端会话。此前“session task terminated unexpectedly”是探针进程与 GUI 抢占导致，不是本仓缺陷；复测时应先关闭探针。
- **分发口径修正**：主线明确把远程桌面引擎按插件目录交付（`scripts/tests/test_package_native.py::test_remote_desktop_helpers_are_not_bundled_even_when_stale_resources_exist` 守着这条约束），因此不把 helper 打进应用安装包；本仓只保证 bridge 能在插件目录布局里找到 helper。项 1 的“三平台构建”落在插件仓库（`oxideterm-plugins`）侧，随插件包发布。
- **残留观察**：强杀应用（`Stop-Process -Force`）时 bridge 可能驻留（Windows 终止进程不执行 `Drop`）；正常关闭窗口/标签的清理路径此前已验证，若要在崩溃场景兜底，需要 Job Object 级别约束（未实施）。

## 13. 2026-11-23 指针手感修复与多屏/分辨率结论

**指针手感（已修）**：`crates/oxideterm-gpui-remote-desktop/src/session/interaction.rs`
- 漂移：相对位移原先按“窗口→帧缓冲”比例缩放后再发给服务器，而相对指针服务器是按设备计数直接移动光标，缩放会让 guest 光标速度与物理鼠标不一致。现改为转发未缩放的设备增量（测试更名 `relative_pointer_mode_forwards_device_deltas_only_while_captured`）。
- 延迟：捕获态下原先只画服务器回传的光标位置，一次移动要等“本机→helper→QEMU→guest→回传”整圈。现转发时同步用同一增量推进本地光标（`echo_relative_cursor`），服务器下一次光标事件再覆盖成真实位置。
- 提交：`perf(spice): coalesce pointer motion before forwarding to the helper`、`fix(remote-desktop): keep relative pointer deltas unscaled and echo them locally`。

**多屏/动态分辨率（本地无法闭环，有证据）**：
- QEMU 侧用 `-device qxl-vga,vgamem_mb=64,max_outputs=2` 启动后，guest 里 `/sys/class/drm/card0-Virtual-1..4` 四个连接器只有 `Virtual-1` 是 `connected`，`xrandr --listmonitors` 恒为 1；桥接层发送含 2 个显示器的 `updateDisplayLayout` 后仍是 1。
- 机制原因：OxideSpice 的显示器布局走 **agent 通道**（`oxide-spice-client::agent::set_monitor_layout` → `VD_AGENT_MONITORS_CONFIG`），需要 guest 的 `spice-vdagentd` 接受并应用；当前 guest 的 agent 未表现出该能力（对应 `vdagent-monitors`），因此分辨率/多屏改动被静默丢弃，不是本仓请求构造错误。
- 结论：项 4 的“分辨率/多屏”验收需要一个能接收 monitors 配置的 guest（升级/配置 vdagent，或换 libvirt/virt-manager 启动的虚拟机），本机 WSL + QEMU 8.2 + 该镜像不满足前提。
## 14. 2026-11-23 分辨率对照实验（remote-viewer vs 本应用）

目标：确认“适应当前窗口”不生效的责任方。

实验条件：QEMU 8.2.2 + qxl-vga(max_outputs=2) + Debian 12 guest（spice-vdagentd 0.22.1，已确认 virtio 端口 fd 已打开、agent 在线，日志有 `opening vdagent virtio channel` 与 uinput 尺寸更新）。

结果：

1. 参考客户端 remote-viewer（spice-gtk）连接后，把窗口从 1098x888 拖到 1400x1050、再切全屏（Ctrl+Alt+F），guest `xrandr` 始终为 1024x768；`spice-vdagentd` 日志中**没有任何 monitors-config 相关记录**。
2. 本应用桥接探针发 `updateDisplayLayout` 1440x900：`connected: True`、stderr 无错误，guest 仍为 1024x768。
3. 同一 guest 内手动 `xrandr --newmode/--addmode/--mode 1280x800_60` 成功切到 1280x800，证明显示设备支持任意模式。

结论：client → QEMU → agent 的 monitors-config 路径在这套环境里没有生效；参考客户端同样失败，所以**不是本应用请求格式或桥接层的问题**，属于 QEMU/qxl/guest agent 组合的限制。项 4 的“窗口缩放改分辨率”在本环境无法验收，已在验收记录中标注为环境限制而非缺陷。

排查中发现的真实缺陷（已修）：guest 的 `spice-vdagentd` 被重启后不会重新打开 virtio 端口（`/proc/<pid>/fd` 无 vport 项），此时整条 agent 通道（剪贴板/resolution/输入模式）都会静默失效。验收脚本应在每次重启 guest 后先确认 fd 再断言其它行为。


## 15. 2026-11-23 分辨率链路取证（guest 侧未应用 monitors config）

三处证据：

1. **我们的请求确实发出了**。`RemoteDesktopHelperRequest::Resize` 在 `crates/oxideterm-spice/src/remote_desktop.rs:72-84` 被映射成 `HelperRequest::MonitorLayout`；helper 侧 `crates/oxide-spice-helper/src/runtime.rs:1069` 再走 `set_monitor_layout` → `agent.rs:1281` `encode_monitors_config`（`crates/oxide-spice-protocol/src/agent.rs:815`）。桥接探针 `probe-layout.py 1280 720` 连上后无错误返回，说明消息已交给 helper。
2. **guest 侧没有应用**。探针运行期间对 `spice-vdagentd` 做 `strace -x -e trace=read`（`/tmp/vdhex.strace`，脚本 `tools/guest-strace-hex.sh`、解码 `tools/decode-agent-trace.py`）只看到握手/裁剪板类的 agent 消息，没有出现含 1280x720 尺寸的 MONITORS_CONFIG 负载；`journalctl -u spice-vdagentd` 里只有 `New client connected` / `Set max clipboard` / `received guest xorg resolution`，没有任何 monitor 应用记录；`xrandr --current` 始终是 `1024x768`。
3. **参考客户端同样失败**。`remote-viewer`（`SPICE_DEBUG=1`，日志 `/tmp/rv3.log`）在同一 guest 上调整窗口后打印 `sending new monitors config to guest`，guest 仍是 `1024x768`；而 guest 内 `xrandr --output Virtual-1 --mode <mode>` 手工切换成功，说明 X/qxl 侧有能力。

结论：本环境里 guest 的 `spice-vdagent` 不接受/不应用客户端下发的显示器配置（qxl 输出与 EDID 映射、agent 能力位都在可疑范围），**不是我们客户端独有的问题**；因此「画面未铺满」在该 guest 上无法通过 resize 消除，`ObjectFit::Contain` 的等比留边是当前正确行为（实测蓝底矩形 736x548，比例 1.343 ≈ 1024:768）。

下一步（需要用户决策）：
- A. 换一个已知支持动态分辨率的 guest（Fedora/Ubuntu Desktop + qxl + spice-vdagent 完整桌面环境）复测，确认我们链路端到端可用；
- B. 先在应用侧提供「拉伸填充」显示模式（会变形或裁切），不依赖 guest；
- C. 保持现状，在计划文档中记录该 guest 限制。

点击/拖拽：guest `xinput test-xi2 --root` 抓到 `ButtonPress` x4 / `ButtonRelease` x4（成对）、`Motion` x8、`RawMotion` x4，说明点击与拖拽事件实际到达 guest；用户观感异常需在真实场景复现（例如拖选文本、拖窗口）后定位。

### 拉伸填充的输入映射（2026-11-23 实测）

`remote_desktop_frame_canvas` 把 `ObjectFit::Fill` 算出的 `image_bounds` 写进 `SharedRemoteDesktopGeometry`（`view.rs:181-191`），`SharedRemoteDesktopGeometry::map_window_point`（`input.rs:68-81`）再用同一组 bounds 做线性映射，因此拉伸后的整块帧缓冲（含其中的按钮/输入框）与指针坐标保持一一对应，不是“只拉画面不拉坐标”。

实测（guest 1024x768、面板区域 1397x1342 屏幕像素、拉伸开启）：先把 guest 指针挪到 `(5,5)`，再在面板 70%/60% 位置点击，guest `xdotool getmouselocation` 返回 `x:720 y:458`，与预期 `(716.8, 460.8)` 相差 3px 以内（差值为边界取整）。

### 动态分辨率的端到端验收（2026-11-24 实测）

此前在 Debian + qxl 的 guest 上「改分辨率无效」，责任在 guest 环境而非本仓：该 guest 的 `spice-vdagent` 只上报 `display_id=0 1024x768` 与三个 `0x0` 输出（`No guest output map, using output index as display id`），客户端拿到的 monitor 里有 0 尺寸，spice-gtk 与我们的桥都会判定 `Not sending monitors config, at least one monitor must have dimensions`。

换到 Ubuntu 24.04（noble cloud image + `ubuntu-desktop-minimal` + `xserver-xorg-core`，`-device virtio-vga`）后，guest 有 `/dev/dri/card0`，`spice-vdagent` 日志出现 `Found matching X Output: name=Virtual-1` 与 `device_display_id: 0`，agent 正常绑定 logind 图形会话。此时：

- 参考客户端：`remote-viewer spice://127.0.0.1:5933`，窗口 1600x900 → guest `xrandr` 1280x800 → 1590x844（日志 `monitor #0: 1590x844+0+0 @ 32 bpp`）。
- 本客户端：连接后分辨率菜单显示「当前远端尺寸 1400 × 1346」，与 guest `xrandr` 实际值一致；勾选「跟随窗口大小」后拖动窗口，guest 分辨率随窗口变化（窗口 1600x1000 → 1700x1346；1000x700 → 800x896）。说明 `Resize` → `HelperRequest::MonitorLayout` → `VD_AGENT_MONITORS_CONFIG` → guest `xrandr` 的整条链路可用，此前的失败是 guest 上报的 monitor 列表无效导致请求根本没发出去。

复现脚本：`E:\workspace\tools\restart-noble-virtio.sh`（virtio-vga + 5933 + ssh 2225）、`E:\workspace\tools\noble-check2.sh`（会话与 xrandr 检查）、`E:\workspace\tools\rv-noble-test.sh`（参考客户端 resize 对照）、`E:\workspace\tools\probe-layout-5933.py`（桥接直接发 layout）。

---

## 16. 2026-11-26 按 issue 清单逐项复核（第 1 轮）

环境：WSL 重启后 `/tmp` 已清空，用 `E:\workspace\tools\rebuild-spice-guest.sh` 重建 guest（QEMU 8.2.2，`-device virtio-vga`，SPICE 5932，ssh 2224）。cloud-init 仍在装桌面，复核时 guest 处于 tty1 登录界面。

复核命令与结果：

| 检查 | 命令 | 结果 |
|---|---|---|
| 主线同步度 | `git rev-list --count HEAD..upstream/main` / `--is-ancestor 941190ce HEAD` | 落后 26 个提交；已合并的基线 `941190ce` 在祖先链上 |
| 中立层单测 | `cargo test -p oxideterm-remote-desktop --lib` | 52 passed |
| 适配层单测 | `cargo test -p oxideterm-spice --lib` | 12 passed |
| 会话层单测 | `cargo test -p oxideterm-gpui-remote-desktop --lib` | 60 passed |
| 文案完整性 | `python scripts/quality/audit_i18n.py` | 缺失键 0、占位符不匹配 0 |
| 连接 + 首帧 + 键盘 | `python scripts/spice-dev/verify_e2e.py 5932` | `connected=true`，首帧 720×400 非空；键入 `abc`+Enter 后收到**不同**帧（`changed=true`） |

键盘证据（guest 控制台 `screendump`）：`spice-guest login: abc` → `Password:` → `Login incorrect` → 新的登录提示，说明 `Key` 请求确实送达 guest 并被 tty 消费。

新增/移动文件：

- `scripts/spice-dev/verify_e2e.py`：仓库内的端到端探针（连接 → 抓首帧 → 发按键 → 抓变化帧），默认使用 `target/debug/oxideterm-spice-helper.exe`，真实 helper 通过 `OXIDETERM_SPICE_HELPER` 指定。
- 计划文档迁到 `docs/spice-integration-plan.md`，根目录旧文件改名为本日志（并清掉了文件里的 1 个 NUL 字节，之前导致 `rg` 把它当二进制）。

本轮未复核（需要桌面 guest 或非 Windows 平台）：鼠标绝对/相对定位、捕获与释放、多显示器、HiDPI、音频、文件传输、RDP/VNC 回归。

### 16.1 捕获/释放与断线处理实测（同日第二轮）

| 检查 | 方法 | 结果 |
|---|---|---|
| 指针捕获生效 | 点击画面后把物理指针移到 `(1700,1200)`，读 `GetCursorPos` | 光标被钉在 `(1280,696)`（warp 捕获锚点），证明捕获生效 |
| `Esc` 释放 | 按 `Esc` 后再把指针移到 `(1600,1100)` | `GetCursorPos` 变为 `(1067,733)`，指针恢复自由，捕获已释放 |
| 远端光标隐藏 | 捕获时 `GetCursorInfo` | `showing=False hCursor=0`（我们用 `.cursor(CursorStyle::None)` + 自绘远端光标） |
| 侧栏区域恢复 | 指针移到侧栏 `(120,700)` | `showing=True hCursor=65561`，离开画面区域后系统光标正常显示 |
| helper 异常退出处理 | `Stop-Process oxideterm-spice-helper` | 应用立即显示 `Remote desktop disconnected — Helper exited with code -1`，而不是继续显示冻结画面 |

**发现的问题（本仓 UI，待修）**：断线时右下角「发现新版本 v2.4.0 → v2.4.1」提示浮层会盖住远程桌面页脚的「重新连接 / 断开连接」按钮，导致用户无法点击重连。浮层来自 `crates/oxideterm-gpui-ui/src/toaster.rs:6` 的 `toaster()`（`absolute().right_0().bottom_0()`），与页脚同一角落。属于主线既有布局行为，但会直接影响本功能的恢复路径，建议在页脚宽度内避让或把更新提示上移。

---

## 17. 2026-11-26 第二次同步主线（116 个提交）

`upstream/main` 已从 `8b39bc29` 前进到 `ae6827e0`（116 个提交，1343 个文件），期间主线做了大改造：`crates/gpui-ce` 全量改名为 `crates/gpui-pre`，新增 `oxideterm-gpui-shell` / `oxideterm-gpui-web`，多 crate 支持 wasm32，表单与抽屉结构重排。

合并方式：`git merge --no-ff upstream/main`，本次只有 **4 个内容冲突**（旧分支当年是 33 个），因为 git 的重命名检测把我们对 `gpui-ce` 的补丁自动带到了 `gpui-pre` 下（已验证 `crates/gpui-pre/gpui_windows/src/{events,window}.rs` 中仍含 `relative_mouse_anchor` / `relative_mouse_previous_position`）。

冲突处理：

| 文件 | 处理 |
|---|---|
| `crates/oxideterm-gpui-connections/src/views/form/composer.rs` | 采用上游新的 `enum ProtocolEntry` 分组结构，并把 `Spice` 加进「远程桌面」分组 |
| `crates/oxideterm-gpui-connections/src/views/form/field_controls.rs` | 采用上游抽屉布局（`.when(active_drawer.is_none(), ...)`），保留 `RemoteDesktopProtocol::Spice => true` 分支；`plugin_requirement_message` 补上新的 `cx` 参数；第二处风格冲突取上游的 `form_hairline()` |
| `crates/oxideterm-gpui-connections/src/views/form/form_modal.rs` | 取上游：`root_label` 回到 `&str`（上游已重排分类导航，我们的 `Vec<CategoryNavItem>` 方案被取代） |
| `crates/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs` | 保留我们侧：`password` + `password_available` 双参数（上游只有 `password_available = self.password.is_some()`，不传凭据） |

合并后修掉的两处连带编译错误：

- `crates/oxideterm-gpui-connections/src/views/portable_form/draft.rs` 的 `match f.transport` 需要覆盖新增的 `ConnectionTransport::Spice`，改为 `Rdp | Vnc | Spice` 并用 `match` 产出对应 `RemoteDesktopProtocol`。

验证：

- `cargo check -p oxideterm-gpui-connections -p oxideterm-gpui-remote-desktop -p oxideterm-gpui-app --all-targets`：通过。
- `cargo test -p oxideterm-remote-desktop -p oxideterm-spice -p oxideterm-gpui-remote-desktop --lib`：52 + 12 + 60 全绿。
- `cargo check --workspace --all-targets`：只剩一处**上游自带**的 Windows 测试编译错误 —— `crates/gpui-pre/gpui/tests/cached_line_paint.rs:311` 引用 `MonochromeSprite::pad`，而该结构体字段已改为 `enhance_glyph_edges`；该文件与 `upstream/main` 逐字节相同（`git diff upstream/main -- <file>` 为空），因此是主线自身在 Windows 上的既有破损，不是本次合并引入。

合并提交：`35cf2f9d chore(merge): sync with upstream/main (ae6827e0)`。

## 18. 2026-11-26 第 4 项：主机→guest 文件上传接线

**改动**（提交 `3f38ec8d`）

- `crates/oxideterm-spice/src/remote_desktop.rs`：`ClipboardFiles` 不再落空返回，改为按文件逐个 `FileTransferStart` + 256 KiB `FileTransferData` 分块上传；helper 的 `FileTransferState` 事件驱动补块（`accepted_bytes` + 4 块窗口，避免打满 helper 的有限命令队列），`Completed` 发 `FileTransferFinish` 并产出完成事件，`Cancelled`/`Failed`/`AgentDisconnected` 映射为中立失败事件。
- `crates/oxideterm-spice/src/worker.rs`：`required_helper_capabilities` 增加 `FileTransfer`。
- 事件复用中立层既有的 `VncFileTransferProgress/Completed/Failed`（命名保留以不动既有 UI，语义已泛化为引擎无关）。

**测试**

```bash
cargo test -p oxideterm-spice --lib        # 17 passed（新增 5 项文件传输用例）
cargo clippy -p oxideterm-spice --all-targets
```

**运行时边界**

`scripts/spice-dev/verify_file_transfer.py 5932` 在只有 tty1 控制台的 guest 上未产生 `fileTransfer*` 事件：该 guest 没有运行 `spice-vdagent`，helper 停在等待 agent 的阶段。要验证真实上传，需要一个跑着 agent 的桌面 guest。

**下一步**：桌面 guest 实测上传 → 音频播放数据面 → 剪贴板图片 → 重定向。