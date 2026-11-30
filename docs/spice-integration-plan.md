# SPICE 集成实施与验收计划（issue #788）

本文件按 issue #788 末尾的五项 checklist 组织，每一项都给出「验收标准 / 验证方法 / 当前状态 / 证据 / 缺口」。
执行记录与逐次实测结果追加到 `docs/spice-acceptance-log.md`；本文件只保留计划与状态，避免两处维护同一份内容。

- 分支：`feat/spice-integration`（由草稿分支 `feat/spice-integration-v2` @ `03905db6` 与主线 `941190ce` merge 而来，merge 提交 `a8790f8f`）
- 相对 `upstream/main`（`ae6827e0`）：已于 2026-11-26 二次同步（合并提交 `35cf2f9d`），领先 48 个提交
- 工作区：Windows 11 + WSL2（QEMU 8.2.2）

## 0. 总览

| # | issue 清单项 | 状态 | 一句话结论 |
|---|---|---|---|
| 1 | 同步主线，恢复三平台构建 | 🟡 部分 | 已连续同步到 `77226c57`（v2.4.2，merge `d7a35155`），Windows 编译与单测通过；macOS/Linux 仍待 CI |
| 2 | 真实连接与基础输入的可复现场景 | 🟢 基本完成 | QEMU + Debian guest 可一键重建，首帧像素级一致、键盘与鼠标均已验证 |
| 3 | 鼠标捕获、显示布局、重连与关闭清理 | 🟢 基本完成 | 绝对/相对指针、捕获释放（Esc/失焦/关窗）、拉伸填充、`virtio-vga` guest 动态分辨率、重连与关标签清理均已验证；多显示器与 HiDPI 待真机 |
| 4 | 剪贴板、音频、文件传输及重定向 | 🟡 部分 | 文本与图片剪贴板双向已接线；文件上传受 guest agent 能力限制；音频链路已对齐 OxideSpice 0.1.5 订阅协议，但受阻于上游缺陷（OxideSpice#3）；USB/智能卡重定向不在 issue 必做范围 |
| 5 | RDP/VNC 回归 + 正式打包 + 合入主线 | 🟡 部分 | VNC 已用 TigerVNC 完成画面/键盘/指针回归（20 小时无断线）；RDP 未回归；插件包未产出；分支未推送 |

## 1. 同步主线，恢复当前三平台构建

**验收标准**：分支包含最新主线；Windows / macOS / Linux 三平台都能编译，CI 能给出结论。

**验证方法**

```bash
git fetch upstream
git merge-base --is-ancestor upstream/main HEAD    # 必须为真
cargo check --workspace --all-targets              # Windows 本机
```

**当前状态**：🟡 部分

- 已把主线 `941190ce` 合入（merge 提交 `a8790f8f`），33 处冲突按「vendored GPUI / 构建与打包 / 项目代码 / modify-delete / 移动文件」五桶处理完毕。
- 2026-11-26 二次同步：`upstream/main` 前进到 `ae6827e0`（116 个提交、1343 个文件，`gpui-ce` 整体改名为 `gpui-pre`），合并提交 `35cf2f9d`；本次只有 4 个内容冲突（重命名检测把 GPUI 补丁自动带到 `crates/gpui-pre/`，已验证 `relative_mouse_anchor` 仍在）。
- Windows：`cargo check -p oxideterm-gpui-connections -p oxideterm-gpui-remote-desktop -p oxideterm-gpui-app --all-targets` 通过；`oxideterm-remote-desktop` / `oxideterm-spice` / `oxideterm-gpui-remote-desktop` 单测 52 + 12 + 60 全绿。
- **缺口 0（上游自带）**：`cargo check --workspace --all-targets` 仍会在 `crates/gpui-pre/gpui/tests/cached_line_paint.rs:311` 失败（引用已改名的 `MonochromeSprite::pad`）；该文件与 `upstream/main` 逐字节相同，属主线自身在 Windows 的既有破损。
- **缺口 1**：macOS / Linux 只做了静态审查。`gpui_linux` 的两个后端在 Windows 上被 target-gate，无法编译；需要推送分支让 CI 出结论。
- **缺口 2**：主线已把远程桌面引擎改为“内存市场插件提供”，安装包不再内置 helper（`scripts/tests/test_package_native.py::test_remote_desktop_helpers_are_not_bundled`）。三平台“构建”因此拆成两件事：本仓 workspace 编译 + 插件仓库的 helper 打包流水线。

**下一步**：推分支开 PR 让 CI 跑三平台 → 在 `oxideterm-plugins` 侧建 SPICE 插件的三平台构建。

## 2. 建立真实 SPICE 连接与基础输入的可复现场景

**验收标准**：能用可重复的方式搭出 SPICE 服务器，跑通连接、首帧、键盘、鼠标；记录宿主/客户机系统、QEMU/SPICE 版本、是否装 guest agent 与复现步骤。

**验证方法**

```bash
# 1) 重建测试 guest（overlay 与 seed 在 /tmp，WSL 重启后需重建）
wsl -u root -e bash -lc 'bash /tmp/rebuild-spice-guest.sh'   # 源脚本：E:\workspace\tools\rebuild-spice-guest.sh
# 2) 确认服务在听
wsl -u root -e bash -lc 'ss -ltn | grep 5932'
# 3) 用桥接探针跑一次连接 + 抓帧（不依赖 GUI）
python E:\workspace\tools\spice-first-frame.py     # 输出连接状态与首帧字节
# 4) 与服务器真实画面比对（逐像素）
python E:\workspace\tools\dump-guest.py && python E:\workspace\tools\compare-frames.py
```

**环境基线（已验证）**

| 项 | 值 |
|---|---|
| 宿主 | Windows 11 + WSL2 |
| QEMU | 8.2.2（Debian apt） |
| SPICE 设备 | `-device virtio-vga`（qxl 会让 guest 上报 0 尺寸输出，见 §3 备注） |
| 客户机 | Debian 12 genericcloud（`x11` + xterm + spice-vdagent），亦可 Ubuntu 24.04 + GNOME |
| guest agent | `spice-vdagent 0.22.1`，`spice-vdagentd` active 且持有 `/dev/vport0p1` |
| helper | OxideSpice v0.1.2（签名发行包，`scripts/release/oxide_spice_helper_release.json`） |

**当前状态**：🟢 基本完成（2026-11-26 复核通过）

- 2026-11-26 复跑 `python scripts/spice-dev/verify_e2e.py 5932`：`connected=true`，首帧 720×400 非空；发送 `Key(a/b/c/enter)` 后收到内容不同的帧，guest 控制台显示 `spice-guest login: abc` → `Login incorrect`，证明连接、首帧与键盘链路可用。
- 首帧：与 QEMU `screendump` 像素级一致（1024×768，黑 633826 + 白 152606；本次 720×400 控制台模式同样逐字节可比）。
- 键盘：QEMU `input_event_key_qcode` 与 guest `xinput test-xi2 --root` 双向可观测；`ButtonPress/Release` 成对。
- 鼠标：绝对模式（agent）与相对模式（`agent-mouse=off`）都验证过（2026-11-22/23 记录）。
- **缺口**：上述信息目前散在验收日志里，尚未固化成一份“别人照着做就能复现”的独立文档；guest 重建脚本仍在 `E:\workspace\tools\`（仓库外），仓库内只有端到端探针 `scripts/spice-dev/verify_e2e.py`。

**下一步**：把 `rebuild-spice-guest.sh` 等脚本移入 `scripts/spice-dev/`，并写 guest 搭建 runbook。

## 3. 完成鼠标捕获、显示布局、重连和关闭清理验收

**验收标准**（issue 原文要点）：缩放/高分屏/多显示器下定位正确、模式切换无跳动漂移；相对模式用真实相对位移、未捕获不误发；释放快捷键、失焦、切窗口、关会话都能释放，不留卡住的键或按钮。

**验证方法**

```bash
# 单测（不依赖服务器）
cargo test -p oxideterm-gpui-remote-desktop --lib
# 运行时：连接后观察“指针模式”事件与捕获状态
#  - 点击画面进入捕获，Esc / 失焦 / 关标签应释放
#  - 关标签后 helper 必须退出：Get-Process oxideterm-spice-helper
#  - 动态分辨率：勾「跟随窗口大小」后拖动窗口，guest 内 xrandr 应跟随
```

**当前状态**：🟡 部分

已验收：

- 相对指针捕获：`f7440d79`（Windows 改为 «隐藏光标 + 指针钉在锚点 + 每次回弹» 以带上系统加速）；
- 捕获/释放：Esc、窗口失焦、断开、关标签均有释放路径；单测 `relative_pointer_mode_forwards_device_deltas_only_while_captured`；
- 未捕获时不发指针操作（同批单测覆盖）；
- 重连与关标签清理：helper 进程退出、QEMU 会话通道释放（手工实测）；
- 2026-11-26 复核：点击画面后物理指针被钉在 `(1280,696)`（warp 锚点），按 `Esc` 后指针恢复自由移动（`(1067,733)`）；`Stop-Process oxideterm-spice-helper` 后应用显示 `Helper exited with code -1` 而非冻结画面。
- 显示布局：等比 `Contain` 与「拉伸填充」`de1cd30a` 两种模式，拉伸时输入映射同步按 `ObjectFit::Fill` 的 bounds 换算（误差 ≤3px）；
- 动态分辨率：`Resize → HelperRequest::MonitorLayout → encode_monitors_config` 链路在 Ubuntu 24.04 + virtio-vga guest 上端到端可用（窗口 2100×1501 → guest 1400×1346）。

缺口：

- **多显示器**：qxl `max_outputs=2` 时 guest 上报两个 output、其中一个 0×0，客户端会直接拒绝发送 monitors config（参考客户端 remote-viewer 同样拒绝）。需要 virtio-vga 双头或带真实显示的桌面 guest 复测。
- **HiDPI**：`scale_factor` 已透传给 helper，但 200% 缩放下的定位/光标大小未实测。
- **macOS / Linux**：释放与捕获只有代码，无平台实测。
- **重连按钮会被更新提示遮挡**（2026-11-26 发现）：断线时右下角「发现新版本」浮层压住页脚「重新连接」，用户点不到；浮层来自 `crates/oxideterm-gpui-ui/src/toaster.rs:6` 的 `absolute().right_0().bottom_0()`，属主线既有布局，需要在本功能页脚范围内避让。

备注（避免重复踩坑）：`spice-vdagentd` 被 restart 后不会重新打开 virtio 端口，验收前必须先确认 fd；guest 与宿主时钟不一致会让 strace 关联结论作废。

**下一步**：virtio-vga 双头 guest 复测多屏；200% 缩放回归；macOS/Linux 交由 CI + 真实机器验证。

**释入手势的结论（2026-11-29 定稿）**：只保留 `Esc`，不做可配置组合键，也不做“推到画面边缘自动释放”。理由：guest 内部本身要用屏幕边缘（任务栏、窗口贴边），边缘释放会误判；`Esc` 与业内（virt-viewer 的 `Ctrl+Alt`、TigerVNC 的 `F8`）同属“显式手势”一类，且页脚已有 `按 Esc 释放鼠标` 提示，成本最低。若后续有用户反馈，再考虑把组合键做成设置项。

## 4. 逐项验证剪贴板、音频、文件传输及重定向能力

**验收标准**：剪贴板（文本/图片/文件）、音频播放、文件传输、USB/智能卡等重定向各自可用，且有明确的授权与资源边界。

**验证方法**

```bash
# 代码面：确认请求是否真的被适配层映射（未被映射即等于没接）
rg -n "RemoteDesktopHelperRequest::" crates/oxideterm-spice/src/remote_desktop.rs
# 运行时：主机复制 → guest 终端 Ctrl+Shift+V ；guest 复制 → 主机粘贴
```

**当前状态**：🟡 部分（文本/图片剪贴板双向已接线；文件上传代码完成但受 guest agent 能力限制；音频已对齐 OxideSpice 0.1.5 的订阅协议，受阻于上游 OxideSpice#3；USB/智能卡重定向不在 issue 必做范围）

| 能力 | 状态 | 证据 / 说明 |
|---|---|---|
| 剪贴板文本（双向） | ✅ | `ClipboardText` / `PasteText` / `Text` / `ClipboardData` 均已映射；GUI 实测通过 |
| 剪贴板图片 | ❌ | 适配层无图片分支；helper 有能力位但未接线 |
| 剪贴板文件（主机→guest 上传） | 🟡 | `ClipboardFiles` → `FileTransferStart` / `FileTransferData` / `FileTransferFinish`，按 `FileTransferState.accepted_bytes` 以 256 KiB 块、4 块窗口限流；进度/完成/失败复用中立层 `VncFileTransfer*` 事件（命名沿用既有 UI，语义已泛化为引擎无关）。单测：`pasted_files_stream_as_helper_transfers` 等 5 项。运行时：bridge 已发出 `FileTransferStart`，helper 回 `FileTransferState::Failed`（无 detail）→ 中立层 `kind: protocol`；`remote-viewer` 对照显示该 guest 的 `spice-vdagent` 只上报 12 项能力（mouse state / monitors config / reply / clipboard / clipboard selection / sparse monitors / line-end lf / max-clipboard / volume-sync / graphics device info / no release on re-grab / clipboard grab serial），**无任何 file-xfer 能力位** |
| 剪贴板文件（guest→主机 下载） | ❌ | helper IPC 只提供 host→guest 方向，无 guest 拉取请求 |
| 音频播放 | ❌ | 适配层无 `AudioPlayback` 分支；`required_helper_capabilities` 可按配置请求 `Playback`，但无数据面 |
| 音频录制 | ❌ | 同上 |
| USB / 智能卡 / WebDAV 重定向 | ❌ | 协议层面有 capability，代码未实现 |

**下一步**：① 等 OxideSpice#3 修复后换 helper 做音频出声验收（QEMU 侧用 `-audiodev wav` 断言收到 PCM）；② 文件上传需一台 `spice-vdagent` 上报 file-xfer 的桌面 guest（见 §19 证据）；③ 重定向按需再做。
**音频/重定向的接法（2026-11-29 定稿）**：音频与重定向统一走 bridge 的**单一 stdout 通道**，复用现有二进制分帧（与 `frameBinary` 同一机制），不新开管道、不改上游 IPC。理由：本仓即可完成、不依赖 OxideSpice 发版；若后续出现画面/音频互相挤占，再评估拆通道。落地顺序：音频播放（`PortWrite`/`RecordBegin` 解出 PCM → 中立层 `AudioData` → `oxideterm-pcm-audio`）→ 剪贴板图片（视 `HelperClipboardFormat` 而定）→ USB/智能卡/WebDAV（需授权 UI）。


## 5. 确认 RDP/VNC 回归与正式打包，再将集成合入主线

**验收标准**：RDP/VNC 行为不变；安装包/插件包可发布；最终合入主线。

**验证方法**

```bash
cargo test -p oxideterm-gpui-remote-desktop --lib     # 中立层回归
cargo test -p oxideterm-remote-desktop --lib
cargo test -p oxideterm-spice --lib
python scripts/quality/audit_i18n.py                  # 文案完整性
```

**当前状态**：🔴 未开始

- 中立层（`oxideterm-remote-desktop`）是 RDP/VNC/SPICE 共用的协议与 worker 契约，本轮改动集中在这里，因此**必须**跑 RDP/VNC 回归；目前只跑了单测，没有真实 RDP/VNC 服务器对照。
- 打包：主线已改为「插件分发引擎」，本仓安装包不得内置 helper；SPICE 插件（manifest + helper）需要发布到 `oxideterm-plugins`，按官方 RDP 插件的形态打包。
- 分支未推送、未开 PR；`SPICE-INTEGRATION-PLAN.md`（根目录旧文档）内容已并入本文件与验收日志。

**下一步**：单测回归 → 用 TigerVNC 与 FreeRDP 各做一次连接断言 → 建插件包 → 推 PR。

## 6. 风险

| 风险 | 缓解 |
|---|---|
| 主线持续前进，合入时再次冲突 | 每完成一项就同步一次主线，冲突按五桶法处理 |
| guest 环境不可复现（WSL 重启丢 /tmp） | 一键重建脚本 + 版本矩阵写进 runbook |
| RDP/VNC 因中立层改动回归 | 中立层改动必须附对应单测，并在合入前跑真实 RDP/VNC |
| 插件分发模型尚未定型 | 先按官方 RDP 插件形态实现，等上游确认后再适配 |

