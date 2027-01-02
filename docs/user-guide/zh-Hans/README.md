# OxideTerm 使用指南

OxideTerm Native 是基于 Rust/GPUI 的 SSH 工作区，包含终端、SFTP、端口转发、主机工具、内置 SQLite 数据库工作台、远程桌面、隐私保护、设置、云同步、插件、AI 辅助和独立 CLI 伴侣工具。桌面应用是产品主体；CLI 用于自动化和诊断。

首次使用请从[打开第一个 SSH 会话](getting-started.md)开始；已有连接出现故障，见[连接与传输排查](troubleshooting.md#连接与传输排查)。

## 文档

- [工作区导航](./workspace.md)：标签页、分屏与侧栏、主机工具自定义、容器与 Redis 工具、终端辅助操作与 OSC 界面、远端 IDE 工作流以及 SQLite 数据库工作台。
- [快速开始](./getting-started.md)：首次启动、界面风格与多语言、本地终端配置、启动时恢复工作区、保存连接设置和配置路径。
- [应用指南](./app.md)：现代与经典界面风格、74 款内置主题与毛玻璃效果、标签页、会话、SFTP 与本地文件管理器、IDE、内置 SQLite 数据库工作台、端口转发、主机工具、远程桌面、三层隐私保护、高级命令发送器和设置。
- [OxideSens 与 MCP](./ai-and-mcp.md)：配置模型、附加上下文、审批工具、使用子代理和 ACP、管理知识库与技能、接入外部 MCP 客户端。
- [架构](./architecture.md)：桌面应用组织方式，包括节点、终端、主机工具、modem 传输、远程桌面、SFTP、IDE、AI、插件、同步、安全和 CLI 边界。
- [桌面工作流](./desktop.md)介绍 [RDP、VNC 与 SPICE](./desktop.md#远程桌面)、混合分栏、[Shell 集成](./desktop.md#shell-集成与语义提示符)、[终端触发器](./desktop.md#终端触发器)、[应用锁](./desktop.md#应用锁)、终端文件传输、[会话日志](./desktop.md#会话日志)、审计与会话录制。
- [CLI 伴侣工具](./cli.md)：诊断、设置、连接、备份、云同步和自动化的常用命令。
- [连接与端口转发](./connections-and-forwards.md)：保存 SSH 配置、[动态发现主机](./connections-and-forwards.md#动态发现)、[FIDO2 硬件安全密钥](./connections-and-forwards.md#fido2-硬件安全密钥)、其他认证方式、导入、串口和端口转发。
- [云同步与备份](./cloud-sync-and-backups.md)：首次配置、第二台设备接入、冲突、中断恢复、备份和恢复计划。
- [便携 `.oxide` 包](./portable-oxide.md)：加密导入导出、便携文件夹设置、凭据迁移和数据目录备份。
- [插件与凭据](./plugins-and-secrets.md)：安装和更新插件、审查权限、管理系统钥匙串或便携密钥库中的凭据与托管私钥。
- [Native 插件开发](./plugin-development.md)：面向 Native 应用的清单、进程和 WASM 插件开发。
- [排障](./troubleshooting.md)：SSH 与传输、远程桌面、容器与 Redis、动态发现、云同步、插件、AI 与 MCP、CLI 诊断。
