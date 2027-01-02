# GPUI 维护边界

[English](../gpui.md)

产品行为应由对应的功能 crate 实现。OxideTerm 的共享组件放在 [`oxideterm-gpui-ui`](../../../crates/ui/oxideterm-gpui-ui/)，桌面端和平台集成放在应用外壳或 [`oxideterm-gpui-platform`](../../../crates/ui/oxideterm-gpui-platform/)。只有当最小复现表明问题出在这些层无法负责的框架或后端契约时，才修改 GPUI。[产品界面开发指南](gpui-product-ui.md)说明了功能状态和渲染应放在哪里。

## 平台归属一览

| 故障边界 | 排查入口 | 需要收集的证据 |
| --- | --- | --- |
| 布局、输入分派、窗口契约 | [`gpui` 核心](../../../crates/gpui/gpui/src/) | 出现故障的共享抽象及其调用方或后端。 |
| Windows 窗口、输入和光标、DirectWrite、Direct3D 11 | [`gpui_platform_windows`](../../../crates/gpui/gpui_windows/src/), [`gpui_renderer_d3d11`](../../../crates/gpui/gpui_d3d11/src/) | Windows 消息顺序、焦点和捕获状态，或 D3D 渲染证据。 |
| macOS 应用和窗口集成、文本和 Metal | [`gpui_platform_macos`](../../../crates/gpui/gpui_macos/src/) 与 [`gpui_platform_apple`](../../../crates/gpui/gpui_apple/src/) | 受影响的 macOS 版本、窗口模式和缩放比例下的 AppKit 或 Metal 表现。 |
| Linux 窗口系统、键盘或输入法 | [`gpui_platform_linux`](../../../crates/gpui/gpui_linux/src/linux/)；XIM 另有独立补丁 [`zed-xim`](../../../crates/gpui/zed-xim/)、[`zed-xim-parser`](../../../crates/gpui/xim-parser/) 和 [`zed-xim-ctext`](../../../crates/gpui/xim-ctext/) | 明确标注 Wayland 或 X11；用实际受影响的输入法复现 IME 问题，不要换后端。 |
| WGPU 着色器、GPU 上传或资源恢复 | [`gpui_renderer_wgpu`](../../../crates/gpui/gpui_wgpu/src/) | 区分合成器或窗口的异常表现与渲染器输入、上传及呈现环节的问题。 |
| 浏览器后端或 Web API 行为 | [`gpui_platform_web`](../../../crates/gpui/gpui_web/src/) | 在浏览器中复现，并通过实际浏览器宿主执行 `wasm32-unknown-unknown` 编译。 |

相对指针出现问题时，从 [GPUI 平台契约](../../../crates/gpui/gpui/src/platform.rs)追到对应的操作系统后端，再回到消费方。平台负责获取和释放捕获守卫，远程桌面会话负责守卫的生命周期。仅有 `MouseMoveEvent::relative_delta` 不能证明捕获已生效，因为 macOS 未捕获指针时也会上报位移。在受影响的宿主上检查守卫析构和焦点丢失。帧缓冲区或纹理出现问题时，先查产品层的[帧状态](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs)、[查看器上传](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs)和[会话生命周期](../../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs)。应用的[远程桌面集成层](../../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs)将会话绑定到窗口并提供产品服务，帧缓冲区策略不归它管理。

## 维护已记录的上游差异

[基线记录](../../../crates/gpui/gpui/UPSTREAM_BASELINE.toml)固定了 Zed 独立发布的 GPUI 0.3.0 和 WGPU 31.0.1。OxideTerm 直接使用 GPUI，GPUI Kit 1.0.0 只是版本选择的参考。[根清单](../../../Cargo.toml)将八个 GPUI 包指向 `crates/gpui/`，其余 GPUI 包从注册表解析。三个 XIM 包单独保留 MIT 许可下的本地修复。

替换框架代码前，先查[逐文件差异](../../../crates/gpui/gpui/UPSTREAM_DIFF.md)和[补丁记录](../../../crates/gpui/gpui/OXIDETERM_PATCHES.md)。区分 Zed 已有实现、沿用的 GPUI-CE 代码和 OxideTerm 自有改动。例如窗口控件由上游提供，滤镜和部分颜色混合逻辑沿用社区实现。修改本地源码时，在对应位置用英文说明原因，并同步更新差异和行为记录。发布包使用 `GPUI-LICENSE-APACHE`，保留历史 GPUI-CE 许可和署名。

更新 vendored 代码时，从注册表中八个未经修改的归档包开始，核对记录中的校验和、包元数据和许可证。逐一与上游实现核对已记录的补丁，分别检查 Direct3D、Metal、WGPU 和原生窗口路径。不要重新导入旧版 GPUI-CE 的完整目录结构，也不要移植无关的 Zed 应用源码。

### 0.3.0 基线上的关键本地增强

修改以下契约前，先查阅[补丁记录](../../../crates/gpui/gpui/OXIDETERM_PATCHES.md)了解完整细节和回归测试：

- **图层回放、有界文本缓存与按需帧调度。** 从独立 GPUI 反向移植的改动在字体代次切换时限制光栅化条目和池化宽度表上限，完整回放扁平图层（避免场景绘制期间访问已刷新的图层索引），并控制 Windows 按需帧节奏，同时保留 OxideTerm 的双帧渲染器、常驻共享动态纹理上传和预构建字形批次。
- **WGPU 非矩形批次深度排序。** [`gpui_renderer_wgpu`](../../../crates/gpui/gpui_wgpu/src/wgpu_renderer.rs) 在 `GreaterEqual` 深度测试下让阴影、路径和文本精灵位于后续及同序不透明矩形之后，同时保持内阴影绘制在自身不透明背景之上。
- **macOS AccessKit Touch Bar 清理。** 所有 GPUI 平台 crate 保持在工作区统一的 AccessKit 版本（包含 AppKit Touch Bar KVO 监听修复的 `accesskit_macos` 0.27.3），[`MacWindow`](../../../crates/gpui/gpui_macos/src/window.rs) 在销毁时显式释放 `accesskit_adapter`，打破内容视图的循环引用。
- **跨平台窗口透明与毛玻璃边界。** GPUI 后端负责 `WindowBackgroundAppearance`（`Opaque` / `Transparent` / `Blurred`）与原生 Alpha 表面配置——例如 [`MacWindow::set_background_appearance`](../../../crates/gpui/gpui_macos/src/window.rs) 在 `Transparent` 模式下将 `NSWindow` 设为非不透明并搭配近零 Alpha 的 `NSColor`（保留窗口阴影）且移除 `NSVisualEffectView`，Windows 需要 DirectComposition 交换链（`WS_EX_NOREDIRECTIONBITMAP`），Linux 处理 Wayland 模糊协议与 X11 ARGB 帧。[`oxideterm-gpui-platform::vibrancy`](../../../crates/ui/oxideterm-gpui-platform/src/vibrancy.rs) 在此之上叠加原生模糊策略：macOS 运行时解析 `CGSSetWindowBackgroundBlurRadius`（不可用时回退至 `NSVisualEffectView`），Windows 调用 `DwmSetWindowAttribute`（`DWMWA_SYSTEMBACKDROP_TYPE` 配置 Mica/Acrylic），Linux 探测 X11 `_KDE_NET_WM_BLUR_BEHIND_REGION` 合成器能力。
- **远程桌面 GPU 表面与键盘路由。** 跨 Metal、D3D11 和 WGPU 的原生 GPU 表面呈现与有序拷贝/填充批次（关闭时从所属窗口释放帧纹理），统一的 Kitty / CSI-u / Win32 原生键位标识路由，以及锁屏密码输入在 macOS 安全输入模式下的即时重绘。

## 验证实际使用的后端

在对应宿主上对受影响的后端做定向检查，例如在 Windows 上运行 `cargo check --locked -p gpui_platform_windows`，或在 macOS 上运行 `cargo check --locked -p gpui_platform_macos`。浏览器端使用 `cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown`。产品集成发生变化时才检查 `oxideterm-gpui-app`，底层修改不必一律检查主应用。[验证矩阵](verification.md#ci-对应关系)列出了 CI 覆盖范围；原生焦点、输入法、指针捕获和画面呈现仍须在对应宿主上实际验证。

改动基线、补丁清单或许可证时，运行 [`python3 scripts/quality/verify_gpui_vendor.py`](../../../scripts/quality/verify_gpui_vendor.py)。`--registry-archives /path/to/pristine-archives` 还会对照八个原始 `<package-name>.crate` 文件核验差异清单中的路径和变更类型。用 `--gpui-ce-checkout` 指定历史检出目录，核验沿用的许可证来源。
