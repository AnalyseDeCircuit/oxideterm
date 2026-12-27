<div align="center">

<img src="docs/media/readme-header/en.png" alt="OxideTerm — High-performance terminal emulator & native SSH client." width="920">

---

[![Latest release](https://img.shields.io/github/v/release/AnalyseDeCircuit/oxideterm?label=release)](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest)
[![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Windows%20%7C%20Linux-blue)](#install)
[![License](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)
[![LINUX DO community](https://img.shields.io/badge/LINUX-DO-FFB003.svg)](https://linux.do/)
[![WeChat](https://img.shields.io/badge/WeChat-Join-07C160?logo=wechat&logoColor=white)](https://github.com/AnalyseDeCircuit/oxideterm/issues/752)
[![OxideTerm Mobile](https://img.shields.io/badge/OxideTerm%20Mobile-iOS%20%26%20Android-E26722?logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZmlsbD0iI2ZmZmZmZiIgZD0iTTguNSAyaDdsMS44IDEuOC00LjEgNC4xSDkuOEw2LjIgNC4zIDguNSAyem0xMC4yIDMuMkwyMC41IDd2OC41bC00LjItMi40VjguNWwyLjQtMy4zek0zLjUgOC41bDQuMiAyLjR2NC42bC0yLjQgMy4zTDMuNSAxN1Y4LjV6bTE0LjMgMTEuMkwxNS41IDIyaC03bC0xLjgtMS44IDQuMS00LjFoMy40bDMuNiAzLjZ6Ii8%2BPC9zdmc%2B)](https://github.com/AnalyseDeCircuit/OxideTerm-mobile)
[![Stars](https://img.shields.io/github/stars/AnalyseDeCircuit/oxideterm?style=social)](https://github.com/AnalyseDeCircuit/oxideterm/stargazers)

[**Download**](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest) ·
[**Documentation**](https://oxideterm.app) ·
[**Changelog**](.github/release-notes/stable-changelog.md) ·
[**FAQ**](#faq) ·
[**Report an issue**](https://github.com/AnalyseDeCircuit/oxideterm/issues)

[English](README.md) | [简体中文](docs/readme/README.zh-Hans.md) | [繁體中文](docs/readme/README.zh-Hant.md) | [日本語](docs/readme/README.ja.md) | [한국어](docs/readme/README.ko.md) | [Français](docs/readme/README.fr.md) | [Deutsch](docs/readme/README.de.md) | [Español](docs/readme/README.es.md) | [Italiano](docs/readme/README.it.md) | [Português](docs/readme/README.pt-BR.md) | [Tiếng Việt](docs/readme/README.vi.md) | [Bahasa Indonesia](docs/readme/README.id.md) | [Türkçe](docs/readme/README.tr.md) | [Polski](docs/readme/README.pl.md) | [Русский](docs/readme/README.ru.md) | [Українська](docs/readme/README.uk.md) | [العربية](docs/readme/README.ar.md)

<img src="docs/screenshots/dashboard.png" alt="Live connection topology dashboard showing local pool stats and active SSH, Mosh and RDP nodes" width="920">

</div>

---

## What is OxideTerm

OxideTerm is a free, open-source native SSH client for macOS, Windows and Linux. Working on a server usually means juggling several apps: PuTTY or Xshell for the terminal, WinSCP for files, VS Code for config edits and something else to watch the load. That's a lot of switching, and a lot of memory. OxideTerm puts it all in one window. Connect to a server and its terminals, files, port forwards, code editor and host monitoring are all there, with an AI assistant when you want one. It's drawn natively on the GPU, stays under 100 MB at idle, and is fast to open, switch and scroll.

## Why OxideTerm

- **Bring your hosts with you.** Import from `~/.ssh/config` or from SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell and XTerminal. You preview everything before it's saved.
- **Runs everywhere, connects to anything.** macOS, Windows and Linux (x64, ARM64, RISC-V, LoongArch64), plus [iOS & Android](https://github.com/AnalyseDeCircuit/OxideTerm-mobile). SSH, SFTP, RDP/VNC/SPICE, Mosh, Eternal Terminal, Docker, Serial, Telnet and BLE, from legacy OpenSSH servers to post-quantum KEX and SM2/SM3/SM4 (GMSSL).
- **Actively maintained and regularly updated.**
- **Light on memory.** Drawn on the GPU with [GPUI](https://gpui.rs/), the framework behind Zed. No Electron, no WebView, no GC. About 81 MB idle on macOS and 24 MB on Windows, with compressed scrollback.
- **Make it yours.** Separate app and terminal themes, a built-in theme editor, frosted glass, image and video backgrounds, and up to 16 split panes in one tab.
- **Offline-ready, AI optional.** One switch, or the `--offline` flag, turns off update checks, version history and plugin marketplace requests, while local and intranet connections keep working, so it fits air-gapped networks. AI stays off until you turn it on. No account and no telemetry either way.
- **Built for coding agents.** Claude Code and Codex connect over ACP, other agent CLIs launch in one click, and MCP lets agents read your open terminals and connect to hosts, with permissions you can revoke. `SKILL.md` skills and a built-in remote IDE come with it.

<details>
<summary><b>Memory compared with OxideTerm 1.x</b></summary>

Idle memory before and after the move from Tauri (1.x) to native GPUI (2.0). The 1.x figures include its WebView processes.

| Platform | 1.x (Tauri) | 2.0 (native) | Reduction |
|---|---:|---:|---:|
| macOS | 318.7 MB | 81.3 MB | 74% |
| Windows | 182.4 MB | 23.5 MB | 87% |

![Idle memory of OxideTerm 1.x and 2.0 in the system process monitors](docs/screenshots/oxideterm-memory-comparison.png)

</details>

<details>
<summary><b>Scrollback storage compared with xterm.js (estimate)</b></summary>

For 20 terminals with one million lines each, scrollback rows would take **3.28 GiB** in OxideTerm versus **26.82 GiB** in xterm.js, or **87.8% less**.

![Estimated storage for 20 million lines: 26.82 GiB for xterm.js and 3.28 GiB for OxideTerm, a reduction of 87.8%.](docs/screenshots/oxideterm-scrollback-comparison.png)

- **xterm.js 6.0.0** · [three 32-bit integers per cell](https://github.com/xtermjs/xterm.js/blob/6.0.0/src/common/buffer/BufferLine.ts#L18-L61) · `120 × 3 × 4 = 1,440 B`
- **OxideTerm 2.5.3** · [56-byte row header](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/grid/row.rs#L14-L34) + [120 bytes of text](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.5.3/crates/alacritty-terminal/src/term/cell/history.rs#L321-L335) · `56 + 120 = 176 B`

This estimate assumes a 64-bit system and 120 columns filled with default-style ASCII, with no repeated characters at the end of each line. It excludes JavaScript object overhead, spare capacity, allocator overhead and rendering resources. Unicode and styling can change the result.

</details>

---

## Screenshots

The screenshots use demo connections, listening ports, files, and editor contents.

### Welcome

Resume a saved connection, open a local terminal, or import connections from the welcome screen.

![OxideTerm welcome screen with saved connections and quick actions](docs/screenshots/welcome.png)

### Mixed workspace

An SSH terminal, a local terminal, Markdown notes and SFTP together in one tab. Mix pages from different servers and your own machine in up to 16 panes.

![Four-pane workspace combining SSH, a local terminal, notes and SFTP](docs/screenshots/mixed-workspace.png)

### Connection Manager

Organize saved connections in groups and import them from SSH configuration or other clients.

![Connection Manager with grouped demo connections](docs/screenshots/session-manager.png)

### Terminal

An SSH session. The sidebar lists what you can open on this server: more terminals, SFTP, the IDE and port forwarding.

![SSH terminal with colorized output and connection actions in the sidebar](docs/screenshots/terminal/SSHTERMINAL.png)

### Files

Local and remote folders side by side, with the transfer queue below.

![Dual-pane SFTP file manager with a transfer queue](docs/screenshots/sftp/sftp.png)

### IDE

Open a remote project and edit its files in tabs.

![Remote project open in the built-in IDE](docs/screenshots/miniIDE/miniide.png)

### Port forwarding

OxideTerm lists the ports listening on the server. Forward any of them with one click, or use a quick forward for tools like Jupyter.

![Port forwarding page with quick presets and a list of remote listening ports](docs/screenshots/PORTFORWARD/PORTFORWARD.png)

### Remote desktop

Open an RDP desktop in a workspace tab, with display sizing and reconnect controls below.

![RDP desktop inside an OxideTerm workspace](docs/screenshots/rdp-desktop.png)

### Plugin manager

Manage installed plugins and browse the marketplace.

![Plugin manager showing installed plugins and category filters](docs/screenshots/plugin-manager.png)

### Cloud sync

Check the status and history of encrypted, self-hosted sync.

![Oxide Cloud Sync overview with demo version details and recent activity](docs/screenshots/cloud-sync.png)

<details>
<summary><b>Watch how to edit a file in a Docker container</b></summary>

![Editing and saving a file inside a Docker container in OxideTerm](docs/media/container-file-edit.gif)

</details>

---

## Features

Items marked *(plugin)* are installed from the Plugin Marketplace inside the app.

### Workspace

- Connection Manager for searching, sorting, grouping, importing and exporting saved connections, with nested groups, tags, colors, icons and notes
- Import from `~/.ssh/config`, including `Match` blocks, `ProxyJump` chains and `RemoteCommand`, with imported hosts kept up to date
- Import from SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell and XTerminal (SSH), with a preview before saving
- Tab scopes that show all tabs, global pages, local terminals or a single server, while hidden sessions keep running
- Up to 16 panes in one tab, mixing terminals, SFTP, the IDE, forwards, notes, settings and remote desktops
- Detached windows: move a tab into its own window and back without dropping its sessions
- Tile 2–16 open terminals into one grid without reconnecting them
- Command palette for actions and saved connections, and Zen mode for focusing on one page
- Saved local terminal profiles with their own shell, starting directory and icon
- Workspace, window size, full-screen state and display placement restored at launch

### Terminal

- Local shells detected automatically: Unix shells, Command Prompt, Windows PowerShell, PowerShell Core, Git Bash and Nushell
- Split panes with draggable dividers, where a new local split opens in the same working directory
- Search with regular expressions, case matching and multi-line queries, kept separately in every pane
- Shell integration for Bash, Zsh, Fish, Nushell and PowerShell that tracks working directories, exit codes and command marks, and installs on remote servers from the app
- Command folding that collapses finished output and keeps its exit status
- Bottom command bar with multi-line input, history, built-in and custom command completions, and Quick Commands
- Fuzzy history suggestions, plus optional per-connection history that survives restarts
- Free Type Mode for editing the current command with the mouse
- Edit multi-line pastes before they're sent, with undo and code-fence removal
- Triggers that watch output for text or regex matches, then send input, run a Quick Command, launch a program or turn the match into a clickable action
- Semantic coloring for unstyled output such as errors, Git states, permissions, addresses and dates, plus keyword and regex highlights
- Clickable URLs and file paths, per-line timestamps with millisecond precision, and unread-output markers on tabs
- Sixel and Kitty graphics, including Kitty animations
- Native `tmux -CC` control mode with pane layouts and draggable dividers
- Sync groups that send your typing to several terminals, and a command sender for text or hex with pacing, intervals and repeats
- Quick Commands with groups, pinning, text, choice or secret parameters, and rules for which hosts they appear on
- [Session logs](docs/user-guide/en/desktop.md#session-logs) that update as you work, with filename templates, size and retention limits, and optional ANSI codes
- `.cast` recordings with a built-in player
- Copy, cut and paste that act on Vim, Neovim or Emacs selections, locally and in supported SSH sessions
- Per-connection Backspace and Delete sequences and text encodings

### Connections

- SSH sign-in with passwords, private keys, OpenSSH certificates, managed keys, an SSH agent, keyboard-interactive prompts or Kerberos
- SSH agent discovery or a custom agent endpoint (`SSH_AUTH_SOCK` on macOS and Linux, `\\.\pipe\openssh-ssh-agent` on Windows), and agent forwarding
- Ed25519, RSA and ECDSA keys, ChaCha20-Poly1305 and AES-GCM ciphers, adjustable algorithm order, and a compatibility option for legacy servers
- TOTP codes generated and filled in when a matching verification prompt appears, on the server or on any jump host
- FIDO security keys (`ed25519-sk`, `ecdsa-sk`) with PIN and touch prompts *(plugin)*
- Jump-host chains with separate sign-in for each hop, HTTP CONNECT and SOCKS5 upstream proxies, and ProxyCommand
- Grace Period reconnect, which restores your forwards, resumes transfers and reopens editor files on the new connection
- One shared connection per server, or separate authentication for each new terminal
- X11 forwarding, trusted or untrusted
- Temporary connections without saving, and `ssh://`, `telnet://`, `mosh://`, `rdp://` and `vnc://` links that open in the app
- Mosh with adaptive local echo prediction *(plugin)*
- Eternal Terminal (ET) with SSH bootstrap, persistent sessions across network changes, jump hosts, and local/reverse port forwarding *(plugin)*
- Telnet with option negotiation, proxy routing and configurable line endings
- Serial ports with baud rate, data bits, parity, stop bits and flow control, hex input and output, and Break, DTR and RTS controls
- Bluetooth LE terminals over Nordic UART Service or custom GATT characteristics

### Files and transfers

- Dual-pane local and remote file manager with favorites, path completion, and list or tree views
- Paired local and remote bookmarks, saved per connection
- Transfer queue with parallel transfers, speed limits, ETA, pause, resume and retry, and interrupted SFTP transfers that come back paused after a restart
- Overwrite, skip or rename on conflicts, for one file or all of them
- SFTP with automatic SCP fallback for hosts without an SFTP subsystem
- Standalone SFTP connections, and server-to-server transfers relayed through the app
- FTP and explicit FTPS
- Drop files on an SSH terminal to upload them to its current directory
- `trz`/`tsz` (trzsz) and `rz`/`sz` (ZMODEM) from the remote shell, and XMODEM, YMODEM and ZMODEM on serial connections
- Previews for text, code, Markdown, images, audio, video, hex and fonts
- PDF, SQLite, certificate and binary viewers *(plugin)*
- Jump from a terminal to the same directory in SFTP, and send an SFTP directory back to the terminal

### Editor and IDE

- Remote IDE over SFTP, plain shell commands, or a remote agent that adds symbol indexing, completion and file watching
- Convert an idle terminal into an IDE with the same user, container and directory
- Tabs, a project tree with multi-select, project search, and find and replace with regex and capture groups
- Files up to 100 MiB, with encoding, BOM and line endings preserved
- Safe saves with conflict handling, and optional autosave when you switch tabs
- Open files and unsaved edits restored after a restart
- Git views for branches, worktrees, staging, history, ahead/behind counts and merge or rebase states
- Project task detection and execution
- Syntax highlighting for 15 languages built in, and over 20 more as plugins *(plugin)*
- Markdown preview with tables, formulas and footnotes

### Port forwarding and networking

- Local, remote and dynamic (SOCKS5) forwarding with saved rules that can start with the connection
- Ports listening on the server detected and forwarded in one click
- Standalone SSH tunnels that run without a terminal, optionally from app startup
- Forwards restored after a reconnect, while rules you stopped stay stopped
- App-wide proxy settings, and the system's trusted certificates (including corporate CAs) for the app's network requests
- Connection topology view and ad-hoc socket debugging

### Remote desktop

- RDP and VNC with keyboard, mouse, clipboard, scaling and reconnect *(plugin)*
- RDP across several monitors, with network-quality profiles *(plugin)*
- VNC over VeNCrypt TLS *(plugin)*
- RDP and VNC through SSH jump hosts *(plugin)*
- WSLg apps in a built-in viewer (Windows)

### Host Tools

- Works on the local machine and on any SSH server
- CPU, memory, swap, disks, network, load and latency, with trend charts
- Processes (signals, stop and continue, nice), services (systemd, launchd, BSD and Windows), scheduled tasks and packages, including winget upgrades and uninstalls on Windows
- Logs with presets and follow mode, listening ports with exposure hints, and filesystems with low-space warnings
- Docker containers: status, ports, start, stop, restart and logs
- GPU and NPU monitoring for NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA and Cambricon
- tmux, Zellij and Herdr sessions: attach, create, split and rename
- Connection pool and connection matrix dashboards, and SSH latency in the terminal toolbar

### OxideSens AI

- OpenAI (including the Responses API), Anthropic, Gemini, DeepSeek, xAI Grok, Xiaomi MiMo, Ollama or any OpenAI-compatible endpoint, with thinking-effort controls
- Context from the terminals, files and settings you select, and tools that run commands, drive interactive programs, edit files and transfer data
- Read-only, default or approval-free modes, per-category tool permissions, command policy rules, and extra review for destructive or credential-related commands
- Image attachments, conversation branches, message editing and queued follow-ups
- Subagents that work in parallel, background tasks, and tasks that resume after an interruption
- Codex and Claude Code through ACP, plus launchers for OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code and Kimi CLI *(plugin)*
- MCP servers over stdio, Streamable HTTP or legacy SSE
- External MCP Control, which lets editors and other AI tools use your saved connections through OxideTerm, with permissions you grant per tool group and can revoke
- [Agent Skills](docs/agent-skills.md) (`SKILL.md`) with `/skill-name` completion
- A knowledge base of Markdown notes with BM25 keyword and HNSW vector search, CJK tokenization, and Mermaid diagrams in previews

### Security

- App Lock with Touch ID (macOS) or Windows Hello (Windows), while connections keep running
- Saved sudo and su passwords offered at the prompt, scoped to the local machine, one connection or a host pattern, with optional TOTP for two-step prompts
- Operation audit with filters, retention limits, and JSON or CSV export
- Encrypted session recordings with playback, seeking and speed control
- A permission review before any plugin is activated

### Sync and backup

- Cloud Sync over WebDAV, S3-compatible storage (including Alibaba Cloud OSS), a Git repository, GitHub Gist, Dropbox, OneDrive, Google Drive or HTTP JSON
- Pick what syncs, merge changes made on several devices, and resolve each conflict yourself
- Rollback backups, and recovery from an interrupted sync
- Encrypted `.oxide` bundles for connections, forwards, settings, Quick Commands and keys, with skip, rename, replace or merge on import
- Portable mode that runs from a folder with its own encrypted keystore
- In-app updates on the Stable or Beta channel

### Personalization

- Light, dark or system appearance with separate app and terminal themes, and a theme editor
- Background images, animations and videos, with generated effects such as fog, particles, meteors and water caustics, plus extra media packs *(plugin)*
- Window opacity and corner styles
- Font stacks with separate CJK fonts, ligatures and weights, and separate editor typography
- Interface scaling, cursor style, padding and motion settings
- Custom keyboard shortcuts, and searchable settings you can rearrange
- 16 interface languages, IME input and bidirectional text

### Plugins

| Type | How it runs | What it can reach |
|---|---|---|
| **Manifest** | Declarative extension | Nothing; no code runs |
| **WASM** | Wasmtime/WASI or a sidecar process | Only the host capabilities it is granted |
| **Process** | An ordinary local process | Anything a local program can; the OS does not sandbox it |

Install process plugins only from sources you trust. Plugins made for OxideTerm 1.x may still appear in the list, but 2.x doesn't run them.

### Command-line tool

Install the `oxideterm` command from **Settings → General → CLI Companion**. It shares the app's configuration, so you can check, script and back up your setup without opening the window, or open a new tab from any shell. Commands that change something show a plan with `--dry-run`, apply only with `--yes`, and keep a rollback backup.

```bash
oxideterm terminal --cwd ~/project
oxideterm doctor --strict
oxideterm connections search prod
oxideterm forwards list --format json
oxideterm oxide export ./profile.oxide --connection prod --password-stdin
```

Shell completions are available for Bash, Zsh, Fish, PowerShell and Elvish. The [CLI guide](docs/user-guide/en/cli.md) lists every command.

---

## Install

Download OxideTerm from the [latest release](https://github.com/AnalyseDeCircuit/oxideterm/releases/latest).

| OS | x64 | ARM64 |
|---|---|---|
| **macOS** | DMG (Intel) | DMG (Apple Silicon) |
| **Windows** | Installer (`.exe`) · Portable (`.zip`) | Installer (`.exe`) · Portable (`.zip`) |
| **Linux** | AppImage · `.deb` · `.rpm` | AppImage · `.deb` · `.rpm` |

The release page also has portable archives, signatures and a `sha256sums.txt` file for checking your download.

### macOS

```bash
brew install --cask oxideterm
```

### Windows

```powershell
# Winget
winget install AnalyseDeCircuit.OxideTerm

# Scoop
scoop bucket add extras
scoop install oxideterm
```

If you run the `.exe` installer manually and SmartScreen shows a warning, choose **More info → Run anyway**.

### Linux

```bash
# AppImage
chmod +x OxideTerm_*_linux_*.AppImage && ./OxideTerm_*_linux_*.AppImage

# Debian / Ubuntu
sudo apt install ./OxideTerm_*_linux_*.deb

# Fedora / RHEL-compatible
sudo dnf install ./OxideTerm_*_linux_*.rpm

# Arch Linux (AUR)
yay -S oxideterm-bin

# Nix; updates are managed by Nix
nix run github:AnalyseDeCircuit/oxideterm
```

### If the window doesn't draw

Set `OXIDETERM_RENDER_PROFILE=compatibility` in the environment and start OxideTerm again.

### First steps

1. Open the **Connection Manager** and add a server, or import hosts from `~/.ssh/config`.
2. Connect to open a terminal.
3. From the same server, open SFTP, port forwarding or the IDE.
4. To use OxideSens, add an AI provider in **Settings**.

The [documentation](https://oxideterm.app) covers the rest of the app. To build OxideTerm yourself, see [Build from source](#build-from-source).

---

## Privacy and security

- Saved passwords and keys are stored in your system keychain (macOS Keychain, Windows Credential Manager or libsecret on Linux). AI provider keys are kept out of the app's logs.
- Secrets held in memory are zeroized when they're dropped.
- Host keys are trusted on first use and checked against `~/.ssh/known_hosts`. A changed key is rejected.
- Text sent to an AI provider passes through credential redaction first.
- Session recording is off by default. Recordings are encrypted on your device, left out of Cloud Sync, and don't capture what you type.
- Notifications & Audit is off by default. When you turn it on, its data stays on your device with sensitive details encrypted, and it covers only what happens inside OxideTerm.
- `.oxide` bundles are encrypted with ChaCha20-Poly1305, using a key derived with Argon2id (256 MB of memory, 4 iterations).

---

## FAQ

- **Does OxideTerm require an account, telemetry, or AI?**
  No. There is no account system and no telemetry. OxideSens AI is off by default. Pass `--offline` (or enable offline mode in Settings) to disable update checks, release-history requests and plugin marketplace requests on air-gapped networks.
- **How are passwords and private keys stored?**
  Credentials go into your system keychain (macOS Keychain, Windows Credential Manager or Linux libsecret), and secrets held in memory are zeroized on drop. Plain settings files store only non-sensitive metadata and safe references.
- **Can I import my existing hosts?**
  Yes. Import directly from `~/.ssh/config`, SecureCRT, Xshell, Termius, MobaXterm, WindTerm, Electerm, FinalShell, XTerminal, PuTTY and `.oxide` bundles, with a preview before saving.
- **What if the window doesn't render or looks blank on my GPU?**
  Start OxideTerm with `OXIDETERM_RENDER_PROFILE=compatibility` and check the [troubleshooting guide](docs/user-guide/en/troubleshooting.md) for GPU, Wayland/X11 and IME setup notes.
- **Where are the CLI, plugin API and MCP references?**
  See the [CLI reference](docs/user-guide/en/cli.md), [plugin development & API guide](docs/user-guide/en/plugin-development.md), [AI & MCP guide](docs/user-guide/en/ai-and-mcp.md) and the full [user guide](docs/user-guide/en/README.md).

---

## Build from source

You need Rust (rustup installs the toolchain pinned in `rust-toolchain.toml`) and a desktop environment that can run GPUI.

```bash
# Run the app
cargo run

# Build the oxideterm CLI
./scripts/build/build-cli.sh

# Build the optional Linux remote agent
./scripts/build/build-agent.sh
```

With Nix, use `nix build .#oxideterm`, `nix run .#oxideterm` or `nix develop`. The CLI build is staged at `crates/app/oxideterm-gpui-app/resources/cli-bin/<target-triple>/oxideterm`.

### How it fits together

On desktop, the UI, terminal sessions and SSH run in one Rust process; the optional remote agent and platform helpers run separately. PTY or SSH output passes through the terminal emulator to the shared GPUI canvas. The browser host reuses the emulator, canvas and workspace shell with its own transports.

`NodeRouter` hands out connections from `SshConnectionRegistry`, a DashMap-backed pool, so terminal panes, SFTP, forwards and the editor share one SSH connection per server unless a terminal is set to use its own. Each connection moves through `connecting → active → idle → link_down → reconnecting`. When a jump host fails, the servers behind it go to `link_down`. Each forwarding rule runs its own listener. After a reconnect, SFTP sessions are reacquired on the new connection, and an operation started on the old connection is never moved over silently.

```text
crates/
├── oxideterm-gpui-app/        # Desktop windows and runtime integration
├── oxideterm-gpui-web/        # Browser workspace and transports
├── oxideterm-gpui-shell/      # Shared workspace frame, tabs and pane layout
├── oxideterm-gpui-terminal/   # Desktop terminal panes and session integration
├── oxideterm-gpui-terminal-view/ # Shared canvas, input and standalone TerminalView
├── oxideterm-terminal-emulator/  # Grid, escape-sequence parsing and snapshots
├── oxideterm-terminal/        # Native sessions and transport I/O
├── oxideterm-ssh/             # SSH connections, NodeRouter, jump hosts
├── oxideterm-sftp/            # SFTP sessions and transfers
├── oxideterm-forwarding/      # Port forwarding runtime
├── oxideterm-gpui-ide/        # Remote IDE
├── oxideterm-ai/              # OxideSens: providers, MCP, RAG
├── oxideterm-cli/             # The oxideterm command
├── oxideterm-i18n/            # Locale catalogs for the 16 interface languages
└── gpui/                      # Patched Zed GPUI and Linux XIM
```

Read next: the [development guide](docs/development/README.md), the [crate map](docs/development/crate-map.md) and the [architecture overview](docs/user-guide/en/architecture.md).

---

## Contributing

Code, documentation, translations, plugins, testing and bug reproductions are all welcome. For a larger change, open an issue first. [CONTRIBUTING.md](docs/CONTRIBUTING.md) explains how to prepare a pull request.

Bug reports are easiest to fix with a redacted diagnostic bundle:

```bash
oxideterm report --bundle ./oxideterm-report.zip
```

From a source checkout, run `cargo run -p oxideterm-cli -- report --bundle ./oxideterm-report.zip` instead.

### Contributors

Thanks to everyone who helps make OxideTerm better.

<p align="center">
  <a href="https://github.com/AnalyseDeCircuit/oxideterm/graphs/contributors">
    <img src="https://contrib.rocks/image?repo=AnalyseDeCircuit/oxideterm" alt="OxideTerm contributors">
  </a>
</p>

---

## Credits

OxideTerm is built on these open source projects:

- [russh](https://github.com/warp-tech/russh) and [aws-lc-rs](https://github.com/aws/aws-lc-rs): SSH protocol and cryptography
- [GPUI](https://gpui.rs/): GPU-accelerated UI framework from the Zed editor
- [Alacritty](https://github.com/alacritty/alacritty): source of the screen, native PTY and reference tests adapted for the [OxideTerm terminal engine](crates/terminal/oxideterm-terminal-engine/UPSTREAM.md)
- [portable-pty](https://github.com/wez/wezterm/tree/main/pty): local shells, using ConPTY on Windows
- [Tokio](https://tokio.rs): async runtime
- [Wasmtime](https://wasmtime.dev/): runs WASM plugins
- [tree-sitter](https://tree-sitter.github.io/): syntax highlighting in the editor

---

## Links

- [LINUX DO](https://linux.do/)

---

## License

OxideTerm is licensed under [GPL-3.0-only](LICENSE), with no additional restrictions. Dependency notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [NOTICE](NOTICE).

Use OxideTerm only on systems you own or are authorized to access. [LEGAL.md](LEGAL.md) has the full legal notice.

## Star History

<a href="https://www.star-history.com/?repos=AnalyseDeCircuit%2Foxideterm&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=AnalyseDeCircuit/oxideterm&type=date&legend=top-left" />
 </picture>
</a>
