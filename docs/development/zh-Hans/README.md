# OxideTerm 开发指南

[English](../README.md)

先用 [crate 地图](crate-map.md)确认相关行为由哪个模块负责，再按[本地开发](local-development.md)运行受影响的宿主，并从[验证矩阵](verification.md)选择足以验证改动的最小检查。仓库改动须遵循根目录的 [AGENTS.md](../../../AGENTS.md) 和[贡献指南](../../CONTRIBUTING.md)。

## 架构与功能界面

| 改动范围 | 参阅 |
| --- | --- |
| Crate 依赖、宿主桥接或功能归属 | [Crate 地图](crate-map.md) |
| 页面、对话框、共用控件、Modern/Classic 外壳或 DataGrid | [GPUI 产品界面](gpui-product-ui.md) |
| 内置 SQLite 工作台、虚拟化 DataGrid 或 `db.*` 插件驱动 | [Crate 地图](crate-map.md#从视图追到所属服务) · [数据库工作台与 DataGrid](gpui-product-ui.md#数据库工作台与-datagrid) |
| IDE 文件操作、统一文件预览或插件提供的能力 | [IDE 文件工作流](gpui-product-ui.md#ide-文件工作流) · [插件发现与已安装插件的生命周期](gpui-product-ui.md#插件发现与已安装插件的生命周期) |
| SSH 节点复用、跳板、重连、SFTP 或转发的使用方，以及标签页与窗格的生命周期 | [运行时所有权](runtime-ownership.md) · [页面与窗格挂载](runtime-ownership.md#页面窗格与窗口挂载) |
| 远端命令执行、登录动作、通道回退或 Shell 复用 | [SSH 命令通道](ssh-command-channels.md) |
| RDP、VNC、SPICE、已安装的辅助程序、输入、剪贴板或 PCM 音频 | [远程桌面](remote-desktop.md) |
| 容器引擎或 Redis，包括本地和 SSH 执行目标 | [主机工具](host-tools.md) |
| AI 父级与子级运行、ACP 或 Public MCP 服务 | [OxideSens 智能体与 Public MCP](ai-agents.md) |
| 翻译键、占位符或产品文案 | [国际化与产品文案](i18n-and-product-copy.md) |
| 带补丁的 GPUI 框架、原生窗口系统或渲染器 | [GPUI 框架维护](gpui.md) |

## 终端与文件处理

| 问题 | 参阅 |
| --- | --- |
| SSH 输出何时显示？由谁处理？ | [SSH 终端解析](ssh-terminal-parsing.md) |
| 图像序列在哪里解码、放置和绘制？ | [Kitty 图形兼容性](kitty-graphics-compatibility.md) · [Sixel 图形兼容性](sixel-graphics-compatibility.md) |
| 原生编辑器保留哪些数据？如何测量？ | [原生编辑器内存](native-editor-memory.md) |

## 数据与信任边界

| 改动范围 | 参阅 |
| --- | --- |
| 持久化偏好、数据目录、导出或迁移 | [设置、数据与迁移](settings-data-and-migrations.md) |
| 同步、向远端发布快照、恢复或自定义后端 | [云同步 v3](cloud-sync-v3.md) |
| 凭据、外部命令输入或支持诊断 | [凭据与敏感数据](secrets-and-sensitive-data.md) |
| 结构化操作事件或终端录制 | [审计集成](audit-integration.md) |

## 运行、验证与发布

| 要做什么 | 参阅 |
| --- | --- |
| 运行桌面端或浏览器宿主 | [本地开发](local-development.md) |
| 定位故障所在层并收集可用于复现的信息 | [调试与复现](debugging.md) |
| 编写回归测试或选择测试夹具 | [测试与夹具](testing-and-fixtures.md) |
| 选择包级检查、界面审计（`audit_ui.py`）、语言包审计或测试审计 | [验证矩阵](verification.md) |
| 测量性能关键路径或解读已有实验 | [性能与基准测试](performance-and-benchmarking.md) |
| 准备应用发布、修复发布产物，或区分应用与插件的发布流程 | [发布流程](release-process.md) · [Nix 打包](../../../nix/README.md) |

## 历史审计与基准数据

- 浏览器 Demo、WSS 与桌面端的对照：[功能对照审计](wasm-desktop-parity.md)与[页面、设置和快捷键清单](wasm-desktop-parity-inventory.md)。审计观察以文中注明的基线为准，当前行为以链接指向的代码为准。
- SSH 回环解析：[2026 年 9 月 11 日基准测试](../benchmarks/ssh-background-2026-09-11.md)与[原始样本](../benchmarks/ssh-background-2026-09-11.json)。可选的本地检出笔记 `benchmarks/mixed-text-2026-09-11.md` 记录了一项未被采纳的批处理实验，不随开发指南发布。

[用户指南](../../user-guide/zh-Hans/README.md)介绍产品操作流程。[系统不变量](../../SYSTEM_INVARIANTS.md)说明输入路由、模态层级、渲染和会话约定。历史实验和本地笔记不作为当前贡献要求。
