# 本地开发

[English](../local-development.md)

选择改动所属的入口：原生桌面程序、配套 CLI、Wasm 浏览器宿主或独立的 Linux 远程 Agent。不清楚归属时先查 [crate 地图](crate-map.md)；在构建前，按[验证矩阵](verification.md)选择所需的验证证据。

## 桌面应用与 CLI

在仓库根目录运行命令。[`rust-toolchain.toml`](../../../rust-toolchain.toml)锁定 Rust 1.100.1，并包含 `rustfmt` 和 `clippy`；使用 Rustup 安装。工作区[清单](../../../Cargo.toml)默认选中 `oxideterm-gpui-app`。启动时显式指定包和二进制，避免选错目标：

```sh
cargo run -p oxideterm-gpui-app --bin oxideterm-native
```

这条启动命令用于手动验证桌面应用，不用于单纯检查编译。若需在同一次构建上重复观察，直接运行现有的 `target/debug/oxideterm-native`（Windows 上带 `.exe` 后缀）。如果只需确认能否编译，使用 `cargo check -p <owning-crate>`；例如，修改 `oxideterm-gpui-ui` 内的组件、数据库工作台（`oxideterm-db-core`、`oxideterm-gpui-database`、`oxideterm-gpui-datagrid`）、远程桌面共享表面（`oxideterm-remote-surface`）、受限正则匹配（`oxideterm-user-regex`）或终端镜头解析（`oxideterm-terminal-lens`）都无需链接桌面应用。工作区清单中的共享 dev profile 已启用增量构建、行号表调试信息，并为部分渲染和解析依赖提高优化级别；同时内部 `oxideterm-*` crate 保持固定版本 `0.1.0`（由 [`audit_crate_versions.py`](../../../scripts/quality/audit_crate_versions.py) 校验），避免发布升级版本号时使本地编译缓存失效。相关工作使用同一 target/profile；`cargo clean` 会丢弃可复用的构建产物。

CLI 二进制名为 `oxideterm`，由 [`oxideterm-cli`](../../../crates/app/oxideterm-cli/Cargo.toml)维护。用它检查独立的测试夹具：

```sh
cargo run -p oxideterm-cli --bin oxideterm -- --config-dir ./fixture-config doctor --strict
```

[CLI 路径解析](../../../crates/app/oxideterm-cli/src/paths.rs)支持 `--config-dir` 和所选基础目录下的 `--profile`。转交给运行中 GUI 的命令（`connections open`、`terminal`）拒绝这套仅供 CLI 使用的上下文，改用桌面应用当前的数据目录。安装模式可在设置中查看实际数据目录；便携模式使用自己的 `data` 目录。复制或修改其中任一目录前，请查阅[设置与迁移](settings-data-and-migrations.md)。

只有在把发布版 CLI 打包进桌面应用资源时才运行 [`scripts/build/build-cli.sh`](../../../scripts/build/build-cli.sh)。[远程 Agent](../../../agent/Cargo.toml)是独立的 Cargo 项目，不是根工作区成员。[`scripts/build/build-agent.sh`](../../../scripts/build/build-agent.sh)将 x86_64 和 AArch64 Linux musl 的 `oxideterm-agent` 可执行文件放到应用的 `resources/agents` 目录。只检查 Agent 源码时，使用其独立的清单。

## 浏览器（Wasm）

原生编译检查不会为浏览器入口进行类型检查。检查浏览器 crate 时要使用其实际目标：

```sh
rustup target add wasm32-unknown-unknown
cargo check -p oxideterm-gpui-web --target wasm32-unknown-unknown
```

运行浏览器演示请使用 [`crates/app/oxideterm-gpui-web/dev.sh`](../../../crates/app/oxideterm-gpui-web/dev.sh)。脚本离线构建，先备好 Cargo 依赖，并安装与脚本匹配的 `wasm-bindgen-cli`（当前锁定的依赖版本为 0.2.130）和 Python 3。服务器监听 `127.0.0.1:8000`，可通过 `PORT` 更换端口。没有 `gateway` 查询参数时，浏览器运行内存演示；有此参数时，需要兼容的 WSS 网关，开发脚本只提供静态资源。原生和浏览器各自能验证什么，见[浏览器边界](wasm-desktop-parity.md)。

## 原生平台配置

| 主机 | 环境配置与验证边界 |
| --- | --- |
| macOS | 安装 Xcode Command Line Tools。[发布打包](../../../.github/workflows/native-package.yml)选择 Xcode 26.3，并在构建时记录其 macOS SDK。[打包脚本](../../../scripts/release/package_native.py)独立于 SDK 版本把部署目标设为 13.0；只改应用包元数据，不会改变可执行文件支持的最低系统版本。在真实窗口中检查 AppKit 的窗口、输入法和光标行为。 |
| Windows | 使用匹配的 MSVC Rust 目标、Visual Studio C++ 工具和 Windows SDK。排查编译器或链接器的发现问题时，使用 Developer PowerShell。为本地 Shell 放置锁定版本的 ConPTY 运行时（见下文）。Win32 输入、DirectWrite 和 Direct3D 要单独检查，不能由类型检查替代。 |
| Linux | 查看 [`scripts/ci/install-linux-deps.sh`](../../../scripts/ci/install-linux-deps.sh)中的 Ubuntu 依赖项；其他发行版安装等效的软件包。Linux CI 和发布打包都使用 Ubuntu 22.04。记录故障发生在 Wayland 还是 X11，两者经由不同的窗口路径。 |

如果普通配置下启动或渲染失败，用同一二进制设置 `OXIDETERM_RENDER_PROFILE=compatibility` 做对照。记录哪些现象改变；兼容模式有助于定位渲染问题所在的边界。按[调试与复现](debugging.md)记下准确环境和操作顺序。

桌面应用通过 [`bundled_fonts.rs`](../../../crates/app/oxideterm-gpui-app/src/bundled_fonts.rs)（`crates/app/oxideterm-gpui-app/resources/fonts/JetBrainsMono/`）内嵌经过子集化的 `JetBrainsMono NF` 字体族。Meslo 不再随包内嵌；如需针对它进行测试，请在宿主机操作系统中自行安装。

### 在 Windows 上放置 ConPTY 运行时

[PTY 加载器](../../../crates/terminal/oxideterm-pty/src/tty/windows/conpty.rs)在可执行文件旁查找 `resources/conpty`，不会从 `PATH` 任意加载 DLL。安装包和便携包会自动放置此资源。标准 x64 开发构建使用：

```sh
python scripts/release/conpty_runtime.py --target x86_64-pc-windows-msvc --destination target/debug
```

ARM64 使用 `aarch64-pc-windows-msvc`。指定 Cargo `--target` 或使用 release 模式时，让目的目录与实际可执行文件所在目录一致。[资源准备脚本](../../../scripts/release/conpty_runtime.py)锁定并验证从 NuGet 下载的 Microsoft 运行时。Windows 控制台输入集成测试位于 Cargo 的 `deps` 目录；参见[测试夹具配置](testing-and-fixtures.md#windows-控制台集成)。

### Nix 与 Git 依赖

对于 [`Cargo.lock`](../../../Cargo.lock)中来自 Git 的依赖（例如锁定的 `russh` 源码），Nix 沙盒要求在 [`nix/package.nix`](../../../nix/package.nix)中有固定输出条目。来自注册表的 crate 已有锁文件校验和。主动更新 Git 依赖后，先确认锁定的修订，再更新 Nix 哈希，并按[打包验证流程](../../../nix/README.md#package-verification)操作。RDP、VNC 和 SPICE 引擎独立于本仓库发布；配置原生应用开发环境时，无需把它们的引擎依赖加入工作区。见[远程桌面](remote-desktop.md)。

## 隔离开发数据

使用临时测试夹具目录和合成凭据。不要把正在使用的连接目录、秘密存储或终端记录复制到仓库。若本地改动不涉及代码或依赖，或执行零编译静态检查（如 [`audit_ui.py`](../../../scripts/quality/audit_ui.py)、[`audit_i18n.py`](../../../scripts/quality/audit_i18n.py) 和 [`audit_tests.py`](../../../scripts/quality/audit_tests.py)），直接验证改动的文档、语言包、UI 规则或脚本即可，无需重新构建 Rust。
