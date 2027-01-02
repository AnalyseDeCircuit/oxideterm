# OxideTerm Stable Changelog

[简体中文](stable-changelog.zh.md)

Stable releases are listed newest first. The release workflow combines each versioned
section with `stable-changelog.zh.md` as the bilingual changelog attached to the
corresponding GitHub Release.

## 2.7.0

v2.7.0 is OxideTerm's largest stable release to date (over 450 commits since v2.6.0), introducing the new Modern UI (OxideSens) shell, 74 built-in themes and cross-platform frosted glass, a built-in SQLite workbench with an open database plugin protocol and Declarative UI 2.0, an upgraded AI conversation workbench with toggleable terminal and conversation outlines, per-user sudo multiplexer switching, a zero-copy remote desktop GPU pipeline, three-layer privacy and screen-capture protection, quick commands in both suggestion menus and shell-free command folding, 16 UI languages with CLDR plural rules, and 100+ full-stack performance and reliability improvements.

![OxideTerm 2.7.0 Modern UI (OxideSens) light frosted workspace](https://analysedecircuit.github.io/oxideterm-media/screenshots/2.7.0/modern-ui-light.png)

#### ✨ Key Highlights

- **Modern UI Shell, 74 Built-In Themes & Cross-Platform Frosted Glass**: Added the Modern shell alongside Classic (default for new profiles, switchable anytime), expanded built-in themes to 74 with dual light/dark slots and an HSV color picker, upgraded macOS blur to native window blur radius with a unified cross-page frosted-glass budget (PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076), PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)), and extended translucent workspaces and glass preference gating across Windows and Linux (PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)).
- **Built-In Database Workbench, Open DB Protocol & Declarative UI 2.0**: Shipped a first-class SQLite workbench (virtualized DataGrid, inline transactional editing, visual DDL, auto-layout ER diagram, BI charts, and DBA tools), routed local/SFTP SQLite previews through the built-in read-only workbench, opened the native workbench plus host-managed SSH tunneling via `oxideterm-db-core`, `oxideterm-gpui-database`, and the `db.*` protocol, and added Declarative UI 2.0 (rich layouts, menus, overlays, and native charts) for plugins.
- **OxideSens AI Workbench, Outlines & Streaming Polish**: Added a full AI conversation workbench (full-text message search, host/active/archived filters, bulk archive/delete), toggleable AI conversation and terminal command outline rails/popovers, hairline compact Markdown tables, a bounded scrollable composer, and a low-power hollow rotating streaming rim.
- **Zero-Copy Remote Desktop GPU Pipeline & Three-Layer Privacy**: Added cross-platform shared-frame transport with Metal/D3D11/WGPU GPU surfaces, background composition, video decode policies, and per-connection launch resolutions; introduced OS-level screen-capture protection, hover-to-peek privacy curtains, real-time terminal secret/IP redaction, and workspace-wide masking.
- **Terminal, Quick Commands & Host Ops Upgrades**: Added opt-in command boundary inference without shell integration (PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)), quick commands in both suggestion menus (fill without executing), viewport-fit gutters, full OSC UI surfaces, a read-only session log browser ([#489](https://github.com/AnalyseDeCircuit/oxideterm/issues/489)), startup workspace layout restore & Active Sessions **Reconnect All** ([#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)), per-host SSH quick monitoring (PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)), per-user sudo switching for Tmux/Zellij/Herdr (PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)), hideable/custom-grouped Host Tools ([#1074](https://github.com/AnalyseDeCircuit/oxideterm/issues/1074)), and batch connection editing (PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)).
- **16 UI Languages & 100+ Full-Stack Performance Improvements**: Added Russian (PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)), Polish, Ukrainian, Indonesian, and Turkish with CLDR plural rules, alongside broad speed and memory wins from GPUI layer replay and bounded text caches through terminal, SFTP, AI, and host panels.

#### 🎨 Interface, Themes Gallery & Workspace Experience

- **Modern UI (OxideSens) Shell**: Introduces Modern alongside Classic (default for new profiles, with a one-time opt-in prompt for existing installations and anytime switching in **Settings → Appearance** or Command Palette); unifies `0–16px` concentric radii, a `1px` workbench top rim with an exact seamless opening beneath merged active titlebar tabs, flush leading tab alignment, right-rail sheet integration, floating terminal command bar, top-docked remote desktop controls, centered sidebar grab pills, and edge-aware rounded corner clearance.
- **Cross-Platform Vibrancy & Frosted Glass Budget**: Replaced fixed `NSVisualEffectView` materials on macOS with a transparent `NSWindow` and `CGSSetWindowBackgroundBlurRadius` scaled by the blur strength slider while fixing Chinese opacity labels (PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076)), unified the frosted-glass opacity budget across terminal panes and main workspace pages (including Dashboard, Database, and Welcome) while removing redundant blur bleed on docked sidebars and rails without extra full-canvas blur passes (PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077)), and enabled translucent Windows/Linux workspaces while honoring platform glass support and wallpaper priority (PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078)).
- **Themes Gallery & 41 New Built-In Themes**: Dedicated **Themes** page with All / Dark / Light / Custom and Classic / Mineral / Poetic filters plus centralized create/import/export; redesigns the theme preview into a live miniature OxideTerm workspace window reflecting Classic/Modern chrome and dual light/dark slots, and animates theme transitions from the gallery, picker, and system appearance sync; adds 41 built-in themes (74 total, spanning new light/dark, mineral, and poetic palettes with refined naming), redesigns `Spring Rice` and `Lunar Sea` for stronger light-mode contrast and cursor legibility, supports independent app/terminal palettes and light/dark dual slots when following system appearance, and adds an interactive HSV color picker across the theme editor, highlight rules, quick-command category icons, and local file bookmarks.
- **Grouped Font Picker, UI Typography, Editor Caret & Markdown Authoring/Reading Polish**: Upgrades both terminal and Settings → Appearance **UI Font** pickers to grouped bundled/system lists with instant search and custom font stacks; upgrades bundled JetBrains Mono to `JetBrainsMono NF`; replaces hardcoded `"SF Pro Text"` UI font defaults and overrides across IDE, shared menus/dialogs/palette, AI, and forms with `.SystemUIFont` / inherited workspace UI fonts so custom UI fonts apply consistently, macOS small-size glyph spacing stays crisp, and terminal context menus and overlays no longer inherit the terminal monospace font; extends the text editor caret to full `100%` line height matching selections and active-line gutters; adds built-in LaTeX math (`$...$` / `$$...$$` / `math` fences) and installed-plugin-scoped embedded fenced-code/HTML highlighting in the Markdown source editor (incremental, viewport-bounded) plus `math` / `katex` rendered-preview aliases, while isolating Mermaid/RaTeX rendering panics behind safe fallback blocks; caps rendered Markdown reading width to `1120px` centered across Knowledge Base, Remote IDE, and SFTP previews, places the one-click GFM table copy button cleanly outside the top-right corner of rendered tables, redesigns plain blockquotes as lightweight rounded vertical bars with cleaner callout cards, fixes in-document anchor jumps, the Knowledge Base top-bar divider seam, and SFTP rendered Markdown scrolling (PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)), insets scrollbars past rounded corners across Markdown code blocks, tables, and rounded containers, and refreshes the Legal Notice and Third-Party Licenses dialogs.
- **Startup Workspace Layout Restore & Reconnect All**: Persists lightweight non-sensitive workspace layout metadata (tab order, split trees and ratios, active tab, environment colors, local CWDs, and connection references—never credentials) to `workspaces/last_layout.json`; adds **Restore last workspace on startup** (`Off` / `Restore tab layout` (default) / `Restore and reconnect`) in **Settings → General → Startup**, reopening local tabs and pure-local splits automatically while displaying remote tabs as restored placeholders with proportional split wireframe previews, auth-required cues, and non-interactive auto-reconnect admission; updates and tightens Quit, Restart, SSH Close, and Install Update confirmation dialogs to reflect the active restore policy; adds a **Reconnect All** action to the Active Sessions sidebar header ([#249](https://github.com/AnalyseDeCircuit/oxideterm/issues/249)).
- **Splits, Tabs, Zen Mode, Lock Screen & Rendering Polish**: Adds a live split-ratio HUD, universal pane zoom, even inactive split pane dimming across dark, OLED, and light themes, tab environment colors, and a Tab Scope picker (anchored bubble in Modern, centered in Classic); aligns Modern Zen mode top-bar chrome; keeps left Active Sessions and Connection Manager sidebars cleanly blank when empty while upgrading the main-canvas Connection Manager empty view to match Remote IDE's frosted icon badge and quick-action chips, and unifies remaining AI and SFTP confirmation dialogs; displays protocol icons and connection type badges in Command Palette; moves the connection studio protocol pager to the top-right header and the Ready plugin badge to the modal footer with a unified unavailable banner; merges Knowledge settings into **AI** and removes the legacy 1.x → 2.0 migration dialog; adds an optical glass medallion padlock style for Modern UI lock screens with single-row unlock/biometrics and cleaner portable path wrapping; adds 26 Lucide icons and 17 database/infrastructure brand icons; splits opacity/spatial spring physics; eliminates corner crescent seams across Modern UI `.clip_rounded()` modals, popovers, cards, tables, and Markdown blocks; eliminates fractional-DPI drift and fixes WGPU non-quad depth ordering (PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)).
- **OxideSens AI Workbench, Outlines, Unified Worklog & Composer Polish**: Adds an integrated AI conversation workbench (search titles and full message body, filter by current host / active / archived, bulk multi-select archive and delete, confirmation before deleting a single conversation, single-row full-width inline conversation rename, bottom-right hover actions) and a toggleable AI conversation outline rail/popover; adds configurable AI chat font size in **Settings → AI** ([#1030](https://github.com/AnalyseDeCircuit/oxideterm/issues/1030)); coalesces multi-round agent thinking and tool steps into one unified worklog; refines AI transcript pacing with hairline compact Markdown tables, single-line sticky prompt, user message branch switchers aligned on the same row as Edit/Delete, an unboxed Bypass safety indicator, inline muted tool duration, a bounded `180px` scrollable composer, spring-animated segmented controls for AI provider API/proxy protocols and skill scope filters, and a subtle `1px` constant-arc-speed streaming rim highlight that stays wallpaper-safe and pauses when idle or backgrounded.

#### 🗄️ Built-In Database Workbench & Open Plugin Protocol

- **First-Class Built-In SQLite Workbench**: SQLite joins SSH, Serial, and Remote Desktop as a first-class connection and active session type with file-header validation, resizable panes, object tree (tables, views, indexes, triggers), multi-tab management, context menus, SQL syntax highlighting, contextual completion, formatting, parameter placeholders, bookmarks, properly anchored snippets/history popovers that stay clear of wallpaper tint clamping, and destructive-SQL confirmation.
- **Virtualized DataGrid**: Powered by `oxideterm-gpui-datagrid` with virtual scrolling, inline editing, multi-step undo/redo with SQL preview and atomic commits, visual `WHERE` filter builder, column visibility picker, PK/FK badges with foreign-key jump, multi-cell copy (value / JSON / INSERT SQL), row insert/delete, editor-style focus row highlighting, and custom page sizes (`1–5000`) with direct page jump.
- **Inspector, ER Diagram, BI Charts & DBA Suite**: Cell Inspector adds formatted JSON, hex/ASCII dump, inline image preview, automatic Unix timestamp (s/ms) to UTC conversion, and binary export; Interactive ER Diagram adds Sugiyama layered auto-layout, staggered edges, isolated-table grouping, one-click Auto Layout, minimap, trackpad pan/pinch-zoom, and SVG export; DBA tools cover visual DDL design, responsive Overview & PRAGMA tools (Integrity Check, `VACUUM`, `ANALYZE`, `WAL Checkpoint` with read-only guards), global search, Schema/Data Diff, cross-database table transfer, mock data generator, multi-language Model/data dictionary codegen, CSV/JSON/XLSX/SQL import & 5-format export, and one-click bar/line/pie charts backed by SIMD-accelerated UTF-8/hex/delimiter parsing.
- **Built-In Local & SFTP SQLite Previews**: Previewing `.sqlite`, `.sqlite3`, or header-verified `.db` / `.db3` files in Local File Manager or SFTP opens directly in the built-in read-only workbench, reusing SFTP's secure `SnapshotDir` and pre/post-transfer WAL/journal consistency checks without prompting to install the SQLite Preview plugin.
- **Open Database Workbench Protocol for Plugins**: Extracts engine-agnostic `oxideterm-db-core`, evolves the UI into `oxideterm-gpui-database`, extends plugin manifests with backward-compatible `workbench: "database"`, `supportsSshTunnel`, and `database` config, and implements `PluginDatabaseBackend` over the `db.*` protocol (on-demand `Deferred` cells, structured error codes, credential zeroization, and host-managed ephemeral SSH jump-host tunnels).

#### 🖥️ Remote Desktop GPU Pipeline & Experience

- **Zero-Copy Shared Frames & GPU Surfaces**: Negotiates shared-memory frame transport across macOS, Windows, and Linux (retaining stdio compatibility for older peers), native Metal / D3D11 / WGPU GPU surfaces, mirrorless BGRA slots, and ordered copy/fill batches.
- **Background Compositor & Video Decode Policy**: Moves frame composition off the UI paint path; adds video decode policies (Auto / Prefer Hardware / Software Only) across global settings, RDP/VNC/SPICE forms, and live session controls with active backend/fallback diagnostics; serializes helper recovery and normalizes RDP resize requests.
- **Launch Resolution Presets & Status Metrics**: Saves per-connection launch resolution (fit-to-window or 5 presets from 1280×720 to 3840×2160) and stabilizes VNC status metrics with localized Fence RTT.

#### 🔒 Privacy, Security & Audit

- **Three-Layer Privacy Protection**: OS-level screen-capture protection (macOS `NSWindowSharingType` & Windows `SetWindowDisplayAffinity`), hover-to-peek frosted privacy curtains with a persistent titlebar pill (opening a single-click dropdown menu to toggle Privacy Mode, Privacy Curtain, Screen Capture Protection, or disable all protections at once), and real-time terminal secret/token/IP redaction plus **Redacted Copy**.
- **Workspace-Wide Masking & Live AI Safe Mode**: Extends privacy masking to dynamic OSC titles, toasts/audit, host tools, remote desktop, Known Hosts, AI Runbooks/approval cards, SQLite grids/paths/inspector, and SFTP/Local File Manager paths; toggling OxideSens Safe Mode now takes effect immediately on active and queued turns.
- **Cloud Sync, Audit & MCP Governance**: Redesigned Cloud Sync, Notifications (upgrading Severity and Kind filters to keyboard-navigable dropdown selectors), and Audit views; MCP client management adds renaming, permission copying, credential rotation, IME support, per-server configurable request timeouts (`5–300s`, default `30s`; [#1084](https://github.com/AnalyseDeCircuit/oxideterm/issues/1084)), and keeps healthy stdio MCP servers alive across single-request timeouts ([#1086](https://github.com/AnalyseDeCircuit/oxideterm/issues/1086)); hardens SSH credential persistence ordering until bound to the matching transport attempt.

#### ⌨️ Terminal Engine, Quick Commands, Sessions & Host Tools

- **Shell Integration, Boundary Inference & Full OSC UI**: Derives command status from OSC 133/633 markers, redraws OSC 7501 / 9;4 semantic pills with 2px progress bars, adds opt-in OSC 7501 adapters (Gemini CLI, OpenCode 1, Copilot CLI), and adds OSC 7577 recovery prompts, OSC 8 link hover previews, OSC 3008 context pills, and OSC 9/99/777 background tab highlights; introduces opt-in command boundary inference without shell integration (PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)), surfaces verified command echoes in the command outline without shell integration (PR [#1085](https://github.com/AnalyseDeCircuit/oxideterm/pull/1085)), and fixes block copy/folding (PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)), dynamic fish timestamp prompts & AI command recovery (PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)), and ghost marks after clearing (PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)).
- **Quick Commands in Both Suggestion Menus, Command Sender Upgrades, Command Outline, Viewport-Fit Gutters & DEC Handoff**: Surfaces available quick commands in both the inline terminal autosuggest popup and bottom command bar (matching name and body, filling without executing for single-line items, and routing parameterized or multi-line items to the parameter modal or command sender); upgrades the expanded Command Sender with gutter line numbers and active-line highlighting, a per-sender syntax highlighting language selector (defaulting to `Bash`), spring-animated Mode/Pacing/Scope segmented controls, live locale refresh for placeholders and context menus, and a lower `180px` minimum expanded height; adds a toggleable top-right terminal command outline rail/popover powered by the new `oxideterm-terminal-lens` parsing engine; records timestamps on grid writes with selectable precision, preserves physical line numbers across command folding and long-line views, upgrades line numbers to editor-style active/selected highlights, and fits gutters inside the viewport width so horizontal scrolling stays reserved for Long-Line View; adds one-click terminal bottom bar toggle and replaces manual TUI allowlists with DEC alt-screen focus handoff.
- **Keyboard Protocols, Unicode, Graphics & tmux**: Routes Kitty keyboard protocol, CSI-u, and Win32 keys uniformly; expands DEC charset/REP/query support; improves Unicode BiDi, wide-char, and IME alignment; fixes Kitty/Sixel graphics clipping across splits; hardens tmux control mode (per-pane isolation, nested clients, copy-mode recovery, deferred hidden captures, passthrough guards, outer focus restoration PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048), and incremental tmux layout/graphics in casts); fixes split UTF-8/control strings, Unix PTY EOF truncation, Windows ConPTY resize prompt loss, Windows PTY readiness rearming (PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)), and bracketed IPv6/delimiter URL ranges (PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)).
- **Logs, Login Actions, Triggers, Bounded Advanced Regex & Profiles**: Adds a read-only terminal session log browser ([#489](https://github.com/AnalyseDeCircuit/oxideterm/issues/489)); supports matching and reusing previous output captures in SSH login actions and triggers (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)); introduces bounded `fancy-regex` lookaround and backreference support (`oxideterm-user-regex`, linear-first with strict backtrack/input/deadline limits and circuit breaking) for SSH login previous-output matching, desktop terminal search (logical-line mode without auto-refresh), and shared editor Find & Replace (off-UI with atomic rollback) while keeping triggers, live prompts, TOTP, highlights, and semantic coloring strictly linear ([#1061](https://github.com/AnalyseDeCircuit/oxideterm/issues/1061)); searches Quick Commands across all categories with active-category priority; supports custom executables and startup args in local terminal profiles (fixing built-in shells dropping startup args, bypassing shell-integration hooks on command/rc override flags, adding platform-appropriate examples, and refining the form into a responsive 2×2 layout); adds `--name` for custom temporary CLI SSH display names (PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)).
- **Host Monitor, Per-User Sudo Multiplexer, Custom Rail, Port Forwarding, WindTerm Import & Batch Session Management**: Redesigns the Host Monitor panel (flush hairline sections, arch/RTT badges, CPU/RAM sparklines & per-core grid, dual-series network graph, storage/GPU cards, proportional process bars); adds per-host Quick Monitor in the SSH bar (PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)); adds per-user switching with sudo elevation across Tmux, Zellij, and Herdr sessions (with saved-credential revalidation, isolated password prompts, AI login-account scoping, and smooth provider tab sliding; PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079)); groups 12 host tools into Monitor / Ops / Tools with hover-pinning plus true hiding and free custom grouping ([#1074](https://github.com/AnalyseDeCircuit/oxideterm/issues/1074)); polishes the Port Forwarding and Remote Listening Ports tables (fixing stretched badges, card gaps, and rounded clipping while improving column weights, tabular metrics, and responsive wrapping); upgrades the **WindTerm importer** to accept profile directories or `user.sessions` + `user.config` and decrypt saved SSH usernames, passwords, and private-key passphrases (PBKDF2-HMAC-SHA3-512 + AES-256-CBC, supporting both master-password-protected and unprotected profiles while allowing host-only import if unlocked); adds batch editing for saved connections (PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)) and a unified **Disconnect & Remove** action across all live session types.

#### 📁 SFTP, Local File Manager, IDE & Plugin Ecosystem

- **SFTP & Local File Manager**: Converts **SFTP preview size limit** and **Local preview size limit** in **Settings → SFTP → Performance** to `1–512 MB` numeric inputs (default 10 MB); adds drive capacity bars, centered empty-directory states, customizable favorite bookmarks (40 icons + preset swatches and HSV color picker, backward-compatible with existing bookmarks), and a **Recent** section to the Local File Manager sidebar while splitting refresh/bookmark toolbar actions; unifies all regular plain-text previews in Local File Manager onto the selectable read-only editor and prevents multi-digit preview counters from wrapping; removes the fixed `120px` truncation cap on the active breadcrumb directory segment in both Local File Manager and SFTP (relaxing parent segments to `180px`) so long folder names expand naturally across available path-bar width; adds SFTP sidebar sort controls and case-insensitive sorting; fixes archive preview alignment, preserves existing ZIPs on compression failure (PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)), allows retrying damaged ZIP entries (PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050)), limits Extract to supported ZIP files (PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049)), and prevents recursive copies into the source directory (PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)).
- **IDE, Remote File Preview Plugins, Remote Agent & Runbooks**: Enables installed file-preview plugins, built-in image, font specimen (TTF/OTF/WOFF), archive directory (ZIP/TAR/TAR.GZ/TAR.ZST), chunked streaming read-only text/log previews for oversized files, and built-in read-only SQLite workbench handoff across all Remote IDE access modes (Remote Agent, SSH Commands, Shell-IDE, and SFTP), with private temp-directory permissions, certificate-only PEM extraction stripping private keys, and WAL-checked SQLite snapshots ([#1083](https://github.com/AnalyseDeCircuit/oxideterm/discussions/1083)); moves Knowledge Base Runbook execution and collapsible output inline below clicked code blocks; preserves the project search pattern when opening IDE matches (PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)), compacts the Modern IDE tab strip (removing the redundant preview download button from tabs), unifies IDE wallpaper/frosted-glass chrome opacity with the enclosing `tab_canvas_surface`, straddles the IDE file-tree resize hotzone across the seam with flush right-edge scrollbar alignment, fixes tree truncation, and guards against text-painting panics; upgrades Remote Agent to 1.0.1 (protocol 7) with themed update prompts.
- **Plugin Marketplace, Declarative UI 2.0, Previews & Runtime**: Redesigns the marketplace as a responsive two-column card grid with staged upgrades before retiring active helpers, fixes local ZIP installs blocking themselves, and hardens permissions/WASM caching; overhauls **PDF, font, binary, and certificate preview UIs** (adding bidirectional scrolling, pinned toolbars, continuous page slider dragging, trackpad pinch and `Cmd/Ctrl + Scroll` zoom, and an editable `25%–400%` zoom input with `25%` step buttons for PDFs, plus WOFF 1.0 unpacking and Unicode family names for fonts); introduces **Declarative UI 2.0** (structured layouts, menus, overlays, and native charts) alongside plugin active sessions, unified Studio connection forms, full-height declarative workbenches, declarative `dataGrid` controls, and controlled `sshStream` / `sshConnections` host APIs.

#### ⚡ Full-Stack Performance & Memory Optimizations (100+ Improvements)

- **GPUI Rendering, Startup & Media Pipeline**: Moves workspace preparation and interactive local terminal startup off the UI thread; backports bounded text caches, layer replay, and demand-driven frame scheduling while retaining shared dynamic texture uploads; coalesces remote desktop frames with shared atlas buffers, suspends hidden desktop frame delivery, and releases frame textures on shutdown; optimizes shared SIMD pixel transforms and queues whole PCM audio frames off protocol readers.
- **Terminal, Editor, Markdown & Recording**: Lazily allocates blank terminal rows, fast-paths unchanged ASCII scrollback, compacts command/timestamp storage, and releases idle decoder/recording buffers; refreshes Fig completion specs off the input path and ranks history before risk checks; updates editor indexes, syntax highlighting, and wrapped rows incrementally; windows long Markdown code blocks; streams ordered terminal casts with paged playback; reuses tmux decoding buffers and snapshot rows.
- **SFTP, Local Files & Previews**: Indexes large directories, offloads file/diff work, eliminates duplicate conflict-check sorting, shares listings and tree rows, scopes interrupted-transfer recovery, and pages file previews while reusing preview resources.
- **AI Chat, Knowledge Base & MCP**: Updates only dirty transcript rows, lazily renders tool details, streams indexed tool/history deltas, reuses prompt budgets, batches BM25 rebuild reads with per-query snapshots, and reuses MCP server sessions with bounded tool output.
- **Host Ops, Topology, Connections & Settings**: Reuses Topology canvas layouts and culls offscreen cards/wires; streams and bounds remote Host Tools probe outputs across Docker/containers, logs, packages, ports, and services; paginates Kubernetes/container listings, merges systemd/service units by ID with virtualized snapshots and logs, loads Known Hosts on demand with virtualized filtering, caches Session Manager rows/layouts, refreshes only visible tunnel stats, shares profiler/topology samples, shares settings/wallpaper snapshots with zero-copy i18n label borrowing, and virtualizes complete terminal Git change lists.

#### 🛠️ Protocol, Session & Platform Reliability

- **SSH, Serial, Telnet, Mosh / ET & X11**: Upgrades the SSH stack to `russh 0.67.1` and `ssh-key 0.7.0`; honors OpenSSH identities and agent policies across imports and jumps ([#1035](https://github.com/AnalyseDeCircuit/oxideterm/issues/1035)); coordinates wake-from-sleep, route changes, and per-transport reconnects; hardens chunked HTTP Proxy CONNECT handshakes, security-key signing frame bounds, WSL graphics session isolation, and batched terminal broadcast indexing; preflights Serial opens asynchronously and drives Serial/Telnet I/O by readiness with bounded input; keeps Mosh shutdown and ET/Mosh failures independent of queue pressure; bounds X11 forwarding handshake timeouts and hardens framing.
- **File Transfers & Container I/O**: Hardens FTP, SCP, Kermit, Modem, SFTP Console, and `trzsz` workers with bounded retries, cancellation preservation, reduced buffering, and atomic download commits; stages Docker/Pod file writes with size verification before replacement and streams container downloads safely.
- **Keychain, App Lock & Portable Vault**: Moves App Lock persistence off the UI thread and streamlines macOS lock password repainting/secure typing; bounds macOS keychain waits and rolls back incomplete Windows keychain chunks; publishes portable vault mutations atomically and coordinates graceful exit/locked launches; redacts log records before queueing and safely drops oversized lines.
- **Session Lifecycle & Platform Fixes**: Coordinates terminal close, disconnect, and profile deletion lifecycles and cancels delayed terminal triggers on session close; binds AI ACP calls to turns with bounded diagnostics/skill reads; fixes the macOS AccessKit Touch Bar crash on vault window close ([#1032](https://github.com/AnalyseDeCircuit/oxideterm/issues/1032)), hardens BLE notification liveness and ATT chunking, forces `LC_ALL=C` with installed package tracking for Linux `apt` monitoring, trims Windows Host Monitor PowerShell probes under `cmd.exe`'s 8,191-character limit and terminates timed-out Windows local-shell subprocess trees via Job Objects, recovers the Windows system tray, brings macOS externally launched windows to front, fixes PowerShell OSC 7 paths, dropdown wheel scrolling, and failed settings slider rollback.

#### 🌍 Localization & Release Reliability

- **16 Languages & CLDR Plurals**: Adds complete localizations and READMEs for 5 new languages—Russian (`ru`, PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)), Polish (`pl`), Ukrainian (`uk`), Indonesian (`id`), and Turkish (`tr`)—expanding UI coverage from 11 to 16 languages, and migrates 151 plural families to a zero-dependency CLDR cardinal plural engine.
- **Distribution & Safety**: Publishes dual update manifests to GitHub and AtomGit, adds emergency stable release withdrawal and replay protection, clarifies active-session impact on restart/update confirmations, and prioritizes clipboard shortcuts in focused text fields.

#### ⚠️ Upgrade Notes

- **Default Shell Style**: Fresh installations default to **Modern UI**; existing profiles keep their saved choice with a one-time switch prompt and can toggle Classic / Modern anytime in **Settings → Appearance**.
- **Bundled Fonts**: Bundled JetBrains Mono has switched from `JetBrainsMono NFM` to `JetBrainsMono NF`. Meslo is no longer bundled—install it on your system and re-select it if needed.
- **SQLite Preview Plugin**: The official `SQLite Preview` plugin is now capped to `<2.7.0`. Starting in 2.7.0, local and SFTP SQLite previews are handled natively by the built-in read-only workbench, and the old plugin can be safely uninstalled.
- **Settings Consolidation**: Knowledge Base settings have been merged into **Settings → AI**, and the legacy 1.x → 2.0 migration modal has been removed.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: command boundary inference (PR [#1069](https://github.com/AnalyseDeCircuit/oxideterm/pull/1069)), verified command echoes in shell-free command outlines (PR [#1085](https://github.com/AnalyseDeCircuit/oxideterm/pull/1085)), batch connection editing (PR [#1056](https://github.com/AnalyseDeCircuit/oxideterm/pull/1056)), previous-output captures in login actions and triggers (PR [#1042](https://github.com/AnalyseDeCircuit/oxideterm/pull/1042)), command block copy/folding fixes (PR [#1065](https://github.com/AnalyseDeCircuit/oxideterm/pull/1065)), and ghost command mark fix (PR [#1075](https://github.com/AnalyseDeCircuit/oxideterm/pull/1075)).
- @borisxxz: recursive copy guard (PR [#1034](https://github.com/AnalyseDeCircuit/oxideterm/pull/1034)), outer tmux focus restoration (PR [#1048](https://github.com/AnalyseDeCircuit/oxideterm/pull/1048)), ZIP handling fixes (PR [#1049](https://github.com/AnalyseDeCircuit/oxideterm/pull/1049), PR [#1050](https://github.com/AnalyseDeCircuit/oxideterm/pull/1050), PR [#1052](https://github.com/AnalyseDeCircuit/oxideterm/pull/1052)), IDE search match pattern fix (PR [#1051](https://github.com/AnalyseDeCircuit/oxideterm/pull/1051)), and IPv6/delimiter URL range fix (PR [#1053](https://github.com/AnalyseDeCircuit/oxideterm/pull/1053)).
- @rarnu: native macOS window vibrancy and blur strength scaling, unified cross-page frosted-glass opacity budget, cross-platform glass preference gating, per-user sudo multiplexer switching, and SFTP rendered Markdown preview scrolling fix (PR [#1076](https://github.com/AnalyseDeCircuit/oxideterm/pull/1076), PR [#1077](https://github.com/AnalyseDeCircuit/oxideterm/pull/1077), PR [#1078](https://github.com/AnalyseDeCircuit/oxideterm/pull/1078), PR [#1079](https://github.com/AnalyseDeCircuit/oxideterm/pull/1079), PR [#1081](https://github.com/AnalyseDeCircuit/oxideterm/pull/1081)).
- @jim139129: per-host quick monitoring in the SSH bar (PR [#1040](https://github.com/AnalyseDeCircuit/oxideterm/pull/1040)) and contributing doc links fix (PR [#1038](https://github.com/AnalyseDeCircuit/oxideterm/pull/1038)).
- @qud0: Russian (`ru`) UI localization and Russian README (PR [#1036](https://github.com/AnalyseDeCircuit/oxideterm/pull/1036)).
- @Chabuduo66: custom `--name` display name support for temporary `oxideterm ssh` CLI connections (PR [#1033](https://github.com/AnalyseDeCircuit/oxideterm/pull/1033)).
- @allegrox: WGPU non-quad batch depth ordering fix (PR [#1058](https://github.com/AnalyseDeCircuit/oxideterm/pull/1058)).
- @DirType: Windows PTY read-readiness rearming after bounded read batches (PR [#1063](https://github.com/AnalyseDeCircuit/oxideterm/pull/1063)).
- @AnityaLab: dynamic fish timestamp prompt handling and pending AI command recovery (PR [#1066](https://github.com/AnalyseDeCircuit/oxideterm/pull/1066)).

## 2.6.0

#### ✨ Key Highlights

- **Floating sidebars & Zen mode**: Switch between classic pinned sidebars and frosted floating drawers from one title-bar toggle, keep both sides open at once without squeezing the terminal, and return to Zen mode without losing your layout. (PR [#1009](https://github.com/AnalyseDeCircuit/oxideterm/pull/1009))
- **Ordered SSH login actions**: Automate multi-step bastion or interactive logins with literal or regex prompt matching, referenced credentials, and per-step takeover even when prompts repeat. ([#924](https://github.com/AnalyseDeCircuit/oxideterm/issues/924), [#993](https://github.com/AnalyseDeCircuit/oxideterm/issues/993))
- **Encrypted custom HTTP headers for AI providers**: Configure per-provider request headers stored in the local keystore (names only in settings), strictly isolated across providers, subagents, embeddings, and model discovery. ([#1016](https://github.com/AnalyseDeCircuit/oxideterm/issues/1016))
- **Live encoding switch & flexible session logs**: Switch a pane’s encoding from the terminal toolbar **View & Rules** (`⚙`) popover without reconnecting, export buffer snapshots on demand, rotate logs at size limits, and follow active logs with `tail -f`. ([#1004](https://github.com/AnalyseDeCircuit/oxideterm/issues/1004), [#1005](https://github.com/AnalyseDeCircuit/oxideterm/issues/1005), PR [#1003](https://github.com/AnalyseDeCircuit/oxideterm/pull/1003))
- **Self-hosted terminal parser & end-to-end rendering speedup**: Replaced VTE with OxideTerm’s own batched byte parser shared with Mosh (Fernomade), trimmed copies across SSH/PTY ingress, shared scrollback and snapshot rows with sparse cell damage, and reused cached frame rows, shaped text runs, and sorted GPUI glyph batches.

#### 🪟 Workspace, sidebars, and navigation

- **Unified floating sidebar mode & Zen mode**: A single title-bar toggle switches between classic pinned sidebars and frosted-glass floating drawers. In floating mode, left and right toggles sit on their matching title-bar edges (or the outer edges of the tab strip when the window manager owns the title bar), and both sidebars can stay open concurrently without narrowing the terminal. Clicking outside a floating drawer dismisses it while activating the control you clicked, and sidebar preferences, active panels, and Zen mode restore across restarts. (PR [#1009](https://github.com/AnalyseDeCircuit/oxideterm/pull/1009))
- **Light-theme parity, contrast floors & overlay polish**: Replaced hardcoded dark-only colors and mismatched button foregrounds with theme semantic tokens across terminal Git/Project chips, SFTP Diff, Port Forwarding, Host Tools (health panels, process readouts, and topology canvas), File Manager, IDE, and core UI controls. Calibrated dark surface elevation steps, enforced minimum `text_muted`/`text_secondary` contrast across all 33 built-in themes, replaced heavy raw drop shadows with light/dark calibrated overlay shadows, aligned all terminal bottom-bar popovers (Git, Project, Directory, Privilege, View & Rules, Broadcast, Recording) to a consistent offset and popover shell, and refined light-theme background compositing (higher milky-white default card/sidebar opacity, luminous nocturnal daylight tint, automatic soft white veil over dark wallpapers, and accurate theme preview cards).
- **Appearance preview deduplication, segmented controls & visual hierarchy polish**: Removed the duplicate live preview from **Settings → Appearance → Background** so the Appearance page keeps one clean live preview at the top of the scrollable Theme section. Upgraded segmented controls, tabbed switches, and the active Settings navigation item to sunken tracks with opaque elevated active pills that remain legible over wallpapers (with inactive Settings nav icons muted to keep focus on the active section). Strengthened active tab contrast and medium-weight titles across Workspace and IDE tabs (aligning IDE tabs to the top accent bar and `shell_bg` strip separation), softened status pill borders and protocol micro-badges, and refined three-tier heading/body/metadata contrast in the Active Sessions tree and Session Manager.
- **Scrollbars, focus rings, command palette, accessibility & non-intrusive tooltips**: Upgraded custom scrollbars with hover widening/brightening and track click-to-jump while adding visible scrollbars to dropdowns and popovers. Fixed focus-border layout jitter in the session tree, added keyboard focus rings and hover feedback across sliders, radio buttons, segmented tabs, select triggers, and IDE tabs, softened tooltip and font-size HUD corners, updated both workspace and native tooltips to dismiss immediately on click and stay suppressed until the pointer leaves the trigger, and refined the Command Palette with neutral row selection, softer keycap borders, primary-title width protection, `ListBoxOption` accessibility semantics, and hover-isolated scrolling on Web. Wired AccessKit roles, states, and labels across core UI primitives (`icon_button_with_tooltip`, `switch`, tri-state `checkbox`, `confirm_dialog`, `choice_dialog`, `toast`, `segmented_control`), shared toolbar/input/select/slider hubs (with secret-safe `PasswordInput` handling that never exposes password values), and primary chrome (workspace & IDE tab bars, activity/host-tools rails, and Settings navigation).
- **Editor Find/Replace, IDE project search & status bar**: Added focus-aware input borders and the whole-word (`Ab`) toggle to the editor Find/Replace bar; clamped IDE project search popovers to the viewport with scrollable results and case-insensitive match highlighting; and added live cursor `Line / Column` (tabular numerals) and detected language display to the IDE status bar.
- **Security Audit in-app confirmations & detail grid**: Replaced system `window.prompt()` dialogs in Security Audit with an in-app scrollable confirmation dialog (showing a redacted preview before exporting details) and rearranged event details into a scrollable two-column metadata grid.
- **Right-click toolbar customization**: Right-click the left activity bar, right host tools rail, or terminal bottom bar to show or hide individual items (including plugin entries, overflowed tools in **More tools**, and terminal bar controls/status metrics) with per-bar **Reset to default** and a lock guard keeping **Settings** reachable; visibility preferences persist across restarts.
- **Keyboard paging & Windows page-wheel scrolling**: Added focused keyboard paging (`PageUp`/`PageDown`/`Home`/`End`) in Settings and file browsers while respecting text inputs, terminal shortcuts, filtered SFTP views, and expanded trees ([#1014](https://github.com/AnalyseDeCircuit/oxideterm/issues/1014)). Fixed Windows page-wheel scrolling so fractional page detents resolve against the receiving viewport, hand off cleanly at nested scroll boundaries, and keep terminal mouse reports in wheel units ([#1013](https://github.com/AnalyseDeCircuit/oxideterm/issues/1013)).
- **SFTP filtering, preview search & panel focus**: Changing directories in SFTP and the local File Manager resets the active filter while preserving filters on refresh and in the opposite pane, and highlights case-insensitive filename matches without coloring symlink targets ([#1011](https://github.com/AnalyseDeCircuit/oxideterm/issues/1011)). Late SFTP responses no longer steal sidebar focus or show stale destination prompts after switching panels, Find/Replace inputs in SFTP preview and archive command editors no longer lose keystrokes to the enclosing modal, and search shortcuts now work for preview editors opened from the embedded SFTP sidebar.
- **Background session recovery**: Fixed the detached session menu closing immediately or rendering behind other panels. The badge counts only detached terminals, and reopening one restores the original session. (PR [#1008](https://github.com/AnalyseDeCircuit/oxideterm/pull/1008))
- **Session Manager custom drag-and-drop ordering**: Added a persisted **Custom Order** sort option and upper/lower insertion indicators in the Session Manager and sidebar host tree. Drag connections or tunnels onto an item row to insert them before or after that item (switching to Custom Order while preserving other items’ positions), drop onto a group header to move between groups, and drag sibling group headers to reorder groups; unordered items fall back to the previous field sort and order syncs with settings. ([#760](https://github.com/AnalyseDeCircuit/oxideterm/issues/760))
- **Streamlined Knowledge Markdown toolbar**: Reorganized the Knowledge Base Markdown editor toolbar into unified icon controls with compact **Heading**, **List**, and **Insert** dropdown menus (covering headings `H1–H6`, lists, code blocks, images, tables, horizontal rules, and inline/block math) to keep formatting controls uncluttered on narrower panes.

#### 🔐 SSH and FTP

- **Ordered SSH login steps**: Open **Login actions (Expect / Send)** when creating or editing a saved SSH connection to configure up to 32 steps in a dedicated card layout with inline step reordering, deletion, and a segmented Text/Credential editor. Each step waits for literal text or a regular expression and sends non-sensitive text or a referenced credential, with an optional Enter. Configured login actions also apply when Host Tools, port-forward probes, and IDE shells open fresh shell channels (sharing channel selection only within one SSH transport, gating credential-required steps, redacting login echoes in probe diagnostics, and preserving file ownership during shared IDE saves). ([#993](https://github.com/AnalyseDeCircuit/oxideterm/issues/993), PR [#1025](https://github.com/AnalyseDeCircuit/oxideterm/pull/1025))
- **Per-profile remote environment probe toggle**: SSH connection profiles can now opt out of automatic remote environment detection when connecting to restricted or non-standard hosts. (PR [#1023](https://github.com/AnalyseDeCircuit/oxideterm/pull/1023))
- **External `sftp-server` discovery from OpenSSH config**: SFTP elevation now checks OpenSSH `sshd_config` (`Subsystem sftp`) to locate non-standard `sftp-server` paths automatically. (PR [#1021](https://github.com/AnalyseDeCircuit/oxideterm/pull/1021))
- **Prompt disambiguation & local-only credentials**: Matching starts after SSH authentication once the interactive terminal is ready, handles prompts split across packets, and waits for fresh output after each reply so repeated `Password:` prompts can receive separate credentials. Only enabled, password-only elevation credentials for that connection are selectable, and login actions stay local to the device. ([#924](https://github.com/AnalyseDeCircuit/oxideterm/issues/924))
- **Manual takeover & timeouts**: The terminal shows the active step with a configurable timeout of 1–300 seconds (default 30 seconds). Typing, cancelling, timing out, or disconnecting stops the remaining steps, and any post-connect command runs only after the sequence finishes.
- **X11 forwarding on macOS**: SSH connections with X11 forwarding enabled now start XQuartz on demand in the background to avoid opening an extra `xterm` window. If XQuartz fails to start, the SSH terminal remains available.
- **FTP unsaved password prompts & passive modes**: Opening a saved FTP profile without a stored keychain password now pauses with a focused password prompt (including explicit **Use empty password** and **Save password to keychain** toggles) instead of immediately trying an empty login. Added per-profile **Passive mode** selection (**Auto**, **EPSV**, **PASV**); in **Auto** mode, an IPv4 `EPSV` probe rejected with `550` now falls back to `PASV` without replaying data transfers. ([AtomGit #1](https://atomgit.com/AnalyseDeCircuit/oxideterm/issues/1))

#### 🖥️ Terminal emulation, encoding, and logs

- **Command history suggestions**: The list now opens automatically after a 120 ms pause in typing to reduce flicker on short commands. It updates immediately once open, and you can still bring it up instantly with a shortcut.
- **Per-connection terminal type (`TERM`)**: Choose a preset or custom `TERM` for SSH, local/WSL, Telnet, container/Docker and Eternal Terminal profiles. The default remains `xterm-256color`; if you switch `TERM` to the optional `oxideterm` preset, install [oxideterm.terminfo](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/crates/terminal/oxideterm-terminal-engine/terminfo/oxideterm.terminfo) on the remote host first.
- **Live encoding switch & mismatch hints**: UTF-8 sessions suggest alternatives when output appears to use another encoding, and opening **Encoding** inside the bottom terminal toolbar’s **View & Rules** (`⚙`) popover lets you switch the current pane without reconnecting or altering the saved connection. Serial connection forms and the serial control bar also expose encoding selection. Live switching is unavailable in Mosh, ET, the SFTP console, and recording playback. ([#1004](https://github.com/AnalyseDeCircuit/oxideterm/issues/1004))
- **Unified terminal highlighting popover**: Redesigned the in-session **View & Rules → Terminal highlighting** subpage to match the width and compact layout of the Encoding and Terminal mode popovers, replacing nested collapsible sections with direct switches for semantic coloring, command context, and selection matches (with inline reset when overridden), followed by a scrollable rule-set picker and connection actions.
- **Buffer export & rotating log limits**: Export the current terminal buffer to a file even when session logging was off, and configure ongoing logs to either stop at the size limit or roll into a new numbered file. ([#1005](https://github.com/AnalyseDeCircuit/oxideterm/issues/1005))
- **Live log flushing**: Active session logs flush buffered text roughly every 500 ms so `tail -f` works while connected, including trailing lines without a newline. (PR [#1003](https://github.com/AnalyseDeCircuit/oxideterm/pull/1003))
- **Asciicast v3 replay & v2 marker fix**: Added playback support for asciicast v3 recordings (accumulating relative intervals across events and keeping markers and exit status separate) while keeping the built-in recorder on v2 for compatibility, and prevented v2 marker events from leaking into terminal output.

#### 🖥️ Terminal compatibility

- **Live emulation switching**: Set a default mode for any terminal profile except Mosh, including Serial and BLE. Open **View & Rules → Terminal mode** on the bottom toolbar to switch between Auto, xterm (VT420), VT320, VT220, VT100 and VT52 without clearing the screen. A temporary `TERM` override takes effect on reconnect.
- **VT52 through VT420 and xterm**: Added G0–G3 character sets, national replacements, single-byte/UTF-8 switching, double-width and double-height lines, protected cells and selective erase, column insertion and deletion, rectangular editing, status lines and cross-page copying. Fixed stale colors after reversing the screen and inconsistent VT52 parsing across packet boundaries.
- **Keyboard and device reports**: Enter now follows newline mode, and Kitty and Win32 input take precedence over legacy keys. Device replies respect 7/8-bit output selection, key capability queries reflect the active settings, and pixel mouse and size reports agree at fractional scaling.
- **Session-local glyphs and function keys**: Programs can download bitmap glyphs (DRCS) via DECDLD without installing fonts. Each press of a redefined function key (DECUDK) requires confirmation before sending its contents to the originating session. Definitions are excluded from recordings and broadcasts.
- **Clipboard, progress and resume**: Fixed incomplete large clipboard replies over SSH, incorrect PNG success reports and automatic replies interrupting login actions. Improved tab progress indicators, handling of partially displayed scaled text, and local program recovery after closing a pane or restarting OxideTerm.

#### ⚡ Terminal engine and performance

- **Smoother SSH output**: OxideTerm combines redraws for output already in the queue, reducing visible jumps when running commands such as `ls` without waiting for more data to arrive.
- **Self-hosted byte parser**: The terminal engine and Mosh’s state synchronization component (Fernomade) now share OxideTerm’s own batched byte parser while maintaining separate screens, retiring the VTE dependency. Regression tests cover recorded sessions, fragmented UTF-8, long control sequences, and final screen parity.
- **Terminal compatibility checks**: Used `vttest 2.7` to spot-check VT52 identification, device replies, double-width and double-height lines, protected areas, rectangular operations and status lines. See the [control sequence matrix](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/crates/terminal/oxideterm-terminal-engine/CONTROL_SEQUENCES.md) for individual commands and limits.
- **Bounded control sequences**: Caps standard OSC metadata at 1 MiB and OSC 52 clipboard payloads at 128 MiB, discarding oversized sequences in full instead of executing truncated payloads while keeping existing clipboard authorization checks intact.
- **Zero-copy stream ingress & adaptive parsing**: Ordinary terminal output (including Unicode and CSI sequences) is now borrowed without extra copies through modem and `trzsz` filters, skipping unused marker scans and masking control strings lazily. Reuses SSH output buffers and validated UTF-8 across triggers, elevation prompts, and plain-text logs, moves decoding preflight and trigger regexes outside the grid lock, adapts PTY and SSH parser slices to stream load, and schedules bounded per-pane background drains for stream sessions.
- **Shared scrollback, incremental snapshots & sparse damage**: Reads packed history directly with retained Unicode width hints, shares wrapped scrollback segments with accumulated reflow summaries, and batches short Unicode runs alongside batched SGR writes, colored scrollback handoff, skipped redundant erases, and row-indexed Kitty placeholder tracking. Snapshots share unchanged rows, precompute column signatures, reuse logical line mappings, carry sparse cell-level edits across updates, and defer redraws while the session mutex is busy.
- **Cached frame rows, links & GPUI glyph replay**: Terminal views cache links per logical line (skipping unnecessary URL scans), share link and semantic highlight mappings, patch only dirty rows in cached frames, reuse row hints, shaped text runs, and background layers, and snap smooth-scroll offsets to device pixels across fractional display scales so text stays crisp during scrolling. GPUI scene replay now reuses sorted glyph instances for eligible static batches without allocating an extra texture.
- **Keyboard mode stack & scroll-margin fixes**: Fixed Kitty keyboard mode eviction so overflowing entries no longer touch the window title stack, and validated DECSTBM scroll margins before clipping to the last row.

**OxideTerm 2.6.0 benchmark:** each workload processes **16 MiB**, with **1 warm-up and 3 measured runs**. The table reports the median elapsed time and median throughput. Run time: **2026-12-25 18:07:50 UTC**.

| Workload | Median elapsed time (ms) | Median throughput (MiB/s) |
| --- | ---: | ---: |
| Plain text (`plain`) | 49.296 | 324.572 |
| ANSI (`ansi`) | 55.442 | 288.591 |
| Unicode (`unicode`) | 112.208 | 142.592 |
| Long CSI (`long-csi`) | 51.973 | 307.854 |

The chart places these results alongside the previously recorded benchmarks, with 2.6.0 highlighted in deep blue. These measurements cover process-to-PTY throughput, not frame rate or GPU presentation.

![OxideTerm terminal throughput comparison through 2.6.0](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.6.0-comparison.png)

#### 🤖 OxideSens AI and MCP

- **Encrypted per-provider custom HTTP headers**: All HTTP AI providers now support custom request headers with RFC 9110 validation and protection against overriding transport or built-in authentication headers. Settings persist only header names, while values remain masked in the UI (never echoed back) and encrypted in the local keystore (`com.oxideterm.ai.headers`). Headers apply across chat, responses, embeddings, model discovery, and online probes with strict provider isolation when subagents switch providers. ([#1016](https://github.com/AnalyseDeCircuit/oxideterm/issues/1016))
- **Resilient multi-turn agent execution**: Expired connection or terminal references can locate the original target and re-verify access without reusing approvals across targets. Terminal command waits hold subsequent commands until the prior command exits or the prompt returns, omit raw terminal output from timeout errors, pause automation when repeated waits make no progress, and distinguish manual takeover, interrupted tool replies, and save failures. Also lifted micro text sizes in the AI sidebar to follow system UI scaling, compacted the AI model selector footer into a single inset bar (fixing bottom-corner hover bleed), and aligned hover/focus states.

#### 🛡️ Host Tools and Docker

- **Per-host collection controls & bounded retries**: Override each tool’s enabled state and polling interval per host from the sidebar or inherit global defaults. Repeatedly failing checks stop retrying automatically and can be retried individually without blocking other tools. Per-host preferences sync with SSH profiles with independent per-tool merging (preferring the connection’s saved profile over stale cached owners), and AI, MCP, and plugins respect per-host switches (partial MCP profile updates preserve unspecified tool permissions). (PR [#1006](https://github.com/AnalyseDeCircuit/oxideterm/pull/1006))
- **Read-only Docker monitoring with `sudo`**: When the SSH user lacks Docker socket permissions, retry with `sudo` over a dedicated channel limited to reading container lists and resource usage. Passwords are not saved, container management privileges are not granted, and refreshes pause when authorization expires. ([#982](https://github.com/AnalyseDeCircuit/oxideterm/issues/982))

#### ⌨️ Remote Desktop

- **Send Keys menu & custom key combos**: Added a unified **Send Keys** footer menu across RDP, VNC, and SPICE sessions with quick presets (`Ctrl+Alt+Del`, `Ctrl+Shift+Esc`, `Alt+Tab`, `Alt+F4`, `Win+L`, Windows shortcuts, Linux `TTY1–TTY7`, and special keys), an in-popover custom modifier + key combo builder, and a **Release Stuck Keys** action. Keyboard input stays isolated while the menu is open, unsupported protocol keys are disabled with tooltips, and remote focus restores automatically after sending. ([#1017](https://github.com/AnalyseDeCircuit/oxideterm/issues/1017))
- **Modifier presets & custom key mappings**: Added modifier presets (**Passthrough**, **Cmd → Ctrl**, **Swap Cmd ↔ Ctrl**, **Swap Alt ↔ Win**) across RDP, VNC, and SPICE with session > connection > global precedence, plus global custom local-to-remote shortcut mappings. Switch presets per session from **Send Keys → Key Mapping**, choose defaults per connection in the connection form, or manage global presets and custom mapping rules in **Settings → Keybindings → Remote Desktop**.

#### 🐧 Linux and Nix

- **Client-side frames & geometry stability**: Main and detached Linux windows now render themed rounded borders, shadows, and resize handles. Fixed window size and position drift across restores and title-bar mode switches on X11 and Wayland. ([#1007](https://github.com/AnalyseDeCircuit/oxideterm/issues/1007))
- **Nix packaging**: The Nix dev shell and package build now track the repository’s pinned Rust toolchain and include missing dependencies such as SQLite. (PR [#1002](https://github.com/AnalyseDeCircuit/oxideterm/pull/1002))

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: Pinned/floating sidebars and Zen mode, background session recovery, per-host collection controls, and SSH login-action support for Host Tools and IDE shells (PR [#1009](https://github.com/AnalyseDeCircuit/oxideterm/pull/1009), PR [#1008](https://github.com/AnalyseDeCircuit/oxideterm/pull/1008), PR [#1006](https://github.com/AnalyseDeCircuit/oxideterm/pull/1006), PR [#1025](https://github.com/AnalyseDeCircuit/oxideterm/pull/1025)).
- @closehandle: Per-profile toggle to disable remote environment detection on SSH connections (PR [#1023](https://github.com/AnalyseDeCircuit/oxideterm/pull/1023)).
- @TrustAsia: Periodic flushing for active session logs (PR [#1003](https://github.com/AnalyseDeCircuit/oxideterm/pull/1003)).
- @Ecamika: NixOS dev shell toolchain pinning, missing package dependencies, and OpenSSH `sshd_config` discovery for external `sftp-server` paths (PR [#1002](https://github.com/AnalyseDeCircuit/oxideterm/pull/1002), PR [#1021](https://github.com/AnalyseDeCircuit/oxideterm/pull/1021)).

Special thanks as well to @hotime for the Linux window-geometry reproducer, reference patch, and desktop testing ([#1007](https://github.com/AnalyseDeCircuit/oxideterm/issues/1007)).

## 2.5.7

#### ✨ Key Highlights

- **Edit remote files directly**: Open a file in the built-in editor or an external app, upload changes on save, and review conflicts if the remote copy has changed.
- **Elevate one pane and edit permissions in bulk**: Use `sudo` to browse restricted directories in a single SFTP pane, or update POSIX permissions on multiple files at once.
- **Spend less time waiting for directories**: SFTP reuses browsing channels, shows recent listings from cache, and starts new navigation without waiting for the previous directory to finish loading.
- **Batch terminal output**: The new terminal engine reuses line boundaries and character widths to reduce repeated work on mixed-width text, colored logs, and frequent screen updates.
- **Review commands before approving**: Built-in AI and external MCP approvals show pending terminal input and whether Enter will be sent.

#### 📂 SFTP editing and permissions

- **Choose an editor**: Right-click a file in the sidebar or dual-pane browser and choose **Edit** to skip the preview. Configure a default editor, launch arguments, and file extensions in SFTP settings. Extension matches take precedence, and **Open with External Editor** lets you choose an app for a single edit. ([#929](https://github.com/AnalyseDeCircuit/oxideterm/issues/929))
- **Upload on save**: External editing defaults to automatic uploads. You can pause uploads or sync manually. If the remote file changes while you edit, the default policy asks whether to overwrite it, reload it, or keep your local copy and pause uploads.
- **Elevate with sudo**: Choose a target user from the pane menu or permission-denied prompt. Use passwordless sudo, enter a password, or reuse a saved elevation credential. The host must allow sudo to run a standalone `sftp-server` without a TTY. Hosts limited to `internal-sftp` or enforcing `requiretty` are not supported. ([#983](https://github.com/AnalyseDeCircuit/oxideterm/issues/983))
- **Keep elevation local**: A status strip shows the elevated account and lets you exit. Other panes, the console, AI, MCP, and plugins do not inherit elevation. Reconnecting requires fresh authorization. Elevated transfers use SFTP only, with no SCP or tar fallback.
- **Edit permissions**: Right-click one or more items in the sidebar, dual-pane browser, or directory tree. Checkboxes and octal input stay in sync, and you can change only selected bits across files. SetUID, SetGID, and Sticky bits are supported. Unknown permissions no longer appear as `000`. ([#986](https://github.com/AnalyseDeCircuit/oxideterm/issues/986))

#### ⚡ SFTP browsing and transfers

- **Channel reuse**: Directory navigation, tree expansion, and path completion reuse the browsing channel. Transfers still follow the connection’s configured policy. Directories with many symlinks now use up to eight concurrent target lookups.
- **Rapid navigation**: A new request can start immediately. The previous request stops reading after its current reply and closes its directory handle. The list stays visible, with a loading indicator in the footer only after 150 ms.
- **Revisit recent directories**: Each pane caches up to eight directories for 30 seconds, with a combined limit of 4,096 entries and a 2 MiB data budget. Caches are isolated by session. Previous and cached listings remain read-only until the server confirms the new listing.
- **Large files and batches**: Subsequent files on the same SSH connection can reuse recent transfer windows, tracked separately for uploads and downloads. Out-of-order data now counts toward the download buffer budget. Upload buffers respect negotiated write limits, and directory downloads no longer calculate latency percentiles for every chunk.
- **Timeouts and cancellation**: Timeouts now cover waits for data, queue capacity, and final write acknowledgments. Cancellation interrupts transfer and rate-limit waits without disconnecting the shared SSH connection.
- **Download conflicts**: Conflict checks now inspect the local filesystem instead of relying on the visible list. **Keep Both** rechecks the new filename. If another program creates the target before the download starts, SFTP and SCP prompt again. ([#994](https://github.com/AnalyseDeCircuit/oxideterm/issues/994))
- **SFTP access guide**: The user guide explains how to control the panel globally or per connection, and why remote shell integration may still use SFTP in the background when the panel stays closed. (PR [#998](https://github.com/AnalyseDeCircuit/oxideterm/pull/998))

#### 🔐 SSH, FTP, and FTPS

- **Batch SSH logins**: Connections that share a TOTP credential now queue before authentication. Waiting for a fresh code no longer counts against the interactive prompt timeout. **Prevent code reuse** is on by default and can be changed per credential. (PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000))
- **Connection Manager**: Renamed Session Manager to Connection Manager. Manage saved connections under **Connections** in the sidebar and see running sessions under **Active Sessions**.
- **SSH system icons**: With automatic detection enabled, saved connections and active sessions now show the same OS icon once OxideTerm identifies the remote system. OxideTerm remembers the result locally and leaves manually selected icons unchanged.
- **FTPS login compatibility**: Fixed `530` errors on servers that require login before data channel protection is negotiated. Explicit FTPS still verifies the certificate and hostname before sending credentials and stops if the server refuses encrypted data transfers.
- **FTP connection diagnostics**: Initial connections, directory reconnects, and new transfer connections now distinguish negotiation failures before login, login failures, and setup failures after login, even when the server returns `530` for all three.
- **Saved FTP passwords**: If OxideTerm cannot read a saved credential or its reference has changed, it asks you to re-enter the password before connecting instead of trying a blank password. Intentionally empty passwords still work.

#### 🖥️ Terminal engine and performance

- **One terminal engine**: Local PTYs, SSH, serial, Telnet, Mosh, ET, and tmux now share `oxideterm-terminal-engine`. OxideTerm maintains the Alacritty-derived screen and history code and handles ANSI commands in the engine. VTE still parses the byte stream.
- **Screen and history updates**: Parsing, screen writes, and history storage reuse validated UTF-8, line boundaries, and column widths. Mixed-width lines reuse runs of double-width characters, with SIMD acceleration on supported ARM64 and x86-64 processors.
- **Colored logs and inline graphics**: Batched common color and style sequences and reduced duplicate OSC parsing between shell integration and the terminal. Synchronized updates preserve text and graphics order with fewer temporary copies. Large OSC buffers are released after use.
- **Terminal images**: Kitty images are decoded as chunks arrive and displayed after the final chunk, reducing temporary copies for large images.
- **Cursor movement and blinking**: The cursor now draws independently of text layout. Blinking alone no longer rebuilds the terminal view, and moving the cursor reuses the layout of unchanged rows.
- **Selection, search, and link hover**: Dragging a selection, stepping through matches, or hovering over a link updates the affected highlights and reuses drawing commands for unchanged rows. Search also reuses position mappings for long lines and folded regions.
- **Busy and idle sessions**: During sustained output, the focused pane gets priority when retrying screen updates. Idle sessions release unused reader resources. Fixed a missing final frame at the end of recording playback.

**OxideTerm 2.5.7 plain-text benchmark:** the `plain` workload processes **16 MiB**, with **1 warm-up and 3 measured runs**. The table reports the median elapsed time and median throughput. Run time: **2026-12-22 15:55:05 UTC**.

| Workload | Median elapsed time (ms) | Median throughput (MiB/s) |
| --- | ---: | ---: |
| Plain text (`plain`) | 53.740 | 297.729 |

The chart places this `plain` result alongside the previously recorded benchmarks, with 2.5.7 highlighted in deep blue. These measurements cover process-to-PTY throughput, not frame rate or GPU presentation.

![OxideTerm plain text terminal throughput comparison through 2.5.7](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.5.7-comparison.png)

#### ⌨️ Terminal input and shortcuts

- **Shortcut priority**: Choose **Terminal first** in **Settings → Keybindings** to use `Ctrl+W` in Bash to delete the previous word instead of closing the tab. **App first** remains the default. Choose **Custom** to decide which `Ctrl + letter` shortcuts go to the terminal when it has focus. ([#991](https://github.com/AnalyseDeCircuit/oxideterm/issues/991))
- **Shift+Enter**: Added xterm `modifyOtherKeys` support and corrected the Kitty keyboard encoding so applications using these protocols can distinguish `Shift+Enter` from Enter. Legacy input stays unchanged when neither protocol is enabled. ([#991](https://github.com/AnalyseDeCircuit/oxideterm/issues/991))
- **Windows paste**: **Paste with Ctrl+V** now shares its binding with the shortcut settings, including conflict detection and support for `Win+V` clipboard history. Free Type Mode respects custom bindings. Turning off the option leaves `Ctrl+Shift+V` and `Shift+Insert` available by default. ([#1001](https://github.com/AnalyseDeCircuit/oxideterm/issues/1001))
- **Command suggestions and history**: Turning off **Read Local Shell History** now excludes local shell history from both terminal suggestions and the bottom command bar. Commands entered in the current session remain available.
- **Command sender**: Hide the input row without hiding the bottom command bar. The toolbar toggle and **Show Command Sender** setting stay in sync across restarts. ([#926](https://github.com/AnalyseDeCircuit/oxideterm/issues/926))

#### 🛡️ Host Tools, AI, and MCP

- **Per-provider AI proxies**: Each provider can follow the app’s network settings, connect directly, or use a system, shared, or custom proxy. Custom proxies support HTTP, HTTPS, SOCKS5, and authentication. Passwords stay in the credential store, and matching configurations reuse connections without changing how other requests are routed.
- **Background MCP connections**: Set `background: true` on `nodes_connect` and use the returned `operation_ref` to check progress or cancel a pending connection. Cancellation leaves shared connections in use by terminals, SFTP, or port forwarding intact. (PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000))
- **Per-connection Host Tools**: The new **Enable Host Tools** switch defaults to on. Turning it off disables host monitoring, snapshots, and management tools for that connection, including Host Tools requests from AI, MCP, and plugins. Hidden monitoring panels stop their page-specific sampling, and repeated failures trigger longer retry intervals.
- **Approval previews**: Built-in AI tool cards show pending commands even when arguments are collapsed. **View Details** expands the current external MCP request. Terminal previews distinguish control keys and an appended Enter. Fixed mouse-wheel scrolling in floating approvals so you can read long commands without dragging the scrollbar. ([#996](https://github.com/AnalyseDeCircuit/oxideterm/issues/996))
- **Tool limits and continuation**: Separate messages explain when a run hits the round limit or requests too many calls in one round. Completed tool calls and their matching results carry over after a round limit, transient streaming error, or cancellation. The maximum round setting can now exceed 30; the default remains 25. ([#995](https://github.com/AnalyseDeCircuit/oxideterm/issues/995))
- **Nested scrolling in AI settings**: In **Provider Settings** and **Model context capacity (advanced)**, the list under the pointer scrolls first. The surrounding page takes over at the boundary instead of moving at the same time.

#### 🛠️ Desktop compatibility

- **Windows**: Fixed a taskbar icon that could stay unchanged after the system tray icon had already switched.
- **Ubuntu**: Fixed missing Dock highlighting for the focused window on first launch under X11 and XWayland.
- **Nix**: Fixed a build failure caused by a source hash that did not match the locked `russh` revision. (PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000))

#### 👥 Contributors

Special thanks to:

- @TrustAsia: Documented SFTP panel settings and background access when opening SSH connections (PR [#998](https://github.com/AnalyseDeCircuit/oxideterm/pull/998)).
- @BilityLeu: Improved batch SSH logins with shared TOTP credentials and added cancellable background connections for MCP (PR [#1000](https://github.com/AnalyseDeCircuit/oxideterm/pull/1000)).

## 2.5.6

#### ✨ Key Highlights

- **Streamlined chrome, cascading menus & Quick Commands**: Converged the terminal command bar (including Git, CWD, and Project popovers), SFTP toolbars, tab titles, and 2-level right-click menus, and rebuilt Quick Commands into a compact launcher drawer with 28 built-in ops commands.
- **27 app icons & full-bleed Windows icons**: Added 15 dark, styled, and special-edition app icons organized into 4 groups in Appearance settings, plus full-bleed 32-bit Windows icons with DPI-aware big/small handles.
- **Actionable SSH failure diagnostics**: Identifies the failing jump hop and transport/auth/PTY stage with redacted diagnostic reports and one-off keyboard-interactive (2FA) retries.
- **GPUI 0.3.0 / WGPU 31.0.1 & lower idle overhead**: Migrated the rendering stack, replaced background polling with event-driven updates, localized UI repaints across panes and toolbars, and eliminated nested frosted-glass blur passes.
- **Zero-footprint log Off mode & transfer hardening**: Added **Off / Standard / Debug** diagnostics logging with zero disk writes in **Off** mode, bounded SFTP RPC timeouts with `uid/gid` preservation, and per-credential TOTP replay serialization.

#### 🎨 Interface refinement & ergonomics

- **Terminal command bar & popovers**: Consolidated secondary controls into a single **View & Rules** popover with in-popover Highlight Rules switching, merged the active broadcast pill into one clickable button, removed duplicate recording controls and decorative local/remote indicators, exposed Long-Line View exit only while active, and removed the top accent border on compact sender focus. Redesigned the Git popover with one-click header **Fetch / Pull / Push** actions and 3 tabs (**Changes / Branches / More**, hiding the commit composer on clean worktrees and warning-tinting destructive actions); updated the CWD popover to compact single-line rows with single-click browsing, `←`/`→` navigation, search-safe sorting, and non-overlapping chip tooltips.
- **Streamlined SFTP sidebar & dual-pane headers**: Reduced the embedded SFTP sidebar header from 12–13 wrapped icons to 5 icons on two non-wrapping rows with a unified pane action menu (including single-layer in-popover bookmarks and an active corner indicator for terminal follow / server pin). Reduced dual-pane SFTP headers to 3 local and 4 remote icons, moved **Up** left of the path bar, enabled single-click path editing on the breadcrumb trailing space, fixed the local root `/` icon, and surfaced synchronized browsing only while enabled.
- **Shorter tabs & cascading right-click menus**: Dropped redundant type prefixes from SFTP, IDE, and Port Forwards tabs (keeping full type-qualified hover tooltips), unified Simplified Chinese `SFTP` labeling, and refined tab font size (13px) and horizontal padding. Grouped both the tab context menu (18 items → 7) and terminal context menu (18–22 items → 9) into clean 2-level cascading submenus with edge-flipping placement.
- **15 new app icons & grouped picker**: Expanded App Icon choices to 27 variants—adding 9 dark/styled designs (Obsidian Oxide, Stealth Mono, Dark Verdigris, Brushed Titanium, CRT Phosphor, Amber CRT, Cyber Synth, Pixel 8-Bit, Terminal Window) and 6 special editions (Solar Eclipse, Mechanical Keycap, LED Dot Matrix, Neon Glass Tube, Aperture, Gold PCB Via)—grouped under **Light / Solid / Dark & Styled / Special Editions**, and aligned the `.oxide` document icon with the main brand mark.
- **Quick Commands, Settings & connection form polish**: Rebuilt Quick Commands as a compact 2-line categorized launcher drawer with monospace command text and 28 built-in system, network, disk, and Docker commands; switched Settings sub-page switchers to full-width underline tabs; distinguished **Not Installed / Disabled / Unavailable / Ready** states for RDP, VNC, and SPICE plugins in connection forms with direct install/enable actions; fixed inflated sidebar minimum widths on 4K/ultrawide displays; refreshed GPUI toast borders and surfaces for consistent readability.

#### 🔗 SSH diagnostics, SFTP & authentication

- **SSH failure diagnostics & guided recovery**: Classifies network, handshake, host-key, authentication, private-key, agent, PTY, and shell failures, pinpoints the failing hop in multi-hop jump chains, offers targeted recovery actions (edit connection, pick key, adjust algorithms, edit hop, or run a one-off keyboard-interactive retry without altering saved auth settings), and copies an allowlist-redacted report free of raw logs or credentials. Unified keyboard-interactive auth wording across connection forms.
- **SFTP timeouts & ownership preservation**: Added explicit timeouts for SFTP channel open, subsystem startup, metadata (`stat`/`symlink_stat`), and directory RPCs so half-open dead SSH links return clear errors instead of hanging indefinitely. Regular remote file saves now preserve `uid/gid` on a best-effort basis with `chown` applied before `chmod` so `setuid`/`setgid` bits survive saves, gracefully falling back to permission-only updates on restricted servers.
- **Concurrent TOTP anti-replay waiting**: Serializes TOTP code consumption per `totp_credential_id` so concurrent logins to the same bastion wait cleanly for the next time-step (with cancellation support) instead of failing with replayed codes.

#### ⚡ Rendering engine, performance & platform

- **Zed GPUI 0.3.0 & WGPU 31.0.1 migration**: Migrated the vendored UI stack to Zed GPUI 0.3.0 and WGPU 31.0.1 with OxideTerm patches, invalidated stale DPI-scaled glyph caches, rejected failed GPU texture uploads cleanly, honored synchronous XIM commit flags for combined X11 text input, and streamed desktop HTTP asset responses.
- **Terminal scheduling & frosted-glass GPU reduction**: Coalesced SSH terminal wakeups, scheduled background parsing by pane visibility, reclaimed hidden view caches, moved scrollback search matching off the UI thread, and prioritized focused panes under split contention. Kept the sticky AI prompt header solidly opaque with no nested `backdrop_blur` (exempted from sidebar tint clamping so scrolled text never bleeds through) and consolidated the bottom command bar + sender into a single blur pass.
- **Idle wakeup reduction & on-demand sampling**: Replaced periodic polling with file notifications for settings/connections and window/focus events for plugin overlays, and slowed idle Git/project checks until commands finish. Hidden latency indicators no longer probe (concurrent samples share one request while health checks still probe fresh), and hiding or locking the window pauses recording timer/playback updates until you return.
- **Localized workspace & terminal updates**: Reused Active Sessions lists per refresh and shared common terminal preferences across batch pane updates; localized compact command-sender typing updates and collected quick-command broadcast targets in a single pass; shared compiled trigger regexes across sessions (with compilation error reporting); indexed text fragments during cross-paragraph drag-selection; and scoped plugin toolbar updates and translated labels per pane.
- **Windows icons, metadata & package managers**: Re-exported `icon.ico` and all 27 variant `.ico` files as 100% full-bleed 32-bit RGBA icons (16–256px, removing macOS outer padding and legacy 8-bit small-size halos) with separate DPI-sized `SM_CXICON` (big) and `SM_CXSMICON` (small/tray) Win32 handles; embedded verified Windows product version metadata in release executables; updated all 11 README translations with official Homebrew Cask (`brew install --cask oxideterm`) and Windows Winget (`winget install AnalyseDeCircuit.OxideTerm`) commands.

#### 🛠️ Diagnostics privacy & reliability fixes

- **Three-mode diagnostics logging (`Off / Standard / Debug`)**: Replaced the boolean debug-logging toggle in **Settings → Help** with an **Off / Standard / Debug** dropdown while keeping backward compatibility with `diagnostics.debugLogging`. In **Off** mode, OxideTerm creates no runtime or crash log files, skips starting the background non-blocking log queue, clears the in-memory flight recorder, and skips snapshot dumps on **Open Logs**, activating lazily if re-enabled mid-session.
- **Plugin compatibility messages**: When a plugin’s version requirement isn’t met, the message now shows the running OxideTerm version rather than the version of the plugin manager’s UI component.
- **Windows startup on mixed-DPI displays**: Fixed a crash when restoring a window that filled the width or height of a monitor’s work area at fractional scaling while preserving valid negative coordinates on secondary monitors. ([#990](https://github.com/AnalyseDeCircuit/oxideterm/issues/990))
- **Debian / Ubuntu installation**: Updated READMEs and release notes to use `sudo apt install ./OxideTerm_*_linux_*.deb` so APT resolves missing dependencies in one step (run `sudo apt --fix-broken install` if a prior install left the package unconfigured). ([#989](https://github.com/AnalyseDeCircuit/oxideterm/issues/989))
- **AI prompt tracking & Help settings reliability**: Prevented AI command prompt tracking from deadlocking on common prompts or full scrollback buffers, persisted draft AI safety mode choices before the first conversation is created, and moved external Help URL/path launches off the UI thread so Windows `ShellExecuteW` cannot pump a nested message loop during input dispatch. ([#987](https://github.com/AnalyseDeCircuit/oxideterm/issues/987))

## 2.5.5

#### ✨ Key Highlights

- **Native Windows X11 forwarding**: Loopback X11 with SECURITY negotiation (no `xauth`), optional managed VcXsrv plugin, and auto-discovery for system VcXsrv / Xming.
- **Live-switchable Linux system titlebars**: Toggle between OxideTerm's custom titlebar and native desktop window decorations on the fly without restarting.
- **Unified floating approval bar**: Approve or deny live AI tool runs and external Public MCP requests in place with a scrollable preview from the bottom-right corner.
- **One-step terminal duplication**: Duplicate the active SSH, Local, or WSL terminal (`Cmd/Ctrl+Shift+N`) while keeping its current working directory.
- **High-impact reliability fixes**: Eliminated Windows large-selection context-menu freezes, Linux automount file-manager stalls, empty Unix FTP root listings, and WSL directory jumps.

#### 🖥️ Windows, Linux & platform experience

- **Native Windows X11 forwarding**: Added native X11 forwarding on Windows over loopback with X11 SECURITY negotiation (no local `xauth` required), an optional managed VcXsrv runtime plugin shared across SSH sessions on x64 and ARM64, automatic discovery and launch of system-installed VcXsrv / Xming, and live X11 runtime status with plugin setup actions in the connection form.
- **Linux system titlebar**: Added a **Use system titlebar** option under Appearance on Linux with live switching between OxideTerm's custom titlebar and native desktop window decorations without restarting. ([#977](https://github.com/AnalyseDeCircuit/oxideterm/issues/977))
- **Linux DEB launcher icons**: Aligned packaged icons with the desktop ID, refreshed the icon cache on install, and added a theme-aware `/usr/share/pixmaps` fallback for Qt and dock launchers. ([#978](https://github.com/AnalyseDeCircuit/oxideterm/issues/978))
- **WSL terminal directories in File Manager**: Opening a WSL terminal directory in the file manager now resolves the active distribution, maps standard drive mounts to Windows paths, and preserves UNC share roots in breadcrumbs and parent navigation. ([#980](https://github.com/AnalyseDeCircuit/oxideterm/issues/980))
- **Custom Git Bash discovery on Windows**: Detects custom Git for Windows installs via registry, `PATH`, and standard install roots without mistaking unrelated Bash shells for Git Bash. (PR [#971](https://github.com/AnalyseDeCircuit/oxideterm/pull/971))
- **Windows CLI `--cwd` paths**: Simplified canonicalized working directories with `dunce` so `oxideterm terminal --cwd` no longer passes verbatim `\\?\` prefixes into `cmd.exe`, PowerShell, or default shell prompts. ([#985](https://github.com/AnalyseDeCircuit/oxideterm/issues/985))

#### ⌨️ Terminal & workspace

- **Duplicate active terminal**: Added a configurable shortcut (`Cmd+Shift+N` / `Ctrl+Shift+N`) and tab context menu action to duplicate the current SSH, Local, or WSL terminal while preserving its working directory. ([#972](https://github.com/AnalyseDeCircuit/oxideterm/issues/972))
- **Context menu responsiveness & Windows clipboard**: Fixed a UI freeze when opening the terminal context menu with large or folded selections by checking Free-Type guards before extracting scrollback, and streamlined Windows clipboard UTF-16/CRLF encoding to avoid multiple full-buffer copies.
- **Frosted glass controls & background loading**: Separated frosted glass blur strength from background opacity (skipping blur at zero strength) and streamed PNG and JPEG background posters with bounded memory buffers.
- **Kermit settings & command palette**: Moved Kermit transfer options out of the SSH right-click menu into persistent **Settings → Terminal → Transfer** preferences alongside XMODEM, and added manual Kermit upload/receive actions to the Command Palette for active SSH and serial panes.
- **Password visibility buttons**: Centered the password reveal eye icon across connection forms and saved-password fields across compact, comfortable, and spacious UI densities.

#### 🤖 AI assistant & MCP

- **Unified floating approval bar**: Live AI tool approvals now stay directly actionable (**Deny / Allow once**) with a scrollable preview instead of requiring a switch back to the AI panel for long or multiline commands. External Public MCP pending actions now appear in the same bottom-right floating bar with direct **Approve / Reject** buttons and quick navigation to MCP settings, hiding automatically when the MCP settings page is already open.
- **Older MCP HTTP gateways**: Negotiates supported legacy MCP protocol versions when older HTTP gateways return method-not-found during initialization. (PR [#970](https://github.com/AnalyseDeCircuit/oxideterm/pull/970))

#### 🔗 SSH, forwarding, files & cloud sync

- **Single-hop SSH host key preflight**: Direct (non-jump) connections opened from the session tree now preflight unknown host keys and show the trust dialog instead of failing immediately at transport start. (PR [#976](https://github.com/AnalyseDeCircuit/oxideterm/pull/976))
- **Remote listening port ownership & instant baseline**: Distinguished OxideTerm's own remote forwards, other SSH tunnels, and remote services with dedicated filter chips ([#975](https://github.com/AnalyseDeCircuit/oxideterm/issues/975)), and surfaced remote port detection on the first sample without waiting for a later poll. (PR [#974](https://github.com/AnalyseDeCircuit/oxideterm/pull/974))
- **FTP root directory listing**: Fixed empty root listings on Unix FTP servers by supporting RFC 3659 `OS.unix=symlink` / `slink:` facts, 5-digit `UNIX.mode`, POSIX ACL markers (`+`/`.`/`@`), and `CWD` + bare `MLSD`/`LIST` fallback.
- **Non-blocking local file loading on Linux**: Avoided probing Linux automount paths during capacity checks and moved drive discovery and local directory reads off the UI thread so unresponsive mounts no longer stall the file manager or SFTP pane. ([#981](https://github.com/AnalyseDeCircuit/oxideterm/issues/981))
- **Cloud Sync export review**: Lists unselected SSH connections that own forwarding rules and asks for explicit confirmation before omitting orphaned rules during local export.
- **Host Tools container probing**: Failed automatic container probes on hosts without a container engine now stay silent and stop retrying on every lifecycle tick until manually refreshed or the session reconnects; closing, reconnecting, switching hosts, or disabling container monitoring resets container state and discards stale in-flight captures. (PR [#984](https://github.com/AnalyseDeCircuit/oxideterm/pull/984))
- **Plugin authorization & recording compatibility**: Scoped plugin device-authorization progress reports to the requesting process and normalized legacy recorded grid heights during replay.

#### 👥 Contributors

Thank you to the contributors to this release:

- @samchaolau: Immediate remote port detection baseline and single-hop SSH host key preflight (PR [#974](https://github.com/AnalyseDeCircuit/oxideterm/pull/974), PR [#976](https://github.com/AnalyseDeCircuit/oxideterm/pull/976)).
- @sichunqin: Legacy MCP HTTP gateway negotiation and custom Git Bash discovery on Windows (PR [#970](https://github.com/AnalyseDeCircuit/oxideterm/pull/970), PR [#971](https://github.com/AnalyseDeCircuit/oxideterm/pull/971)).
- @moro-s: Quiet one-shot container discovery failures and session-scoped container state resets in Host Tools (PR [#984](https://github.com/AnalyseDeCircuit/oxideterm/pull/984)).

## 2.5.4

OxideTerm 2.5.4 lets you keep two independent tab groups side by side. Watch production logs on the left while switching between test hosts on the right. Resizing terminals with long scrollback now takes less work, and multiple sessions share more resources.

#### 🗂️ Workspace and sessions

- **Independent tab groups**: Choose **Move to Other Tab Group** from a tab’s context menu. Each side has its own tab strip and active tab, and each tab still supports split panes. Moving a tab keeps its session connected. OxideTerm remembers the divider position. (PR [#955](https://github.com/AnalyseDeCircuit/oxideterm/pull/955))
- **Swappable sidebars**: Choose **Swap Sidebar Positions** from the sidebar context menu to move Sessions and Host Tools to opposite sides. The selected host, panel state and active monitoring stay in place, and the layout persists across launches. (PR [#953](https://github.com/AnalyseDeCircuit/oxideterm/pull/953))
- **Closing the last pane**: The Close Pane shortcut now closes the tab when only one pane remains, with the same close checks as the pane header button. (PR [#967](https://github.com/AnalyseDeCircuit/oxideterm/pull/967))
- **Pinyin search**: Search Chinese host names in Session Manager and the command palette using full pinyin or initials. For example, both `shanghai` and `sh` match 上海.
- **Sidebar scrolling**: Fixed a conflict between the left sidebar’s vertical scrollbar and the resize handle.

#### ⌨️ Reading and copying terminal output

- **Long-Line View**: Turn on **Long-Line View** from the terminal menu or command palette to scroll wide tables and log lines horizontally without changing the remote terminal width. The view pauses on the alternate screen or while an application tracks the mouse.
- **Select All and Copy All**: Both actions cover the visible screen and retained scrollback. Use the context menu or assign shortcuts. Copy All preserves the selection and scroll position, with a 32 MiB limit per clipboard extraction. (PR [#954](https://github.com/AnalyseDeCircuit/oxideterm/pull/954))
- **Copy a command with its output**: The copy button on a command block still copies just the output. Open its menu to copy the command alone or include it with its output in a bug report.
- **Mouse selection priority**: The default **Application first** mode uses `Shift`+drag for selection. With **Terminal first**, drag to select and hold `Alt` (`Option` on macOS) to interact with the application. **Require Shift to Select Text** takes precedence. (PR [#956](https://github.com/AnalyseDeCircuit/oxideterm/pull/956))

#### ⚡ Terminal performance and memory

- **Resizing with long scrollback**: When you resize a split, change the window width or adjust the font size, the terminal calculates wrapping changes by page. Unread pages can skip intermediate widths instead of rebuilding the entire history at each step.
- **Unicode output**: Reduced repeated checks for character boundaries and expanded batch processing for CJK and other Unicode text. The terminal can keep processing output in batches while you scroll back or select text.
- **Input under heavy output**: Local and SSH terminals now make room for keystrokes and `Ctrl+C` between batches of output. Mode-dependent operations such as paste still respect the order of preceding terminal updates.
- **Opening the first terminal**: With automatic CJK font selection, the bundled Maple Mono fallback loads only when needed. On macOS, registering a font also avoids an extra copy of its data.
- **Memory across sessions**: Panes share compiled rules for built-in semantic highlighting. Each local terminal read-ahead buffer starts at 8 KiB and grows to 64 KiB only when full, reducing allocations for idle sessions.
- **High-resolution backgrounds**: Static backgrounds can release their CPU pixel buffers after a successful GPU upload. Settings previews load images only when visible, and repeated updates within a frame no longer keep waking the animation decoder.
- **Performance overlay**: Renamed the input metric to **Input → Next Frame**. It measures the time to the next frame rather than treating unrelated background output as a command echo.

#### 📁 File transfers and serial sessions

- **Native Kermit**: Added Kermit upload and receive actions to the terminal menu. Choose binary, UTF-8 or Latin-1 text, include subfolders, and rename, skip or replace conflicting files.
- **Resuming and streaming**: Kermit negotiates long packets and sliding windows with compatible peers. SSH sessions can also use streaming. Binary transfers can request a resume, with file identity and offset checks on receipt.
- **U-Boot `loadb`**: When OxideTerm detects the receive prompt, choose a single file to send. Packet length follows the peer’s capabilities, serial timeouts account for the baud rate, and `Ctrl+C` cancels the transfer.
- **ZMODEM and trzsz**: Fixed `sz` stalls after Unicode output, missed handshakes split across reads and cancellation during negotiation. Transfers now preserve the following shell prompt and avoid competing with trzsz for the same stream.
- **SFTP directory pairs**: Edit both paths and the synchronized browsing option on a bookmark. Hover to preview the paths, update an existing pair instead of adding a duplicate, and repair missing local directories.

#### 🔗 SSH reconnects, forwarding and CLI

- **SSH connection progress**: Progress and errors now appear as soon as key loading or a pre-connect command starts. Fixed a case where Sessions kept showing a spinner after SSH had reconnected. (PR [#964](https://github.com/AnalyseDeCircuit/oxideterm/pull/964))
- **Reopening a saved connection**: The command palette returns to a working terminal or restarts an exited shell in its original pane. Repeated requests for the same offline connection are queued only once. (PR [#964](https://github.com/AnalyseDeCircuit/oxideterm/pull/964))
- **Port forwarding errors**: Local and dynamic forwarding now suggest elevated privileges only when binding to an explicit port from 1 to 1023 fails for lack of permission. (PR [#965](https://github.com/AnalyseDeCircuit/oxideterm/pull/965))
- **Shared logins and empty passwords**: `connections create` and `connections edit` now accept `--auth login-credential --login-credential "Team SSH"` to bind an existing login or `--auth empty-password` for an explicit empty password. JSON specs support both on the target and on individual hops. (PR [#969](https://github.com/AnalyseDeCircuit/oxideterm/pull/969))
- **CLI edits and previews**: Exact IDs take precedence, and ambiguous names require an ID. `--dry-run` shows added and removed hops and login binding changes without printing passwords. With Kerberos preferred, `--auth` changes the fallback; `--clear-kerberos` turns off that preference. Targets and hops now reject port `0`. (PR [#969](https://github.com/AnalyseDeCircuit/oxideterm/pull/969))

#### 🖥️ Host Tools and AI assistant

- **Independent refresh intervals**: Set separate intervals for system metrics, processes, GPU/NPU metrics and containers, or click the interval on a panel to cycle through presets. Services, logs, listening ports and filesystems default to manual refresh, with optional polling while visible.
- **Host names and container monitoring**: Host Tools shows saved connection names to distinguish similar hosts. Turning off container monitoring stops refreshes and prevents late results from repopulating the list.
- **Background AI approvals**: Pending tool and agent requests appear without taking keyboard focus. Deny a request or allow it once when available. If the preview is incomplete, review the full action in the AI panel before approving.

#### 🛠️ Input, updates and platform fixes

- **Password fields**: Fixed missing or duplicate pastes. Password fields on Windows, macOS, X11 and Wayland now skip IME composition while preserving direct typing and Unicode paste.
- **Editing shortcuts**: Select All, Copy, Cut, Paste and Undo now follow focus between the command sender, workspace fields such as SFTP paths, and the expanded editor. Switching fields preserves drafts and clears stale selections and IME composition.
- **App updates**: The update notice and Help & About page now show download speed and estimated time remaining. You can copy error details if an update fails.
- **Linux / X11**: Fixed a startup crash on some X11 desktops where a RandR display identifier was mistaken for an X11 screen index.

#### 👥 Contributors

Thank you to the contributors to this release:

- @ulventrek: Sidebar swapping, terminal Select All and Copy All, independent tab groups and mouse selection priority (PR [#953](https://github.com/AnalyseDeCircuit/oxideterm/pull/953), PR [#954](https://github.com/AnalyseDeCircuit/oxideterm/pull/954), PR [#955](https://github.com/AnalyseDeCircuit/oxideterm/pull/955), PR [#956](https://github.com/AnalyseDeCircuit/oxideterm/pull/956)).
- @BilityLeu: SSH connection progress and recovery, shared logins and empty passwords in the CLI (PR [#964](https://github.com/AnalyseDeCircuit/oxideterm/pull/964), PR [#969](https://github.com/AnalyseDeCircuit/oxideterm/pull/969)).
- @samchaolau: More accurate permission hints for port forwarding (PR [#965](https://github.com/AnalyseDeCircuit/oxideterm/pull/965)).
- @hehe77xiao: Consistent behavior when closing the last pane in a tab (PR [#967](https://github.com/AnalyseDeCircuit/oxideterm/pull/967)).

## 2.5.3

OxideTerm 2.5.3 introduces privacy-preserving AI Smart Import with a dual-mode external AI workflow, SSH key generation and one-click public key deployment, 4-layer AI model context window discovery, Host List Privacy Mode, compact terminal storage, and Longbridge GPUI 0.3.16, alongside targeted fixes for ProxyJump deduplication, legacy encrypted PEM keys, updater proxy defaults, and error readability.

#### 🔗 Connection Management, Migration & Key Tools

- **AI Smart Import and expanded third-party client migration**: Added a privacy-preserving **AI Smart Import** pipeline (local fast paths, redacted structural skeletons, and 100% local declarative decryption/mapping so credentials never leave the machine, with expanded local decryption recipes covering XChaCha20-Poly1305, Argon2i/d, AES-192/ECB, EVP_BytesToKey, derived IVs, and field-level password decryption, plus optional online format lookup and user-provided docs). Added built-in importers for **Tabby, WinSCP, PuTTY, SuperPuTTY, Remote Desktop Manager (JSON), Royal TS, mRemoteNG, FileZilla, Cyberduck, Transmit, ZOC, and CSV**, upgraded Xshell directory-tree and RDP import, and added direct launch support for `.xsh`/`.xrdp` session files and `jms://` URIs.
- **Redesigned external AI import and multi-protocol JSON schema**: Added dual-mode localized prompts for external AI agents (direct JSON conversion or a self-contained Python 3 local conversion script) with 6-protocol examples (`ssh`, `sftp`, `ftp`, `ftps`, `rdp`, `vnc`, including `proxy_chain`, `auth_type`, and `password`) and links to the published schema and parser source. Hardened the parser with strict JSON boundary extraction, safe field aliases, per-entry redacted diagnostics, omitted-password reminders, and a direct **Choose JSON File** picker in the external AI panel.
- **SSH keypair generation and one-click public key deployment (graphical `ssh-copy-id`)**: Added local Ed25519 / RSA / ECDSA OpenSSH keypair generation into managed keys and one-click deployment of managed public keys to active SSH hosts from the sidebar, Session Manager, dashboard topology canvas, and Command Palette—atomically writing and deduplicating `authorized_keys` with `0700`/`0600` permissions on POSIX hosts and writing user `.ssh\authorized_keys` with administrator guidance on Windows OpenSSH ([#842](https://github.com/AnalyseDeCircuit/oxideterm/issues/842)).
- **Fixed SSH ProxyJump duplicate nodes and lost jump-host names**: Reused matching saved ProxyJump routes before expanding new trees, persisted jump-host source connection IDs so saved bastion names are retained, and deduplicated stale duplicate routes on restart while preserving any shared connection still used by terminals, SFTP, forwards, or child hops ([#791](https://github.com/AnalyseDeCircuit/oxideterm/issues/791)).
- **Legacy encrypted PEM private key decryption and accurate error classification**: Added read-only decryption for legacy OpenSSL/PuTTYgen-exported encrypted PEM keys (`Proc-Type: 4,ENCRYPTED` with `DES-EDE3-CBC`, `AES-192-CBC`, and `AES-256-CBC` via `EVP_BytesToKey(MD5)`, with zeroized key/DER buffers and no weak-cipher export) and fixed private-key decode error classification so unsupported formats or ciphers report `Unsupported SSH private key format` instead of `Invalid SSH key passphrase` ([#949](https://github.com/AnalyseDeCircuit/oxideterm/issues/949)).
- **Host List Privacy Mode**: Added a session-only presentation toggle (resets on restart) via sidebar/Session Manager context menus, the Session Manager tab toolbar, the Command Palette, and `Cmd+Shift+H` / `Ctrl+Shift+H`. Masks IPs, hostnames, usernames, ports, and jump-host routes across the Session Manager, Active Sessions (including hover tooltips), tab/window titles, Welcome recent connections, Command Palette, terminal target chips, SFTP headers, and Port Forwards while preserving readable custom aliases.
- **Opt-in local copies of discovery target lists**: Added an opt-in setting to retain a local copy of each discovery source's last complete target list and restore it on restart, automatically discarding persisted copies when a source is disabled, reconfigured, or revoked with durable cross-restart revocation grants and private file permissions (PR [#945](https://github.com/AnalyseDeCircuit/oxideterm/pull/945)).
- **Connect Group and "Expand groups by default"**: Added **Connect Group** actions to open every connectable member of a host group at once (PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)) and added an **Expand groups by default** preference for the host list (PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)).
- **Multi-select batch actions, compact protocol badges, and 32 OS icons**: Added multi-select mode and batch actions across both the Session Manager tab and sidebar; added compact connection protocol badges (including SSH, SFTP, and RDP) with a global visibility toggle; added 32 verified OS and distribution icons with third-party license notices.
- **Dedicated `.oxide` bundle icons, double-click import, and 8-protocol URI alignment**: Added custom dark obsidian vault padlock icons for `.oxide` archives (with optically tuned 16/24/32px sizes) across macOS, Windows, Linux, and the in-app file manager, with double-click launch directly into the preloaded `.oxide` import dialog; aligned packaging and Nix registrations across all eight connection URI schemes (`ssh://`, `telnet://`, `mosh://`, `et://`, `rdp://`, `vnc://`, `spice://`, `jms://`), alongside `.oxide` format documentation and an offline unpack example.

#### 🤖 AI Context Discovery & Interaction

- **4-layer model context window discovery and redesigned AI Context settings**: Raised the unknown-model fallback window to `128K`, expanded `/models` context-length alias parsing and Ollama `<arch>.context_length` detection, added runtime self-learning from provider context-overflow errors, and added opt-in `models.dev` catalog sync (disabled by default, respecting Offline Mode, with explicit network disclosure). Redesigned **AI → Context** settings into standard cards with search, All/Customized filtering, active-provider auto-expansion, shorthand input parsing (`128k`, `1m`), quick presets, and per-override reset icons.
- **Redesigned AI question cards and dialog polish**: Redesigned the AI `ask_user` interactive question card and tightened spacing, layout, and states across credentials, subagents, MCP, triggers, and confirmation dialogs.

#### ⌨️ Terminal, SFTP, File Manager, IDE & CLI

- **Scrollbars, concise status bars, and blank-area parent navigation in SFTP & File Manager**: Added vertical scrollbars to SFTP/FTP and local File Manager file lists, streamlined footer status bars to compact item/selected counts and sizes, and supported double-clicking blank list space to navigate to the parent directory ([#871](https://github.com/AnalyseDeCircuit/oxideterm/issues/871)).
- **Fixed soft-wrapped URL and path detection in terminals**: Resolved wrapped URLs and file paths across soft-wrapped lines (including scrollback continuation context) with coherent per-line cache invalidation ([#941](https://github.com/AnalyseDeCircuit/oxideterm/issues/941)).
- **Opt-in `rz`/`trz` terminal drop fallback and ZMODEM `ZSkip` fix**: Added an opt-in **Terminal drag-and-drop fallback** setting (`Off` / `ZMODEM (rz)` / `trzsz (trz)`, default `Off`) under **Settings → Terminal → Transfer & Logging**. When an SSH terminal working directory cannot be resolved, OxideTerm checks safety guards, requests pane-local confirmation, submits fixed `rz`/`trz`, and supplies the dropped file directly within a 10-second window without a second file picker; also fixed ZMODEM uploads misreporting remotely skipped (`ZSkip`) files as completed ([#942](https://github.com/AnalyseDeCircuit/oxideterm/issues/942)).
- **Opt-in built-in interactive SFTP console**: Added an interactive SFTP console gated behind an opt-in **Settings → File Transfer** switch (off by default), and fixed a re-entrant `TerminalPane` borrow panic during input broadcast.
- **Remote IDE deletion confirmation targets and warnings**: Updated the IDE delete confirmation dialog to display the exact deletion targets and high-risk warnings before removing files or directories.
- **CLI Quick Command metadata persistence and exact ID matching**: Fixed CLI quick command edits failing to persist metadata-only changes while applying storage normalization to edit previews (PR [#946](https://github.com/AnalyseDeCircuit/oxideterm/pull/946)), and prioritized exact quick command IDs over matching names (PR [#947](https://github.com/AnalyseDeCircuit/oxideterm/pull/947)).
- **Additional terminal and X11 enhancements**:
  - Click anywhere along a command block's gutter rail to collapse or expand long output;
  - Added opt-in **DEC Mode 2027** grapheme cluster width support and fixed wide-spacer selection;
  - Added an optional configurable cursor trail effect with animation guards, reusing retained WGPU scenes on window frame callbacks, tracking atlas content versions, and releasing intermediate targets once trails finish (PR [#944](https://github.com/AnalyseDeCircuit/oxideterm/pull/944));
  - Added choosing and remembering the session log directory (PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937));
  - Added searching and dispatching Quick Commands directly from the Command Palette with per-command send-Enter support;
  - Added macOS **XQuartz** detection, copyable install command guidance, and automatic launch on connect, and removed the outdated `xattr` quarantine workaround from the README.

#### 🔄 Updates, Visual Polish, Host Tools & Engine

- **Updater proxy default, `Auto` mirror fallback, and wrapped copyable errors**: Changed the default update proxy mode from `Direct` to **Follow application network** (inheriting system proxies on Windows and macOS by default). Added **Auto (GitHub → AtomGit)** as the default update source to automatically fall back to AtomGit on network/5xx failures across update checks, downloads, and release history while keeping explicit GitHub or AtomGit selections locked. Moved long update errors into a dedicated full-width wrapped callout with a one-click **Copy** button and improved long-URL wrapping in error toasts ([#951](https://github.com/AnalyseDeCircuit/oxideterm/issues/951)).
- **Full-chrome in-app frosted glass and portable unlock polish**: Added an opt-in **In-App Frosted Glass** toggle with a linear `0–100%` opacity slider spanning the titlebar, tab strip, sidebars, detached windows, split headers, terminal bars, overlays, and toasts; aligned the portable bootstrap unlock view visually with App Lock.
- **Unified Settings alignment, streamlined categories, and refreshed Help & About**: Standardized settings cards, row separators, minimum row heights, `220px` right-column control alignment, and a shared `1440px` responsive reading-width cap; reorganized categories while preserving custom sidebar layouts—merging **Portable Runtime** into **General**, splitting **Connections** into **General · Keys & Trust · Import**, consolidating **Terminal** from 8 subpages to 5, and combining MCP settings under **AI → MCP** ([#824](https://github.com/AnalyseDeCircuit/oxideterm/issues/824)). Aligned right-edge titlebar utility icons with the activity rail and refreshed Help & About resources (Mobile, Plugins repo, AtomGit mirror, community links), monospace tech badges, and safety layout.
- **Unified and hardened Host Tools container sampling**: Unified container monitoring into a single sampler, retired the legacy standalone Docker panel UI while retaining the AI Docker action executor (PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940), PR [#943](https://github.com/AnalyseDeCircuit/oxideterm/pull/943)), preserved the last healthy container inventory on rediscovery failures while surfacing errors, retired samplers across SSH reconnects/host switches, made the server selector scrollable, switched log dialogs to bidirectional scrollbars, and scaled table row heights with UI font tokens.
- **Compact terminal storage, GPU geometry caching, and deferred startup**:
  - Compacted terminal scrollback history, snapshots, and row timestamps while batching parser input, and cached terminal cell geometry with GPU braille strip rendering to cut CPU and memory usage during heavy output and scrolling;
  - Deferred idle services, registries, and platform discovery at startup to speed up cold launch and reduce idle memory;
  - Deduplicated `oxideterm-i18n` key tables with per-locale lazy decompression to cut binary size and runtime memory, and localized native update installation states and messages.
- **Longbridge GPUI 0.3.16, Rust 1.100.1, and renderer fixes**: Upgraded Longbridge GPUI to `0.3.16` (including the separate D3D11 backend, async windows, and updated drawing APIs), pinned Rust `1.100.1`, updated `libzstd` to `1.6.0` (PR [#948](https://github.com/AnalyseDeCircuit/oxideterm/pull/948)), and fixed unpaired WGPU frame query closing across filter pass splits and missing path intermediates in retained-scene rendering.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @yma-het: Added Connect Group to open every member of a host group (PR [#914](https://github.com/AnalyseDeCircuit/oxideterm/pull/914)) and added the "Expand groups by default" host list option (PR [#936](https://github.com/AnalyseDeCircuit/oxideterm/pull/936)).
- @moro-s: Added choosing and remembering the session log directory (PR [#937](https://github.com/AnalyseDeCircuit/oxideterm/pull/937)), unified Host Tools container sampling, and retired the legacy Docker panel while hardening container sampling lifecycles (PR [#940](https://github.com/AnalyseDeCircuit/oxideterm/pull/940), PR [#943](https://github.com/AnalyseDeCircuit/oxideterm/pull/943)).
- @SweerItTer: Optimized terminal cursor trails to reuse retained WGPU scenes and release intermediate targets after animation completion (PR [#944](https://github.com/AnalyseDeCircuit/oxideterm/pull/944)).
- @a76yyyy: Added opt-in local copies of discovery target lists with hardened lifecycle and persistence cleanup (PR [#945](https://github.com/AnalyseDeCircuit/oxideterm/pull/945)).
- @GGGODLIN: Fixed CLI persistence for metadata-only quick command edits (PR [#946](https://github.com/AnalyseDeCircuit/oxideterm/pull/946)) and prioritized exact quick command ID matching (PR [#947](https://github.com/AnalyseDeCircuit/oxideterm/pull/947)).

## 2.5.2

OxideTerm 2.5.2 introduces reusable SSH login credentials, External MCP open-terminal inspection and discovered-host connections, and deep idle and GPU offscreen memory reductions, alongside new SFTP workflow controls and cross-platform interaction and compatibility fixes.

#### 🔐 SSH Credentials, Terminal History & SFTP Workflow

- **Reusable SSH login credentials**: Added shared SSH login credentials that can be referenced across multiple SSH profiles and updated centrally, with full protection across encrypted imports/exports and Cloud Sync (PR [#907](https://github.com/AnalyseDeCircuit/oxideterm/pull/907)).
- **Resilient multi-key SSH agent authentication across agent stream disconnects**: Opened a fresh, timeout-bounded agent connection per sign request instead of reusing the identity-listing stream across keys so agents that close the socket/pipe after listing or refusing a key do not fail remaining identities; separated endpoint-open failures from per-key refusals and added redacted debug outcome logs (PR [#923](https://github.com/AnalyseDeCircuit/oxideterm/pull/923)).
- **Opt-in client-side SSH command history fallback without Shell Integration**: Added an opt-in toggle (off by default) under **Settings → Terminal → Command Bar** that records visibly echoed normal-screen SSH commands per host and offers insert-only inline autosuggestions when remote Shell Integration is absent (automatically yielding whenever Shell Integration is detected). Includes normal-screen-only gating, password/passphrase/PIN/OTP prompt suppression, visible screen-echo (`ECHO=0`) verification, leading-space exclusion, and full isolation from command marks, audit logs, and AI context ([#896](https://github.com/AnalyseDeCircuit/oxideterm/issues/896)).
- **Global "Auto-open SFTP on SSH connect" preference with per-connection override**: Added a global toggle under **Settings → File Transfer** (off by default) so SSH connections automatically open SFTP in your chosen surface (tab or primary sidebar); Connection Studio upgrades the per-connection setting to a 3-state override (Follow Global / On / Off) while staying fully compatible with existing profiles ([#912](https://github.com/AnalyseDeCircuit/oxideterm/issues/912)).
- **Optional automatic SFTP sidebar directory following for SSH terminals**: Added a "Follow terminal directory" toggle (off by default) in both the SFTP sidebar toolbar and **Settings → File Transfer**. When enabled, the embedded SFTP sidebar automatically follows directory updates reported by the bound SSH terminal via OSC 7 / Shell Integration (and active SSH pane switches on the same node) without stealing terminal keyboard focus, while suspending auto-follow during path/filter editing, dialogs, menus, drags, or when pinned to a different node, and leaving standalone SFTP tabs untouched ([#913](https://github.com/AnalyseDeCircuit/oxideterm/issues/913)).
- **SFTP synchronized browsing with per-bookmark sync toggle**: Added a Synchronized Browsing toggle to the dual-pane SFTP tab toolbar that mirrors relative ancestor/descendant navigation across Local and Remote panes (pausing cleanly and keeping the existing listing if the counterpart folder does not exist), and added a persistent per-bookmark "Synchronized browsing" switch in the bookmark dialog and popover that restores sync state when jumping to a bookmark ([#576](https://github.com/AnalyseDeCircuit/oxideterm/issues/576)).
- **Default project directory per SSH, Mosh, and Eternal Terminal profile**: Added an optional **Default project directory** field persisted across restarts, `.oxide` export/import, and Cloud Sync. SSH and ET execute the safely quoted `cd` in the login shell *before* any post-connect command so attaching to an existing `tmux` session leaves its working directory untouched, while Mosh starts `mosh-server` in that directory when available. Opening the remote IDE preselects the configured directory across all access modes (SFTP, Shell Commands, SSH Agent) while remaining manually overridable, and both Convert to IDE and SFTP fall back to it when live terminal cwd is unavailable ([#804](https://github.com/AnalyseDeCircuit/oxideterm/issues/804)).
- **Per-connection SSH companion tool toggles (SFTP / IDE / Port Forwarding / Drill-Down)**: Added four default-on switches under **SSH Options** in the SSH connection form (omitted when all defaults, with full `.oxide`, Cloud Sync, Public MCP, and Web support). Disabling a tool hides node-specific action entries across the Active Sessions tree, tab context menu, dashboard topology cards, and terminal CWD popover, grays out global commands and saved tunnel start buttons, and applies live on save without breaking in-flight SFTP transfers, dirty IDE buffers, saved `auto_start` preferences, jump-host chaining, Remote Desktop private tunnels, X11/Agent forwarding, or internal IDE/shell SFTP operations.
- **Fixed garbled CJK/non-ASCII commands in local Zsh history suggestions**: Added per-line Zsh metafy decoding (`0x83` escape un-XOR) when reading `~/.zsh_history` while preserving already-valid plain UTF-8 lines, eliminating garbled characters and replacement glyphs in local Zsh history popups.
- **Fixed ZMODEM (`sz`) file downloads hanging at 100% and failing with timeout**: Treated the optional trailing `"OO"` ("Over and Out") bytes in `finish_zmodem_receive` as a short bounded drain so completed `ZEOF` + `ZFIN` transfers commit cleanly even when the sender exits without sending `"OO"`; switched outgoing hex headers to plain ASCII `\r\n` (avoiding `0x8a` corruption over Windows ConPTY / UTF-8 bridges), and handled retried `ZEOF`, extra `ZPAD` prefixes, and PTY-expanded `\r\r\n` line endings ([#922](https://github.com/AnalyseDeCircuit/oxideterm/issues/922)).

#### 🤖 External MCP Control & AI/MCP Stability

- **Inspect open terminals and connect to discovered hosts via External MCP**: Within an explicit client scope, external coding agents can browse and borrow user-opened terminal panes, search retained output, and send approved input to transports with writer-side cancellation guards (local PTY, SSH, Telnet), as well as connect to discovered hosts through cancellable operations preserving provider auth, SSH ownership, and revocation lifecycles (PR [#910](https://github.com/AnalyseDeCircuit/oxideterm/pull/910)).
- **Fixed main-thread crash when connecting/refreshing/disconnecting local MCP servers on Windows**: Dispatched `DesktopMcp` `connect`, `refresh`, `disconnect`, and `remove` onto the Tokio runtime with non-panicking join-error handling, fixing `there is no reactor running` panics when manually managing stdio MCP servers from Settings ([#911](https://github.com/AnalyseDeCircuit/oxideterm/issues/911)).
- **Fixed AI sidebar caret staying after `@` / `/` / `#` on autocomplete acceptance**: Both keyboard (`Enter`/`Tab`) and mouse autocomplete acceptance now advance the composer IME caret to the UTF-16 end of the inserted token and refresh caret visibility ([#920](https://github.com/AnalyseDeCircuit/oxideterm/issues/920)).
- **Fixed crash when clicking Run on Knowledge Base Markdown code blocks**: Released the `WorkspaceApp` handle before updating `KnowledgeWorkspaceView::open_runbook_command` so reading `run_targets(cx)` no longer triggers a re-entrant GPUI entity borrow panic, and added an `AbortOnDrop` guard to runbook tasks so stopping or closing the drawer cancels the Tokio task and child process immediately ([#873](https://github.com/AnalyseDeCircuit/oxideterm/discussions/873)).

#### ⚡ Memory Optimization & Performance HUD

- **Redesigned terminal debug bubble as a collapsible performance HUD with deduplicated memory accounting**: Replaced the terminal corner debug overlay with a collapsible floating HUD bubble supporting one-click diagnostics snapshot copy, grouped live metrics for session backend (Local / SSH / Mosh / ET / Telnet / Serial / BLE / Container), render tier (Boost / Normal / Idle), frame breakdown (Snapshot / Layout / Paint / Cache hit rate), input latency, scrollback lines, I/O drain & parse/lock-wait diagnostics, and deduplicated terminal memory usage across grid storage, graphics/image caches, search, and command folding.
- **Substantial terminal, GPU offscreen, and idle memory reductions**:
  - Explicitly release GPU atlas render caches on pane close and shrink terminal scrollback outer slot capacity on purge/limit reduction; keep uncompressed bundled fonts borrowed from read-only rodata; defer audit recording workers, command-history SQLite threads, and HTTP client initialization; tighten VTE buffers.
  - Split and immediately release GPUI Metal/wgpu offscreen filter and path textures so backdrop-only blurs (toasts/modals) allocate zero group textures and clean frames release offscreen targets instead of holding them indefinitely; lowered initial instance buffers from `2 MiB` to `256 KiB` with automatic shrinking after 4 quiet frames and bounded idle pooling.
  - Switched `oxideterm-i18n` to compile-time sorted static tables (0 B runtime heap); deferred 7.5 MB `MapleMono` decompression until the first terminal opens; persisted a 24-hour cooldown for automatic update checks so restarts within 24h do not wake TLS/root-CA stacks at 8s; lazy-started the Public MCP HTTP listener and delivery tasks when zero enabled clients exist; parked RAG idle cleanup until first access, released all three `BackgroundPreview` caches when leaving Appearance settings, and fixed a close/reap lock race so the audit recording ticker parks immediately when all sinks close.

#### 🖼️ Backgrounds, UI Polish & Linux LoongArch64 Compatibility

- **Fixed 4K background images (including static WebP) failing to load**: Lowered single-frame static WebP working-memory reservation from 12× to 4×, released decode/resize leases prior to blur, and scaled decode targets to the active cache byte limit so 4K stills load reliably within the 192 MiB budget.
- **Switched LoongArch64 packages to a Deepin 25 `crimson` (glibc 2.38) baseline**: Eliminated `GLIBC_2.39` `pidfd` symbol bindings and `libglib2.0-0t64` / `libasound2t64` dependency mismatches across Deepin 25 and Debian 13/Forky, and extended glibc 2.38 verification to all shipped CLI and update helper ELFs.
- **Fixed Browse key-file button appearing unresponsive on minimal Linux WMs (e.g. Fedora + i3)**: Extended `xdg-desktop-portal` fallback detection to cover missing `FileChooser` interfaces/backends (`UnknownMethod`, `UnknownInterface`, `UnknownObject`, `PortalError::NotFound`, `NoResponse`, and missing D-Bus addresses); replaced the unsupported `--ok-label` flag on `zenity --file-selection` with `--title` and continued across fallback pickers (`kdialog`, `yad`) on non-cancel failures; surfaced file-picker errors inline in the Connection Studio form instead of silently dropping them (and wired standalone SFTP secondary key/cert browse results) ([#917](https://github.com/AnalyseDeCircuit/oxideterm/issues/917)).
- **Dashboard topology canvas & UI polish**: Upgraded topology edges to 4-way smart anchor routing (top/bottom/left/right card handles with vertical and horizontal Bezier tangents), redesigned host cards with cleaner hierarchy, compact action strips, and rounded top status accents, and added on-demand soft wire pulse dots for focused/hovered nodes and active port forwards (zero idle repaints); cleaned up dashboard connection menus and standalone SFTP lifecycles; removed redundant background/accent description subtitles from application theme pickers and previews; reorganized the Settings → Appearance Theme and Background cards (preview on top, compact single-row light/dark preset toggle, inline icon-button theme actions, high-frequency background sliders promoted above collapsible Layout & Performance limits, and a true 4-column gallery with a 2-row compact preview, active-wallpaper surfacing when collapsed, a full-width Show all / Show less footer bar, and expanded All / Built-in / Custom filtering while preserving thumbnail badges).
- **Fixed native file dialogs defaulting to English across macOS, Linux, and Windows**: Declared all 11 supported languages in macOS `Info.plist` (`CFBundleLocalizations` + `CFBundleAllowMixedLocalizations`) so AppKit open/save panels and native menus follow the macOS system language; removed hardcoded English `"Open File"` / `"Open Folder"` / `"Save File"` titles from Linux portal and fallback pickers; replaced the hardcoded `"All files"` filter label in Windows save dialogs with neutral `"*.*"`.
- **Fixed `Ctrl+W` and rebound Close Tab shortcuts not closing terminal tabs on Windows/Linux**: Updated `app.closeTab` to `TerminalBehavior::Always` (consistent with `Ctrl+T` / `Ctrl+N` / `Ctrl+K`) and stopped action propagation on `CloseTab` to prevent double-closing ([#919](https://github.com/AnalyseDeCircuit/oxideterm/issues/919)).
- **Fixed overlapping Settings search result rows and mouse pass-through on left-sidebar SFTP context menus**: Added `flex_shrink_0()` to shared `entity_list_row` rows so multi-line search results inside scrollable lists no longer compress to `min_h` and collide vertically; moved the full-viewport SFTP context/bookmark menu backdrop into the same `deferred(anchored(...))` popover layer and added `.occlude()` to `overlay_content_boundary` and `context_menu_pointer_event_boundary` so pointer hover, scroll, and clicks cannot pass through embedded sidebar menus to sibling panes such as the terminal.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: Added reusable SSH login credentials (PR [#907](https://github.com/AnalyseDeCircuit/oxideterm/pull/907)) and External MCP open-terminal inspection and discovered-host connections (PR [#910](https://github.com/AnalyseDeCircuit/oxideterm/pull/910)).
- @Forest-Isle: Improved multi-key SSH agent authentication recovery when an agent closes its stream between requests (PR [#923](https://github.com/AnalyseDeCircuit/oxideterm/pull/923)).

## 2.5.1

OxideTerm 2.5.1 is a substantial update introducing full Eternal Terminal (ET) support alongside everyday Container and Kubernetes operations, smoother updates and Cloud Sync, Linux compatibility, power efficiency, and core stability. This release adds native Eternal Terminal persistent sessions and tunneling, Kubernetes namespaces, live logs, file transfers, ephemeral debug containers, and native Pod port forwarding, plus an official AtomGit update mirror, an in-app version history viewer, guided Cloud Sync setup, upgraded AI conversation compaction, and one-click shell code execution in Knowledge Base previews. On Linux, it adds official LoongArch64 (New World) and RISC-V 64 release packages (`.deb`, `.rpm`, and portable `.tar.gz`), introduces Safe Render Mode (explicit Vulkan/OpenGL/Software and Wayland/X11 controls), lowers the glibc baseline to 2.31, and fixes duplicate titlebars on DDE and other server-decorated desktops. It also ships Offline Mode and local plugin archive import, a default hybrid dual-slot local credential vault, event-driven idle and background throttling improvements, redacted local flight-recorder diagnostics, on-demand remote agent plugin distribution with slimmer release binaries, an upgraded `russh 0.66.1` SSH stack, and targeted fixes for SSH timeouts and reconnects, VNC compatibility, Windows MCP launches, and startup stalls.

#### 🔌 Eternal Terminal (ET) Support

- **SSH-bootstrapped persistent encrypted sessions**: Added native Eternal Terminal transport and session management (powered on-demand by the marketplace `et` plugin across all 8 desktop targets including LoongArch64 and RISC-V 64). Bootstraps `etterminal` over SSH with credentials passed strictly on stdin, uses libsodium-compatible SecretBox encryption with classic v6 handshakes and authenticated epoch resets, and automatically reconnects with sequence-numbered catchup replay across network drops, roaming, or sleep/wake.
- **Built-in TCP and Unix socket tunneling**: Supports local TCP, reverse TCP, and Unix domain socket forwarding (including IPv6 endpoints and half-close preservation) that survive session reconnects.
- **Full workspace & tooling integration**: Added a dedicated Eternal Terminal profile form in Connection Studio, full integration with terminal panes, Quick Commands, triggers, encrypted `.oxide` import/export, Cloud Sync (including credentials and tombstones), CLI & `et://` URI launches, and AI / Public MCP tools.

#### 🐳 Container and Kubernetes Workflows

- **Kubernetes namespaces, live logs, and container file browsing**: Added a namespace selector (including All Namespaces) to the container surface, read-only live container/Pod log streaming, and Container/Pod file browsing and transfers powered by the SFTP workspace.
- **Ephemeral debug containers, Pod port forwarding, and expanded runtime discovery**: Added Kubernetes ephemeral debug container launches and window-owned native Pod TCP port forwarding with inline copyable endpoints; added exec user/working-directory options and one-click Start for stopped Docker/Podman containers, plus broader automatic discovery for Rancher Desktop, Lima, Podman Machine, Colima, and Windows named pipes.

#### ☁️ Cloud Sync, App Updates, and Tab Navigation

- **AtomGit mirror download source and update controls**: Added an update download source selector in **Settings → Help & Updates** to switch between GitHub and the official AtomGit mirror (both verified with Minisign signatures and SHA-256), alongside an auto-check toggle, skip-version support, streaming verification, and macOS install-directory writability checks.
- **In-app version history viewer**: Added a Version History dialog in **Settings → Help & Updates** to browse paginated Markdown release notes across GitHub and AtomGit release sources.
- **Guided Cloud Sync setup and file-backed rollback backups**: Added guided setup for Cloud Sync, bulk conflict resolution actions, and file-backed local rollback backups for safer onboarding and multi-device recovery.
- **Stop tab cycling at first and last tab**: Added a setting under **Settings → General → Window Behavior** to disable wrapping around when cycling past the first or last tab (PR [#894](https://github.com/AnalyseDeCircuit/oxideterm/pull/894)).

#### 🤖 AI Compaction, Transcript Tools, and MCP Compatibility

- **Progressive context compaction with configurable policy**: Upgraded the AI compaction pipeline with a new **Context Compaction** section under **Settings → AI**, allowing users to toggle auto-compaction, tune the context-window threshold, and enable progressive pruning of older large tool outputs while preserving summaries, evidence, and recent tool turns; supports in-turn auto-compaction recovery with inline compacted/pruned indicators and a one-click **View Summary** action.
- **Compacted transcript recall and cross-conversation messaging**: Added three built-in AI tools — `read_conversation_transcript` (search/paginate pre-compaction source messages in the current chat), `read_other_conversation` (list, search, and read other conversations), and `send_conversation_message` (enqueue a turn or leave a cross-conversation note in an existing or newly created chat) — complete with source-conversation/note badges in the transcript UI and granular toggles in the AI tool policy settings.
- **Run shell code blocks directly from Knowledge Base previews**: Added a **Run** button next to Copy on shell code blocks in Knowledge Base Markdown previews; clicking it opens a collapsible runner drawer where you can pick Local Shell, a connected SSH node, or a saved SSH host to capture stdout/stderr and exit codes (with cancellation) or hand off to an interactive terminal tab ([#873](https://github.com/AnalyseDeCircuit/oxideterm/discussions/873)).
- **Fixed Windows stdio MCP server launches**: Resolved Windows `PATHEXT` executables (such as `.cmd` and `.bat`) and preserved base environment variables for stdio MCP and ACP subprocesses, fixing local `npx` and script-backed MCP servers on Windows ([#898](https://github.com/AnalyseDeCircuit/oxideterm/issues/898)).

#### 🖥️ Remote Desktop, SSH, and Terminal Fixes

- **Per-connection VNC Extended Clipboard toggle and preserved failure state**: Added a per-connection option to disable VNC Extended Clipboard for compatibility with older or incompatible servers; fixed trailing `Disconnected` events overwriting earlier remote desktop connection errors, hid pending capability indicators while inactive, and added failure logging ([#897](https://github.com/AnalyseDeCircuit/oxideterm/issues/897)).
- **Bounded SSH auth/tunnel timeouts and cancelling connecting nodes**: Applied network timeouts across RSA algorithm negotiation, public-key/certificate/agent auth, chained keyboard-interactive startup (paused during interactive signer approval), and jump-host `direct-tcpip` opens; exposed Disconnect on connecting SSH nodes in Active Sessions to cancel queued attempts and prevent `CHAIN_LOCK_BUSY` stalls ([#851](https://github.com/AnalyseDeCircuit/oxideterm/issues/851)).
- **SSH post-connect commands on reconnect and invalid RSA host key reporting**: Fixed automatic and manual SSH terminal reconnects skipping configured post-connect commands ([#895](https://github.com/AnalyseDeCircuit/oxideterm/issues/895)); reported invalid server RSA host key lengths directly instead of misreporting `Wrong server signature` ([#900](https://github.com/AnalyseDeCircuit/oxideterm/issues/900)).
- **Upgraded SSH stack to `russh 0.66.1` (security fixes & post-quantum algorithms)**: Pulls in upstream certificate role enforcement (`GHSA-x27v-4rm5-89m6`) and agent lock/unlock throttling (`GHSA-x28r-6p66-v6mv`), per-direction cipher negotiation, `ssh-mldsa44-ed25519` / `ssh-mldsa87-p384` post-quantum hybrid host keys, and opt-in RFC 10042 `mlkem768nistp256-sha256` / `mlkem1024nistp384-sha384` key exchange exposed in Connection Studio's SSH Algorithms editor and `diagnose` capability report.
- **Opt-in `ssh-dss` (DSA) support for legacy switches**: Added `ssh-dss` host key verification and direct OpenSSH DSA private-key authentication in Legacy SSH Compatibility Mode and explicit algorithm selection while keeping default offers unchanged, improving compatibility with older network switches and appliances.
- **Repair Xshell-exported Ed25519 private keys on managed-key import**: Automatically detect, validate, and normalize unencrypted OpenSSH Ed25519 private keys exported by Xshell (which omit the empty comment field) during managed SSH key import (PR [#906](https://github.com/AnalyseDeCircuit/oxideterm/pull/906)).
- **Fixed remote Bash integration breaking Debian/GDM POSIX `/bin/sh` logins**: Bumped remote shell integration to v8, guarded the Bash startup reference in `~/.profile` with `BASH_VERSION`, split `bash.sh` into a strictly POSIX `/bin/sh`-parseable guard plus `bash-hooks.bash`, and ensured upgrades also rewrite legacy unguarded blocks left in `~/.profile` so `dash` / `/etc/gdm3/Xsession` never hits Bash array syntax errors ([#904](https://github.com/AnalyseDeCircuit/oxideterm/issues/904)).
- **Clear stale terminal selection highlights on overwritten text**: Automatically drop terminal selection highlights when output overwrites, combines, or re-wraps text inside the selection while preserving style-only repaints and untouched rows (PR [#902](https://github.com/AnalyseDeCircuit/oxideterm/pull/902)).
- **Off-thread local shell discovery at startup**: Moved local shell discovery off the UI startup thread and bounded WSL probes to prevent startup freezes on Windows and WSL systems ([#899](https://github.com/AnalyseDeCircuit/oxideterm/issues/899)).

#### 🐧 Linux Compatibility, Safe Rendering, and Power Efficiency

- **Official Linux LoongArch64 (New World) and RISC-V 64 release packages & marketplace plugins**: Added `loongarch64-unknown-linux-gnu` and `riscv64gc-unknown-linux-gnu` release builds shipping `.deb`, `.rpm`, and portable `.tar.gz` packages (with serial port support) alongside `x86_64` and `aarch64`; updated the plugin marketplace to publish native LoongArch64 and RISC-V 64 packages for RDP / VNC / SPICE / Mosh / ET, MQTT, SQLite / Certificate / Binary previews, Tailscale / Ansible host sources, Workspace Dashboard, and all 9 ACP agent plugins.
- **Opt-in openEuler Guomi SSH suite (SM2 / SM3 / SM4)**: Added native ShangMi SSH support (`sm2-sm3` KEX, `sm2` host and user public-key auth, `sm4-ctr` / `sm4-cbc` ciphers, `hmac-sm3` / `hmac-sm3-etm@openssh.com` MACs, `id_sm2` discovery, and OpenSSH / PKCS#8 / SEC1 PEM key decoding) with a Guomi suite switch alongside Legacy SSH Compatibility Mode under SSH Options in Connection Studio while keeping default offers unchanged.
- **Safe Render Mode, graphics/display controls, and glibc 2.31 baseline**: Added `--safe-render`, `--gpu-backend` (`auto` / `vulkan` / `opengl` / `software`), and `--display-protocol` (`auto` / `wayland` / `x11`) CLI flags and matching environment variables, Linux-only Graphics Backend and Display Protocol selectors under **Settings → Appearance**, and a `.desktop` right-click action ("Launch in Safe Render Mode (OpenGL / X11)") to recover from black screens or startup crashes on domestic GPUs and problematic compositors; relaxed Linux package dependencies, lowered the glibc baseline to 2.31 (broadening compatibility with UOS, Kylin, and LTS distros), and replaced `ring` with `aws-lc-rs`.
- **Offline Mode, local plugin archive import, and cross-platform theme export**: Added an Offline Mode toggle under **Settings → General** (plus `--offline` and `OXIDETERM_OFFLINE=1` startup overrides) to block update checks, version history, and online plugin marketplace requests without affecting local or intranet connections; added local `.zip` / `.tar.gz` / `.tgz` plugin archive inspection and confirmation in Plugin Manager; added cross-platform JSON export for custom and built-in themes under **Settings → Appearance**.
- **Linux file-picker and CJK UI font fallbacks**: Automatically fell back sequentially to `zenity`, `kdialog`, and `yad` when `xdg-desktop-portal` is missing or unavailable on Linux (while respecting user cancellation); expanded GPUI and default Linux UI font fallback stacks with `Liberation Sans`, `Noto Sans CJK SC`, `Source Han Sans CN / SC`, `WenQuanYi Micro Hei / Zen Hei`, and `Droid Sans Fallback`.
- **Fixed AppImage `libstdc++` and host GPU library conflicts on newer Linux distros**: Excluded `libstdc++`, `libgcc_s`, and host GPU/display libraries (Vulkan, Mesa/OpenGL/EGL, DRM, Wayland, X11, `libxkbcommon`) from AppImage `usr/lib` bundling with post-package verification, fixing `No GPU adapters found` crashes on newer distributions such as Ubuntu 26.04 where host Vulkan ICDs require newer `GLIBCXX_*` symbols ([#908](https://github.com/AnalyseDeCircuit/oxideterm/issues/908)).
- **Fixed double titlebars on DDE and server-decorated Linux desktops**: Automatically suppressed client-side titlebar chrome and duplicate caption buttons on Linux when the window manager or Wayland compositor provides server-side decorations (such as Deepin/UOS DDE, XFCE, or SSD Wayland compositors), and refreshed the window immediately on asynchronous decoration mode changes.
- **Default hybrid dual-slot local credential vault**: Added a hybrid dual-slot encrypted local credential vault as the default credential store (under `security/`) and pruned stale audit lock files for reliable storage even on desktops without a system keyring.
- **Event-driven idle wakeups, background throttling, and cursor blink pause**: Replaced fixed polling loops for terminal CWD updates, native plugin delivery, and SSH latency/health probes with event-driven wakeups and demand-driven timers; paused background monitor/Host Tools sampling across platforms when hidden, occluded, minimized, or locked (with 3x throttling while unfocused); stopped 500ms cursor/caret blink redraws whenever the window is unfocused, hidden, or locked.

#### 🩺 Diagnostics Logging and Binary Size

- **Redacted local logging, flight recorder, and end-to-end spans**: Upgraded `oxideterm-native.log` with local millisecond timestamps, complete non-sensitive runtime environment headers, global line-buffered credential redaction, and an always-on 256-entry in-memory flight recorder that flushes pre-failure breadcrumbs on panic, Debug toggle, or opening the logs folder; bridged remote desktop and native plugin helper `stderr` and added correlation spans and detailed error chains across SSH, terminal, SFTP, forwarding, remote desktop, AI, and container crates (all logs remain strictly local with zero telemetry).
- **Smaller release binaries**: Enabled size optimization for cold dependencies and restored dependency-level `codegen-units = 1` while keeping terminal emulation, rendering, and async runtime hot paths at `-O3`, significantly reducing release binary and installer sizes.
- **On-demand remote agent plugin distribution**: Desktop packages no longer bundle Linux `oxideterm-agent` binaries; instead, remote agents are distributed as non-executed `manifest-only` plugin packages (verified as Linux ELF with SHA-256 at install and prior to SSH upload), further slimming installers and allowing independent agent updates.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @yma-het: Added a setting to stop tab cycling at the first and last tab (PR [#894](https://github.com/AnalyseDeCircuit/oxideterm/pull/894)) and fixed stale terminal selection highlights when output overwrites selected text (PR [#902](https://github.com/AnalyseDeCircuit/oxideterm/pull/902)).
- @closehandle: Repaired Xshell-exported unencrypted OpenSSH Ed25519 private keys on managed SSH key import (PR [#906](https://github.com/AnalyseDeCircuit/oxideterm/pull/906)).

## 2.5.0

OxideTerm 2.5.0 introduces SPICE remote desktop support alongside major RDP and VNC upgrades, adds plugin-driven dynamic host discovery, direct Docker/Podman/Kubernetes container terminals, and nerdctl support, expands IDE and terminal workflows, and adds Public MCP approval suspension and remote desktop gestures.

#### ⚠️ Upgrade Notes

- **Update installed RDP and VNC plugins**: This release updates the remote desktop helper protocol and capability set. After upgrading from 2.4.2 or earlier, open **Plugin Manager → Marketplace** and update **RDP** to `0.3.0` or later (latest `0.3.5`) and **VNC** to `0.2.0` or later (latest `0.2.4`). Older plugin versions (RDP `<= 0.2.1`, VNC `<= 0.1.1`) only support OxideTerm `<= 2.4.2` and are flagged as incompatible on startup.
- **Install the SPICE plugin on demand**: To connect to QEMU/KVM or Proxmox SPICE consoles, install the **SPICE** plugin (`0.1.6` or later) from the Plugin Marketplace.

#### 🖥️ Remote Desktop and Audio

- **SPICE connections and `.vv` import**: Added full SPICE connection forms, native session viewer UI, CLI integration, and 11-locale translations. Paired with the SPICE plugin (`0.1.6+`), it supports direct TCP, TLS certificate verification, HTTP proxy, SSH jump hosts, and importing virt-viewer / Proxmox `.vv` files.
- **SPICE shared folders, virtual USB CD-ROM, file upload, and bidirectional audio**: Supports WebDAV local folder sharing, runtime ISO mounting via virtual USB CD-ROM, file upload to guests, layout-origin multi-display cursor mapping, audio playback, and microphone capture.
- **Cross-platform relative pointer capture (Pointer Lock)**: Locks the local pointer and paces relative motion deltas when the remote session enters relative mouse mode, automatically releasing the pointer and held buttons on `Escape`, window blur, or disconnect. (Informed by PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891))
- **Stretch to fill, native cursor, and surface translucency**: Added **Stretch to fill** (scales local presentation with matching pointer coordinate mapping without changing remote resolution) and **Use native cursor** (renders only the OS cursor without overlaying the remote cursor) in the viewer menu; fixed inconsistent system cursor hiding across macOS, Windows, and Linux, and added background translucency to the remote desktop toolbar. (Informed by PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891))
- **macOS AirPods audio routing coordination**: Coordinated remote desktop helper audio playback through the desktop host's routing arbiter, default-output switching, and Now Playing state for smoother AirPods switching and audio quality on macOS.
- **RDP writable shared folders and `.rdp` launch options**: Added writable shared folder support, `.rdp` file import, and remote program/working directory launch options for RDP profiles.
- **VNC routing options and frame pipeline optimization**: Added VNC route and color depth options, and optimized single-pass binary frame encoding and host frame queues across RDP, VNC, and SPICE for faster resize recovery and cleaner toast feedback.

#### 🐳 Containers and Dynamic Host Discovery

- **Direct container terminals (Docker, Podman, Kubernetes)**: Open interactive terminals directly into Docker, Podman, and Kubernetes containers without manually attaching from a host shell, with hardened launch identity, cancellation, proxy routing, and stream error handling. (PR [#879](https://github.com/AnalyseDeCircuit/oxideterm/pull/879))
- **`nerdctl` support in Host Tools**: Added `nerdctl` detection, container stats, lifecycle actions, optional command probing, and explicit rejection of unsupported TLS endpoints. (PR [#884](https://github.com/AnalyseDeCircuit/oxideterm/pull/884))
- **Plugin-driven dynamic host discovery**: Integrated discovery providers into the session tree and command palette with source-grouped entries and direct session launch. (PR [#872](https://github.com/AnalyseDeCircuit/oxideterm/pull/872))
- **In-place reconnect for discovered sessions**: Reopening or reconnecting a discovered terminal now restores it in the original pane while preserving broadcast and trigger bindings. (PR [#885](https://github.com/AnalyseDeCircuit/oxideterm/pull/885))

#### 🔌 Connection Migration and Cloud Sync

- **MobaXterm `.mobaconf` import with saved passwords**: Third-party import now supports `.mobaconf` and `MobaXterm.ini`, importing saved credentials into secure local storage.
- **Secret-free OpenSSH `ssh_config` export**: Export saved SSH connections to a standalone OpenSSH config file without writing passwords or private keys, ready to use with `ssh -F`.
- **Field-level Cloud Sync preview diffs**: Cloud Sync previews now display field-level diffs for Remote Desktop and Container configurations before applying changes.
- **Cloud Sync reliability fixes**: Added the missing `User-Agent` header for GitHub sync, preserved stored secrets when blurring an empty secret field, avoided re-entrant portal reads in confirmation dialogs, and localized decryption errors. (GitHub sync fix: PR [#888](https://github.com/AnalyseDeCircuit/oxideterm/pull/888))

#### 📝 IDE Workspace

- **Unified single-file upload and download**: Upload or download individual files directly from the IDE tree across SFTP, pure-shell, and Agent backends while keeping open buffers intact if a transfer refresh fails. (PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))
- **One-click terminal-to-IDE conversion**: Convert an active terminal session directly into an IDE workspace rooted at its directory. (PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))
- **Quick open by name or path**: Press `Cmd+P` / `Ctrl+P` in the IDE to search and open files by filename or relative path. (PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))
- **Multi-cursor editing and initial highlight fix**: Added multi-cursor editing in the native editor, fixed missing syntax highlighting on initial IDE tab activation, and matched layout-produced symbols in modified editor shortcuts. (PR [#877](https://github.com/AnalyseDeCircuit/oxideterm/pull/877), PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878))

#### ⚡ Terminal Experience and Performance

- **Clipboard image upload over SFTP**: Pasting an image from the clipboard into an SSH terminal uploads it via SFTP and inserts the remote file path.
- **Line-by-line terminal paste**: Added a line-by-line send mode to the paste dialog and focused the Paste button by default for fast keyboard confirmation. (PR [#876](https://github.com/AnalyseDeCircuit/oxideterm/pull/876))
- **Faster terminal parsing and rendering**: Accelerated UTF-8/ANSI parsing and direct history packing, merged wide-Han text runs, and eliminated per-cell `TextRun` clones during paint.
- **10,000-line default scrollback**: Raised the default terminal scrollback buffer to 10,000 lines and expanded the configurable upper bound.
- **Full command output copy without 400-line truncation**: Removed the hardcoded 400-line / 24,000-byte cap from the Copy command output button so it copies the full command output retained in the terminal's configured scrollback ([#892](https://github.com/AnalyseDeCircuit/oxideterm/issues/892)).
- **Visual bell and UI polish**: Rendered a soft-flash visual bell above the terminal surface, added smooth terminal scrolling and staggered disclosure motion, and stabilized the tab close strip.

**OxideTerm 2.5.0 benchmark:** each workload processes **16 MiB**, with **1 warm-up and 3 measured runs**. The table reports the median elapsed time and median throughput. Run time: **2026-12-02 08:49:04 UTC**.

| Workload | Median elapsed time (ms) | Median throughput (MiB/s) |
| --- | ---: | ---: |
| Plain text (`plain`) | 68.854 | 232.375 |
| ANSI (`ansi`) | 97.616 | 163.908 |
| Unicode (`unicode`) | 114.149 | 140.168 |
| Long CSI (`long-csi`) | 86.144 | 185.736 |

The chart places these results alongside the previously recorded benchmarks, with 2.5.0 highlighted in deep blue. These measurements cover process-to-PTY throughput, not frame rate or GPU presentation.

![OxideTerm terminal throughput comparison through 2.5.0](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/main/.github/release-notes/assets/terminal-performance-2.5.0-comparison.png)

#### 🤖 AI and Public MCP

- **Public MCP approval suspension**: High-risk calls from external MCP clients now suspend while awaiting interactive desktop approval before execution.
- **Public MCP remote desktop frames and gestures**: External MCP clients can open saved remote desktops, capture frames, and send mouse/keyboard gestures with immediate local input takeover.
- **AI image lightbox and collapsible messages**: Added an image lightbox viewer and inline collapse/expand toggles for user messages in the AI sidebar, and fixed image corner clipping.

#### 🛠️ Fixes, Documentation, and Packaging

- **SSH and non-POSIX shell fixes**: Upgraded bundled `russh` to `0.65.4`, fixed Fish and other non-POSIX login shells across probes, sampling, and Host Tools, and added `ETXTBSY` retry on plugin process spawn.
- **Input, copy, and scroll fixes**: Prevented explicit `terminal.copy` bindings from falling back to Smart Copy `Ctrl+C`, fixed copying revealed secret inputs so plaintext is copied instead of mask bullets, deferred Windows modifier reset on `WM_ACTIVATE`, chained nested vertical scroll events at bounds in Settings, and allowed concurrent audit writers to finish database initialization.
- **Bilingual user and development documentation**: Rebuilt and expanded bilingual user and development guides, added a dedicated AI & MCP guide, translated all 25 development docs to Simplified Chinese, and audited all 48 bilingual Mermaid architecture diagram pairs.
- **Installer size and build improvements**: Excluded duplicate and mobile icon assets from desktop packages, optimized non-hot-path heavy crates for smaller binaries, and moved macOS x64 packaging to cross-compilation on `macos-15`.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @BilityLeu: plugin-driven dynamic host discovery and in-place reconnect, IDE unified single-file transfer / terminal-to-IDE / quick open / multi-cursor editing, IDE initial syntax highlight fix, and line-by-line terminal paste (PR [#872](https://github.com/AnalyseDeCircuit/oxideterm/pull/872), PR [#876](https://github.com/AnalyseDeCircuit/oxideterm/pull/876), PR [#877](https://github.com/AnalyseDeCircuit/oxideterm/pull/877), PR [#878](https://github.com/AnalyseDeCircuit/oxideterm/pull/878), PR [#885](https://github.com/AnalyseDeCircuit/oxideterm/pull/885)).
- @allegrox: direct container terminals for Docker, Podman, and Kubernetes (PR [#879](https://github.com/AnalyseDeCircuit/oxideterm/pull/879)).
- @moro-s: `nerdctl` support in Host Tools, plus relative pointer capture, stretch-to-fill, native cursor, microphone audio capture, and SPICE plugin improvements (PR [#884](https://github.com/AnalyseDeCircuit/oxideterm/pull/884), PR [#891](https://github.com/AnalyseDeCircuit/oxideterm/pull/891)).
- @yma-het: fix missing `User-Agent` header in GitHub Cloud Sync (PR [#888](https://github.com/AnalyseDeCircuit/oxideterm/pull/888)).

## 2.4.2

OxideTerm 2.4.2 adds container management (Docker, Podman, WSL) and a Redis tool to Host Tools, strengthens weak-network SSH keepalive and legacy appliance compatibility, introduces AI Auto safety mode and local-path large file transfers in Public MCP, and refines the multiline command bar, terminal link menu, tab menus, and connection forms.

#### 🐳 Host Tools and Monitoring

- **Container management and Redis tool**: Host Tools now includes unified container management with detection across Docker, Podman, and WSL container engines covering containers, images, volumes, networks, and pods, along with lifecycle actions, log following, exec/attach, structured image run, pull/push/build/search, and disk usage. A new Redis tool provides endpoint discovery, per-database key trees with search and TTL filtering, text and JSON value views, rename, TTL editing, and an inline editor that verifies values before writing while keeping passwords and values on stdin rather than argv or logs. (PR [#854](https://github.com/AnalyseDeCircuit/oxideterm/pull/854))
- **Non-POSIX remote shell compatibility**: Unix Host Tools probes and action scripts now run via `/bin/sh -c`, fixing parse failures on hosts whose default login shell is non-POSIX such as Fish.

#### 🔌 Connections, SSH, and SFTP

- **Weak-network resilience and per-connection keepalive**: SSH liveness checks now use peer-confirmed global requests alongside OS-level `TCP_KEEPALIVE`, wider weak-network and RTT-adaptive probe budgets, and coalesced probes on system wake and network interface changes. Connection forms expose per-connection keepalive interval and retry limits, and SSH config import preserves `ServerAliveInterval`, `ServerAliveCountMax`, and `Compression`.
- **Legacy SSH compatibility**: Legacy mode now prefers fixed-group KEX (`group14-sha1` / `group1-sha1`) ahead of dynamic DH-GEX to avoid 1024-bit prime rejections on older appliances, adds `3des-cbc`, relaxes explicit `diffie-hellman-group-exchange-sha256` group bounds, uses RFC 4254 2 MiB windows / 32 KiB max packet size in legacy mode, and tries `ssh-rsa` first when servers omit RFC 8308 `server-sig-algs`.
- **Connection forms and Session Manager**: Redesigned connection studio forms with responsive summary navigation, split endpoint fields (user / host / port), a three-column terminal options grid, and unified disclosure layout for standalone SFTP. Fixed Session Manager search so matches inside collapsed groups are revealed in Tree view, and included target endpoint and protocol in proxy TCP dial errors. (Search fix: PR [#861](https://github.com/AnalyseDeCircuit/oxideterm/pull/861))
- **SFTP interaction fixes**: Prevented re-entrant view update panics when focusing or dragging SFTP filter, path, or dialog inputs; focused the remote path prompt for quick SCP downloads; and stopped path-bar padding clicks from resetting active path edits.

#### 🤖 AI and MCP

- **AI Auto safety mode**: Added Auto safety mode, fast-pathing known read-only shell commands while routing grey-area execute, write, and interactive tool calls through a cache-isolated, fail-closed classifier. Tool settings now act as explicit enable/disable switches, and Bypass skips approval for all enabled non-credential tools.
- **Public MCP local-path large file and directory transfers**: `transfers_start` now accepts an optional absolute `local_path` for both uploads and downloads, streaming arbitrarily large files and directories (using streaming tar pack/unpack with recursive SFTP fallback) without hitting MCP JSON-RPC or 64 MiB artifact limits while preserving SFTP root/symlink boundaries and approval checks.

#### ⚡ Terminal, Tabs, and UI

- **Auto-expanding multiline command bar**: Inserting, appending, or pasting multiline commands into the compact command bar—or pressing `Shift+Enter` there—now promotes automatically to the multiline command editor with all lines intact for editing before send.
- **Open link from terminal context menu**: Right-clicking a URL or openable path in terminal output now offers an Open link action.
- **Tabs and detached windows**: Added Edit connection to the tab context menu and grouped tab merge actions into cascading submenus. Detached windows now route shared IME text-editing shortcuts, delete/navigation keys, settings input handling, and blur/drag cleanup consistently with the main window.
- **Appearance, plugins, and platform foundations**: Added surface opacity control for background media and unified translucent surface scrims across tabs, sidebars, and terminal. Aligned Cloud Sync card headers with Settings cards and flattened the Knowledge Base source/preview switcher into icon buttons. Language plugins can now provide SHA-256-verified dark and light custom SVG file icons ahead of built-in icons. Extracted the shared `oxideterm-gpui-shell` layer, established `wasm32` browser-preview foundations, and improved native release build speed and installer compression.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @idxdy: container management (Docker, Podman, WSL) and Redis tools in Host Tools (PR [#854](https://github.com/AnalyseDeCircuit/oxideterm/pull/854)).
- @heinhtetag-dev: reveal Session Manager search matches inside collapsed groups (PR [#861](https://github.com/AnalyseDeCircuit/oxideterm/pull/861)).

## 2.4.1

OxideTerm 2.4.1 rebuilds the new-connection form, improves AI multi-turn tool calls and prompt caching, and adds multi-select batch removal in Active Sessions and the session manager sidebar.

#### 🔌 Connections and Session Manager

- **Rebuilt new-connection form**: A protocol rail at the top with single-open category drawers, basic fields aligned as name/group and host/port/user rows, and test actions and feedback in a footer. Tunnel, SFTP, and FTP forms share the layout, and the SSH tunnel form is redesigned with the connection modal axes swapped. SSH and BLE progress shows on a staged signal track, SSH algorithms are edited on a dedicated page, and standalone SFTP endpoints and routes are grouped in the form.
- **Batch add and jump hosts**: The batch add modal is redesigned, batch previews stay local, and jump-host editing is easier. Forms no longer truncate in any language.
- **Multi-select batch removal**: Active Sessions and the session manager sidebar support click, Ctrl-toggle, and Shift-range selection. Batch removal disconnects live nodes first and reports how many were skipped; hidden members of collapsed groups are not included in a Shift range. The terminal tab context menu offers SSH node actions. (PR [#821](https://github.com/AnalyseDeCircuit/oxideterm/pull/821), [#848](https://github.com/AnalyseDeCircuit/oxideterm/pull/848))
- **Closed-session cleanup and idle connection retirement**: Closed sessions are cleaned up under a retention policy and idle SSH connections are retired. (PR [#843](https://github.com/AnalyseDeCircuit/oxideterm/pull/843))
- **SSH reconnects**: Reconnecting split panes on several servers no longer waits on the global multi-hop lock, closed or stale connection handles are not reused, and transport loss is reported when a shell exits on a closed physical transport. Jump chains are built one at a time, conflicting reconnects are deferred, and MCP waits for the jump chain before leasing its target.
- **RDP and VNC**: Explicit empty passwords can be saved and synced, and Windows clipboard file lists are published and repeated copies recognized.
- **Tabs**: Terminal title and icon are restored when detaching or collapsing merged tabs.

#### 🤖 AI

- **Tool-call context is preserved**: Multi-turn tool calls replay exactly as sent to the provider, and OpenAI-compatible, Anthropic, and Gemini requests keep their tool turns. Child agents and summary turns share the same tool definitions, permissions are checked at execution, and no tools run during a summary.
- **More stable prompt caching**: Provider prompt prefixes stay stable, and duplicated system prompt and tool descriptions were removed, so requests are shorter and caches hit more often.
- **Cache usage is visible**: The context popover has a new Prompt Cache section with the hit rate (cache reads / input tokens) for the last request and the session total, plus cache writes. The next-input estimate is anchored to the last actual usage, and reserved output now shows tokens.
- **Crash fix**: The settings page no longer crashes when refreshing the model list.

#### ⚡ Terminal

- **Rendering**: Improved terminal rendering and semantic coloring with pixel-snapped line height; Metal dark-background glyph edge compensation on macOS; OpenType tabular numerals for numeric readouts; optional OLED bloom and CRT effects across GPU backends; vector bounds in the Windows and wgpu composite shaders; and recovery after Windows loses a DirectX renderer.
- **Bell and tabs**: Visual bells can be configured per connection, and background tabs can be highlighted.
- **Interaction fixes**: A drag selection ends when the pointer leaves the window. Right-clicking inside command output makes “Previous command” jump to the command that owns it. Windows and Linux emoji fonts join the fallback chain, `df`/`free` output is colored by column without shell integration, and each local shell's command history is bound to the file it uses. (Emoji, drag selection, and coloring: PR [#840](https://github.com/AnalyseDeCircuit/oxideterm/pull/840))
- **Zen Mode**: The tab bar can stay visible, and the exit button no longer overlaps tabs. (PR [#839](https://github.com/AnalyseDeCircuit/oxideterm/pull/839))

#### 🛠️ Settings and more

- **Settings**: Search results and the query stay visible after opening a match.
- **Layout**: Menus, segmented controls, and selects size to each language's text. Compact host-tool tables no longer truncate primary labels, and quick-command editor fields no longer overflow, with translations completed and leading and trailing spaces in commands preserved.
- **Markdown**: Improved document layout, code highlighting, and CJK diagrams.
- **Desktop**: Respects the window-button layout, clarifies macOS login items, records release-build panics, and reloads desktop log filters.
- **Dependencies and build**: Removed unused dependencies and updated locked versions for RustSec advisories, changed how macOS Metal shader sources are resolved, and listed Windows portable archives in the release notes. (PR [#819](https://github.com/AnalyseDeCircuit/oxideterm/pull/819), [#820](https://github.com/AnalyseDeCircuit/oxideterm/pull/820))

#### 👥 Contributors

Thank you to the external contributors to this release:

- @allegrox: local multi-select and batch removal in the Active Sessions sidebar (PR [#848](https://github.com/AnalyseDeCircuit/oxideterm/pull/848)).
- @BilityLeu: closed-session retention with idle SSH connection cleanup, and an optional tab bar in Zen Mode (PR [#843](https://github.com/AnalyseDeCircuit/oxideterm/pull/843), [#839](https://github.com/AnalyseDeCircuit/oxideterm/pull/839)).
- @backkoom: drag-selection cleanup, `df`/`free` coloring, and emoji font fallbacks (PR [#840](https://github.com/AnalyseDeCircuit/oxideterm/pull/840)).
- @moro-s: batch removal of session nodes and multi-select in the sidebar (PR [#821](https://github.com/AnalyseDeCircuit/oxideterm/pull/821)).
- @HarpeLm: removed unused dependencies and updated dependencies for RustSec advisories (PR [#819](https://github.com/AnalyseDeCircuit/oxideterm/pull/819), [#820](https://github.com/AnalyseDeCircuit/oxideterm/pull/820)).

## 2.4.0

OxideTerm 2.4.0 adds pre-connect commands and SSH connection import from XTerminal, restores completion in the bottom command bar, and updates the lock screen, terminal typography, and session group counts.

#### 🔌 Connections and Session Manager

- **Pre-connect commands**: Run a local command before a saved connection, for example to start a VPN or wake a host. A failure or timeout stops the attempt. Opening another terminal on an already connected node does not run the command again. (PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817))
- **SSH import from XTerminal**: Passwords and key passphrases in the export go to protected credential storage and stay out of the preview. Select the original private key file to copy it; jump chains and non-SSH connections are not imported.
- **Correct group totals**: Parent groups count saved connections in every descendant group. Searching, expanding, or collapsing the tree leaves those totals unchanged.
- **BLE adapter fixes**: Saved connections use the selected adapter, and duplicate connection attempts to the same device are blocked. (PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807))

#### ⚡ Terminal and command bar

- **Command completion restored**: The bottom command bar offers built-in and custom completions. Commands such as `docker ` show suggestions without history, custom specs take effect on save, and history suggestions still work.
- **Three right-click actions**: Choose Open Menu, Paste in Shell, or Always Paste. Paste in Shell passes right-clicks to apps that track the mouse; Shift+right-click always opens the OxideTerm menu.
- **Focus handoff**: Delete reaches the terminal or command bar after leaving the host-tools search field, without clearing the search query.
- **Typography and scrolling**: Added character spacing, based line height on native font metrics, and converted saved line heights on upgrade. Scrollbars no longer take up content width, search highlights and semantic colors on soft-wrapped lines stay stable while scrolling, and heavy output causes less terminal grid lock contention. (PR [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802), [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809))
- **Startup and fullscreen**: The first SSH frame uses the selected palette without automatically opening the sidebar. On macOS, fullscreen and display scaling changes no longer render an old-size frame. (PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801))

#### 🖥️ Workspace, plugins, and installation

- **New lock screen and first-run setup**: The lock screen has a two-panel layout and animated padlock that respects reduced motion. First-run setup is shorter, with Code Light and GitHub Dark as defaults for new profiles.
- **Command palette**: Keyboard navigation skips unavailable entries and makes the active session and recent items easier to identify.
- **Plugins and AI**: Fixed Windows process plugins that use `.cmd` or `.bat` launchers; ordinary `.exe` entries still launch as before. Also fixed some AI providers losing context across tool-call turns. (Windows plugin fix: PR [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813))
- **Kitty file-transfer approval**: Approval is revoked when the terminal session ends. Old dialogs cannot authorize a new session, and late notifications no longer clear requests received after reconnection. (PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803))
- **macOS installers**: Signed with Developer ID and notarized by Apple.
- **Internal organization**: Split settings, connections, SFTP, file management, cloud sync, and Public MCP into independent modules.

#### 👥 Contributors

- Thanks to @alkaid-ops for pre-connect commands (PR [#817](https://github.com/AnalyseDeCircuit/oxideterm/pull/817)).
- Thanks to @allegrox for fixing multi-adapter BLE connections and Windows process plugin startup (PR [#807](https://github.com/AnalyseDeCircuit/oxideterm/pull/807), [#813](https://github.com/AnalyseDeCircuit/oxideterm/pull/813)).
- Thanks to @BilityLeu for the terminal startup, macOS fullscreen, scrollbar, and semantic-color fixes (PR [#801](https://github.com/AnalyseDeCircuit/oxideterm/pull/801), [#802](https://github.com/AnalyseDeCircuit/oxideterm/pull/802), [#809](https://github.com/AnalyseDeCircuit/oxideterm/pull/809)).
- Thanks to @m00nLi for fixing the session boundary for Kitty file-transfer approval (PR [#803](https://github.com/AnalyseDeCircuit/oxideterm/pull/803)).

## 2.3.3

OxideTerm 2.3.3 moves Session Manager into the sidebar and redesigns Host Monitoring with a compact layout, while adding template-driven batch SSH creation, BLE plugin host APIs, Trusted Hosts management, editable multiline paste protection, terminal resize and streaming responsiveness gains, and cross-platform GPUI and IME fixes.

#### 🗂️ Session Manager, Workbench, and Navigation

- **Sidebar Session Manager**: Render Session Manager directly in the sidebar with mutual exclusion against the dedicated Session Manager tab while keeping SFTP docked below; supports local search (cleared and closed on `Esc`), whole-row drag-and-drop, Ctrl/Cmd and Shift multiselect, and context-menu batch deletion across active selections. (PR [#796](https://github.com/AnalyseDeCircuit/oxideterm/pull/796))
- **Group Badge Count Fix**: Saved BLE connection profiles are now included in Session Manager group totals. (PR [#793](https://github.com/AnalyseDeCircuit/oxideterm/pull/793))
- **Batch SSH Connection Creation**: Create up to 2,000 SSH connections at once from Session Manager or the CLI (`oxideterm connections batch-create`) using an OpenSSH-style `Host` template with `{host}`, `{profile}`, `{user}`, `{port}`, `{name}`, and `{group}` placeholders and one connection per line. Previews classify additions, in-place updates, skips, and invalid rows with all-or-nothing transactional writes; saved templates live in the system credential store or encrypted portable vault and strictly preserve `ProxyCommand` argument boundaries. (PR [#773](https://github.com/AnalyseDeCircuit/oxideterm/pull/773))
- **Compact Host Monitoring Sidebar**: Rebuilt the Host Monitoring panel into a denser stacked view showing CPU utilization and trend sparklines, expandable per-core usage grids when supported, memory and swap capacity, uptime and system identity, disk usage and I/O rates, network RX/TX sparklines, and RTT status.
- **Streamlined Active Sessions Tree**: Removed the redundant Focus View and drill-down breadcrumbs from Active Sessions in favor of unified Tree View and Host View modes, cleaner node and `Terminal #N` labels, tree guide rails, and direct inline controls.
- **Welcome Workbench, Tab Scope, and Settings Polish**: Refined the Welcome page layout, added a titlebar Tab Scope selector to filter tabs with inline clear, and streamlined Settings card shells, inline rule editors, and the terminal command sender bar.

#### ⚡ Terminal, Paste, and Encoding

- **Editable Multiline Paste Preview**: When multiline paste protection is enabled, pasted drafts open ready to edit with `Enter` for newlines, `Esc` to cancel, Undo/Redo, and an explicit action to strip Markdown code fences; unmodified drafts pass through normal paste handling with original line endings intact.
- **Zen Mode Top-Edge Exit Control**: Move the pointer to the top edge of the window in Zen mode to reveal an exit button without relying solely on keyboard shortcuts, while isolating the control from terminal focus and input capture. (PR [#799](https://github.com/AnalyseDeCircuit/oxideterm/pull/799))
- **Resize Redraws and Streaming Responsiveness**: Fixed resized terminal grids flashing blank and prompts redrawing incompletely; moved local UI resizes off blocking parser work and cut repeated snapshot, style-hash, highlight, and streaming link-detection allocations during heavy output while bounding combining-character input. (PR [#784](https://github.com/AnalyseDeCircuit/oxideterm/pull/784))
- **Legacy Encoding and Split UTF-8 Fixes**: Unrepresentable characters in legacy encodings (GBK, Big5, Shift_JIS, EUC-JP, EUC-KR, Windows-1252, and Telnet usernames) now send `?` instead of HTML numeric character entities, and valid UTF-8 sequences split across serial, Telnet, or BLE reads no longer trigger false encoding-mismatch warnings. (PR [#776](https://github.com/AnalyseDeCircuit/oxideterm/pull/776), [#777](https://github.com/AnalyseDeCircuit/oxideterm/pull/777))

#### 🔐 SSH, Host Keys, and Shell Integration

- **Trusted Hosts Management in Settings**: Added a **Trusted hosts** section in Connection Settings to search saved keys by host, port, or fingerprint, copy fingerprints, delete entries, or open the trust file; when a remote host key changes, the confirmation prompt offers **Replace key and connect**, replacing only the entry matching the reviewed host, port, key type, and expected fingerprint.
- **ProxyJump Route Reuse and Hop Identity**: Separated jump-hop identity from route ownership so restored multihop SSH routes preserve per-hop connection settings and upstream proxy policies.
- **Remote Shell Integration v7**: Gates OSC 133 command markers and private OSC adapters behind verified SSH session markers (`OXIDETERM_PRIVATE_OSC=1`) while keeping OSC 7 working-directory tracking active even if servers strip `LC_OXIDETERM_SESSION`; existing v6 scripts upgrade automatically.
- **SFTP and Modal Scrolling Fixes**: Restored advanced fields and vertical scrolling in the standalone SFTP form, aligned the SSH tunnel modal backdrop with connection dialogs, and restored scrolling in multiline fields and key-import modals.

#### 🔌 Plugins, BLE, and MCP

- **BLE Plugin Host APIs, Toolbars, and Floating Overlays**: Added `ble.read` and `ble.write` capabilities alongside `ble.sessions`, `ble.describe`, `ble.read`, `ble.write`, `ble.onNotification`, and `ble.offNotification`, plus manifest-declared terminal toolbar chips and pane-bound floating overlays with automatic focus handover. GATT payloads never enter logs or error messages; because reconnect assigns a new BLE terminal session ID, plugins must re-query `ble.sessions` and re-subscribe after reconnect. (PR [#775](https://github.com/AnalyseDeCircuit/oxideterm/pull/775))
- **MCP Viewport-Independent Terminal History**: Added the `terminals_history` MCP tool so AI clients can paginate through scrollback or screen contents using snapshot slots and `next_cursor` without losing their place when the user scrolls the terminal. (PR [#790](https://github.com/AnalyseDeCircuit/oxideterm/pull/790))

#### 🖥️ UI Chrome, Input Methods, and Platform Compatibility

- **Dark Theme Contrast and Unified Menus**: Improved luminance separation between sidebars/titlebars and workspace surfaces on dark themes (including One Dark) with crisp collapsed activity-bar borders, and unified borders, icon rows, shortcut alignment, hover highlights, and separators across terminal, editor, IDE, SFTP, file manager, tab, Session Manager, and SSH algorithm menus.
- **Toolbar Feedback and Knowledge Dialog Keyboard Handling**: Preserved per-button hover tints on filled toolbar controls and consistent hover alpha on destructive buttons; in the new knowledge-document dialog, `Enter` submits from the title field and `Tab` cycles focus strictly inside the modal until dismissed. (PR [#781](https://github.com/AnalyseDeCircuit/oxideterm/pull/781), [#783](https://github.com/AnalyseDeCircuit/oxideterm/pull/783), [#785](https://github.com/AnalyseDeCircuit/oxideterm/pull/785), [#786](https://github.com/AnalyseDeCircuit/oxideterm/pull/786))
- **Tab-Bar Trackpad Scroll and Editor IME Caret Fixes**: Tab-bar trackpad scrolling locks to the dominant axis to reduce diagonal jitter, and the built-in editor now keeps IME caret position, visibility, buffer selection isolation, and wrapped preedit anchors accurate during composition. (PR [#780](https://github.com/AnalyseDeCircuit/oxideterm/pull/780), [#782](https://github.com/AnalyseDeCircuit/oxideterm/pull/782))
- **GPUI 0.3.12 Upgrade and Native Platform Fixes**: Upgraded patched GPUI to recover malformed compound text in Linux XIM sessions, fix segmented font run kerning under Windows DirectWrite, handle native Windows paths in local project probing, and isolate macOS Core Graphics fallback glyph tables when distinct faces share a PostScript name.

#### 👥 Contributors

Thanks to @idxdy (PR [#773](https://github.com/AnalyseDeCircuit/oxideterm/pull/773)), @allegrox (PR [#775](https://github.com/AnalyseDeCircuit/oxideterm/pull/775), [#793](https://github.com/AnalyseDeCircuit/oxideterm/pull/793), [#796](https://github.com/AnalyseDeCircuit/oxideterm/pull/796)), @HarpeLm (PR [#776](https://github.com/AnalyseDeCircuit/oxideterm/pull/776), [#777](https://github.com/AnalyseDeCircuit/oxideterm/pull/777)), @BilityLeu (PR [#782](https://github.com/AnalyseDeCircuit/oxideterm/pull/782), [#784](https://github.com/AnalyseDeCircuit/oxideterm/pull/784), [#790](https://github.com/AnalyseDeCircuit/oxideterm/pull/790)), @m00nLi (PR [#780](https://github.com/AnalyseDeCircuit/oxideterm/pull/780), [#781](https://github.com/AnalyseDeCircuit/oxideterm/pull/781), [#783](https://github.com/AnalyseDeCircuit/oxideterm/pull/783), [#785](https://github.com/AnalyseDeCircuit/oxideterm/pull/785), [#786](https://github.com/AnalyseDeCircuit/oxideterm/pull/786), [#799](https://github.com/AnalyseDeCircuit/oxideterm/pull/799)) for contributing to this release!

## 2.3.2

OxideTerm 2.3.2 expanded macOS Host Tools and Herdr session management, added command-line launches into a chosen directory, and improved reconnection to saved BLE devices. It also fixed terminal history loss during resizing, input loss when clearing the screen, connection import conflicts, and remote file saves.

#### 🧰 Host Tools and macOS monitoring

- Herdr loads workspaces, tabs and panes per session, with agent status and restore errors. You can create sessions and workspaces, rename objects, split panes, run commands, read recent output, and attach to a session or an unlinked agent. (PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753))
- Stopping a Herdr session, deleting a stopped session, and closing a workspace, tab or pane require confirmation. The panel distinguishes a missing installation, a stopped server and a failed query instead of showing them all as empty lists. (PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753))
- macOS hosts gained Apple GPU utilization and used unified-memory readings. The memory reading shows actual usage rather than a dedicated VRAM capacity; per-process GPU usage is currently unavailable.
- Local macOS monitoring gained per-core CPU readings, and macOS host monitoring gained disk read and write rates.
- Fixed disk capacity appearing as roughly 2 GB with 100% usage on some Linux hosts. Disk samples no longer hit the integer-format limit in older mawk versions.
- Homebrew inventory distinguishes formulae and casks, shows installed versions and available updates, and supports inspection, upgrades and uninstallation.
- macOS services and scheduled tasks show their system or user domain, running state and enabled state. Services support start, stop and restart. Scheduled tasks can be enabled or disabled, and loaded tasks can run immediately. System logs retain timestamps and levels, with errors reported when a query fails.
- Docker reports when its daemon is stopped or unreachable. Passwordless elevation is attempted only for permission errors, and the original error is retained if that retry fails.

#### ⚡ Terminal and workspace

- Narrowing a terminal no longer discards existing history during reflow, and subsequent height changes preserve that content. New output still reclaims history beyond the configured limit, preventing unbounded growth after repeated resizing. (PR [#766](https://github.com/AnalyseDeCircuit/oxideterm/pull/766))
- Clearing the screen preserves the current prompt, input and cursor position, including wrapped input extending offscreen, so typing can continue the same command. (PR [#759](https://github.com/AnalyseDeCircuit/oxideterm/pull/759))
- Holding a dragged tab at either edge keeps the tab strip scrolling, letting you reorder beyond the visible area. The insertion marker follows the scroll position.
- Sidebar content refreshes no longer replay the entrance animation.
- After installing the CLI companion, use `oxideterm terminal --cwd ~/project` to open a chosen directory, optionally adding a program and its arguments after `--`. OxideTerm starts if needed or opens a tab in the existing instance. Arguments are passed literally; shell expressions require an explicit shell. This command uses the application's active data directory and does not accept `--config-dir` or `--profile`.

#### 🔗 Connections and file transfers

- Saved BLE connections try a direct reconnect using the device identity before scanning. If a system or adapter restart clears the OS cache, discovery finds the matching device again. (PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757))
- BLE sessions reuse the verified device link, with bounded retries after notification subscription failures and stale-link cleanup on Linux. Late connection results cannot reopen a terminal after cancellation or session closure. (PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757))
- Accepted redundant zero padding in ECDSA host signatures from some older SSH devices. Connections explicitly using legacy SSH compatibility or SHA-1 group exchange can use 2048-bit groups; ordinary connections retain their existing algorithm and group limits.
- Connection imports match conflicts by name and group while retaining connection-ID matching. Moves and replacements also reserve their destinations, preventing duplicate names within a group during a batch import. Ungrouped aliases follow the same normalization as stored connections. (PR [#769](https://github.com/AnalyseDeCircuit/oxideterm/pull/769))
- SFTP editor saves check whether the remote file changed and report a conflict instead of overwriting it. Saves replace the target through a temporary file. When atomic rename is unavailable, the original is backed up before replacement rather than truncated for a direct write.
- SFTP operations preserve the original identity of non-UTF-8 filenames, preventing distinct files with identical display labels from being confused. Path handling and IDE file mapping use the same identity.
- XMODEM and YMODEM uploads tolerate boot text before negotiation and retry data blocks or transfer completion within a fixed retry limit when acknowledgements time out.
- Terminal takeover waits for a complete tmux control-mode confirmation. Similar control sequences in ordinary output no longer trigger tmux commands directly.

#### 🖥️ Platform compatibility and documentation

- Linux graphics initialization now reads wgpu environment settings. Set `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` to explicitly allow an adapter without conformance certification, as needed in some PanVK environments. Default behavior is unchanged when the variable is unset. (PR [#765](https://github.com/AnalyseDeCircuit/oxideterm/pull/765))
- Updated the feature overview and screenshots across README translations, added a mixed-workspace example and WeChat community links, and documented CLI terminal launches and multiplexer controls.

#### 👥 Contributors

- @idxdy expanded Herdr session, workspace and pane management. (PR [#753](https://github.com/AnalyseDeCircuit/oxideterm/pull/753))
- @allegrox improved direct reconnection and link recovery for saved BLE devices. (PR [#757](https://github.com/AnalyseDeCircuit/oxideterm/pull/757))
- @HarpeLm fixed input preservation on clear, history preservation during resizing, and group-aware import conflicts. (PR [#759](https://github.com/AnalyseDeCircuit/oxideterm/pull/759), [#766](https://github.com/AnalyseDeCircuit/oxideterm/pull/766), [#769](https://github.com/AnalyseDeCircuit/oxideterm/pull/769))
- @alkaid-ops fixed Linux graphics initialization ignoring wgpu adapter environment settings. (PR [#765](https://github.com/AnalyseDeCircuit/oxideterm/pull/765))

## 2.3.1

OxideTerm 2.3.1 brought Host Tools to the local machine: inspect ports, processes and containers without opening an SSH connection. You can also tile terminals that are already running and start several saved tunnels without leaving Session Manager.

#### 🖥️ Local and remote Host Tools

- Select the local machine or an SSH connection to inspect processes, ports, services, logs, filesystems, containers and packages, and run the actions available on that platform. Windows gained winget inspection, upgrade and uninstall by package ID. Windows host actions stay on Windows even when the preferred terminal is WSL. Cancelled or timed-out local captures clean up their process trees. (PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750))
- The terminal multiplexer panel now supports tmux, Zellij and Herdr. Expand a session to inspect tabs and panes, plus workspaces in Herdr. Attach on the selected host, or focus, create, split and close panes where the multiplexer supports it. (PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750))
- Monitoring requests fewer unused Docker, system, log and AMD/Intel GPU fields. Oversized Docker samples are reported as incomplete rather than shown as empty lists. Container state is also available with Docker CLI versions before 20.10.

#### ⚡ Terminal rendering and layout

- Streaming output and scrolling reuse unchanged glyphs and text layouts. In a Windows x64 drawing benchmark rerun, plain streaming text fell from 1,108 to 773 microseconds and mixed Unicode from 1,133 to 824 microseconds. These timings cover the drawing workload, excluding SSH transport. [Benchmark setup and results](https://github.com/AnalyseDeCircuit/oxideterm/blob/v2.3.1/docs/development/performance-and-benchmarking.md#incremental-terminal-drawing-2026-11-03)
- OSC payloads such as titles and hyperlinks are scanned in batches. UTF-8-encoded C1 controls now work across input chunk boundaries, and transparent Powerline separators render correctly over custom backgrounds.
- Tile 2 to 16 open terminals in one tab without reconnecting. Double-click a pane header to enlarge it and restore the original layout, or extract a pane into its own tab.
- Command suggestions recover after shell history navigation. Replacement and execution recheck the current input, so delayed echo cannot overwrite a newer command. Previous and next suggestion shortcuts are configurable and retain their existing defaults.

#### 🔗 SSH, tunnels and file transfers

- The SSH terminal toolbar can show request round-trip time for the active connection. Tabs sharing a connection share its probe. The default interval is 10 seconds; you can change it or disable the display. Timeouts are shown separately from valid readings.
- Starting a tunnel no longer takes you out of Session Manager. Batch starts authenticate once per saved host and start its rules in sequence. Errors identify affected tunnels by name, and the forwarding table shows their saved names.
- The command palette can find and open all saved connection types. SFTP rows and buttons follow the UI font size; hover over a modification date to see local time down to the second.
- Reconnecting a saved BLE device on Linux no longer matches offline devices from the BlueZ cache. (PR [#749](https://github.com/AnalyseDeCircuit/oxideterm/pull/749))

#### 🎛️ Appearance and shortcuts

- Choose standard rounded corners or continuous curves in Appearance. On macOS, you can also rebind the shortcuts for hiding the app and minimizing the window.

#### 👥 Contributors

- @idxdy brought Host Tools to the local machine, added winget actions and improved Windows sampling. (PR [#750](https://github.com/AnalyseDeCircuit/oxideterm/pull/750))
- @allegrox fixed offline device matching during Linux BLE reconnects. (PR [#749](https://github.com/AnalyseDeCircuit/oxideterm/pull/749))

## 2.3.0

Terminal memory is the main change in OxideTerm 2.3.0: redesigned history storage, fewer temporary search allocations, and reclamation of idle caches in background tabs and images. This release also expands Kitty and Sixel graphics support, adds BLE terminals, and improves large-file editing, Markdown previews, and SFTP workflows.

#### ⚡ Substantially lower terminal memory use

##### 20,000 full history rows: from 196.47 MB to 15.50 MB

![Memory for 20,000 history rows at 400 columns: full ASCII falls from 196.47 MB to 15.50 MB; ten color runs per line fall from 196.47 MB to 21.26 MB](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/v2.3.0/.github/release-notes/assets/terminal-memory-2.3.0-comparison.png)

Previously, each character in a full history row stored a full copy of its colors and attributes. Ordinary history rows now store text separately from styles, letting adjacent text share them. This saves memory even when every character is different and every column is filled.

With the same workload of **20,000 history rows × 400 columns, plus 40 screen rows**:

| Full-line text workload | Full-cell baseline | Compact history in this release | Reduction |
| --- | ---: | ---: | ---: |
| Ordinary ASCII text | 196.47 MB | **15.50 MB** | **92.1%** |
| Ten color runs per line | 196.47 MB | **21.26 MB** | **89.2%** |

These figures come from the staged benchmarks for this work; the full-cell baseline already included tail compression. They measure terminal/parser heap allocations in decimal MB. The [terminal benchmark record](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/docs/development/performance-and-benchmarking.md#text-run-history-and-sequential-reads-2026-10-26) documents the environment and each stage.

Repeated tails remain compressed. Rows with frequent style changes use eight-byte compact cells or full cells according to their storage cost. Wide characters, combining marks, hyperlinks, and colors are preserved. Search and copy read compact history directly instead of expanding the entire history to access its contents.

##### Fewer search copies and smaller background-tab caches

- Search shares text snapshots and uses smaller position records for complex Unicode and cross-line matches. In the CJK-and-combining-character regex-hit benchmark, the position-mapping optimization reduced extra peak heap from **119.79 MiB to 74.13 MiB**.
- Hidden terminal tabs release glyph, paint, highlighting, and link-layout caches, rebuilding them when shown. Sessions, selections, scroll positions, and search state remain intact. In the eight-terminal benchmark with seven tabs hidden, additional heap allocations fell from **60.02 MiB to 35.25 MiB**.
- Static terminal images share pixels across placements. Eviction releases the image data held by the backend, and hidden terminals release derived rendering caches. Animations continue to reuse complete frames rather than repeatedly decoding them to shrink the cache.

#### ✨ Graphics and device support

##### Kitty and Sixel: images follow text, animations reuse cached frames

- Kitty now supports Unicode placeholders, virtual placements, and relative positioning. Images can follow placeholder text or a parent image, with placement updates across main/alternate screen switches, partial scrolling, reflow, and history trimming.
- Kitty animations support frame composition, partial updates, transparency, loop counts, pause/resume, loading waits, and frame deletion. Playback reuses complete decoded frames and redraws when the next frame is due.
- Sixel images follow text through scrolling, reflow, and cleanup. Text overwrite or erasure clears only the affected image area; character insertion and deletion move the corresponding image strips. Images keep their native size inside tmux panes and stay within pane boundaries.
- Fixed oversized, clipped, or incorrectly offset images on Retina and other high-DPI displays. Kitty images reaching the bottom of the screen no longer cover subsequent prompts.

##### New BLE terminal connections

With operating-system Bluetooth permission, you can scan adapters and nearby devices, inspect GATT services, and connect to Nordic UART Service or custom services with compatible notification/write characteristics. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))

- Send and display text or hexadecimal data, set input/output line endings separately, and configure local echo, MTU, and write mode. Connections can be saved, edited, reconnected, cloud-synced, and included in encrypted `.oxide` imports and exports. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))
- Choose a group when creating a BLE connection or move an existing profile between groups in Session Manager. (PR [#735](https://github.com/AnalyseDeCircuit/oxideterm/pull/735))
- Improved device identity matching, with a notice when device names are ambiguous. Canceled discovery or connection attempts cannot reopen a session through stale results, and closing a connection cleans up notifications and the device link. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))

#### 🛠️ Changes and fixes

##### Terminal interaction fixes

- Local terminals answer cursor, color, and window-size queries on the background worker without waiting for the UI, fixing programs waiting for replies and replies appearing as Shell input. SSH terminals also answer pixel-size queries. (Issue [#733](https://github.com/AnalyseDeCircuit/oxideterm/issues/733))
- Serial text mode correctly parses valid OSC sequences such as Shell markers and working-directory reports instead of printing them. Handling for malformed startup output remains in place. (Issue [#732](https://github.com/AnalyseDeCircuit/oxideterm/issues/732))

##### Large-file editing and Markdown reading

- Editing, undo, saving, and syntax analysis share chunked text to avoid full-file copies. Batched edits update the text structure once, and large deletions reuse the existing storage for undo.
- Search runs in the background, keeping scans off the UI thread and storing match ranges compactly. Additional heap use in the million-match benchmark fell from **16.00 MiB to 4.78 MiB**.
- Added horizontal viewport segmentation for very long lines and compact wrap/fold maps. Background editors release layout, highlighting, and syntax-tree caches while keeping unsaved text, undo history, and scroll position.
- IDE `.md` files open in preview, with a one-click switch to source. Preview supports mouse selection, copying across paragraphs, and Select All, producing the rendered reading text. Returning to editing preserves focus, unsaved content, and undo history. (PR [#726](https://github.com/AnalyseDeCircuit/oxideterm/pull/726))
- Markdown previews share parsed trees and locate visible content through a height index, reducing repeated traversal when scrolling long documents. IDE, local-file, and SFTP previews reuse parsing for unchanged content and release unused caches after mode changes or close.

Additional layout memory for 10,000 Markdown paragraphs fell from **6.26 MiB to 0.31 MiB**, excluding the original text, parsed tree, glyphs, and images. The [editor memory report](https://github.com/AnalyseDeCircuit/oxideterm/blob/main/docs/development/native-editor-memory.md) documents the editor and Markdown comparison conditions.

##### Image transfers and resource limits

- Kitty supports chunked uploads, compressed payloads, image identifiers, multiple placements, cropping, pixel offsets, layers, and additional deletion selectors. Placements of the same image share data.
- Kitty file and shared-memory transfers can access local resources after per-session authorization, without a private transfer directory. Allow access from the terminal menu beforehand, or grant it after a blocked request and retry. **Remote programs in the session receive this permission too.** It expires on close or reconnect; direct image-data transfers do not need it.
- Sixel decoding checks the complete canvas and memory budget before allocating the required space once. It supports pixel aspect ratios, color registers, transparency, capability and geometry queries, and both fixed-display and text-scrolling modes.
- The default quality profile's per-terminal image retention budget is now **256 MiB**, used as images arrive. Terminal images, decode/upload buffers, and backgrounds share a **512 MiB CPU image budget**; GPU storage is separate. Per-frame and pixel-count limits still apply, with smaller budgets in low-power and compatibility profiles.

##### Images, knowledge, and background memory

- Images decode at their displayed size and load sharper versions after zooming or moving to a higher-DPI display. Updated PNG, JPEG, background-image, and rotated-preview decoding to reduce peak memory when opening large images.
- The default image cache reclaims idle entries by byte usage, and closing an SFTP preview releases its resources. CPU/upload paths keep fewer duplicate pixel buffers, and idle UI memory pools release excess capacity.
- Animated images decode and cache complete frames on load, then reuse them during playback. Visible animations reuse uploaded frames; hidden views stop unnecessary redraws and release their textures.
- Chat history, knowledge storage, and transfer progress use smaller database page-cache budgets. Background knowledge views release rebuildable caches, and statistics no longer scan vectors on every render. Vector-index construction makes fewer copies; saving and loading use streaming I/O with bounded decompression.
- WSL graphical desktops keep one fewer full CPU-frame copy, reducing resident memory at high resolutions.

##### SFTP and session management

- The SFTP sidebar switches between list and tree views, loads subdirectories on demand, and remembers the view preference. The tree handles symbolic-link cycles, and context-menu actions use the selected entry's full path. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Send the selected SFTP directory to its terminal, with a notice if the terminal is busy. Files dropped onto an SSH terminal can upload to its current directory through the corresponding connection. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Path bookmarks save paired local/remote directories, with rename, delete, and per-connection organization. Remote-to-remote tabs do not offer path bookmarks. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Upload and file-picker workflows check for changes to the target connection or directory, preventing uploads to an old destination after navigation. (PR [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729))
- Active SSH sessions are grouped by host and user, show saved connection names, and distinguish ports and jump-host routes so sessions on the same host are easier to identify. (PR [#727](https://github.com/AnalyseDeCircuit/oxideterm/pull/727))

##### SSH, cloud sync, and configuration

- Upgraded the SSH protocol dependency to russh 0.65.0, keeping OxideTerm's existing patches and updating the dependency lock and Nix source configuration.
- SSH `ProxyCommand` helpers no longer open an extra console window on Windows. (PR [#730](https://github.com/AnalyseDeCircuit/oxideterm/pull/730))
- Fixed Alibaba Cloud OSS addressing through its S3-compatible API, supporting official S3 endpoints, native OSS endpoints, and endpoints already qualified with the same bucket name. Setup guidance now covers regions, permissions, and STS Session Tokens. (PR [#725](https://github.com/AnalyseDeCircuit/oxideterm/pull/725))
- Standalone-profile sync respects selected deletion records in both previews and transfers, including upload, download, and `.oxide` import/export. (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731))

##### Window behavior and everyday interactions

- Fixed startup focus and unified closing and exit behavior for main and detached windows. macOS fullscreen hiding can recover from failure, and attempting to quit a locked application shows a clear notice. (PR [#721](https://github.com/AnalyseDeCircuit/oxideterm/pull/721))
- Command-palette search prioritizes names, reduces irrelevant matches from descriptions, and preserves search sources and correct text highlighting. (PR [#722](https://github.com/AnalyseDeCircuit/oxideterm/pull/722))
- Checkbox animations are independent, so toggling one no longer removes another control's checkmark.
- The terminal scrollbar and its hit area are both 8 px wide. Dashboard cards align with the header, and the fixed “capacity 128” readout has been removed because it did not represent an enforced limit.

#### 👥 Contributors

- @BilityLeu: Workspace focus, window closing, and command-palette search improvements (PR [#721](https://github.com/AnalyseDeCircuit/oxideterm/pull/721), [#722](https://github.com/AnalyseDeCircuit/oxideterm/pull/722)).
- @livy: Default Markdown preview and Alibaba Cloud OSS compatibility (PR [#725](https://github.com/AnalyseDeCircuit/oxideterm/pull/725), [#726](https://github.com/AnalyseDeCircuit/oxideterm/pull/726)).
- @idxdy: Active-session grouping, SFTP directory and transfer workflows, and the Windows `ProxyCommand` console fix (PR [#727](https://github.com/AnalyseDeCircuit/oxideterm/pull/727), [#729](https://github.com/AnalyseDeCircuit/oxideterm/pull/729), [#730](https://github.com/AnalyseDeCircuit/oxideterm/pull/730)).
- @allegrox: BLE terminal connections and BLE profile grouping (PR [#731](https://github.com/AnalyseDeCircuit/oxideterm/pull/731), [#735](https://github.com/AnalyseDeCircuit/oxideterm/pull/735)).

Full change range: [v2.2.6…v2.3.0](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.6...v2.3.0).

## 2.2.6

OxideTerm 2.2.6 fixes Shell integration line endings in Windows builds and improves updating and verifying damaged installations. It includes all changes from 2.2.5: connection-scoped tabs, quick-command group filtering and icon colors, standalone SSH tunnels, and optional command-output folding. It unifies terminal and editor search and supports opening the remote IDE in the current terminal environment. The release also improves interface motion, privilege authentication, light/dark appearance schemes, plugin connection sync, and RDP display layouts, while fixing CJK selections, file links, SSH Agent handling, and file access on restricted servers.


#### 🛠️ Shell integration fixes

- Fixed Windows builds embedding CRLF line endings in bundled Shell scripts, causing syntax errors when remote Bash loaded them. The fix also covers local Shell integration, WSL launch scripts, and editor adapter scripts. (Issue [#720](https://github.com/AnalyseDeCircuit/oxideterm/issues/720))
- Existing older integrations can be rewritten through Update; mismatched contents or missing files at the current version can be restored through Repair. Only OxideTerm's bundled files and marked startup references are replaced, and unchanged startup files are not rewritten.
- Installation, updates, and repairs now read back and verify the complete contents. Write failures or verification mismatches remain retryable, and success is reported only after verification.

#### 🗂️ Workspace and tabs

- The title-bar scope selector shows all tabs, global pages, local terminals, or tabs for one connection, remembering the selected page in each scope. Filtered scopes show visible and total counts and a Show All action; clearing the filter preserves the current page.
- Scope names are centered in the title bar. Tab widths account for titles and controls, improving long titles, close buttons, and horizontal scrolling.
- Added compact workspace actions and a background-task summary to the title bar, with navigation to the associated work. Tooltips transition more smoothly when moving, switching, or disappearing, and Zen-mode hints reflect configured shortcuts.
- Moved the assistant and host tools to the right activity rail, grouped tools by purpose, and clarified their icons. Overflow appears only when the rail runs out of space.

#### ⚡ Quick commands

- Added a fixed group selector with search to the left of the quick bar while commands scroll independently on the right. The selection persists across restarts independently of management-panel filtering; deleting a group returns to All Groups, and empty groups remain switchable. (Issue [#717](https://github.com/AnalyseDeCircuit/oxideterm/issues/717))
- Group icons support custom colors, validation, and resetting to the theme color. Commands inherit their group's color, which is preserved in saved data, import/export, and cloud sync.
- Long command names use an ellipsis, with the full name and command preview available on hover. Long previews have line and character limits to avoid covering the terminal; ordering remains in the management panel.

#### 🔎 Search and remote IDE

- Unified search controls across terminals, the IDE, and SFTP editors, including case sensitivity, regular expressions, and multiline input. Editors support capture-group replacement and Replace All. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Terminal search starts near the current viewport and reanchors navigation after manual scrolling. Matches update during ongoing output, and CJK highlight ranges use the correct cell widths. Editors can scroll the final line into view and coordinate horizontal scrolling with cursor and search navigation. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Improved newline entry in multiline find/replace, search focus in detached windows, and automatic scrolling when dragging a text selection to editor edges.
- Remote IDE access can use SFTP or SSH; SSH supports pure Shell access or an agent installed or reused on demand. Convert to IDE from an existing terminal preserves its current user, container, and directory and supports returning to the original terminal. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- Agent installation shows progress, file reads detect binary content early, and saves are serialized per file while retaining conflict checks. Pure Shell search has bounded results and execution, and remote save temporaries use restricted permissions. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- The IDE file-tree divider is draggable. File-access choices use themed application dialogs with keyboard support.

#### ⌨️ Terminal and Shell integration

- Added opt-in command-output folding. Completed output can be collapsed while retaining a summary, exit status, and an expand action. Fold ranges survive window resizing, with clearer gutter markers.
- Terminal triggers support click actions, menu entries, and hover hints for matched text, with matched content and named captures available in text and addresses.
- Shell integration reports the working directory, command boundaries, and exit status, coordinating native and injected Shell markers. Remote integration distinguishes installation, updates, and repairs and supports deferring an update; changes take effect in new terminals.
- Hovering Unix timestamps shows local time. Clicking supported archive paths generates an extraction command for the current Shell and available tools, with a preview before inserting it into the command bar.
- Fixed translucent selection backgrounds being painted twice over wide CJK characters and applied theme selection colors and opacity correctly. Windows file links now handle drive letters, network shares, Unicode, and special characters.
- Configured middle/right-click paste takes precedence over application mouse tracking. Fixed Kitty images disappearing during synchronized redraws and improved monospace font fallback and unavailable-font notices.
- Local Shell executables can be overridden per device or restored to automatic detection. These paths are excluded from cross-device settings exports.
- Deleting saved Telnet, Mosh, or serial profiles removes their associated command history, and asynchronous restoration cannot bring deleted history back. Empty retirement prefixes no longer risk clearing all history. (PR [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712))

#### 🔌 SSH, tunnels, and device connections

- Added standalone SSH tunnel profiles for local, remote, and dynamic SOCKS5 forwarding, with Save and Start and optional application-startup activation. Tunnels can run without a terminal pane; profiles support cloud sync and encrypted `.oxide` import/export. Exiting the application stops the tunnels.
- SSH Agent authentication tries all identities before RSA algorithm retries, avoiding premature exhaustion of the server's authentication budget. Multiple Shell channels on one physical connection reuse accepted Agent forwarding.
- SFTP reuses available channels when the server limits SSH sessions, reducing failures caused by opening additional sessions.
- Host tools support servers that reject exec or require Shell/PTY access and correctly handle echoed probe commands. Commands whose results are unknown after submission are not automatically replayed. (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701))
- Telnet send and receive line endings are configurable independently. XMODEM upload blocks can use 128 or 1024 bytes.

#### 🔑 Privilege credentials and authentication

- Common SSH privilege credentials support host wildcards, with connection-specific credentials taking precedence over host matches and generic defaults. A unique match can optionally be filled and submitted automatically. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Prompt types and response modes are configured independently: password only, password followed by a separate TOTP response, or a combined password-and-TOTP response. Two-stage verification supports separate prompt matching and user hints; repeated second-factor requests fall back to manual input. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Encrypted connection exports include only common privilege credentials matching the connection's host and the TOTP credentials they reference. Imported copies remain scoped to the connection. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Metadata-only credential imports retain existing keychain references when identity, type, and connection scope match. Replacements clean up old secrets, and deferred cleanup preserves references still in use. (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703))
- Credential save failures retain the original persistence error. Failed cleanup is queued for retry rather than masking the save failure. (PR [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706))

#### 🎨 Appearance and AI

- Choose fixed light, fixed dark, or system-following appearance, configure application and terminal themes independently for each scheme, and assign the current appearance to a scheme.
- Unified transitions across sidebars, selection highlights, dialogs, notifications, and button feedback. Rapid changes and reversals continue smoothly from the current state instead of restarting and jumping.
- Interface motion consistently follows the Normal, Fast, Reduced, and Off profiles. Reduced removes movement and rotation while retaining subtle fades; Off updates the interface immediately without waiting for animations.
- The Knowledge workspace's Notes header now matches the navigation sidebar's translucent theme background for clearer structure over background media.
- Network requests use the operating system's certificate trust store, including installed corporate or proxy CAs. Model-refresh failures show clearer errors. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Nix packages preserve explicit certificate environment overrides and prefer host certificates. Model-refresh notifications avoid exposing raw server error bodies or credentials. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Fixed model-list discovery for custom OpenAI-compatible endpoints. Conversation images now appear above the text bubble.

#### 🧩 Plugin connections and remote desktops

- Plugins can provide live workbenches and persistent connection types that can be opened, edited, and deleted in Session Manager.
- Plugin connection profiles and credentials support cloud sync and encrypted `.oxide` import/export, including previews, change merging, and sensitive-data selection.
- Unified RDP single- and multi-monitor sizing: single-monitor resolution follows the window, while multi-monitor sessions use the active display layout and window resizing changes only local scaling. Improved layout updates when the internal display is disabled, external displays change, or sessions reconnect, preventing window dimensions from overriding multi-monitor layouts.
- macOS release packages use a newer SDK to align the system-control styling baseline. Intel and Apple Silicon builds explicitly target macOS 13.0 as the minimum, fixing build-version verification failures for Intel packages.

#### 👥 Contributors

- @BilityLeu: Shell-only SSH host-tool compatibility, remote IDE access in the terminal environment, and terminal/editor search improvements (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701), [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716), [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)).
- @m00nLi: Privilege-credential persistence and cleanup, and command-history deletion/restoration consistency (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703), [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706), [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)).
- @idxdy: Host matching, automatic filling, two-stage privilege authentication, and system certificate trust (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708), [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)).

#### 📌 Usage and upgrade notes

- If remote Shell integration was installed using 2.2.5, update the application, run integration Update or Repair for affected hosts, and open a new terminal after success. Updating the application alone does not immediately rewrite every remote host. Automatic integration updates during the checks for a new remote terminal; Ask mode requires confirmation. Local integration scripts are regenerated when a new local terminal is opened.

- The RDP display and resize-renegotiation fixes require RDP plugin 0.2.0, which requires OxideTerm 2.2.5 or later.
- Before converting the current terminal to IDE mode, return to an idle Shell prompt and handle any pending input. Terminal input is paused during conversion. Pure Shell file access requires Linux with GNU find, stat, grep, and coreutils; agent mode installs or reuses an agent in the selected environment.
- Automatic privilege filling is opt-in. A common SSH credential with the host pattern `*` applies to every host; configure patterns for the intended scope.
- Full changelog: [v2.2.4…v2.2.6](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.4...v2.2.6).

## 2.2.5

OxideTerm 2.2.5 adds connection-scoped tabs, quick-command group filtering and icon colors, standalone SSH tunnels, and optional command-output folding. It unifies terminal and editor search and supports opening the remote IDE in the current terminal environment. The release also improves interface motion, privilege authentication, light/dark appearance schemes, plugin connection sync, and RDP display layouts, while fixing CJK selections, file links, SSH Agent handling, and file access on restricted servers.

#### 🗂️ Workspace and tabs

- The title-bar scope selector shows all tabs, global pages, local terminals, or tabs for one connection, remembering the selected page in each scope. Filtered scopes show visible and total counts and a Show All action; clearing the filter preserves the current page.
- Scope names are centered in the title bar. Tab widths account for titles and controls, improving long titles, close buttons, and horizontal scrolling.
- Added compact workspace actions and a background-task summary to the title bar, with navigation to the associated work. Tooltips transition more smoothly when moving, switching, or disappearing, and Zen-mode hints reflect configured shortcuts.
- Moved the assistant and host tools to the right activity rail, grouped tools by purpose, and clarified their icons. Overflow appears only when the rail runs out of space.

#### ⚡ Quick commands

- Added a fixed group selector with search to the left of the quick bar while commands scroll independently on the right. The selection persists across restarts independently of management-panel filtering; deleting a group returns to All Groups, and empty groups remain switchable. (Issue [#717](https://github.com/AnalyseDeCircuit/oxideterm/issues/717))
- Group icons support custom colors, validation, and resetting to the theme color. Commands inherit their group's color, which is preserved in saved data, import/export, and cloud sync.
- Long command names use an ellipsis, with the full name and command preview available on hover. Long previews have line and character limits to avoid covering the terminal; ordering remains in the management panel.

#### 🔎 Search and remote IDE

- Unified search controls across terminals, the IDE, and SFTP editors, including case sensitivity, regular expressions, and multiline input. Editors support capture-group replacement and Replace All. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Terminal search starts near the current viewport and reanchors navigation after manual scrolling. Matches update during ongoing output, and CJK highlight ranges use the correct cell widths. Editors can scroll the final line into view and coordinate horizontal scrolling with cursor and search navigation. (PR [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719))
- Improved newline entry in multiline find/replace, search focus in detached windows, and automatic scrolling when dragging a text selection to editor edges.
- Remote IDE access can use SFTP or SSH; SSH supports pure Shell access or an agent installed or reused on demand. Convert to IDE from an existing terminal preserves its current user, container, and directory and supports returning to the original terminal. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- Agent installation shows progress, file reads detect binary content early, and saves are serialized per file while retaining conflict checks. Pure Shell search has bounded results and execution, and remote save temporaries use restricted permissions. (PR [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716))
- The IDE file-tree divider is draggable. File-access choices use themed application dialogs with keyboard support.

#### ⌨️ Terminal and Shell integration

- Added opt-in command-output folding. Completed output can be collapsed while retaining a summary, exit status, and an expand action. Fold ranges survive window resizing, with clearer gutter markers.
- Terminal triggers support click actions, menu entries, and hover hints for matched text, with matched content and named captures available in text and addresses.
- Shell integration reports the working directory, command boundaries, and exit status, coordinating native and injected Shell markers. Remote integration distinguishes installation, updates, and repairs and supports deferring an update; changes take effect in new terminals.
- Hovering Unix timestamps shows local time. Clicking supported archive paths generates an extraction command for the current Shell and available tools, with a preview before inserting it into the command bar.
- Fixed translucent selection backgrounds being painted twice over wide CJK characters and applied theme selection colors and opacity correctly. Windows file links now handle drive letters, network shares, Unicode, and special characters.
- Configured middle/right-click paste takes precedence over application mouse tracking. Fixed Kitty images disappearing during synchronized redraws and improved monospace font fallback and unavailable-font notices.
- Local Shell executables can be overridden per device or restored to automatic detection. These paths are excluded from cross-device settings exports.
- Deleting saved Telnet, Mosh, or serial profiles removes their associated command history, and asynchronous restoration cannot bring deleted history back. Empty retirement prefixes no longer risk clearing all history. (PR [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712))

#### 🔌 SSH, tunnels, and device connections

- Added standalone SSH tunnel profiles for local, remote, and dynamic SOCKS5 forwarding, with Save and Start and optional application-startup activation. Tunnels can run without a terminal pane; profiles support cloud sync and encrypted `.oxide` import/export. Exiting the application stops the tunnels.
- SSH Agent authentication tries all identities before RSA algorithm retries, avoiding premature exhaustion of the server's authentication budget. Multiple Shell channels on one physical connection reuse accepted Agent forwarding.
- SFTP reuses available channels when the server limits SSH sessions, reducing failures caused by opening additional sessions.
- Host tools support servers that reject exec or require Shell/PTY access and correctly handle echoed probe commands. Commands whose results are unknown after submission are not automatically replayed. (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701))
- Telnet send and receive line endings are configurable independently. XMODEM upload blocks can use 128 or 1024 bytes.

#### 🔑 Privilege credentials and authentication

- Common SSH privilege credentials support host wildcards, with connection-specific credentials taking precedence over host matches and generic defaults. A unique match can optionally be filled and submitted automatically. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Prompt types and response modes are configured independently: password only, password followed by a separate TOTP response, or a combined password-and-TOTP response. Two-stage verification supports separate prompt matching and user hints; repeated second-factor requests fall back to manual input. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Encrypted connection exports include only common privilege credentials matching the connection's host and the TOTP credentials they reference. Imported copies remain scoped to the connection. (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708))
- Metadata-only credential imports retain existing keychain references when identity, type, and connection scope match. Replacements clean up old secrets, and deferred cleanup preserves references still in use. (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703))
- Credential save failures retain the original persistence error. Failed cleanup is queued for retry rather than masking the save failure. (PR [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706))

#### 🎨 Appearance and AI

- Choose fixed light, fixed dark, or system-following appearance, configure application and terminal themes independently for each scheme, and assign the current appearance to a scheme.
- Unified transitions across sidebars, selection highlights, dialogs, notifications, and button feedback. Rapid changes and reversals continue smoothly from the current state instead of restarting and jumping.
- Interface motion consistently follows the Normal, Fast, Reduced, and Off profiles. Reduced removes movement and rotation while retaining subtle fades; Off updates the interface immediately without waiting for animations.
- The Knowledge workspace's Notes header now matches the navigation sidebar's translucent theme background for clearer structure over background media.
- Network requests use the operating system's certificate trust store, including installed corporate or proxy CAs. Model-refresh failures show clearer errors. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Nix packages preserve explicit certificate environment overrides and prefer host certificates. Model-refresh notifications avoid exposing raw server error bodies or credentials. (PR [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718))
- Fixed model-list discovery for custom OpenAI-compatible endpoints. Conversation images now appear above the text bubble.

#### 🧩 Plugin connections and remote desktops

- Plugins can provide live workbenches and persistent connection types that can be opened, edited, and deleted in Session Manager.
- Plugin connection profiles and credentials support cloud sync and encrypted `.oxide` import/export, including previews, change merging, and sensitive-data selection.
- Unified RDP single- and multi-monitor sizing: single-monitor resolution follows the window, while multi-monitor sessions use the active display layout and window resizing changes only local scaling. Improved layout updates when the internal display is disabled, external displays change, or sessions reconnect, preventing window dimensions from overriding multi-monitor layouts.
- macOS release packages use a newer SDK to align the system-control styling baseline. Intel and Apple Silicon builds explicitly target macOS 13.0 as the minimum, fixing build-version verification failures for Intel packages.

#### 👥 Contributors

- @BilityLeu: Shell-only SSH host-tool compatibility, remote IDE access in the terminal environment, and terminal/editor search improvements (PR [#701](https://github.com/AnalyseDeCircuit/oxideterm/pull/701), [#716](https://github.com/AnalyseDeCircuit/oxideterm/pull/716), [#719](https://github.com/AnalyseDeCircuit/oxideterm/pull/719)).
- @m00nLi: Privilege-credential persistence and cleanup, and command-history deletion/restoration consistency (PR [#703](https://github.com/AnalyseDeCircuit/oxideterm/pull/703), [#706](https://github.com/AnalyseDeCircuit/oxideterm/pull/706), [#709](https://github.com/AnalyseDeCircuit/oxideterm/pull/709), [#712](https://github.com/AnalyseDeCircuit/oxideterm/pull/712)).
- @idxdy: Host matching, automatic filling, two-stage privilege authentication, and system certificate trust (PR [#708](https://github.com/AnalyseDeCircuit/oxideterm/pull/708), [#718](https://github.com/AnalyseDeCircuit/oxideterm/pull/718)).

#### 📌 Usage and upgrade notes

- The RDP display and resize-renegotiation fixes require RDP plugin 0.2.0, which requires OxideTerm 2.2.5 or later.
- Before converting the current terminal to IDE mode, return to an idle Shell prompt and handle any pending input. Terminal input is paused during conversion. Pure Shell file access requires Linux with GNU find, stat, grep, and coreutils; agent mode installs or reuses an agent in the selected environment.
- Automatic privilege filling is opt-in. A common SSH credential with the host pattern `*` applies to every host; configure patterns for the intended scope.
- Full changelog: [v2.2.4…v2.2.5](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.4...v2.2.5).

## 2.2.4

OxideTerm 2.2.4 adds image input, tool-result images, Xiaomi MiMo, and independently configured DeepSeek web search and page reading to OxideSens. It also improves SSH privilege credentials, command history, file navigation, and offline forwarding management, reorganizes settings and onboarding, and fixes cloud-sync initialization, host monitoring, and SSH reconnection.

#### 🖼️ AI image input and tool-result images

- Conversations accept pasted images and image files, with removable thumbnails in the composer. Sent attachments are saved with the conversation and remain available when reopening history.
- Image input supports OpenAI Chat Completions, Responses, Anthropic, and Gemini interfaces. Images undergo format, size, and request-budget checks and are resized before sending. Context budgeting includes estimated image tokens; unspecified pricing rules remain provisional, and provider-reported usage is authoritative.
- Corrected model capability detection: models known to lack image support show an error when adding attachments, while unknown custom models are no longer treated as text-only. Image capability can still be specified in settings.
- Switching to a text-only model with images in the conversation context asks whether to retain the images in history and continue with text only, rather than deleting the attachments.
- Tool-result images now flow through tool messages, model requests, and conversation storage, including MCP image results and ACP host-tool replies. Attachments remain separate from ordinary tool text output.
- Added Xiaomi MiMo provider configuration, with image-capability and reasoning-setting support for its models.

#### 🌐 Independent web tools and global subagent settings

- Added DeepSeek web search and page-reading tools with a search account configured separately from the chat model. Global AI settings can use a saved official DeepSeek configuration so other chat models can access the search service through tools.
- Search and page-reading results show source links and distinguish authentication errors, insufficient balance, rate limits, unavailable pages, and request failures. Page reading accepts supported public HTTP/HTTPS URLs.
- Subagent enablement, default model, and concurrency limits are now global. Conversations share the concurrency limit, and waiting tasks release their running slots. Disabling subagents prevents new subtasks while allowing running tasks to finish.
- Tool settings distinguish tool availability from automatic approval. Unchecked entries in the automatic-approval list can still run after confirmation; disabled tools cannot run. Subagents retain their parent task's allowed tools and approval rules.

#### 🔑 SSH privilege credentials and one-time passwords

- Added a common SSH privilege-credential scope for sudo, su, and custom password prompts. Connection-specific matches take priority, and local terminals retain a separate scope.
- At a password prompt, Enter fills a single matching credential. Multiple matches open a chooser showing name, type, and source, with arrow-key, Enter, mouse, and Esc support. Manual input or switching terminals closes the chooser.
- Full connection sync includes common SSH credentials when sensitive-credential sync is enabled; syncing selected connections leaves the common scope unchanged. Encrypted connection exports that include passwords carry connection-scoped copies, which do not become global defaults on import.
- Shared TOTP credentials now support editing connection bindings in settings, with replacements applied on save. CLI connection creation and editing can select an existing TOTP credential by name or ID, or remove its binding.

#### ⌨️ Command history and quick commands

- Saved SSH, Telnet, Mosh, and serial connections can optionally retain command history on this device across restarts. Restored history suggestions for Telnet, Mosh, and serial text consoles.
- History supports current-connection and all-connection scopes, pausing recording for a connection, deleting individual entries, and clearing history. Retention is configurable, with up to 10,000 entries across saved connections.
- Quick-command rules can match host addresses, connection names, or all fields, using wildcards and comma-separated patterns.
- Simplified the history scope selector and coordinated wallpaper-backed surfaces in the terminal input bar, quick-command panel, and command sender.

#### 📁 File navigation and port forwarding

- Added Go to Terminal Directory in SFTP, using the current or most recently used terminal on the same server, including detached SFTP windows. The customizable default shortcut is `⌘⇧G` on macOS and `Ctrl+Shift+G` on Windows/Linux. Terminal navigation does not automatically move the file browser.
- Local File Manager favorites can be reordered by dragging, and the favorites sidebar can be resized or reset by double-clicking its edge. Order and width are saved; system folders and drives keep their positions.
- Saved forwarding rules remain visible and editable while disconnected and can be saved or deleted offline. Save and Start uses the existing SSH connection flow without opening an extra terminal. (Issue [#694](https://github.com/AnalyseDeCircuit/oxideterm/issues/694))
- Stopping a forward retains its rule and disables automatic startup. Manually stopped rules remain stopped after reconnection; interrupted forwards retain their identity, and cleanup from an old connection does not affect its replacement.

#### 🎨 Settings, skills, and onboarding

- Unified setting labels, descriptions, control alignment, and narrow-window wrapping, while retaining suitable layouts for paths, proxy forms, numeric fields with units, and background previews.
- Skill management now offers name and description search, scope filtering, enabled counts, expandable details, and diagnostics for invalid, unreadable, or overridden skills, plus an Open Containing Folder action. Disabling a skill preserves its files.
- Reorganized AI provider and context pages to distinguish the current chat configuration, search-service configuration, and advanced context-capacity settings, with clearer tool-approval and subagent scope descriptions.
- External MCP controls separate the endpoint, listening port, pending approvals, and client permissions. Fine-grained permissions are grouped by function, with tool access and approval mode configured separately and existing permission semantics preserved.
- Coordinated wallpaper-backed tabs, cards, input controls, and terminal panels, limited accumulated opacity in nested surfaces, and softened sidebar separators. Text, accents, and media retain their own rendering rules.
- Refined the five-page onboarding flow with consistent widths and spacing, side-by-side connection steps and feature introductions, and expandable additional features. AI switches appear earlier, the background gallery has a bounded height, and the final page uses compact actions without duplicate shortcuts.

#### 🛠️ Connections, monitoring, and sync fixes

- SSH connection failures now reset only panes still waiting for a connection, preserving reconnects already starting a shell and preventing duplicate attempts. (PR [#682](https://github.com/AnalyseDeCircuit/oxideterm/pull/682))
- Fixed loss of temporary-node cleanup state when a reconnect and a new terminal open share a node and the reconnect pane is closed. (PR [#685](https://github.com/AnalyseDeCircuit/oxideterm/pull/685))
- X11 forwarding reports per-terminal negotiation success, missing local display or authorization, server rejection, and timeouts. Windows guidance now explains the local X server requirement; the SSH server assigns the remote `DISPLAY`.
- Remote platform detection explicitly uses a POSIX shell and supports SSH servers that accept interactive shell requests but reject exec requests. Unsupported shells no longer trigger repeated automatic integration-check notices.
- Host monitoring samples immediately on opening and retains existing data during refresh until replacements arrive. It distinguishes environment detection, unknown systems, and sampling failures, with a retry action. Fixed tooltip state leaking between list rows.
- Disconnected or failed VNC viewers remain stopped until an explicit reconnect instead of restarting during a redraw.
- Fixed first-sync initialization against WebDAV servers that return 409 when a sync directory's ancestor is missing. Failed or canceled initial sync attempts allow password setup to be retried, while existing encrypted data continues to use the password-rotation flow.
- Corrected scheduling of workspace startup and lifecycle timers for more consistent notification, background-state, and UI updates.

#### 📦 Build environments

- The Nix development shell now exposes graphics runtime-library paths and includes `libdrm` and Mesa, allowing `cargo run` inside `nix develop` to locate the required libraries. This fixes the development environment; reported packaged-app startup failures still require separate investigation. (PR [#688](https://github.com/AnalyseDeCircuit/oxideterm/pull/688))
- macOS builds locate the installed Metal toolchain through Xcode instead of relying solely on the default tool path. Metal Toolchain must still be installed locally.

#### 👥 Contributors

- @m00nLi: SSH reconnect-state and temporary-node cleanup fixes (PR [#682](https://github.com/AnalyseDeCircuit/oxideterm/pull/682), [#685](https://github.com/AnalyseDeCircuit/oxideterm/pull/685)).
- @sincerely-hello-world: Nix development-shell graphics runtime configuration (PR [#688](https://github.com/AnalyseDeCircuit/oxideterm/pull/688)).

#### 📌 Usage and upgrade notes

- Saving command history locally is off by default. When enabled, complete commands are written to an unencrypted local file, including any passwords or tokens in arguments. Recording begins when enabled; the default retention is 90 days, and 0 retains history indefinitely.
- Web tools require tool calling and an official DeepSeek account. Search queries and page URLs are sent to DeepSeek, and search and page-reading requests are billed separately.
- Image support depends on the actual model and endpoint. Estimated image tokens do not replace the provider's billing data.
- Full changelog: [v2.2.3…v2.2.4](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.3...v2.2.4).

## 2.2.3

OxideTerm 2.2.3 adds animated backgrounds, composable visual effects, and on-demand background packs, with complete appearance profiles for the system's light and dark modes and a redesigned first-run guide. It also makes cloud download, merge, and upload directions explicit and fixes SSH session reconnection, Linux paste editing, macOS remote desktop file clipboard synchronization, and update handling for installed and portable builds.

#### 🎨 Complete light and dark appearances and background editing

- Follow System Appearance now supports separate light and dark profiles, each containing an application theme, terminal theme, and background. System appearance changes update the interface, existing terminals, and background together without reconnecting sessions.
- Background settings separate image or video media, overlay effects, and interactions. Generated effects can stand alone or be layered over images, animations, and videos.
- Added nine-point alignment to control which part of a background remains visible after cropping. Media opacity, blur, a readability overlay, background scope, and enabled pages can be configured separately.
- Theme and editor previews show the background, transparency, and crop together. Theme editing uses a separate draft; cancellation restores the previous appearance.
- Media cards show their file format at the top left, retain deletion at the top right, and identify the active item. Fixed missing thumbnails for some videos and imported images.
- Controls now reflect the selected media and effect, hiding irrelevant playback-speed controls for static content. Fixed pointer offsets in new sliders and settings scroll jumps after changing options.

#### ✨ Generated effects and background interactions

- Added subtle texture, fog glow, light tides, combined tides and particles, meteors, depth particles, and water caustics. Effects expose applicable strength, color, size, speed, direction, roughness, sheen, or density controls, with default colors derived from the current theme.
- Effect strength and media opacity are independent. Strength behaves consistently with or without media, improving overlays that were too faint on images, videos, and animations.
- Added an optional Pause Effects While Typing setting. Animated media and effects pause during continuous input and resume approximately one second after typing stops.
- Added background parallax for static images and effect layers. Depth-particle layers move by different amounts while terminal text stays fixed.
- Added slow camera motion for static images, with pan, zoom-in, and zoom-out options, adjustable amount and speed, and edge coverage throughout the repeating motion.
- Added all-day lighting that gradually changes background light and color with local time, with morning, afternoon, evening, and night previews. Application and terminal themes continue to follow their configured light and dark profiles.
- Background changes now transition smoothly. Playback pauses when the window is inactive, hidden, or minimized and follows the existing reduced-motion settings.

#### 🎬 Native video playback and on-demand background packs

- Video backgrounds use macOS system media decoding, Windows Media Foundation, and Linux GStreamer. Native video buffers or textures can enter the corresponding graphics backend to reduce CPU copies and repeated uploads where supported.
- Software decoding and pixel-upload paths remain available. Automatic mode adjusts playback dimensions and frame rate under sustained processing load while preserving manually configured limits. Hardware acceleration depends on the device, driver, and video format.
- Backgrounds and previews share media processing results, schedule presentation by video time, and bound decode-ahead work and buffering. Supported paths perform scaling, cropping, and blur in the graphics backend.
- Fixed missing Windows video thumbnails and backgrounds when decoded buffers omit their row stride. Fixed color and opacity handling for opaque videos resized at 4K through the software path.
- Linux packages now include media decoding components and locate the bundled plugin scanner so packaged applications can discover their decoder support.
- Added a Background Media marketplace category and a Get More Backgrounds entry in the media library. Videos are distributed independently as optional packs; the application retains its existing static backgrounds.
- Installing a pack imports its declared media into the current configuration's library, including the portable data directory. Installation leaves the current theme and background unchanged. Imported media remains after uninstalling the pack and can be deleted separately from the library.
- The published OxideTerm Backgrounds 1.0.0 pack provides two original 3840 × 2160, 24 fps, 16-second loops, Dawn Mist and Night Flow, for light and dark appearances. Installation requires this host release or a later version.

#### 🧭 First-run guide and interface experience

- Reorganized onboarding into five pages: Welcome and Notices, Appearance, Connections and Operations, AI and Command Line, and Getting Started. Wide windows use columns; narrow windows adapt the layout, and the content area follows the window size.
- The first page uses a separate application mark and title, retaining language selection and essential information. Theme preview is concentrated on Appearance, and the final page focuses on opening a terminal, creating a connection, and importing connections.
- Centered step navigation and page numbering, reused existing entry and switching animations, made button colors follow the theme, and rewrote guidance more directly.
- New users see onboarding without the old-version migration introduction. Completion is saved before closing to avoid showing the guide again after restart; a failed save keeps the guide open with a message. (Issue [#666](https://github.com/AnalyseDeCircuit/oxideterm/issues/666))
- Translucent panels and sidebar regions now have softer edge definition that follows the theme and opacity, improving abrupt separators over backgrounds. Background and media rendering retain rounded clipping.
- Connection forms use installed-plugin state instead of repeatedly probing external programs during rendering. SSH agent discovery also avoids blocking probes, improving responsiveness when opening forms and switching remote desktop pages on Windows.
- Updated Windows background and interface rendering to reduce repeated graphics work. Fixed overlay dismissal states that depended on wall-clock time so they use the interface animation clock consistently.

#### ☁️ Cloud sync direction and first-device downloads

- Added a read-only View Cloud Configuration entry to inspect remote configuration before applying it.
- Sync previews explicitly offer Use Cloud Configuration, Merge Local and Cloud, and Update Cloud from This Device, with matching explanations and confirmation buttons.
- A new device discovering existing cloud configuration defaults to previewing Use Cloud Configuration. Confirmation downloads and applies it, establishes a sync baseline, and does not upload local defaults. Initial automatic sync also requires explicit confirmation. (Discussion [#663](https://github.com/AnalyseDeCircuit/oxideterm/discussions/663))
- Local preview edits remain in the plan; cancellation does not advance the saved sync baseline. Merging re-reads current local configuration to include edits made during the preview. All directions preserve excluded scope, and downloads require choices for conflicts already present in the cloud.
- Download completion records the correct cloud state and download history, retaining existing recovery and sync-password-change flows.

#### 🔌 Terminal, SSH, SFTP, and remote desktop fixes

- After a remote SSH shell exits, its reconnect button or Enter restores the session in the original pane, preserving pane identity and scrollback. SFTP, forwarding, and other consumers retain their ownership of the shared connection. (Issue [#669](https://github.com/AnalyseDeCircuit/oxideterm/issues/669))
- Remote shell integration failures now explain the cause, including unavailable SFTP, unsupported shells, read/write permissions, and incomplete installation, and clarify whether the SSH terminal remains usable. (Issue [#664](https://github.com/AnalyseDeCircuit/oxideterm/issues/664))
- Fixed the Linux multiline paste editor accepting Backspace and Delete but not typed characters. Text reaches the existing editor, editing keys are not forwarded to the background terminal, and content is sent only after confirming the paste. (Issue [#677](https://github.com/AnalyseDeCircuit/oxideterm/issues/677))
- Fixed SFTP mouse release clearing drag state before completing a drop, restoring upload, download, and conflict handling across panes.
- Fixed macOS RDP file clipboard synchronization. Connecting or returning to the window advertises locally copied files so the remote menu can recognize available files without a preceding paste shortcut, while avoiding echoing remote-origin files. (Issue [#670](https://github.com/AnalyseDeCircuit/oxideterm/issues/670))
- Fixed workspace reentry when closing a Linux window through its client-side titlebar.

#### 📦 Updates and portable builds

- Update completion releases the current workspace update before saving history and quitting, fixing the macOS old process reporting a crash during update shutdown.
- Windows in-app updates now launch the helper from the application, wait for the old process to exit, replace files, and start the new version, avoiding duplicate helper launches from the installer that interfered with automatic restart.
- Portable storage preserves the running package's update format: macOS application bundles, Linux AppImages, and extracted portable builds each select their corresponding package.
- macOS application replacement preserves bundle-local portable markers, configuration, and data directories, with rollback if replacement or data restoration fails.

#### 📌 Upgrade notes

- Background effects, typing pauses, parallax, camera motion, and all-day lighting are optional. Disable them for a static appearance. Playback performance and acceleration depend on hardware, drivers, and media formats; resolution and frame rate can be set manually instead of using automatic mode.
- Video packs are installed on demand from the marketplace and are not bundled with the application. Imported videos occupy space in the current configuration's data directory; uninstalling a plugin does not automatically delete imported media.
- Update shutdown, installation, and restart fixes are performed by the new client. The first upgrade from an older version still uses that older client's update logic.
- Full release range: [v2.2.2…v2.2.3](https://github.com/AnalyseDeCircuit/oxideterm/compare/v2.2.2...v2.2.3).

## 2.2.2

OxideTerm 2.2.2 moves ACP adapters, RDP/VNC engines, and Mosh transport into independently updated plugins, adds FIDO security-key authentication, and introduces the extensible v2 marketplace. Plugins can now declare language associations and embedded grammars dynamically, alongside improvements to plugin installation, AI conversations, file previews, and connection interactions.

#### 🧩 Marketplace and independent updates

- Switched the marketplace to v2: plugin summaries load first, with individual version histories fetched and verified on demand. The client continues to select the highest release compatible with the application and platform.
- Added sorting by name, recently updated, and newly listed, with the selection saved. Sorting applies to the complete filtered result before pagination; changing it returns to the first page while preserving search and category filters.
- Added an installation queue with individual installing, queued, retry, and cancel-queued states. Search, filters, pagination, and additional installation requests remain available during installation.
- Expanded marketplace and installed-plugin details display the license, with links to license text and third-party notices when provided by the plugin.
- Missing, disabled, or incompatible ACP, RDP, VNC, and Mosh plugins now show explicit guidance and a plugin-management entry, replacing ambiguous provider-unavailable messages after upgrades.

#### 🔌 ACP and remote connection plugins

- Codex and Claude Code ACP adapters, plus RDP, VNC, and Mosh executables, now load from marketplace plugins and update independently. The application retains its native chat, remote desktop, terminal, connection profiles, and authentication flows.
- ACP agents communicate directly with the application using standard ACP; RDP/VNC and Mosh use their dedicated protocols. Disabling, updating, or uninstalling a plugin stops its associated processes and sessions.
- Removed the ACP settings page. Installing and enabling an ACP plugin automatically creates its agent configuration without a startup-command form. Working directory, additional arguments, and environment variables remain optional settings.
- Added launchers for locally installed OpenCode, Antigravity, Cursor, Grok Build, GitHub Copilot CLI, Qwen Code, and Kimi CLI. These plugins discover and start the program; users must install and sign in to the corresponding official CLI first.
- Integrated Cursor question selection and plan confirmation, including single choice, multiple choice, approval, rejection, and cancellation, so agents can complete these interactions.
- Aligned the RDP/VNC footer with the workspace status bar and the SSH session expansion arrow with other connection types. Nix packaging also stops bundling the extracted remote desktop executables.

#### 🔐 FIDO security-key authentication

- Added integration with the FIDO Security Key plugin for SSH authentication using existing `ed25519-sk` and `ecdsa-sk` private-key files, with native PIN, touch, and cancellation prompts.
- Starts the signing provider on demand through private pipes, verifies protocol versions and signatures, and stops and reaps it on cancellation, timeout, or plugin retirement. PINs and credential handles are excluded from settings and logs, and temporary buffers are cleared after use.
- The plugin does not enroll keys, export device private keys, or cache PINs. Generate keys with FIDO-capable OpenSSH and configure the public key on the server first. Protocol and software-signing paths have been verified; real-device touch, PIN, and SSH login still need hardware validation.

#### 🎨 Dynamic language support

- Language plugins can declare language names, extensions, and exact filenames. The host discovers these associations and installation entries dynamically, allowing future languages without adding each one to a host-side list.
- Open editors and local or SFTP code previews refresh language support when plugins are installed, enabled, disabled, or updated.
- Plugins can include embedded grammars so mixed-language files such as Vue and Svelte highlight scripts, styles, and markup separately.
- Added marketplace plugins for XML, DTD, INI, Kotlin, Dart, Nix, Julia, Vue, Svelte, Slint, AWK, jq, Justfile, Groovy, Clojure/ClojureScript, Erlang, OCaml, OCaml Interface, and Typst. Lua, TOML, and YAML remain built in.

#### 💬 AI and workspace experience

- Replaced individual AI tool cards with compact flat activity lists that group related calls, show status, count, and duration, and expand to reveal calls and results.
- ACP context usage now uses agent-reported data instead of ordinary model-history estimates, avoiding premature context-limit warnings.
- Placed changing runtime observations after the stable prompt prefix, retaining current targets, state, and timestamps while reducing changes to the fixed prompt.
- Unified the start page's connection, terminal, import, and management entries as buttons, retaining recent connections and shortcut entries.
- Raised the local PDF preview limit to 100 MiB. Local audio and video play from the original files. Other local previews retain their existing limits, and SFTP preview limits are unchanged.

#### 🛠️ Connection and input fixes

- Enter in local and SFTP path bars now opens the typed path by default. A completion is opened only after explicit arrow-key selection; Tab still accepts completion, so suggestion timing no longer changes navigation. (Issue [#659](https://github.com/AnalyseDeCircuit/oxideterm/issues/659))
- Terminal context menus use their rendered size for positioning and correctly adjust at window edges, including scaled displays and plugin menus. (Issue [#658](https://github.com/AnalyseDeCircuit/oxideterm/issues/658))
- SSH interactive-authentication dialogs now use an opaque overlay and pause connection animations while awaiting input, reducing graphical work triggered by cursor and countdown redraws. (Issue [#612](https://github.com/AnalyseDeCircuit/oxideterm/issues/612))

#### 📌 Upgrade notes

- After upgrading, install and enable the ACP, RDP, VNC, or Mosh plugins you need from the marketplace. Existing connection profiles remain usable; consult plugin details for platform support and external-program requirements.
- FIDO integration and the new dynamic-language capabilities require OxideTerm 2.2.2 or later. Native process plugins still require approval to run local code.
- Marketplace v1 is permanently frozen, with its original URL, index contents, and packages retained. Future plugins and releases are published only to v2; older clients must upgrade the application to receive them.

## 2.2.1

OxideTerm 2.2.1 improves the plugin marketplace, on-demand language support, and file previews, with native plugin capabilities for workspace summaries, host discovery, and text tools. This release also upgrades cloud-sync merging and recovery, separates application and terminal themes, and fixes shared SSH disconnects during SFTP directory uploads, IDE multiselection, terminal input, and Windows console behavior.

#### 🧩 Plugin marketplace and on-demand languages

- The marketplace and installed-plugin pages use compact rows with descriptions, versions, status, and actions. Expanded details remove repeated descriptions and nested containers. Categories come from the catalog and also filter installed plugins.
- Both lists support pagination, defaulting to 10 entries per page, with a custom page size and direct page navigation. Page-size controls appear below the list, and enable/disable notifications use plugin names.
- Fixed focused search and pagination fields in the plugin manager not accepting text input.
- Refreshing the plugin list or enabling, disabling, or uninstalling another plugin preserves unchanged running plugins' navigation entries and views, fixing undeclared-tab errors in plugins such as Toolbox.
- Plugin navigation entries are grouped below built-in tools with a separator. Plugin sidebar panels now honor their declared bottom position. Plugin tabs reuse the application's page headers, native controls, and themes.
- Moved syntax support for 21 languages into independent plugins: C, C++, C#, CSS, Common Lisp, Elixir, Go, HTML, Java, JavaScript, Objective-C, Perl, PHP, R, Ruby, Rust, Scala, Swift, TypeScript, TSX, and Zig. Added file recognition and plugin entry points for Nginx, Terraform/HCL, and Protobuf.
- Kept 15 languages built in: Bash, Zsh, Fish, PowerShell, JSON, YAML, TOML, Markdown, Dockerfile, Make, CMake, Diff, Python, Lua, and SQL. Files remain editable when an external language plugin is missing, with a prompt to install syntax support.
- The marketplace selects the highest plugin version compatible with the host and platform, distinguishing available updates from newer releases that require an application upgrade. Installed plugins are checked again at startup after upgrades or downgrades; incompatible plugins retain their files and settings.

#### 🔎 Native file previews and plugin workspaces

- Local file-manager and SFTP previews can use installed PDF, SQLite, certificate, and binary-inspection plugins through the existing preview entry point.
- Local code previews also offer installation of missing language support. Read-only previews use the native editor and update highlighting after a language plugin is installed.
- PDF previews support page navigation. SQLite previews provide read-only native tables with table selection and pagination. Remote databases with nonempty WAL or rollback journals, or changes during download, are rejected to avoid displaying an incomplete copy.
- Certificate previews browse multiple certificates in one file and show validity dates separately from trust or revocation verification. Binary inspection displays format, architecture, and sections, with offset navigation through the existing hexadecimal preview.
- Closing a preview cancels its background work and releases remote temporary files without disconnecting other consumers of the shared SSH connection. Process plugins retain the existing enable-time approval for trusted local code.
- Added workspace summaries and navigation for Workspace Dashboard, supporting recent connections, active tabs, recording states, connection and plugin issues, and links back to application pages. Summaries exclude terminal content and diagnostic text.
- Host-source plugins such as Tailscale and Ansible can open the native connection form with discovered host metadata for users to review, configure authentication, and then save or connect.
- Text tools such as Toolbox can use multiline input, read-only results, copying, and chained operations. Terminal context-menu actions capture the selection at click time, preserve it across tab changes, and never send results back to the terminal automatically.

#### ☁️ Cloud-sync merging and recovery

- Cloud sync now combines independent encrypted snapshots from participating devices, automatically merging nonconflicting edits and retaining concurrent candidates for explicit resolution. Excluding a resource from sync does not delete it remotely.
- Added recovery records for interrupted application of connection, forwarding, settings, Quick Command, plugin, and credential changes. Upload retries reuse prepared data, while edits made during upload remain pending for the next sync.
- Desktop, CLI, and MCP share the synchronization flow, with CLI support for previewing merges before applying them. Legacy cloud data can be imported into the new mechanism without deleting the original objects, and older `.oxide` files remain readable.
- Fixed application-theme preservation when upgrading legacy backups and cloud-sync data.

#### 🎨 Themes and workspaces

- Application and terminal themes can be selected independently and viewed together in a workspace preview. Opacity offers finer adjustment near the opaque end of the slider. (PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650))
- Terminal color and appearance queries use the active palette. SSH palette updates are queued to avoid blocking the interface. (PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650))
- Workspace pages can share split-tab layouts. The IDE file tree supports modifier-key multiselection, range selection, and related batch actions, with a bottom bar aligned to other workspaces.
- The command palette finds saved local-terminal and WSL profiles. Launch failures surface in the workspace, and hovered list rows refresh correctly. (PR [#649](https://github.com/AnalyseDeCircuit/oxideterm/pull/649))

#### 🛠️ Connection, transfer, and terminal fixes

- Fixed shared SSH transport shutdown during SFTP directory uploads, which could also disconnect the terminal, with improvements to channel flow control and disconnect diagnostics.
- Restored saved authentication choices and persisted confirmed credentials only after successful authentication, against the connection that actually authenticated. (PR [#647](https://github.com/AnalyseDeCircuit/oxideterm/pull/647))
- Fixed TOTP autofill for echoed verification prompts such as JumpServer's, and SSH configuration discovery from the wrong directory in portable mode.
- trzsz and ZMODEM downloads honor the requested overwrite behavior.
- Fixed wide-glyph placement in bidirectional rows, IME caret positioning and preedit colors, touchpad scroll accumulation, and newline preservation in bracketed paste. (PR [#651](https://github.com/AnalyseDeCircuit/oxideterm/pull/651))
- Bundled a pinned ConPTY runtime on Windows and fixed pipe readiness, empty reads, Ctrl+J identity, and key-release pairing with delivered key presses. (PR [#648](https://github.com/AnalyseDeCircuit/oxideterm/pull/648))
- Fixed unchanged terminal rows receiving new timestamps when the window or timestamp gutter changes width, while preserving detection of meaningful styled-blank changes. (PR [#655](https://github.com/AnalyseDeCircuit/oxideterm/pull/655))
- Updated native UI dependencies and platform integration, and reverted tab hover changes that could trigger a duplicate-hover-style assertion.

#### 👥 Contributors

- @stabey contributed independent application and terminal themes, saved local and WSL profile discovery, SSH authentication restoration, terminal input fixes, and Windows console fixes. (PR [#647](https://github.com/AnalyseDeCircuit/oxideterm/pull/647), PR [#648](https://github.com/AnalyseDeCircuit/oxideterm/pull/648), PR [#649](https://github.com/AnalyseDeCircuit/oxideterm/pull/649), PR [#650](https://github.com/AnalyseDeCircuit/oxideterm/pull/650), PR [#651](https://github.com/AnalyseDeCircuit/oxideterm/pull/651))
- @m00nLi fixed terminal row timestamps changing when the grid width changes. (PR [#655](https://github.com/AnalyseDeCircuit/oxideterm/pull/655))

#### 📌 Upgrade notes

- External language plugins and plugins using the new host capabilities require OxideTerm 2.2.1 or later and are installed separately through the marketplace. Consult each plugin's details for supported platforms and runtime dependencies.
- Upgrade all participating devices for multi-device sync. After importing legacy cloud data, the new client uses the new synchronization mechanism and does not write back to the legacy one. Self-hosted HTTP JSON backends must support the new object-listing and deletion endpoints.
- RDP and VNC remain bundled in this release; plugin migration is planned for a later version.

## 2.2.0

OxideTerm 2.2.0 introduces a Notification & Audit workspace, encrypted session recordings, and reusable TOTP credentials, bringing connection history, commands, file operations, and automated tasks into one place. This release also adds editing before terminal paste, improves local session management and quick-command groups, introduces Linux Nix packaging, and fixes cloud-sync crashes, Windows terminal output, and Linux recording recovery.

#### 📋 Notification & Audit Workspace

- Expanded the notification center into Notification & Audit, with views for notifications, audit records, session summaries, and session recordings. The audit switch is visible at the top of the page and is **off by default**. Enabling it captures subsequent operations; existing records remain readable after it is turned off.
- Added filtering by time, category, severity, source, and outcome, plus searches for content, connections, sessions, local accounts, and remote accounts. Record details show operation history, duration, the basis for an outcome, and exit codes or transferred bytes when available.
- Added session summaries with command, file-operation, other-operation, and connection counts. Open a session's related records or follow parent and child operations to trace the work triggered by a request.
- Distinguished user actions, the command bar, quick commands, broadcasts, AI, MCP, plugins, CLI commands, and system activity. Outcomes distinguish sent, succeeded, failed, cancelled, partially completed, interrupted, and unknown, with their supporting protocol response, exit code, or lifecycle event.
- Set default operation retention to **90 days and 512 MiB**. Days and capacity accept direct numeric input, from 1–3650 days and 1 MiB–64 GiB. Records are pruned according to these limits and can also be cleared manually.
- Added JSON and CSV summary export for the current filters. A separate protected-details export includes commands, paths, accounts, and endpoints in a plaintext file after confirmation.

To use it, open Notification & Audit from the sidebar, enable auditing at the top, and use filters or session summaries to review activity. Audit data stays on the device, with sensitive details stored encrypted.

#### 🔎 Connection, File, and Automation Coverage

- Added SSH auditing for host-key verification, authentication attempts, interactive authentication, connection state, shared-connection consumers, and reconnect stages. Terminals and file browsers sharing a connection retain their own session, channel, and physical-connection identities.
- Added connection and exit records for local terminals, Telnet, Mosh, serial sessions, and remote desktops, along with serial controls, Telnet controls, and remote-desktop clipboard and file transfers.
- Traced terminal commands, quick commands, broadcasts, and tmux operations back to their entry point. Command completion uses available shell integration or exit-code evidence; sending input alone retains a sent outcome.
- Covered local and remote file browsing, search, preview, opening, directory creation, copying, moving, renaming, deletion, uploads, downloads, and editor saves. Records also include transfer pause, resume, cancellation, interruption, and file-conflict decisions.
- Added auditing for port-forward creation, start, stop, suspension, restoration, and rule changes, plus host-panel operations involving processes, services, containers, scheduled tasks, and log queries.
- Added records for settings, connection profiles, keys and credentials, cloud sync, backup and restore, app lock, the portable vault, updates, and support reports. Credential management records actions and outcomes while omitting passwords, private keys, and tokens.
- Associated AI tool calls, background tasks, MCP requests and permission changes, plugin operations, and knowledge-base management with their originating requests. Authorization, denial, cancellation, and execution outcomes retain distinct states.

#### 🎞️ Encrypted Session Recording and Playback

- Added audit recordings for local terminals, SSH, Telnet, Mosh, and serial sessions, capturing displayed terminal output and size changes. **Output recording is off by default** and requires a separate confirmation when enabled.
- Stored recordings locally with encryption and excluded them from cloud sync. Keyboard input and terminal file-transfer payloads are not captured. Sensitive information displayed in terminal output can appear in recordings, as explained when recording is enabled.
- Added play, pause, restart, seeking, and playback-speed controls, with active, finished, interrupted, partial, and expired states. Playback reads content as needed instead of loading an entire long recording at once.
- Used bounded recording queues and background writes. Slow storage applies backpressure to terminal reads while input, cancellation, and closure continue to be serviced. Output and resize events retain their order, and capture gaps are identified explicitly.
- Fixed Linux PTY reads remaining disabled after recording capacity became available again, which could leave sustained output stalled.
- Set default recording retention to **7 days and 2 GiB**, configurable independently of operation-record retention.

To use it, enable auditing, open Session Recordings, and enable Record Terminal Output. Open a recorded session from the list to review it.

#### 🔐 Reusable TOTP Credentials

- Brought privilege credentials and TOTP credentials together under Settings → Credentials. TOTP accepts Base32 secrets and `otpauth://` URIs, with SHA-1, SHA-256, SHA-512, six or eight digits, and a configurable period.
- Allowed multiple SSH connections to share one TOTP credential, with an explicit selection for the target host and each jump host. TOTP works alongside existing password, key, or interactive authentication.
- Limited autofill to SSH authentication prompts. Defaults recognize prompts such as `MFA CODE`, `Verification code`, and `OTP`; custom regular expressions are supported. Autofill requires exactly one matching hidden input.
- Collected manual answers to other questions before generating a current code. Each authentication attempt submits a code automatically once, then uses manual input for further challenges. Concurrent manual authentication prompts are queued.
- Stored secrets in protected storage and kept credential references in connection profiles. Credentials can be edited, disabled, and shared, with deletion blocked while a saved connection still uses them.
- Preserved credential bindings in encrypted connection archives and cloud sync. Secrets are included only when sensitive credentials are selected and are restored into the receiving device's protected storage. Metadata-only synchronization does not reuse an old seed as though it were a newly rotated one.

To use it, add a TOTP credential under Settings → Credentials, then select it when editing an SSH connection or jump host.

#### ✍️ Edit Before Terminal Paste

- Added Edit Before Paste using the existing editor, with multiline editing, selection, and undo. The multiline paste-confirmation flow can also open the editor; content is sent only after confirmation.
- Added an explicit code-fence removal action for code copied from Markdown documents or conversations. Surrounding fences are removed only when that action is selected.
- Preserved original clipboard content and line endings when no edits remain, including after undoing all changes. Edited content retains the source's CRLF convention.

#### 💻 Local Sessions and Remote Terminal Management

- Gave saved local terminal profiles persistent sidebar session entries that group their running terminals, support expand and collapse, and can open additional terminals with the same startup configuration. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- Focused a running terminal when selecting its local session. Removing a session closes that profile's terminals and remembers its hidden sidebar state; reopening the profile from the session manager restores visibility and focus. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- Fixed Windows treating a temporarily empty PTY read as end-of-file, which prevented later terminal output from appearing. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- Kept SSH, Telnet, Mosh, and serial terminal panes and their output available after a session ends, making final errors and exit messages readable. Local shells retain their existing automatic close-on-exit behavior.
- Preserved the chosen sidebar visibility when opening sessions and restored that choice when leaving Zen mode.

#### 🗂️ Quick-Command Groups

- Allowed removal of preset groups such as System, Network, Files, and Docker. Their commands move into Custom, which remains the default destination group.
- Added drag handles for reordering groups in the quick-command manager, with the order retained after restart.
- Applied deletion and reordering only after saving succeeds. A failed save preserves the previous groups and commands.

#### 🛠️ Interface, Input, and Sync Fixes

- Fixed a state-borrow conflict while rendering cloud-sync previews that could crash related synchronization and local-export flows.
- Cancelled obsolete terminal resize requests when the viewport returned to its original size, preventing sidebar animations and similar changes from leaving the terminal with incorrect dimensions.
- Fixed adjacent scroll areas sharing interaction state, keeping their scrolling independent.
- Dismissed terminal context menus and serial-transfer menus when focus leaves the pane, and focused the relevant serial pane before opening its transfer menu.
- Consolidated manual X/Y/ZMODEM actions under Binary Transfer in the serial toolbar. SSH and other terminals continue to prompt for files or directories after detecting a remote transfer program. Failure notices now distinguish timeouts, protocol errors, file I/O, and oversized files.
- Fixed first-character caret positioning when replacing saved passwords, and extra session-log lines caused by repeated or chunk-split carriage returns.
- Added custom Chinese/CJK font names to both terminal and IDE settings. Restored an opaque notes background when no background image is configured.
- Made audit-event, session, and recording rows and separators fill the available width, and used the existing input controls for audit search and retention settings.
- Explicitly encoded Windows installer scripts as UTF-8 to preserve localized prompts across system code pages.

#### 🐧 Linux Nix Support and Documentation

- Added a Linux x86_64 and aarch64 Nix flake with application packages, a CLI entry point, a development shell, an overlay, and a NixOS module. Use `nix build .#oxideterm`, `nix run .#oxideterm`, or `nix develop`. (PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623))
- Recognized Nix installations and delegated updates to Nix. Packages include runtime resources, helpers, and desktop integration, with improved Linux video-preview dependency handling. (PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623))
- Updated the Nix SSH dependency hash, added package verification, and documented Nix builds, development, and dependency maintenance. (PR [#632](https://github.com/AnalyseDeCircuit/oxideterm/pull/632))
- Moved Nix validation into a dedicated workflow triggered by relevant file changes or manual dispatch.
- Added contributor walls and idle-memory comparisons to the localized READMEs and updated related user guides.

#### 👥 Contributors

Thank you to the external contributors to this release:

- @dzzzc: Improved saved local-session sidebar management, removal, and focus, and fixed missing Windows PTY output after an empty read. (PR [#631](https://github.com/AnalyseDeCircuit/oxideterm/pull/631))
- @sgnay: Introduced Linux Nix packaging, NixOS integration, and Nix update detection, then improved dependency hashes, package verification, and maintenance documentation. (PR [#623](https://github.com/AnalyseDeCircuit/oxideterm/pull/623), PR [#632](https://github.com/AnalyseDeCircuit/oxideterm/pull/632))

#### 📌 Usage and Upgrade Notes

- Auditing and session-output recording require explicit activation. Operation records and recordings have separate retention settings; turning auditing off preserves existing records.
- Audit records describe operations and outcomes observable by OxideTerm. The local account identifies the operating-system session, and command completion depends on information available from the protocol or shell integration.
- Exporting protected details creates a plaintext file. Session recordings remain encrypted on the device and are excluded from cloud sync.
- Update Nix installations through Nix. Other installations continue to use their platform packages or the in-app updater.

## 2.1.0

OxideTerm 2.1.0 expands the workspace with mixed panes across hosts, reusable local terminal profiles, richer theme previews, and collapsible serial and tmux control bars. It also improves sustained terminal output processing, AI message editing, and native window behavior. Happy Mid-Autumn Festival! Thank you for making OxideTerm part of your everyday work.

#### 🪟 Mixed Workspaces Across Hosts and Windows

- Added mixed workspaces with up to four panes in one tab. Local, SSH, and Mosh terminals can sit alongside SFTP, IDE, and port-forwarding pages, including pages connected to different hosts. A local development shell, a remote shell, remote files, and an editor can now share one working layout.
- Added edge-based tab placement. Drag a tab into another tab's content and drop it near the left, right, top, or bottom edge to place it beside the destination pane. A placement preview shows where it will land, and existing split dividers remain adjustable.
- Allowed a combined workspace to move into a separate native window and return to the main window while retaining its live sessions and split layout. Moving a page preserves its session and page identity rather than creating another connection.
- Kept file browsing, transfer dialogs, forwarding controls, keyboard focus, and input routing associated with their originating pane and window. Multiple SFTP or forwarding pages can retain their own working state, and a delayed action from a closed page does not fall through to another page.
- Updated pane-aware commands, file actions, and AI context to follow the focused content page within a mixed workspace. Multi-terminal context distinguishes each pane's session, target, and environment.
- Serial terminals remain separate tabs because their device access is exclusive. Mixed workspaces support the terminal and page types listed above; this release does not turn every application page into a splittable pane.

To try it: open the terminals or tool pages you need, drag one tab to an edge of another page, then repeat until the layout contains the desired panes. Move the combined tab to a new window when you want that workspace on another display.

#### 💻 Reusable Local Terminal Profiles

- Added saved local terminal profiles alongside saved remote connections. Profiles retain a name, command-line environment, starting directory, group, icon, foreground color, and icon background, making frequently used projects easier to reopen.
- Added connect-only, save-only, and save-and-connect flows. Saving a profile does not require its selected environment or directory to exist on the current machine; opening it validates the launch target and reports an unavailable environment or directory before registering a failed session.
- Integrated local profiles with session-manager search, groups, editing, deletion, and batch group operations. Opening a saved profile also records its usage through the existing profile store.
- Included local profiles in cloud-sync selection and previews, including field-level changes, conflict merging, and deletion records. A synchronized profile remains a launch configuration; the required command-line environment and directory must be available on the machine that opens it.
- Made new local splits inherit the source terminal's launch environment and use its known current directory when available. WSL starting directories are passed through the WSL launch arguments, including paths containing spaces.
- Grouped running local terminals under one Local Terminal entry in the active-session sidebar. The count reflects running local sessions, each child keeps its own title and icon, and New Terminal appears below the existing terminals.

To create a reusable entry, choose Local Terminal in the connection form, select the environment and working directory, give it a name, and save it. Open it later from the session manager like other saved configurations.

#### 🎨 Theme Discovery and Connection Icons

- Added palette swatches to the theme selector and a live terminal preview. Hovering a theme previews its colors without applying it to the workspace; clicking or confirming the selection applies it.
- Added keyboard preview navigation with Up, Down, Home, and End. Enter or Space confirms the previewed theme; Escape or Tab closes the selector without applying the preview. Opening the selector brings the current selection into view.
- Made custom-theme previews use their configured background, foreground, cursor, and displayed ANSI colors. Preview labels and guidance now follow the selected application language.
- Added color-preserving Linux distribution icons for Ubuntu, Debian, Arch Linux, Linux Mint, Gentoo, Rocky Linux, and NixOS. SSH sessions can select an icon from the detected remote distribution, while an explicitly chosen custom icon takes precedence.
- Clarified Automatic and Custom icon choices in SSH connection properties. Selecting either mode closes the icon picker, and the automatic mode explains how the remote system determines the icon. Distribution artwork attribution and licenses are included in packaged builds.

#### 🎛️ Clearer Serial and tmux Control Bars

- Replaced the dense capsule-button presentation with lightweight text controls and short vertical separators, matching the terminal command bar's visual style. Active settings, sessions, and windows use the theme's accent color; unavailable operations remain visually disabled.
- Split each toolbar into two rows. Serial connection details, device parameters, connection state, and port presence appear above the send/display modes, line-ending settings, local echo, refresh, Break, DTR, and RTS controls. In tmux control mode, sessions, windows, and status appear above rename, command, navigation, creation, split, resize, close, and detach actions.
- Added a fixed disclosure arrow at the far left of the information row. It hides or restores the lower action row while keeping connection information visible. Each pane retains its own expanded state during its lifetime, and the terminal viewport grows or shrinks with the toolbar.
- Gave the two rows independent horizontal scrolling, with the disclosure arrow staying reachable. Updated the terminal's content bounds and tmux message placement to account for the current toolbar height.
- Aligned child-terminal selection and hover backgrounds with their parent row's right edge across connection types, retaining the left tree indentation at narrow and wide sidebar sizes.

#### ⚡ Terminal Output and Snapshot Performance

- Batched long CSI parameter sequences, DEC line-drawing character runs, and OSC payload collection to reduce repeated per-byte work.
- Added bounded PTY read-ahead on macOS for sustained output, and reused contrast-adjusted styles and shared metadata when building terminal snapshots.
- Fixed an SSH rendering stall caused by reading tmux state while the parser was busy. Deferred output continues to schedule a redraw so the final received output can appear without waiting for another packet.

**OxideTerm 2.1.0 benchmark:** each workload processes **16 MiB**, with **1 warm-up and 3 measured runs**. The table reports the median elapsed time and median throughput. Run time: **2026-09-25 17:35:10 UTC**.

| Workload | Median elapsed time (ms) | Median throughput (MiB/s) |
| --- | ---: | ---: |
| Plain text (`plain`) | 111.104 | 144.009 |
| ANSI (`ansi`) | 131.939 | 121.268 |
| Unicode (`unicode`) | 146.536 | 109.188 |
| Long CSI (`long-csi`) | 124.260 | 128.763 |

The chart places these results alongside the previously published benchmarks, with 2.1.0 highlighted in gold. These measurements cover process-to-PTY throughput, not frame rate or GPU presentation.

![OxideTerm terminal throughput across releases — Mid-Autumn edition](https://raw.githubusercontent.com/AnalyseDeCircuit/oxideterm/34657ab9a2ffc0975660283c72f6a9618ab4ef42/.github/release-notes/assets/terminal-performance-2.1.0-comparison.png)

#### 🤖 AI Message Editing and Input

- Added multiline editing for historical messages, including explicit newlines, visual wrapping, and a bounded vertical editing area. Long edits keep the caret visible instead of being squeezed into a single-line field.
- Aligned mouse placement, selection, vertical caret navigation, and IME candidate positioning with the displayed text rows. Unicode text, empty lines, and both soft-wrap and explicit-newline boundaries are covered by focused checks.
- Corrected the AI sidebar composer's hit testing to use its visual wrapped lines. In mixed workspaces, AI context and tool targeting follow the active content page and identify individual terminal environments.

#### 🛠️ Native Window and Installer Fixes

- Preserved valid saved window dimensions when display information is not yet available during startup, including the Wayland startup path. A temporary bootstrap size no longer prematurely clips the saved size; known-display constraints and first-launch defaults remain in place.
- Updated Windows tray restoration to restore only minimized windows. A hidden maximized or fullscreen window keeps its existing size and state when shown again.
- Added a Windows installer preflight for applications holding files in the selected installation directory. The installer asks before requesting a normal shutdown, verifies that files are released before overwriting, offers retry when needed, and stops on cancellation or a silent-mode conflict. The staged automatic-update path remains unchanged.
- Localized the installer prompts and all new application labels across the existing 11 languages.

#### 🧪 Validation and Platform Scope

- Development validation covered terminal parsing, grid behavior, real local PTY replies and shutdown, SSH output rendering, tmux interaction, toolbar collapse/restore, theme preview data, and sidebar row geometry. The final terminal-view suite passed 221 tests with one manual test excluded; application all-target checks passed. Earlier performance validation also passed the terminal and grid suites, VTE all-feature and fixed-buffer configurations, and the native application build.
- The reported performance measurements were collected on macOS with an Apple M5. Native Windows execution and Ubuntu Wayland runtime validation for the platform-specific fixes remain pending. Automated and headless checks do not replace those platform checks.

## 2.0.31

OxideTerm 2.0.31 adds independent terminal sync groups and standalone FTP/explicit FTPS connections, moves quick commands into a resizable bottom panel, and improves terminal history, AI interaction, and native window behavior.

#### ⌨️ Terminal Sync Groups and Commands

- Replaced global interactive broadcasting with groups of individual terminal panes. Multiple groups can run or pause independently, and input from a pane outside an enabled group no longer broadcasts to that group's members. Separate terminals connected to the same host can belong to different groups; each pane belongs to at most one group.
- Added per-pane isolation and resume controls, with the group name and syncing, paused, or isolated state shown above member terminals, including detached windows. Isolation stops both outgoing and incoming synchronized input without removing membership or replaying input afterward.
- Kept saved connection groups as templates for initial pane selection. Selecting a template does not start synchronization; new panes are not automatically recruited into an initialized group. Reconnected panes retain their group but remain isolated until manually resumed, and closing the last member disables the group.
- Routed quick commands through the invoking pane's active sync group while retaining per-target parameter expansion. The batch sender keeps its explicit target selection; its saved connection groups still select matching terminals independently of interactive isolation, with an explanatory hint in the interface.
- Moved quick commands from a floating card into a resizable panel below the terminal toolbar. Preserved categories, search, management, pinning, and parameter entry while keeping the terminal visible above; quick commands and the batch sender retain separate panel state.
- Added fuzzy history suggestions, match highlighting, a scrollable candidate list, and visible navigation hints. Selecting candidates keeps them in view; clicking fills the command line without executing, and accepting a fuzzy match replaces the query while handling Unicode input.
- Isolated terminal search state and focus per pane so searches in split or detached terminals do not share the wrong query or input target.

#### 📁 FTP, FTPS, and File Transfers

- Added standalone FTP and explicit FTPS connection creation, saving, editing, and opening through the existing file-transfer interface. Supported directory browsing, file and directory upload/download, file preview and editing, directory creation, renaming, and deletion.
- Added direct, global-proxy, and custom-proxy routing for FTP control and passive data connections. Used EPSV with a supported-server fallback to PASV, and kept data connections directed to the configured host. This release supports plain FTP and explicit TLS, not implicit FTPS or active-mode transfers.
- Validated FTPS certificates against system trust. Saved passwords use the existing credential store; FTP profiles and selected credentials participate in cloud synchronization and encrypted `.oxide` import/export under file-transfer connections.
- Added cancellation and timeout handling for FTP operations. Uploads use temporary remote files before renaming, downloads stage local data before replacement, and a failed remote rename does not delete the existing destination.
- Updated the SFTP dependency to `russh-sftp` 3.0.0 while retaining OxideTerm's maintained transport patches.

#### 🤖 OxideSens and AI Interaction

- Made the AI sidebar honor the configured AI submit shortcut, including custom modifier bindings. Plain Enter remains available for newlines when another send binding is selected; composition and visible completion selection do not accidentally submit a message.
- Added a sticky question header with a “Back to question” action while reading long conversations. Expanding or collapsing reasoning and tool details preserves the reading position; chat, model-selection, and tool-call controls received more consistent spacing and styling.
- Made command approval previews readable and clarified execution guidance to continue authorized work while respecting requests for diagnosis only and the existing approval policy.
- Bounded each visible-terminal observation to 30 seconds so missing completion signals no longer hold a single observation open for an extended period. Returning a shell prompt or captured output is distinguished from a confirmed command exit; observation does not interrupt the running command.
- Distinguished the local application's operating system from the selected terminal's environment, including SSH, Mosh, Telnet, and serial targets, to avoid treating remote devices as the local machine.

#### 🪟 Navigation and Native Interface

- Added command-palette searches using multiple keywords in any order, with matching across connection details. Widened the palette as space permits and added a full connection preview for identifying similar entries.
- Refined active-session navigation, session-manager search and actions, the welcome screen and shortcut hints, and plugin-manager spacing. Simplified batch-sender controls and improved panel transitions.
- Unified floating surfaces and added theme-aware transitions for sidebars, disclosures, menus, tooltips, and segmented controls, respecting reduced-motion settings. Kept connection forms opaque for readability over background images and rendered Markdown blockquotes as one rounded surface.
- Fixed detached-window input and window styling, including routing RDP/VNC keyboard and clipboard shortcuts to the window's own session. Fixed an entity re-entry failure while detaching tabs.
- Fixed scrolling in the terminal-trigger connection picker.

#### 🛠️ Platform Fixes and Validation

- Fixed Wayland startup sizing to preserve restored floating-window dimensions while respecting compositor-controlled maximized, fullscreen, and tiled states; state changes are recorded even when pixel dimensions stay the same.
- Stopped macOS frame callbacks during window teardown to avoid late rendering against a closed window.
- Compressed bundled MapleMono fonts with Zstd and reused application font assets for SVG rendering. Improved missing-character fallback and reduced diagnostics for successful font fallback.
- Updated affected interface text across all 11 supported languages. The maintainer ran the GUI before approving release. Before the version bump, application tests passed 775 cases with 7 ignored, and terminal tests passed 218 with 1 ignored; formatting, locale consistency, application checks, and the build also passed. These checks do not establish a complete cross-platform or multi-host runtime matrix.

## 2.0.30

OxideTerm 2.0.30 adds a native notes workspace with synchronized Markdown source and preview, expands document rendering, and brings proxy support to Telnet. This release also improves host monitoring, session management, configuration transfers, and terminal input behavior.

#### 📝 Notes and AI Knowledge

- Added a native notes workspace with notebooks, title-and-body search, file import, and note creation, renaming, moving, copying, cutting, pasting, and deletion. Compact file rows, a collapsible navigator, and notebook controls follow the application's existing theme and animation settings.
- Added Markdown source, read-only preview, and side-by-side source/preview modes. The split view updates while editing, supports dragging the divider between 20% and 80%, and synchronizes vertical scrolling in both directions using source positions, including virtualized preview content.
- Kept the same editor buffer, selection, cursor, and undo history when switching modes. Added Markdown formatting controls, autosave, explicit save, and unsaved-change handling when navigating or closing notes; conflicting saves retain the draft instead of silently overwriting stored content.
- Saved the last Markdown mode and split ratio as device-local preferences. They are excluded from cloud synchronization and `.oxide` exports, and importing settings preserves the receiving device's values.
- Integrated notes with the existing knowledge store and AI indexing actions. Unchanged chunks can retain embeddings; edited or removed content invalidates stale vectors. Save state and AI index state are shown separately, with clearer feedback when embedding configuration is missing or generation fails.

#### 📖 Markdown Rendering and Reading

- Preserved nested lists, multiple paragraphs within list items, and mixed Markdown/HTML structure. Added native handling for supported HTML blocks and inline formatting, collapsible `details` sections, image dimensions and alignment, and linked images. HTML support remains a limited native rendering subset; scripts, event handlers, and embedded active content are not executed.
- Improved mixed text, links, and inline formulas, including formula baseline alignment and formulas inside tables. Adjusted heading weights and sizes, paragraph spacing, table text, and code-block spacing for more consistent reading.
- Added preview text selection and copying, heading and footnote navigation, and relative document/image resolution. Wide tables and code content can scroll horizontally; source and preview views expose scrollbars for overflowing content.
- Replaced the previous Mermaid engine with background rendering through `mermaid-rs-renderer`, and connected diagram enlargement and localized feedback to note previews.
- Fixed missing images, incomplete scrolling to the document bottom, excessive overscroll, and blank preview frames during fast synchronized scrolling. Preview surfaces respect image-background transparency without imposing a fixed maximum reading width.

#### ⌨️ Terminal and Editor Interaction

- Added configurable previous-word and next-word terminal shortcuts to shortcut settings: Option+Left/Right on macOS and Alt+B/F on Windows and Linux by default. Bindings can be changed or disabled.
- Restored shell handling of Ctrl+L on macOS. The default host-side clear-screen shortcut is now Ctrl+Shift+L on all platforms; explicit custom bindings remain configurable.
- Suppressed shell-history suggestions while a TUI owns terminal input, including inline applications that report their working directory. Submitting commands through history navigation or completion also leaves shell-prompt input tracking, and TUI input is excluded from command-history recording.
- Added semantic coloring for UUIDs and complete hexadecimal MD5/SHA digests, plus short Git object IDs and container IDs in their corresponding command output. Existing ANSI colors and higher-priority URLs, paths, and quoted strings remain intact.
- Fixed terminal search refreshes pulling the viewport away from a manually selected scroll position, and focused the command-palette search field immediately when opening it.
- Improved the shared text editor's wrapping and scroll geometry using rendered font metrics, kept the caret visible while typing beyond the viewport, and fixed clipping of the final line. Multi-line selections highlight the selected rows while retaining the cursor line's distinct gutter highlight.
- Replaced the quick-command body field with the shared multiline editor and stabilized its form scrolling and overflow behavior.

#### 🔗 Connections, Sessions, and Transfers

- Added Telnet proxy choices for global settings, direct connection, and custom proxy configuration, reusing proxy authentication, remote DNS, and bypass-list behavior. Proxy settings survive saving and reconnecting and participate in cloud synchronization and `.oxide` import/export; sensitive credentials follow the existing encrypted transfer options. Older Telnet profiles continue to connect directly by default.
- Added session search and persistent active-session sorting by name or connected state. SSH algorithm lists can be reordered in the connection editor.
- Ran configured post-connect commands when opening another terminal from an existing active SSH session, using the current saved connection settings.
- Fixed missing-password prompting while preserving explicitly selected empty-password authentication, including saved connections and portable transfers. Temporary SSH connections now use the host-key confirmation flow before connecting.
- Fixed Windows command-line connection requests failing to reach an already-running application because of platform-specific instance-lock error handling.
- Unified local encrypted configuration archives with cloud synchronization's scope selection, item selection, and preview flow. Fixed WebDAV folder creation to build missing child folders beneath the configured endpoint without attempting to create the service root.
- Aligned connection-note fields with the basic-information section across connection forms.

#### 📊 Monitoring, Appearance, and Responsiveness

- Added theme-aware usage indicators and trend charts to Host Tools monitoring while retaining detailed system, storage, network, and latency values.
- Bounded pending monitoring notifications and retained sample history so a slow interface cannot accumulate an unbounded queue of samples. Stopping monitoring releases its retained history.
- Adopted Material file and folder icons across file-list surfaces, including language-specific icons, and included the icon theme's license in packaged distributions.
- Reduced repeated session-tree and sorting work, moved local directory listing off the UI thread, coalesced frequent serial-output updates, and reduced fitted background-image memory and repeated decoding.
- Fixed native menu language selection at startup and after language changes. AI command approvals now show temporary command previews, and pending AI history is flushed on exit even when no Tokio runtime is active on the calling thread.

#### 🧰 Maintenance and Validation

- Added bounded retries for macOS DMG creation when `hdiutil` reports a transient resource-busy error; other creation errors still stop packaging immediately.
- Moved the maintained `russh` dependency to a separate repository pinned to a specific revision, and applied the workspace's Clippy policy across application crates.
- Updated affected interface text across all 11 supported languages. The maintainer completed GUI validation before approving this release. The latest identifier-coloring changes passed 44 classification tests, 11 rendering tests, and the application build; Windows CLI handoff still needs Windows-specific runtime confirmation.

## 2.0.29

OxideTerm 2.0.29 expands OxideSens with more AI providers, resumable task execution, complete persistent history, and conversation archiving. It also improves terminal responsiveness and command observation, reduces editor memory and background work, and adds independent IDE typography settings.

#### 🤖 AI Providers and Task Execution

- Added OpenAI Responses API support with stateless history replay, including restoration of the conversation context needed for subsequent requests.
- Added a native xAI Grok provider with model discovery and model capability settings.
- Updated the recommended DeepSeek Flash model to `deepseek-flash`, with matching context-window and reasoning-level support. Existing Flash aliases remain recognized, and `deepseek-v4-pro` keeps its current name; saved custom model lists are not rewritten.
- Added task checkpoints and resumable execution, bounded condition waits, dependency-aware read scheduling, and classified recovery for interrupted or failed operations.
- Replaced manual context and response limits with automatic budgeting, and improved handling of follow-up instructions during running tasks.
- Added clarification questions during execution. An agent can present a question, wait for the user's answer, and continue the task.

#### 💬 Complete Chat History and Archiving

- Removed the conversation message-count cap. Persistent history retains messages, tool activity, subagent history, and alternative branches rather than discarding older messages at a fixed limit.
- Reworked history storage around incremental writes, separately stored metadata, chunked content, and on-demand message loading. Large conversations no longer require all message bodies to be loaded for browsing the conversation list.
- Added conversation archiving, an archived-conversation list, and restore actions. Archiving hides a conversation from the normal list while retaining its history; archiving alone does not cancel running work.
- Added separate indexed pagination for active and archived conversations. Startup loads the first 50 active conversations; archived conversations load when their list is opened, with additional pages available on demand. Clearing all conversations still includes histories outside the loaded pages.
- Fixed loading failures involving older history metadata. Existing history is migrated to the new store while the original database is retained. Conversations written after migration are stored in the new database and are not copied back to the old version's database.
- Added regression coverage for archive and restore persistence, metadata pagination, message preservation, and conversation switching without losing drafts.

#### 🖱️ Chat Display and Scrolling

- Added a chat scrollbar and improved scroll-position preservation when reading earlier messages, reducing jumps back to the current screen during content updates.
- Fixed a list-rendering borrow conflict that could crash the application during tool activity and history loading.
- Simplified tool activity presentation, removing internal activity navigation, JSON-path controls, and redundant “more content” rows. Messages display their complete activity content automatically.
- Fixed stopped or historical tool calls remaining in a spinning state, preventing continued animation and unnecessary redraws after the operation ended.
- Adjusted conversation-list heading typography and selected-row corners so the highlight follows the list's actual boundaries.

#### 🛠️ AI and Terminal Command Handling

- Removed the recurring manual terminal-control handback gate. Tool request ownership is released when the request ends, while stale requests cannot release ownership belonging to a newer operation.
- Improved command completion, cancellation, and owned-process cleanup. Stopping observation does not claim that an already-issued remote command has stopped.
- Improved output capture on shells without integration events. Stable output can be returned as a captured snapshot without being reported as a confirmed command exit.
- Kept AI command tracking functional when visual command marks are disabled.
- Kept privilege-authentication input local to the running command and improved isolation from ordinary terminal input handling.

#### ⚡ Terminal, Connections, and Remote Desktop

- Moved SSH terminal parsing to an owned background worker, reduced output copies, and bounded batch-flush latency to reduce UI work during continuous output.
- Fixed switching away from a terminal incorrectly marking already-displayed output as unread, including the first switch after opening a terminal.
- Fixed the command sender retaining keyboard focus after clicking a terminal pane.
- Improved RDP text pasting through acknowledged clipboard transfers.
- Added default connection names when editing unnamed saved connections.
- Fixed detached-tab cleanup after native window closure on Windows.

#### ✍️ IDE Mini and Editor Performance

- Added independent IDE font-family, Chinese/CJK fallback-font, and font-weight settings alongside the existing font-size and line-height controls. Editor settings can continue to follow the terminal defaults or use explicit overrides.
- Shared immutable document text across editor snapshots and save requests, and reclaimed unused text storage to reduce retained memory.
- Moved cancellable syntax work off the UI thread and avoided redundant queued work for superseded document versions.
- Reused syntax blocks, updated presentation indexes locally, and reduced temporary highlight copies and repeated derived calculations.
- Fixed editor callback ownership cycles and made caret-blink scheduling cancel correctly when the editor loses focus or is released.

#### ⌨️ Shortcuts and Validation

- Exposed context-specific and plugin shortcuts in settings, and fixed old shortcuts remaining registered after runtime updates.
- Expanded mixed-language terminal benchmark coverage and recorded SSH background-parsing measurements.
- Fixed CI formatting and asynchronous scheduler issues, and adjusted large-storage test timeout guards without reducing their data-preservation assertions.
- Updated affected interface text across all 11 supported languages. Focused archive, pagination, draft-preservation, and storage regression checks passed; the maintainer completed GUI validation before approving this release.

## 2.0.28

OxideTerm 2.0.28 adds AI message queues and optional subagent collaboration, expands encrypted credential sync and RDP proxy support, raises the IDE editing limit to 100 MiB with encoding preservation, and improves terminal interaction, session recovery, and settings navigation.

#### 💬 OxideSens Conversations and Subagents

- Added queued follow-up messages while a response is running, with editing, deletion, reordering, and send-now actions. Normal completion sends the next queued message; stopping or a failed turn keeps pending messages available for explicit continuation. Each message retains its originating conversation, model, and prepared context.
- Added separate steering and interrupt-and-send actions. Steering supplies additional instructions to a native run without replacing its model or permissions; interrupt-and-send cancels the current turn and submits the replacement before queued messages. Drafts and pending queues remain in memory and are not replayed after restarting the workspace.
- Added optional subagent collaboration for native AI conversations, disabled by default per conversation. Child tasks can inherit the parent model or use another configured model, with one to four runnable subagents across the application and a default of two. ACP sessions are not subagent backends.
- Added task-group progress, individual and group stopping, follow-up instructions, expandable task details, and parent/child token-usage reporting. Completed child history stays with its parent conversation; unfinished historical runs reopen as interrupted.
- Scoped delegated terminal, SFTP, and IDE access to the resources assigned to each task. User terminal input takes priority over queued AI work. Stopping an agent does not guarantee that an already-issued remote command has ended; unresolved terminal control requires explicit handling.

#### 🖱️ Terminal Input, Selection, and Display

- Added a setting to disable terminal command suggestions while preserving the current draft. Windows local PowerShell suggestions now read PSReadLine history.
- Added independent horizontal and vertical terminal padding, both defaulting to 1 px. Selection at the content edges no longer accidentally consumes input, and Shift-click can extend an existing selection.
- Added optional highlighting of other occurrences of selected text, with global and per-session controls in the existing highlighting interface. This feature is off by default.
- Kept selections attached to their original content during scrolling and scrollback eviction. Stabilized timestamp row identity, and restored free-type mouse positioning after leaving history search.
- Improved cell-aligned box, block, and other terminal graphics, and preserved the actual DirectWrite fallback font face on Windows to avoid incorrect glyph rendering.
- Fixed IME candidate positioning in alternate-screen applications such as Vim and tmux, including switching back from another terminal. Regression checks cover the terminal input-handler path; native Windows Chinese-input-method behavior still needs confirmation.

#### ⚡ Terminal Output and File Transfers

- Reduced repeated scanning and copying of ordinary terminal output while retaining the stateful detection paths for terminal control strings, graphics, triggers, and transfer protocols.
- Made local terminal snapshots defer a busy parser lock with bounded retries, reducing UI waits during continuous output without indefinitely postponing a fresh snapshot.
- Fixed long or truncated command-like output being mistaken for XMODEM/YMODEM transfer commands. Complete subsequent transfer commands remain detectable, including across input chunks.
- Made trzsz wait for complete handshake lines before starting a transfer, avoiding premature detection when protocol markers are split across reads.

Local benchmark results for OxideTerm 2.0.28, recorded on 2026-09-10 at 09:00:29 UTC using the [repository benchmark](https://github.com/AnalyseDeCircuit/oxideterm/tree/v2.0.28/benchmark): 16 MiB per workload, one warm-up and three measured runs. The table reports medians.

| Workload | Median time (ms) | Median throughput (MiB/s) |
|---|---:|---:|
| plain | 133.606 | 119.755 |
| ansi | 159.822 | 100.111 |
| unicode | 165.883 | 96.454 |
| long-csi | 153.803 | 104.029 |

These results measure process-to-PTY throughput, not completed rendering or input latency.

#### 🔌 Connections, Recovery, and Encrypted Sync

- Added restart recovery for standalone serial, Telnet, Mosh, RDP, and VNC session entries, including temporary sessions. Entries return disconnected; temporary credentials are not persisted and must be supplied again when reconnecting. This restores session entries, not past terminal output.
- Added SOCKS5 routing for RDP, including authentication, session-manager editing, and synchronization of its saved configuration. When an SSH gateway is selected, the gateway's own proxy settings take precedence; RDP's SOCKS5 settings apply when no SSH gateway is used.
- Extended the separately selectable encrypted credential-sync scope to standalone SFTP and Mosh authentication, RDP/VNC passwords, and supported SOCKS5/HTTP upstream proxy credentials. Restored secrets use protected storage on the receiving device rather than copied device-local keychain references.
- Preserved explicitly configured SSH algorithms during host-key preflight as well as connection setup. Improved SSH terminal-channel cleanup and retention of startup failures, and cleared expired keyboard-interactive authentication prompts.
- Restored revealing saved SSH passwords without replacing the saved credential, and preserved saved serial profile names in active sessions.
- Updated IronRDP to handle additional Font Map messages from RDP servers.

#### 📂 SFTP, IDE, and Knowledge

- Made the SFTP sidebar follow the active SSH terminal, with a pin action to keep a chosen server. Pending file selections are retired when the destination changes, preventing uploads to an unintended server. Reopening SFTP from session management preserves an existing full-tab view.
- Raised the IDE editing limit to 100 MiB independently of the file-preview limit, across local, SFTP, and remote-agent file access. Large-file mode disables syntax processing and wrapping to limit editing overhead.
- Preserved file encoding, BOM, and line endings when opening and saving. Added encoding and line-ending controls to the IDE status bar, including reopening with a specified encoding and choosing the save format. Text is normalized internally, and saving rejects characters that the selected encoding cannot represent.
- Added knowledge-document pagination beyond the first 100 documents, with page navigation and recovery when the final page becomes empty. Embedding configuration now has its own card and remains available before a collection is created.

#### ⚙️ Settings Organization

- Renamed the connection and network pages to clarify their scope, reorganized cards across General, Terminal, Appearance, Connections, SFTP, and IDE, and restored missing card descriptions. Terminal input now separates clipboard, mouse/link, and keyboard/suggestion controls.
- Moved external connection-link handling to Network & External Access and the terminal performance overlay to Help & About → Diagnostics. Clarified the two MCP directions, placed pending external MCP approvals before client management, and made client permissions expandable.
- Separated current-conversation subagent options from global tool concurrency. Corrected missing and misplaced search entries, removed unavailable targets, and expanded matching collapsed AI settings when navigating from search. Updated all 11 languages and platform-specific labels.

#### 🖥️ Desktop Interaction

- Fixed Windows animation-frame scheduling that could starve input and quit messages.
- Made connection tabs select on mouse press so fullscreen input-event ordering cannot clear a pending switch before release.
- Restored a consistently visible close button on non-blocking connection progress cards.

## 2.0.27

OxideTerm 2.0.27 expands terminal semantic highlighting, adds merging existing terminal tabs into split panes and more flexible session logs, and improves serial output, connection prompts, AI streaming, and desktop compatibility.

#### 🎨 Terminal Highlighting and Display

- Expanded command-aware highlighting for compiler diagnostics, Git status and diffs, systemd services and journals, test results, and Docker/Kubernetes resource states. Classification follows the command context rather than treating every matching word as a status.
- Added structured highlighting for `ls`, `stat`, `getfacl`, `df`, `free`, `ip`, `ss`, and `ping`, including file metadata, capacity, interface and socket states, and packet loss. File-listing parsing accounts for omitted owner/group columns and common GNU/BSD output differences.
- Added distinct colors for Unix read, write, execute, and special permission bits. Weekday and month names also use separate colors, including in ordinary output.
- Added nested bracket colors and subtle background bands for explicit error and warning lines. Semantic coloring continues to respect explicit terminal colors and manual foreground highlights; detected URLs no longer overwrite colors supplied by the shell.
- Added horizontal scrolling to reveal terminal columns obscured when timestamps are enabled, without changing the terminal's column count.
- Improved custom font-stack parsing so quoted family names and fallback fonts are handled correctly.

#### 🪟 Terminal Tabs and Session Logs

- Added horizontal and vertical merge actions to terminal tab context menus. Existing sessions of the same terminal type can be moved into the active tab as split panes without opening replacement connections.
- Added a configurable session-log root directory and relative subdirectory templates, such as `{session}/{date}`, for organizing logs by session and date.
- Added an unlimited log-file size option by setting the maximum size to `0`. Positive limits remain available; unlimited logging can consume additional disk space.

#### 🔌 Serial and Connection Reliability

- Added independent transmit and receive line-ending controls for serial sessions. Receive normalization handles CRLF split across input chunks; saved line-ending choices are retained in connection profiles and included in cloud sync.
- Fixed ordinary terminal output being held indefinitely when its trailing bytes resemble the beginning of a modem-transfer handshake. Incomplete ambiguous prefixes are released when their wait expires or the stream ends.
- Made connection and reconnection progress cards non-blocking. Dismissed cards remain dismissed across retries, and progress cards yield to keyboard-interactive authentication dialogs instead of covering the prompt.
- Preserved explicitly configured legacy SSH algorithm preferences when creating sessions from saved connections.

#### 🖥️ Desktop Compatibility and Credentials

- Fixed tab clicks near the top edge of macOS fullscreen windows and adjusted traffic-light controls to native sizing.
- Fixed macOS Keychain reads that could alter saved password text, including values that resemble hexadecimal data. Existing affected entries are read through the native Keychain path and migrated; macOS may request access during that migration.
- Normalized Windows ConPTY environment blocks to avoid conflicting case variants of environment-variable names.
- Removed duplicate entries from Linux local-shell discovery and improved checkbox visibility across the interface.

#### 💬 AI Chat

- Reduced repeated connection setup for AI chat and tool rounds by reusing the application's HTTP connection pool while keeping authentication request-scoped.
- Fixed streamed chat events being lost during window updates, improving continuity of incremental responses and tool activity.

#### ⚡ Terminal Performance and Contributor Documentation

- Fixed command marks retaining obsolete coordinates after scrollback eviction. New output is no longer mistaken for an old command, and retained output remains associated with its running command. A macOS Apple M5 synthetic renderer workload with 2,000 previous commands improved from approximately 4.5–4.8 ms/frame to 0.58–0.66 ms/frame; this is a workload-specific result, not a cross-platform throughput claim.
- Reused the current frame's logical-line index for semantic classification, avoiding repeated scans of wrapped lines without adding a persistent cache.
- Added development documentation covering crate responsibilities, platform setup, verification, runtime ownership, GPUI CE maintenance, debugging, sensitive data, settings, localization, benchmarking, and releases.

## 2.0.26

OxideTerm 2.0.26 adds configurable terminal font weight and multiline Quick Command editing, improves native drag-and-drop and input handling across all three desktop platforms, and repairs macOS Keychain compatibility without reintroducing duplicate startup authentication.

#### ✨ Terminal Display and Quick Commands

- Added a terminal font-weight setting from 100 to 900. Regular text uses the selected weight, bold terminal cells remain at least bold, and fonts without an exact face may select their nearest available weight.
- Replaced the Quick Command body field with a multiline editor. Enter and pasted line breaks are preserved so shell continuations, heredocs, and other structured commands can be stored without flattening them into one line.
- Limited Quick Command template expansion to the explicit `{{param.*}}` and `{{ctx.*}}` namespaces. Other double-brace syntax, including Docker Go templates such as `{{.LogPath}}`, now remains literal.
- Added deletion for every custom Quick Command group. A confirmation explains the operation, and commands in the removed group move to the built-in default group instead of being deleted.

#### 🖥️ Desktop Input and Drag Reliability

- Added macOS file and folder drag-and-drop for local terminal panes. Dropped paths are inserted as POSIX-quoted shell words with a trailing space and are never executed automatically; remote and non-terminal sessions do not accept this drop path.
- Fixed Linux text input for XIM methods that send `COMPOUND_TEXT`; malformed or unsupported input is rejected safely instead of being accepted as invalid text.
- Fixed a Windows redraw loop that could occur while editing SFTP and local file-manager address fields.
- Fixed Windows tab dragging that could remain active after the mouse button was released and interfere with later clicks.

#### 🔐 macOS Keychain and Managed SSH Keys

- Preserved multiline managed SSH private keys when reading from newer macOS Keychain implementations, and added a guarded recovery path for entries previously stored as hexadecimal text. Unencrypted recovery is persisted only after the public-key fingerprint matches the saved metadata; encrypted recovery is not rewritten before it can be validated with its passphrase.
- Restored opening encrypted connection data with a single Touch ID request instead of a password prompt followed by Touch ID, while retaining correct multiline managed-key reads.

#### 🧰 Package Compatibility

- Moved Linux arm64 release builds to the Ubuntu 22.04 runner and added an ELF symbol-version check that rejects binaries requiring newer than glibc 2.35, matching the existing Linux compatibility baseline for distributions such as Kylin V11.
- Added complete Windows installer file properties, including the package version, application description, and copyright metadata.

## 2.0.25

OxideTerm 2.0.25 refreshes the native GPUI desktop runtime, adds shared and independently authenticated SSH terminal splitting, aligns reconnect behavior across standalone protocols, improves session and SFTP organization, and resolves several Windows pointer, text-selection, editor-font, and native-window regressions while further increasing terminal throughput.

#### ⚡ Terminal Performance and Pane Workflows

- Retained physical terminal rows across scroll damage, reused generation-aware glyph data, batched native rendering work, and reduced repeated snapshot and paint preparation while preserving the existing fast path when no extra projection is needed.
- In the current reproducible 16 MiB benchmark, median process-to-PTY throughput reached 89.959 MiB/s for plain text, 94.358 MiB/s for ANSI output, 77.642 MiB/s for Unicode output, and 100.820 MiB/s for long CSI sequences. Compared with the published 2.0.24 release results, these are further gains of 8.6%, 3.0%, 10.9%, and 1.2% respectively.
- The benchmark used one warm-up and the median of three measured runs. It measures process-to-PTY throughput rather than completed rendering or input latency.
- Added the normal split controls to eligible SSH terminals, removed the distracting active-pane background highlight, and made split dividers visible at 3 px when idle, 4 px on hover, and 5 px while dragging without enlarging the layout footprint.
- Preserved tmux split dimensions, restored the cursor to the home position after clearing the buffer, kept `Ctrl+L` shell clearing intact, and stopped OxideTerm history suggestions from consuming Up/Down when the shell's own completion UI should handle them.

#### 🔗 Shared Connections and Reconnect

- Added multiple SSH terminals on one registry-owned physical transport. Closing one pane no longer disconnects sibling terminals, SFTP, port forwards, or monitoring consumers that still hold the node.
- Added an SSH profile option for independently authenticated new terminals while retaining the same split workflow and stable saved-connection identity. Shared and dedicated channels now use explicit consumer leases and clean up failed consumers without transferring node ownership to a pane.
- Reworked Serial, Telnet, Mosh, RDP, and VNC session records so disconnected sessions retain their original profile identity and can use the same explicit reconnect model instead of being replaced by another target.
- Coalesced repeated reconnect requests, cancelled stale retries cleanly, and prevented restored SSH node identifiers from colliding with live nodes. Serial device-open failures are now surfaced instead of leaving an apparently connected but unusable session.

#### 🗂️ Session and File Management

- Added drag-and-drop organization for saved connections and groups, including nested folders, group-wide drop regions, explicit child-group creation, rename and delete actions, and context menus located beside the group being changed.
- Simplified the Session Manager toolbar to one top-level **New Group** action; group-specific maintenance remains in each folder's context and overflow menus, while the shared editor continues to handle creation and renaming consistently.
- Optimized recursive SFTP deletion and transfer progress delivery with bounded scheduling, less per-entry coordination, cancellable work, and coalesced progress updates; restored keyboard focus for SFTP file-row navigation.
- Reordered connection forms so transport and endpoint fields appear before optional name, group, and notes metadata, and removed the retired standalone connection-monitor and macOS Launchpad entries from the application chrome.

#### 🖥️ Native Desktop and Editor Reliability

- Updated the vendored GPUI runtime and completed the application migration across macOS, Linux, and Windows, including refreshed text, scene, input, accessibility, scheduling, and native-window integration.
- Linux client titlebars now respect the desktop button side and order, hide unsupported minimize or maximize controls, maximize on double-click, open the compositor window menu on right-click, activate buttons on completed clicks, and route Close through the normal close-request flow.
- Repaired Windows pointer-capture and cursor reconciliation when mouse-up or capture-loss messages are missing, restored scenes after window blur, completed edge and corner resize hit testing, and cleared stale caption-button state. This prevents the persistent I-beam cursor and application-wide click lock seen after interacting with selectable text and controls.
- Constrained selectable text to measured glyph hitboxes, stopped zero-length selections from swallowing unrelated clicks, and prevented page headers, empty states, and controls from entering read-only text-selection ownership.
- Restored the configured terminal/code font in the editor on Windows, bundled the code-font resources needed by the refreshed runtime, and retained UI-font fallback for non-Latin glyphs. Static AI tool-call names are now localized consistently across all 11 supported languages.

#### 🔒 Security, Sync, and Portable Runtime

- Sandboxed Kitty local-file transmission behind an explicit per-session approval. Approved sessions receive a private transfer directory whose path is copied only after confirmation; the permission and directory lifetime end with the terminal session.
- Restored Cloud Sync and encrypted `.oxide` compatibility for authenticated archives created before SSH algorithm-preference fields were added, while continuing to reject payloads whose protected connection data was actually modified.
- Added opt-in portable automatic unlock using the current device's system credential manager. The portable password remains required after moving the folder to another device, and stale device credentials are removed before falling back to normal password entry.
- The maintainer completed GUI validation for this release; localization catalogs, registered tool-name coverage, release metadata, and composed bilingual notes are validated by the release preparation checks.

## 2.0.24

OxideTerm 2.0.24 adds native tmux control-mode sessions, parameterized Quick Commands, configurable session logging, named broadcast groups, cross-platform Kerberos authentication, richer remote-desktop workflows, and scoped terminal history while further improving terminal throughput and saved-connection routing correctness.

#### ⚡ Further Terminal Performance

- Reduced repeated work across PTY draining, snapshot conversion, text layout, link preparation, and rendering; compacted snapshot-cell storage and reused unchanged terminal data more aggressively; and batched common ASCII parsing and grid writes in the vendored terminal stack.
- In OxideTerm's reproducible 16 MiB release-build benchmark, median process-to-PTY throughput increased from 69.031 to 82.864 MiB/s for plain text, from 88.384 to 91.609 MiB/s for ANSI output, from 68.711 to 69.988 MiB/s for Unicode output, and from 96.685 to 99.644 MiB/s for long CSI sequences. These are further gains of 20.0%, 3.6%, 1.9%, and 3.1% over 2.0.23 respectively.
- Across both optimization rounds, 2.0.24 reaches 26.36×, 12.50×, 15.93×, and 9.78× the original baseline throughput for plain text, ANSI output, Unicode output, and long CSI sequences respectively.
- The comparison used the same fixture size, one warm-up, and the median of three measured runs. It measures process-to-PTY throughput rather than completed rendering or input latency.
- Corrected precise touchpad smooth scrolling so a new gesture preserves its fractional visual position and consumes the first pixel delta instead of briefly snapping in the opposite direction.

#### ✨ Native tmux, Session Logs, Broadcast Groups, and History

- Added native tmux `-CC` control-mode sessions with session, window, and pane actions, synchronized pane layouts, draggable dividers, rename and command prompts, and explicit detach or close controls inside the terminal workspace.
- Added configurable terminal session logging with global and per-connection policies, file-name and line templates, unique, append, or overwrite modes, optional ANSI control sequences, retention and size limits, and start, pause, resume, stop, and open-file actions. Automatic logging remains disabled by default because terminal output may contain sensitive data.
- Added named broadcast groups alongside temporary target selection. Group membership remains explicit, closed targets are not silently replaced, and the command sender continues to skip unavailable members instead of widening the target set.
- Restored compact Rich Input as a single-line text field with scoped ghost-text completion and an Up/Down history menu. Terminal history suggestions remain in process memory, are scoped to the relevant local session or SSH node, and are not stored in the operating-system credential store.

#### 🧩 Parameterized Quick Commands

- Added text, choice, and secret parameters plus target-context tokens for host, username, port, current directory, connection, group, and selection. Templates support explicit POSIX shell quoting and are expanded independently for each selected target.
- Added protocol and host-pattern availability, per-target previews, unavailable-target reporting, bounded expansion, and per-command confirmation policies. Commands approved by the user are frozen before dispatch so later target or input changes cannot alter the authorized payload.
- Secret parameter values use short-lived protected buffers, stay out of stored Quick Command definitions and diagnostic output, and hide expanded previews that would expose them. Risk classification and confirmation are applied to the final expanded command.
- Expanded Quick Command management across the desktop UI, CLI, plugins, Public MCP, terminal triggers, Cloud Sync, and `.oxide` transfer. Categories and commands now support explicit ordering, and desktop exports use atomic snapshot replacement.

#### 🤖 AI Provider Compatibility

- Aligned OpenAI-compatible model discovery, selector readiness, and chat execution. Local and private endpoints now reuse optional stored credentials and the same `/v1` fallback during readiness checks, while compatible keyless gateways remain selectable.

#### 🔐 SSH, Kerberos, and Connection Identity

- Added Kerberos-preferred SSH authentication on macOS, Linux, and Windows through the operating system's current credentials, with conventional fallback authentication, optional server identity, credential-availability feedback, and an explicit delegation warning and control.
- Added editable SSH negotiation order for key exchange, host-key, cipher, MAC, and compression categories, together with stage-aware connection progress, redacted connection traces, and progress cards that can be dismissed without cancelling the connection.
- Added operating-system connection handlers and an opt-in setting for external `ssh://`, `telnet://`, `mosh://`, `rdp://`, and `vnc://` links, including safe delivery from a second application launch into the existing workspace.
- Corrected Saved Connection reuse so route endpoints, complete proxy paths, runtime ownership, and workspace ownership must all match before an existing logical node or terminal can be focused. Profiles that share a host, username, and port remain logically isolated, while different ports are also distinct physical connection identities.
- Preserved local authentication material when synchronized connection metadata adds or changes Kerberos settings, so a metadata update cannot discard device-local passwords or passphrases.

#### 🖥️ Remote Desktop and SFTP

- Expanded remote-desktop file transfer with remote browsing, root and parent navigation, downloads, progress and cancellation, destination selection, and overwrite, rename, or skip conflict policies.
- Expanded VNC security compatibility with VeNCrypt Plain and SASL authentication over TLS, including verified X.509 variants, credential-aware subtype selection, bounded protocol exchanges, and protected handling of usernames and passwords.
- Added RDP network-quality profiles for automatic detection, local networks, broadband, and low-bandwidth links so visual effects and bandwidth hints can match the connection.
- Improved SFTP upload buffering, hardened streamed archive transfers with bounded errors, idle timeouts, cancellation, cleanup, and unpacked-byte progress, and stopped slow terminal working-directory discovery from prematurely failing otherwise healthy SFTP workflows.

#### ☁️ Backup and Sync Workflows

- Moved local encrypted `.oxide` import and export into the Cloud Hub so local backups and cloud synchronization live in one place while remaining available without configuring a cloud provider.
- Extended synchronized Quick Command and SSH metadata while keeping device-local secret values outside portable snapshots and preserving them across compatible updates.

## 2.0.23

OxideTerm 2.0.23 adds terminal-output triggers, substantially improves terminal throughput, strengthens cross-device Cloud Sync conflict handling, and fixes several SSH, Quick Command, semantic-highlighting, editor, and native-window workflows.

#### ✨ Terminal Triggers and Toolbar Workflows

- Added a global trigger rule library with per-session temporary toggles. Rules can be managed from Terminal settings and opened directly from the terminal toolbar, context menu, or Command Palette without losing the source pane.
- Added literal and regular-expression matching with case sensitivity, whole-word matching, named captures, immediate or next-line execution, optional delay, and a per-rule cooldown to prevent echo loops and repeated bursts.
- Added trigger actions for sending text to the matching terminal, running an existing Quick Command, and launching a local program. Direct-program arguments preserve argument boundaries, while Shell execution requires a separate explicit authorization and warning.
- Added scopes for all terminals, local terminals, or selected saved SSH, Telnet, Mosh, and Serial connections. Delayed and confirmed actions remain attached to the pane that produced the match and are cancelled if the pane, session, or rule is no longer valid.
- Kept trigger scanning incremental and bounded across fragmented UTF-8, ANSI control sequences, line rewrites, and chunk boundaries. Sessions without active rules retain a dedicated no-op path and do not enable full terminal-output events.
- Consolidated **Record Session** and **Open Recording** into one terminal-toolbar control with a compact action popover.

#### ⚡ Terminal Performance

- Optimized terminal output processing and high-density scrolling by eliminating repeated scanning, copying, scheduling, layout, and rendering work while preserving protocol detection and terminal compatibility.
- In OxideTerm's reproducible 16 MiB release-build benchmark, median process-to-PTY throughput increased from 3.144 to 69.031 MiB/s for plain text, from 7.330 to 88.384 MiB/s for ANSI output, from 4.393 to 68.711 MiB/s for Unicode output, and from 10.191 to 96.685 MiB/s for long CSI sequences. These results correspond to speedups of 21.96×, 12.06×, 15.64×, and 9.49× respectively.
- The comparison used the same fixture size, one warm-up, and the median of three measured runs. It measures process-to-PTY throughput rather than completed rendering or input latency.

#### ☁️ Cloud Sync Reliability

- Corrected structured synchronization when another device publishes an empty section, so deletions and empty baselines are applied instead of being skipped and later reported as false conflicts.
- Repaired conflict preview selection for empty connection, Quick Command, forwarding, profile, credential, application-setting, and plugin-setting sections.
- Kept **Pull & Preview** available when a real conflict needs inspection, and added a separately confirmed **Force Upload** choice for users who intentionally want the local state to replace the remote state.

#### 🔐 SSH and Connection Workflows

- Imported OpenSSH `RemoteCommand` into the existing post-connect command field, including supported token expansion and source-aware refresh behavior when `~/.ssh/config` changes.
- Fixed editing saved password authentication: typing or pasting now replaces the keychain-backed value without loading it into the form, while clearing an unfinished replacement restores the protected saved-password placeholder.
- Preserved jump-host and proxy-chain routes when saved connections are edited, synchronized, imported, exported, or opened through supported public connection workflows.
- Reorganized advanced SSH explanations into the existing information popovers for connection timeout, per-terminal authentication, agent forwarding, X11 forwarding, and legacy-server compatibility, reducing permanent form text without removing guidance.

#### 🛠️ Terminal, Editor, and Window Fixes

- Preserved semantic highlighting across wide and multi-column characters, including complete localized dates such as `6月22` instead of styling only part of the value.
- Restored scrollable Quick Command category lists and the confirmation view for commands that require approval, including long commands that exceed the visible panel height.
- Restored persisted normal, maximized, and full-screen window state after Wayland and macOS window-state transitions.
- Painted editor selections across empty lines and clipped horizontally scrolled editor content at the gutter boundary.

#### 🧰 Linux Build Maintenance

- Removed obsolete GTK, JavaScriptCoreGTK, Soup, and WebKitGTK development packages from the Linux dependency installer while retaining the DBus development files required by system-keyring integration. OxideTerm's native GPUI interface continues to render directly to the GPU and does not require a WebView runtime.

## 2.0.22

OxideTerm 2.0.22 is a feature-heavy update with several subsystem-level additions. It introduces independent and remote-to-remote SFTP workflows, a complete configurable terminal semantic-coloring system, richer saved connection profiles, and broad terminal, remote-desktop, editor, and native-window improvements while intentionally remaining on the 2.0 release line.

#### ✨ Standalone SFTP and Connection Workflows

- Added standalone SFTP profiles for cases where an SFTP endpoint must not reuse a saved SSH host, including servers with different SSH and SFTP ports or credentials.
- Added both local-to-remote and remote-to-remote transfer modes. Remote-to-remote profiles expose two independently authenticated endpoints, each with its own host, port, username, authentication method, initial directory, timeout, `ProxyCommand`, and upstream proxy settings.
- Added a dedicated advanced SFTP workspace that reuses the dual-pane file-transfer experience, keeps endpoint settings visually separated, and supports creating, saving, reopening, and editing standalone profiles.
- Added application-managed relays between two remote SFTP endpoints with bounded buffering and concurrency, so large transfers do not require loading an entire file or directory into memory.
- Added persisted restart recovery for single-file remote relays. Resume validates the profile, both endpoints, source identity, partial destination, and staging metadata before continuing; directory relays retain bounded in-session scheduling but do not yet resume after an application restart.
- Integrated standalone SFTP profiles with the Session Manager and connection-opening flows and preserved them through `.oxide` import and export, Cloud Sync, and the shared connection data model.
- Added a compact editable path field to the SFTP sidebar with remote directory completion, keyboard navigation, direct path submission, and synchronization with normal folder navigation without using the wider breadcrumb component.
- Added optional multiline notes to every saved connection type except local terminals. Notes survive editing, import and export, Cloud Sync, and public or command-line connection data paths, with a clear warning not to store passwords, private keys, or other credentials.
- Added SSH `ProxyCommand` configuration and persistence, and reorganized connection forms so transport selection precedes the endpoint-specific fields it controls.

#### 🎨 Terminal Semantic Coloring and Highlighting

- Added a semantic-coloring engine for otherwise unstyled terminal text while preserving explicit ANSI foreground colors, backgrounds, and text attributes emitted by terminal applications.
- Added distinct semantic classes and colors for commands, keywords, options, operators, strings, variables, comments, links, paths, network addresses, timestamps, numbers, errors, warnings, successes, and informational values instead of routing unrelated matches through one accent color.
- Expanded structured recognition for IPv4 and IPv6 addresses, MAC addresses, UUIDs, POSIX and Windows paths, URLs, localized dates, 12-hour and 24-hour times, elapsed and long-duration values, assignments, `key=value` fields, and common log status expressions.
- Added command syntax recognition for Bash, Zsh, Fish, and PowerShell and a specialized `ps` output parser that distinguishes process identifiers, resource values, states, dates, elapsed times, options, assignments, commands, and paths by column and context.
- Added punctuation and operator styling for pipes, assignment signs, separators, asterisks, and related shell symbols, including separate punctuation inside structured values such as the colon in a time.
- Added balanced multi-level bracket coloring for parentheses, square brackets, braces, and supported full-width pairs. Nested levels cycle through distinct colors, and unmatched delimiters are handled without recursively scanning the terminal buffer.
- Added built-in balanced and conservative schemes plus user-managed custom semantic schemes with per-class colors and create, import, export, select, and delete workflows.
- Added transient command-context highlighting that extracts literal query terms from `grep` and `rg`, limits each term to the corresponding command output block, and automatically expires it for later commands instead of creating a persistent rule.
- Reorganized the terminal highlight menu into semantic coloring, persistent keyword or regular-expression rules, and `grep` or `rg` command-context highlighting. Each layer can be controlled independently and overridden for the active session.
- Semantic coloring is disabled by default and remains available as an explicit global or per-session choice from the terminal highlight controls.
- Updated terminal row timestamps with clearer bracketed presentation while keeping timestamp display separate from text semantic coloring.

#### ⚙️ Compatibility, Performance, and Reliability

- Reduced redundant terminal scheduling, layout, and rendering work; bounded output draining and byte-aware backpressure; and reused scroll snapshots, rows, and layout results more effectively during high-output sessions.
- Kept semantic analysis limited to relevant visible logical lines, reused compiled schemes and cached layouts, and skipped semantic work entirely when the feature is disabled or the terminal is in an alternate-screen application.
- Added an RDP graphics-pipeline compatibility option for servers that render Progressive RemoteFX incorrectly, allowing those profiles to fall back to bitmap updates without changing the endpoint itself.
- Compactly reorganized remote-desktop session feature controls while retaining saved RDP and VNC behavior.
- Rebuilt stale GPU scenes after graphics-device recovery, stabilized Windows fallback-font identity, and applied the configured system-font fallback consistently.
- Restored native Linux client-window edge resizing and added a horizontal overflow scrollbar to the editor for long lines and wide content.
- Restored printable terminal input when the active shell remains visible but Workspace temporarily owns keyboard focus, matching the existing Enter, Tab, navigation, and protocol-key fallback without intercepting shortcuts or IME composition.
- Preserved shifted text correctly in Kitty keyboard mode, kept long Quick Commands editable, and prevented forwarding statistics events from feeding back into repeated updates.
- Preserved stored terminal options when command-line connection specifications are cloned.
- Preserved backslashes in Windows drive-letter and UNC private-key paths imported from SSH configuration files.
- Added copyable external MCP stdio JSON configuration so supported external clients can be connected without manually reconstructing the launch configuration.
- Refined the local-terminal form and editor selection behavior for consistency with the other connection workflows.

#### 🧰 Release Maintenance

- Consolidated redundant and low-value tests, replaced repeated setup with shared defaults or builders, and moved runtime-dependent PTY, network, thread, and platform behavior into integration coverage while retaining security, credential, persistence, migration, protocol-compatibility, and data-loss protection.
- Restored standalone SFTP synchronization snapshots and localization completeness checks across supported languages.
- Made stable release notes bilingual, with aligned English and Chinese sections for each new release.

## 2.0.21

OxideTerm 2.0.21 adds controlled external MCP access, expands ACP and plugin interoperability, and improves SFTP, remote-desktop, Cloud Sync, and native window workflows.

### ✨ Highlights

- Added authenticated External MCP Control for editors, command-line agents, and other clients, with loopback HTTP and stdio access to explicitly granted connection, terminal, SFTP, transfer, forwarding, remote-desktop, recording, IDE workspace, Quick Command, addon, Cloud Sync, and Host Tools workflows.
- Added ACP presets for Gemini CLI and OpenCode, and allowed the built-in Codex and Claude Code adapters to consume session-scoped HTTP MCP servers without placing authorization values in process arguments.
- Added a searchable native plugin marketplace with compatibility, platform, checksum, installation, and update checks, and moved the complete Host Tools Dashboard example into the official plugin catalog.
- Added an embedded SFTP sidebar browser with a remembered sidebar, tab, or ask-each-time presentation preference while keeping transfers and shared SSH connections owned independently from the visible surface.
- Added SSH jump and proxy-chain support to saved RDP and VNC connections, direct CLI opening of saved SSH connections, and complete Telnet profile coverage in `.oxide` import, export, and Cloud Sync.

### 🛠️ Fixes

- Restored the main window's normal bounds, maximized state, and full-screen state across launches, retained valid secondary-display placement, and recentered windows that would otherwise reopen off screen.
- Initialized the OneDrive application folder before creating nested Cloud Sync objects, reused existing parents, and recovered cleanly when another client created the same folder concurrently.
- Preserved every saved connection profile type during structured synchronization and kept background MCP mutations, cancellations, revocations, and dependent refreshes aligned with their committed application state.
- Removed the unintended divider above installed plugins and retired the obsolete downloadable Wasm runtime installer from builds that do not include Wasm plugin support.

### 🔒 Security

- Kept external MCP credentials digest-only and device-local, required explicit tool-group grants, retained in-app approval for elevated access requests, and cancelled active work and released capabilities immediately when access is revoked.

## 2.0.20

OxideTerm 2.0.20 adds native Mosh and local-terminal workflows, refreshes session and start-page management, improves remote-desktop and Cloud Sync reliability, and expands terminal feedback and SSH controls.

### ✨ Highlights

- Added native Mosh sessions with SSH bootstrap, adaptive prediction, saved-profile editing, Session Manager and sidebar integration, `.xoide` import and export, and Cloud Sync support.
- Redesigned the start page around recent connections, local terminals, imports, Session Manager, and Cloud Sync, with responsive layouts for narrow workspaces and a clearer view of standalone active connections.
- Expanded Session Manager selection and batch group operations to saved serial, Telnet, Mosh, and remote-desktop profiles, and added complete in-place editing for serial and Telnet settings without disturbing active sessions.
- Added millisecond terminal timestamps, richer matched-text or logical-line highlight controls, and an optional accent for background tabs with unread terminal output.
- Added direct local-terminal launch from the connection flow, refined the terminal Git workflow with inline commit messages and clearer action grouping, and updated DeepSeek v4 reasoning support.
- Redesigned the connection runtime overview around pool usage, consumers, health attention, and refresh status, and allowed approved OxideSens tools to update non-secret Cloud Sync configuration.

### 🛠️ Fixes

- Improved RDP automatic reconnect and frame uploads, preserved sparse update regions through presentation, and reduced RDP and VNC work for incremental framebuffer changes.
- Repaired HTTP JSON Cloud Sync revision baselines, preserved configuration drafts across provider changes, reused snapshot encryption keys within one operation, and batched macOS credential authorization during imports.
- Made SSH connection timeouts configurable across saved connections, SSH config import, `.xoide` transfer, Cloud Sync, and CLI specifications while preserving imported timeout values.
- Preserved serial and Telnet profile identity and automatic-open metadata when editing, and ensured Telnet changes mark Cloud Sync state dirty.

## 2.0.19

OxideTerm 2.0.19 improves native window and terminal behavior, repairs Windows PowerShell and OneDrive compatibility, and simplifies supported update channels.

### ✨ Highlights

- Added native full-screen shortcuts with F11 on Windows and Linux and Control-Command-F on macOS, exposed the action in shortcut settings, and made macOS title-bar double-clicks follow the system preference.

### 🛠️ Fixes

- Prevented Windows PowerShell 5.1 from displaying OSC 7 directory-reporting bytes as visible `e]7;...` text in local and remote Shell integration.
- Made detached tab windows movable through native Windows caption handling, and made closing a detached window close its tab and local terminal instead of leaving the terminal active in the background; shared SSH node connections remain independently owned.
- Kept typed keys and pasted text flowing to selected broadcast terminals without re-entering the GPUI workspace entity during synchronous input delivery.
- Repaired OneDrive app-folder hierarchy creation by sending Microsoft Graph conflict behavior through the supported request URL annotation.

### 🧰 Release Maintenance

- Retired the GPUI Preview channel from runtime settings, updater selection, help content, and plugin compatibility while preserving Stable and Beta updates and safely migrating older saved channel settings.

## 2.0.18

OxideTerm 2.0.18 makes remote Shell integration safer across terminal clients, restores terminal and SSH interaction workflows, and repairs Windows Cloud Sync and OneDrive behavior.

### ✨ Highlights

- Migrated remote SSH directory reporting to standard OSC 7 while retaining legacy protocol parsing and in-place upgrades for existing integration packages; private editor enhancements now activate only for marked OxideTerm channels and safely remain unavailable when the server rejects the optional marker.
- Added complete editing for saved SSH proxy chains, preserving unchanged hop credentials, copying credentials into independent owners when needed, and resolving saved proxy authentication when connecting.

### 🛠️ Fixes

- Restored terminal input broadcasting for typed text, protocol keys, and paste operations without rebroadcast loops or widening AI and credential input scope.
- Prevented Tab Rename input from reaching the terminal behind its dialog, restored pane focus after the dialog closes, and stopped UTF-8 prompt glyphs such as `❯` from being mistaken for terminal control bytes.
- Preserved terminal-driven SFTP directory navigation when shared-session readiness or an older listing completes after a newer path request.
- Recovered valid Windows credentials when malformed chunk metadata exists, allowed damaged metadata to be replaced or deleted, and retained safe platform error context for Cloud Sync diagnosis.
- Repaired OneDrive app-folder uploads with supported create-conflict semantics, more precise permission and conflict classification, and actionable operation and request identifiers.

### 🔒 Security

- Suppressed private editor OSC messages in tmux, GNU screen, and Zellij shared panes, removed private OSC clipboard payloads from terminal recordings across fragmented and oversized messages, and zeroized captured payload buffers after use.

## 2.0.17

OxideTerm 2.0.17 strengthens Windows SSH, SFTP, and RDP workflows, adds terminal tab naming and optional SSH close-confirmation suppression, and improves AI provider compatibility and settings polish.

### ✨ Highlights

- Added terminal tab renaming from attached or detached windows while preserving the existing pane and session.
- Added direct custom model ID entry for AI providers and consolidated system monitoring into the Host Tools sidebar instead of a duplicate full-page health view.
- Added an opt-out checkbox to SSH close and disconnect confirmations, persisting the preference only after the user confirms the action.

### 🛠️ Fixes

- Preserved credentials entered during SSH connection tests when saving a connection, allowed unavailable X11 forwarding to fall back to a normal shell, and applied saved X11 policy changes to subsequent shells without restarting the application.
- Made RDP display resizing recover through a controlled reconnect with stale-frame isolation instead of leaving the remote view stalled or incorrectly sized.
- Prevented SFTP downloads from silently overwriting local files, strengthened collision and resume validation, and restored text-editor keyboard input on Windows.
- Stored oversized Windows Credential Manager values, including long OneDrive tokens, in bounded chunks and restored them transparently.
- Kept AI model chips visible in narrow provider cards, showed successful SSH connection tests with the success color, and stopped broad conversational wording from forcing unnecessary AI tool calls.

### 🧰 Release Maintenance

- Added an artifact-repair workflow that can republish successfully built native packages without rebuilding unaffected platforms.
- Updated issue intake to close reports from superseded major versions with a bilingual upgrade notice while retaining reminders for older stable patch releases.

## 2.0.16

OxideTerm 2.0.16 adds searchable settings, contextual nested session groups, and secure SSH X11 forwarding while improving terminal startup, remote previews, remote-desktop compatibility, and modem transfers.

### ✨ Highlights

- Added localized settings search with ranked results and direct navigation to matching sections and controls.
- Expanded Session Manager group management with contextual creation, child-group creation without typing full paths, rename and delete actions, and made the tree layout the default and first view option.
- Added persistent trusted and untrusted X11 forwarding for SSH connections, including OpenSSH configuration import and synchronization, local display and xauth preparation, spoofed-cookie handling, forwarding timeouts, and connection-owned channel routing.
- Allowed user-configured MCP server commands without a built-in executable allowlist while retaining structural validation and explicit settings ownership.

### 🛠️ Fixes

- Restored output-independent terminal polling so first and subsequent SSH terminal panes no longer wait for remote output or the deferred PTY timeout before applying their real viewport size.
- Kept terminal processing bounded under heavy output with incremental snapshots, asynchronous search and image preparation, render caches, and byte-aware backpressure while preserving responsive startup scheduling.
- Reused the full text editor for SFTP text and Markdown previews, restoring consistent keyboard, selection, scrolling, and rendering behavior.
- Accepted RDP progressive graphics updates that legitimately omit an optional context and launched local Zsh sessions as non-login shells to avoid duplicate login initialization.
- Strengthened X/Y/ZMODEM transfers with transactional downloads, collision-safe file persistence, stricter frame validation, peer cancellation, resume handling, and safer filename processing.

## 2.0.15

OxideTerm 2.0.15 substantially expands OxideSens with application-aware tools, background tasks, Agent Skills, and modern MCP interoperability while improving AI context accuracy, terminal efficiency, and remote-session reliability.

### ✨ Highlights

- Expanded OxideSens tools across interactive terminal control, prompt and command completion waits, RDP, VNC, serial and Telnet sessions, Host Tools, forwarding, plugins, Cloud Sync, credentials, and scoped memory, with the same capabilities available to ACP backends through the application bridge.
- Added cancellable one-shot, interval, and condition-based background tasks owned by each conversation, including visible task state and bounded execution rules.
- Added bounded Agent Skills discovery, explicit skill and resource loading, chat completion, settings visibility, and a portable `skills` directory that is preserved across application updates.
- Added dual-era MCP negotiation that discovers modern servers first and falls back to legacy initialization, with protocol-specific tool and resource handling for compatibility across server generations.

### 🛠️ Fixes

- Corrected AI context accounting across system instructions, tool definitions, skills, ACP handoff, compaction, and continuation turns, and changed conversation history badges to report logical user turns instead of raw stored message rows.
- Improved the AI input surface with correctly layered skill and mention completion, clearer context-capacity feedback, responsive status controls, stable IME composition, and multiline placeholders that no longer interfere with editing.
- Added terminal control and navigation keys, TUI-aware output waits, and tracked command completion and exit status so AI workflows can operate interactive programs without relying on blind text submission.
- Reduced terminal memory and high-output pressure by loading the optional CJK font only when required, coalescing redundant wakeups, and bounding layout caching.
- Restored authentication for additional SSH terminal sessions, SFTP editor keyboard ownership, and Cloud Sync form focus, and updated the remote-desktop codec dependency for broader progressive-codec compatibility.

### 🔒 Security

- Added a read-only AI safety mode and category-level tool policy controls, keeping observation separate from mutating, destructive, credential, and interactive operations while preserving explicit approval boundaries.

## 2.0.14

OxideTerm 2.0.14 unifies ACP and ordinary AI conversations, makes long chats and privilege prompts more reliable, and improves portable credentials, SSH Agent routing, terminal input, and remote compatibility.

### ✨ Highlights

- Integrated ACP agents into the existing OxideSens chat surface, allowing ordinary models and ACP backends to alternate within one conversation while preserving message ownership, incremental handoff, cancellation, and session lifecycle.
- Added an authoritative, capability-scoped AI runtime context so approved terminal, SFTP, IDE, connection, and workspace state is projected consistently without exposing internal runtime handles or unredacted secret-bearing data.
- Added configurable custom SSH Agent endpoints to new and edited SSH connections, including imported `IdentityAgent` values, while preserving automatic system Agent discovery when no override is selected.

### 🛠️ Fixes

- Rebuilt sudo and su password-prompt detection at the decoded local and SSH session boundary, so the first prompt is available immediately even for shell-history commands, split output, localized prompts, and retry flows without leaking full terminal output into the UI event path.
- Virtualized long AI conversation rendering, preserved per-message backend attribution, and limited tool-result progress indicators to the tool call that is actually being summarized.
- Migrated portable Vault credentials to stable account identifiers, allowing managed SSH keys, connection passwords, private-key passphrases, and privilege credentials to remain accessible after moving the portable directory to another machine or operating-system account.
- Restored clipboard editing in managed SSH key dialogs and added an optional right-click terminal paste setting alongside the existing middle-click behavior.
- Restored the compact command input layout and cursor behavior, cleared submitted commands correctly, and kept QuickBar commands on a single horizontal row.
- Updated the RDP ClearCodec dependency to decode valid short vertical-band regions that previously failed during compatible remote-desktop sessions.

### 🔒 Security

- Kept privilege-prompt classification independent from credential retrieval: terminal sessions emit only bounded semantic prompt events, while scoped secret lookup, confirmation, zeroization, and direct PTY writes remain owned by the application boundary.

## 2.0.13

OxideTerm 2.0.13 introduces an advanced terminal command sender, completes portable-mode updates and storage, and substantially strengthens native workspace ownership while resolving important Windows, remote-desktop, font, and AI compatibility issues.

### ✨ Highlights

- Added a unified terminal command sender with compact and expanded layouts, multiline text and hexadecimal input, line or character pacing, configurable intervals and repeat counts, multiple sender documents, progress and cancellation, and current, all, or explicitly selected terminal targets.
- Added per-connection terminal behavior overrides for text encoding and Backspace and Delete sequences, with persistence, import, cloud synchronization, and editing support while retaining application defaults when no override is selected.
- Enabled automatic updates for portable Windows builds and completed portable initialization for application data, secrets, plugins, logs, update staging, and runtime paths without writing those resources into installed-mode locations.
- Reworked native workspace ownership across terminals, tabs, settings, Host Tools, plugins, forwarding, AI, remote desktop, connection monitoring, and updates so background work is actively delivered and cancelled by its owning GPUI entity instead of being polled from the root renderer.

### 🛠️ Fixes

- Fixed Windows Server 2022 RDP sessions that failed while decoding valid single-color ClearCodec RLEX regions, and preserved the original protocol error instead of replacing it with a later closed-pipe message.
- Fixed Windows local file navigation when switching drives and kept keyboard path-completion selection visible as it moves beyond the current popup viewport.
- Corrected bundled JetBrains Mono family resolution and glyph metrics across native text backends, preventing abnormal terminal spacing when the built-in font is selected.
- Preserved Gemini signed tool-call parts across streaming and continuation turns, preventing valid tool workflows from losing provider-required metadata.
- Added AI conversation renaming, Enter-to-confirm editing, dated conversation and message timestamps, and multiline editing for memory and system prompts.
- Restored toggle behavior for active sidebar sections, preserved the previous sidebar state when opening Settings, centered compact command input, and moved the terminal performance overlay to the upper-right corner.
- Applied the OxideTerm application icon to the Windows installer and uninstaller interfaces as well as installed-app registration.

### 🧰 Release Maintenance

- Made terminal playback, SSH keepalive, and reconnect timers explicitly owned and cancelled by their GPUI entities, eliminating timing-dependent cross-test scheduler failures seen in parallel CI.
- Added the missing localized generic error status used by remote Shell integration and expanded packaging regression coverage for Windows installer icons and portable updates.

## 2.0.12

OxideTerm 2.0.12 substantially expands native remote desktop and SSH Agent workflows, adds richer asset and first-run appearance controls, and fixes several terminal, connection, and cloud-sync interactions.

### ✨ Highlights

- Expanded native RDP and VNC support with persisted session options, negotiated capability reporting, stronger VNC security policies, improved display and input handling, audio redirection, and richer clipboard interoperability.
- Added saved RDP and VNC assets to the session manager, including editing, selection, custom icons with independent foreground and background colors, and cloud synchronization alongside existing connection resources.
- Completed SSH Agent authentication and forwarding across supported endpoint types, including OpenSSH certificate identities, `ForwardAgent` and `IdentityAgent` imports, macOS Agent discovery, Windows named-pipe discovery, connection-pool isolation, and visible forwarding rejection errors.
- Expanded first-run appearance setup with bundled and custom terminal fonts, light and dark themes, background guidance, animation controls, and a continuous corner-radius slider.
- Added built-in light palettes and made password and private-key passphrase fields revealable while users enter or edit their own credentials.

### 🛠️ Fixes

- Fixed abnormal character spacing when the bundled JetBrains Mono font is selected on macOS by aligning embedded font metadata with the runtime family name.
- Preserved SSH Agent authentication and asset appearance settings when editing saved connections and other managed resources.
- Kept file-manager path completion navigation intact and added a terminal setting for recognizing local file paths as clickable links.
- Made keybindings explicitly removable without forcing a replacement shortcut.
- Corrected the cloud-sync automatic-upload toggle so the form reflects and saves the selected behavior consistently.

### 🧰 Release Maintenance

- Hardened GPUI draw lifetimes and platform dispatch behavior, expanded platform-focused checks, and documented the maintained GPUI-CE patch set.
- Added recoverable issue-maintenance automation and refined contribution and issue templates around the repository's current support policy.

## 2.0.11

OxideTerm 2.0.11 adds resilient SCP fallback and editor-aware Free Type Mode, improves IDE and terminal reliability, and avoids eager Metal memory allocation on macOS.

### ✨ Highlights

- Added legacy SCP as a compatibility transfer protocol for POSIX hosts, with an Auto mode that continues to prefer SFTP, explicit protocol settings, file and directory transfers, progress and cancellation, restart-aware retry behavior, and capability-gated plugin APIs.
- Expanded Free Type Mode with configurable Copy, Cut, and Paste actions, matched-bracket selection, true movement or copying of command selections, and insertion from command history while keeping the remote line editor authoritative.
- Validated ordinary, Emacs, and Vi command editing against real PTY-backed Bash, Zsh, and Fish sessions, and added opt-in Vim, Neovim, and Emacs adapters that expose bounded editor state without weakening alternate-screen or mouse-tracking protections.

### 🛠️ Fixes

- Prevented Sixel, Kitty graphics, iTerm image, and other terminal control-string payloads from being mistaken for ZMODEM, XMODEM, or YMODEM transfers, while preserving detection immediately after the control string ends.
- Completed the IDE folder path field with focus, IME composition, selection, clipboard actions, grapheme-safe deletion, and pointer positioning; aligned editor cursors and selections with shaped CJK and emoji text and made conflict overwrite reliably bypass stale version preconditions.
- Preserved Ctrl+B as the tmux prefix on Windows and Linux by moving the default broadcast shortcut to Ctrl+Shift+B.
- Made compact Host Tools monitoring responsive at narrow widths, kept network rates structured and readable, and reduced horizontal padding to 12 pixels at every sidebar width.
- Added operating-system name and version, architecture, boot time, and uptime to Host Tools system information.
- Fixed AI conversation titles collapsing to an ellipsis, prevented completed tool messages from retaining an active loading indicator, and kept streaming conversations pinned to the newest content unless the user scrolls upward.
- Allocated Metal path, scene, blur, and filter-group textures only when a frame needs them, avoiding full-window intermediate texture reservation for ordinary idle scenes and invalidating old resources without eager recreation after resize.

### 🧰 Release Maintenance

- Documented the Metal intermediate-texture lifecycle in the GPUI-CE vendor patch ledger and added regression coverage for ordinary scenes, independent path and filter allocation, and resize invalidation.
- Aligned every localized README with the main product overview, native-runtime comparison, CLI examples, technology stack, and host-key security guidance.
- Normalized the leading release-summary paragraph during note composition so source wrapping cannot create artificial line breaks in the GitHub Release editor.
- Made macOS DMG packaging track and detach the root disk-image device so APFS volume teardown cannot race the final compression step.

## 2.0.10

OxideTerm 2.0.10 opens a substantially broader native plugin platform, expands connection migration, and improves terminal, SFTP, and IDE workflows across the app.

### ✨ Highlights

- Expanded the native plugin API with useful redacted data by default plus capability-gated access to connection lifecycle, terminals, Host Tools, notifications, quick commands, complete theme tokens, IDE and AI operations, cloud sync, transfers, and other product controls.
- Added versioned, host-rendered plugin UI components together with plugin tabs, sidebar panels, activity-bar actions, bundled icons, and a complete Host Tools Dashboard example that demonstrates approved custom monitors.
- Added connection import for SecureCRT XML exports, Electerm JSON bookmarks, and FinalShell data folders, with a reviewable preview that excludes passwords and other secret material.
- Promoted Free Type Mode for ordinary shell command lines, including mouse cursor placement, selection replacement, drag editing, a configurable shortcut, and explicit Backspace and Delete sequence settings.
- Added a cross-platform window-opacity slider with persisted settings.
- Added authenticated application-owned Host Tools for ACP agents so approved tools can target explicit OxideTerm terminal sessions without exposing internal runtime handles.

### 🛠️ Fixes

- Added local and remote path completion to SFTP and local file-manager address bars, kept long breadcrumbs horizontally reachable, and prevented completion popups from leaking clicks or wheel input to the file list behind them.
- Made the SFTP local/remote split and transfer-queue height draggable, preserved independent pane sizing, documented the left/right transfer shortcuts in the queue, and refreshed local files without disturbing the remote session.
- Reworked IDE project search around native text input with focus, IME, selection, clipboard, and Unicode-safe deletion; reopening an existing IDE tab no longer asks for a folder again.
- Fixed IDE folder-picker cancellation, added missing toolbar hints and file-tree scrolling, and kept overflowing editor tabs horizontally scrollable with a visible draggable scrollbar.
- Corrected editor cursor, selection, and wrapping calculations for CJK text, emoji, and combining characters; added a visible document scrollbar and consistent monospace fallbacks.
- Aligned syntax-block guide lines with their closing braces instead of shifting them one indentation level into the block.
- Preserved legacy SSH compatibility fields while editing saved connections and improved session-manager selection, tab closing, and stale-action handling.
- Kept the right companion sidebar resizable against the actual maximized viewport after live Host Tool updates.
- Persisted welcome-flow legal acceptance, blocked click-through to the workspace behind the welcome layer, and added a direct entry for importing connections from other applications.

### 🧰 Release Maintenance

- Added policy coverage so manually reopened maintainer issues remain open instead of being closed again by the quality workflow.
- Added release-version consistency checks and expanded focused coverage for plugin permissions, connection imports, SFTP navigation, editor input, and Host Tools.

## 2.0.9

OxideTerm 2.0.9 adds multi-vendor GPU and NPU monitoring, expands native Markdown
compatibility, and improves reliability across sidebars, remote editing, and terminals.

### ✨ Highlights

- Added a GPU / NPU Host Tool with available per-device utilization, memory, temperature, power, health, and process visibility for NVIDIA, AMD ROCm, Hygon DCU, Huawei Ascend, Intel XPU, Moore Threads MUSA, and Cambricon accelerators.
- Added safe native rendering for common inline and block HTML in Markdown, including headings, tables, lists, links, details, alignment, highlighting, and subscript or superscript content without executing active HTML.

### 🛠️ Fixes

- Kept the right companion sidebar freely resizable after live Host Tool refreshes and removed the visible seam between the main workspace and sidebar.
- Stopped high-frequency accelerator polling after a host proves that no supported device is available, while retaining manual refresh for re-detection.
- Rebuilt IDE rename input around the shared text-input contract so the existing name, base-name selection, IME input, clipboard actions, validation, and localized errors behave consistently.
- Preserved CRLF line endings when opening, editing, and saving remote text files through the SFTP editor.
- Returned scrolled terminals to live output when the user types, without changing the viewport for terminal-owned protocol traffic.
- Restored the OxideTerm icon in Windows installed-app and uninstall surfaces.

### 🧰 Release Maintenance

- Split accelerator sampling into provider-owned adapters with focused parsing coverage for each supported vendor family.
- Added a standalone CC BY 4.0 license alongside the bundled background resources.

## 2.0.8

OxideTerm 2.0.8 unifies application proxy routing, strengthens SSH forwarding and
SFTP transfer ownership, and makes network configuration easier to understand.

### ✨ Highlights

- Reorganized Network & Proxy settings around one reusable upstream proxy and explicit routing choices for SSH connections, application requests, and update checks.
- Added system, direct, and shared-proxy routing for application HTTP traffic, covering OxideSens, cloud sync, plugin services, and runtime downloads.

### 🛠️ Fixes

- Preserved explicitly requested remote-forwarding ports when SSH servers return an empty allocation field, while continuing to use server-assigned ports for dynamic allocation.
- Kept local, dynamic, and remote forwarding work owned by their rules so stopping a forward also cancels its listeners, handshakes, bridges, and server registration cleanly.
- Corrected remote-forward health checks to validate the local target and restored uploads to virtual SFTP gateways that reject temporary sibling files.
- Preserved active SFTP transfer ownership across session replacement and reconnects, including paused, cancelled, and resumable transfer state.
- Corrected the disabled OxideSens prompt so it points to Settings → OxideSens instead of the former AI settings label.

### 🧰 Release Maintenance

- Moved proxy policy, settings conversion, credential hydration, and HTTP client construction into a dedicated network-proxy crate with focused security and compatibility tests.
- Moved local directory, project probing, and plugin-settings persistence rules out of the GPUI application layer into their owning domain crates.
- Added end-to-end SSH forwarding coverage for explicit remote ports and shutdown behavior.

## 2.0.7

OxideTerm 2.0.7 expands SSH configuration interoperability and startup controls,
fixes cross-platform terminal rendering defects, and improves workspace reliability.

### ✨ Highlights

- Added automatic SSH Config synchronization that imports new hosts and updates previously imported connections without overwriting same-name manual connections or user-managed metadata.
- Expanded imported SSH routes with recursive `ProxyJump` resolution and opt-in direct `ProxyCommand` execution; shell operators remain rejected and command values stay out of persistence and diagnostics.
- Added launch-at-login controls for Windows and Linux, with a direct link to the system Login Items settings for ad-hoc signed macOS builds.

### 🛠️ Fixes

- Prevented Vim terminal queries from being misclassified as Sixel images, eliminating the repeated black artifact blocks they could leave across supported platforms.
- Preserved a full-screen terminal application's hidden-cursor state instead of replacing it with the configured visible cursor shape.
- Fixed Windows DirectWrite text corruption caused by mutable shaping buffers being reused after their callback lifetime ended.
- Kept all four welcome-screen shortcut hints on one row in standard Windows layouts while preserving wrapping in narrow windows.
- Restored Host Tools when OxideSens AI is disabled and corrected saved-connection search focus so hidden inputs no longer intercept terminal keys.
- Fixed keyboard and IME input routing in portable connection-transfer dialogs.
- Preserved ACP agent context across tool-call continuations and restored the configured default-key fallback when agent authentication is unavailable.
- Added the complete ANSI palette to asciicast v2 recordings for compatibility with conforming players.
- Reported stale saved-connection actions explicitly instead of silently operating on missing entries.

### 🧰 Release Maintenance

- Made issue-quality checks recoverable and covered their policy decisions with focused tests.
- Published repository-owned release, SSH session-ownership, and secret-handling skills for contributors and coding agents.
- Simplified stable release notes so the GitHub Release title is not repeated in the body and change details appear before download links.

## 2.0.6

OxideTerm 2.0.6 improves terminal input and command-mark reliability, adds
customizable settings navigation, and expands Linux window-manager integration.

### Highlights

- Added drag-and-drop settings navigation so pages and groups can be reordered, regrouped, saved, or restored to the default layout.
- Added a Linux-only option to hide the application titlebar for tiling compositors while leaving macOS and Windows behavior unchanged.

### Fixes

- Prevented the terminal command bar from crashing when IME composition creates overflow inside its compact input surface.
- Restored the blinking caret before the placeholder when an empty terminal command bar is focused.
- Reset visual command marks when saved history is cleared or terminal resizing reflows the grid, while preserving completed command facts.
- Improved Fish Shell command capture and command-line placement when shell integration events arrive without the usual prompt-start event.

### Release Maintenance

- Refreshed the terminal, SFTP, port-forwarding, and Mini IDE documentation screenshots.

## 2.0.5

OxideTerm 2.0.5 restores several native interface details and improves terminal
selection, glyph rendering, appearance controls, and packaging reliability.

### Fixes

- Fixed custom-drawn Powerline separators and related terminal glyph geometry across supported shapes and cell sizes.
- Fixed copying terminal selections that span multiple wrapped or visible pages.
- Restored the proven grayscale text path on Windows to prevent overlapping or duplicated glyphs.
- Restored onboarding step content that could collapse to zero height in the GPUI layout.
- Refined select-menu hover and selected surfaces, and added localized tooltips to icon-only terminal actions.
- Expanded the managed appearance gallery to three protected bundled backgrounds and extended background opacity control to the full supported range.
- Corrected the introduction page to describe the current WASM plugin system instead of the legacy ESM runtime.

### Release Maintenance

- Made macOS DMG packaging recover from transient busy-volume detach failures.
- Shipped provenance and CC BY 4.0 licensing for bundled background artwork, and limited remote-agent CI to relevant agent changes.

## 2.0.4

OxideTerm 2.0.4 refreshes the native GPUI runtime, improves Linux and virtualized
graphics compatibility, and polishes remote desktop, transfers, scrolling, and
desktop integration.

### Highlights

- Migrated the native desktop layer to a pinned, vendored GPUI-CE baseline while preserving OxideTerm's platform integration across macOS, Windows, and Linux.
- Improved Linux and virtual-machine graphics startup with deterministic Vulkan/OpenGL adapter selection, virtual-GPU handling, recoverable WGPU device resets, and actionable failure diagnostics.
- Updated remote desktop rendering to reuse a stable dynamic texture, apply incremental framebuffer updates, restore content after renderer resets, and hide the local pointer when displaying a remote cursor.

### Fixes

- Fell back from Wayland to X11 when the selected compositor is missing required capabilities, including affected WSLg environments, and reported both backend failures when neither can start.
- Prevented one trackpad or mouse-wheel gesture from scrolling nested inner and outer surfaces at the same time.
- Improved title-bar window controls and wrapped long graphics-startup diagnostics so they remain readable.
- Enlarged the small Windows taskbar and Linux desktop-panel icon artwork without changing macOS application icons or larger launcher assets.
- Recovered interrupted active SFTP transfers as paused work after restart and removed stale completed or cancelled progress records.
- Limited native application logs to one bounded 10 MiB file while retaining the most recent complete entries.
- Refined cloud-sync metadata layout, background-scope selection motion, and localized remote-agent size information.

### Release Maintenance

- Added a pinned GPUI-CE provenance ledger, vendored-source verification, refreshed third-party notices, and packaged license validation.

## 2.0.3

OxideTerm 2.0.3 improves terminal input compatibility, remote directory awareness,
Linux desktop integration, and interface scaling across the native workspace.

### Highlights

- Added user-controlled remote Shell integration for exact SSH working-directory awareness, with inspectable hook files, ask/always/disabled deployment policies, and explicit install, repair, and removal actions.
- Added an application-wide UI font-size setting and a temporary on-screen indicator when terminal font-size shortcuts are used.
- Added a terminal link activation preference that requires Ctrl + click by default on Linux and Windows, or Command + click on macOS, while retaining direct-click activation as an option.

### Fixes

- Restored Ctrl + Insert and Shift + Insert clipboard shortcuts in terminal panes.
- Fixed Linux window identification so the running application matches the stable desktop entry in Ubuntu Dock and other desktop shells.
- Fixed terminal mouse hit testing during fractional smooth scrolling so selections and command blocks align with the painted rows.
- Kept terminal-grid completion owned by the active Shell or TUI application by limiting OxideTerm ghost text to privilege prompts.
- Prevented edited saved connections and jump-host routes from reusing stale SSH nodes that point to an earlier endpoint.

## 2.0.2

OxideTerm 2.0.2 improves application privacy controls, terminal session ownership,
and visual consistency across the native workspace.

### Highlights

- Added application locking with macOS Touch ID and Windows Hello unlock support, plus a setting to hide the lock action from the activity bar.
- Improved terminal, pane, tab, and SSH node ownership so independent consumers keep shared sessions alive and terminal endpoints remain traceable.
- Added animated authentication selection while preserving the existing connection form appearance and reduced-motion behavior.

### Fixes

- Fixed modal backdrops so confirmations dim the complete application window instead of only the current content surface.
- Refined plugin manager typography, selected connection styling, sidebar selection motion, and other native workspace details.
- Improved terminal graphics cache ownership, rendering state, session cleanup, and transfer integration.
- Fixed local terminal background lifecycle handling and several tab, split-pane, SFTP, forwarding, cloud-sync, and plugin host edge cases.

## 2.0.1

OxideTerm 2.0.1 is a maintenance release focused on Linux startup reliability,
cross-version updater compatibility, and settings navigation consistency.

### Fixes

- Fixed a Linux startup panic caused by a Rust/WGSL backdrop-blur structure name mismatch in the Blade renderer.
- Kept stable updater manifests compatible with 1.x clients, including the gzip-compressed macOS application archives and installer-specific platform keys expected by the legacy Tauri updater.
- Fixed settings navigation selection and hover surfaces stretching vertically when the window had spare height.

### Release Maintenance

- Stable releases now become GitHub's Latest release automatically, while prereleases remain excluded from Latest promotion.
- Added release-time validation for the legacy updater package contract so future 2.x releases remain reachable from 1.x installations.
- Removed obsolete preview-status messaging from the localized READMEs and refreshed third-party notices.

## 2.0.0

OxideTerm 2.0 is the largest release in the project's history. The desktop application has been rebuilt around Rust and GPUI, replacing the bundled WebView application shell with a GPU-rendered workspace while preserving OxideTerm's local-first approach to remote operations.

This release brings terminals, saved connections, SFTP, remote editing, port forwarding, Host Tools, RDP/VNC, serial devices, cloud sync, plugins, the `oxideterm` CLI, and OxideSens AI into one shared workspace and runtime model.

### Highlights

- A new GPUI desktop workspace for macOS, Windows, and Linux, with no Electron or bundled browser runtime.
- Replaced the Tauri WebView and xterm.js terminal path with a direct Rust implementation built around `alacritty_terminal`, `portable-pty`, and `russh`, rendered by GPUI.
- Reduced measured idle memory from roughly 300 MB in 1.x to just over 100 MB in the current 2.0 build.
- One SSH node can now serve terminals, SFTP, remote editing, port forwarding, Host Tools, and downstream connections without tying their lifetime to one terminal tab.
- Grace Period reconnect can preserve an existing SSH runtime across short network interruptions when the original connection recovers in time.
- Host Tools add monitoring, processes, services, logs, ports, scheduled tasks, disks, packages, containers, and tmux workflows beside the active connection.
- Built-in RDP and VNC sessions, plus a Windows WSL Graphics connection flow.
- OxideSens now operates inside the native workspace with BYOK providers, MCP, local knowledge retrieval, risk-aware tools, and user-controlled action policy.
- A new native plugin model supports manifest-only, Wasm, and external process runtimes with capability-scoped host APIs.
- Oxide cloud sync is now a built-in workspace feature with multiple user-owned storage backends, conflict preview, history, and rollback.
- The old `oxt` desktop RPC client is replaced by a standalone `oxideterm` CLI for configuration, automation, diagnostics, migration, and recovery.

### Desktop Workspace

- Rebuilt the activity bar, saved-session sidebar, tab strip, auxiliary sidebar, dialogs, overlays, command palette, and settings surfaces in GPUI.
- Added a Session Manager for searching, sorting, grouping, importing, exporting, and editing saved connections.
- Separated saved connections, active SSH nodes, terminal panes, SFTP sessions, forwarding rules, IDE workspaces, and Host Tools so closing one view does not implicitly destroy unrelated runtime owners.
- Added connection topology and runtime views for jump-host relationships, downstream nodes, active consumers, reconnect state, and connection capabilities.
- Added split terminal panes with draggable dividers, pane focus, pane close behavior, and layout restoration.
- Added horizontal tab overflow with wheel-to-horizontal mapping, a visible scrollbar, pointer dragging, and automatic reveal of the active tab.
- Added matching overflow behavior to Host Tools and other compact tool strips.
- Added resizable and persistent sidebars, including resize behavior that remains available after virtualized content loads.
- Added page, dialog, tab-close, sidebar, toast, and popover motion with Normal, Fast, Reduced, and Off profiles.
- Added Zen mode, workspace restore, notification center, connection-status surfaces, diagnostics, and command-palette navigation.
- Added single-instance application handling and responsive system-tray behavior on Windows.
- Restored reopening from the Dock after the last window closes on macOS.

### Terminal and Local Shell

- Replaced the WebView/xterm.js terminal path with a Rust terminal model rendered directly by GPUI.
- Added local and SSH terminals with shared selection, search, scrollback, hyperlink, context-menu, clipboard, and encoding behavior.
- Added terminal search, command marks, shell integration, scrollback viewing, command playback metadata, and clickable links.
- Added Kitty, Sixel, and iTerm-style terminal graphics infrastructure.
- Added IME composition, Unicode bidirectional text handling, CJK font fallback, selectable terminal encodings, and improved wide-character layout.
- Added configurable cursor shape and blink behavior, terminal fonts, separate CJK fonts, font preview, and an opt-in font-ligatures setting.
- Added smooth scrolling, draggable scrollbars, double-click word selection, shift selection, and native terminal context menus.
- Added a multiline command bar with command history, path suggestions, Quick Commands, completion specifications, and risk-aware execution.
- Added terminal-aware current-directory controls and hooks for Git and project context.
- Added optional `sudo` and `su` credential helpers with scoped prompt detection.
- Added in-band trzsz transfers and modem transfer paths for X/Y/ZMODEM workflows.
- Added configurable automatic pane close after the underlying terminal exits.
- Added local shell discovery and configuration for common Unix shells, Command Prompt, Windows PowerShell, PowerShell Core, Git Bash, and Nushell.
- Added shell integration for Bash, Zsh, Fish, Nushell, and PowerShell so local and remote working-directory metadata does not depend on prompt parsing.
- Suppressed background console windows for local shell discovery and helper commands on Windows.

### SSH, Authentication, and Connection Management

- Moved desktop SSH transport to the Rust `russh` stack with `ring` cryptography and no OpenSSL/libssh2 dependency in the SSH implementation.
- Added password, private-key, OpenSSH certificate, managed-key, SSH Agent, and Keyboard-Interactive authentication flows.
- Added support for keyboard-interactive prompts used by common one-time-password, hardware-token, and challenge-response systems.
- Added managed SSH keys that can be imported or pasted, referenced by saved connections, and optionally moved through encrypted `.oxide` bundles.
- Added SSH Agent forwarding.
- Added multi-hop connection trees with independent host, port, username, and authentication settings at each hop.
- Added reuse of saved connections as jump hosts and next-hop nodes.
- Added HTTP CONNECT and SOCKS5 upstream proxies with global, per-connection, and force-direct policies.
- Added strict host-key confirmation, saved host-key removal, and clearer host-key mismatch handling.
- Added a per-connection legacy SSH compatibility option for servers that cannot negotiate the default algorithms.
- Added more specific algorithm-negotiation and authentication diagnostics without including credential values.
- Added optional post-connect commands.
- Improved OpenSSH config parsing for `Match` blocks and multiple aliases in one `Host` declaration.
- Added import flows for OpenSSH config and supported third-party connection managers, including import preview, unsupported-field warnings, duplicate handling, and source groups.
- Added temporary SSH connections that do not need to be saved first.

### Grace Period Reconnect and Runtime Ownership

- Added a node-level Grace Period reconnect pipeline.
- When a supported SSH connection appears lost, OxideTerm probes the original connection for up to 30 seconds before replacing it.
- If the original connection recovers during the grace period, existing terminal programs can continue on that runtime.
- If replacement is required, OxideTerm updates the node runtime and lets supported consumers reacquire the new transport.
- SFTP and remote editing retain their node identity while reacquiring SSH-backed capabilities.
- Saved and active forwarding rules can be restored after a node reconnect, subject to local port availability, permissions, and remote bind acceptance.
- Downstream nodes now observe jump-host link loss and enter the corresponding disconnected or reconnecting state.
- Added clearer runtime and connection-monitor status for connecting, active, idle, link-down, and reconnecting states.
- Removed duplicate reconnect messages from terminal output.

### Directory, Git, and Project Awareness

- Added current-working-directory awareness for local and SSH terminals.
- Added remote shell integration that reports directory, host, Git, and project metadata without scraping the visible prompt.
- Preserved SSH login banners, MOTD output, and last-login text while staging shell integration outside the visible interactive input stream.
- Added current-directory navigation, parent and child browsing, path insertion, and workspace search entry points.
- Added local and remote Git repository detection, branch or detached-HEAD identity, upstream state, ahead/behind counts, staged changes, modifications, untracked files, and conflicts.
- Added time-bounded remote Git status scans that return repository identity before slower working-tree details.
- Added branches, worktrees, changes, staging, history, references, sync, and conflict-oriented Git views.
- Added detection of merge, rebase, cherry-pick, and revert operations in progress.
- Added project-root and project-type detection, project task discovery, task search, and task execution.
- Isolated Git and project snapshots by host, terminal runtime, and working directory to prevent state from leaking between sessions.

### SFTP, Files, and Remote Editing

- Rebuilt SFTP as a node-level capability rather than a terminal-session attachment.
- Added remote navigation, path editing, refresh, selection, bookmarks, and independently opened SFTP views.
- Added single-file and directory upload/download with background queues, parallelism controls, speed limits, progress, throughput, and ETA.
- Added pause, resume, retry, and cancellation for supported transfer stages.
- Added archive-based directory transfer for suitable workloads with fallback to ordinary recursive transfer.
- Added remote archive extraction.
- Added overwrite, skip, rename, and apply-to-all conflict strategies.
- Improved directory progress accounting, remote modification-time handling, short-read recovery, symlink classification, and Windows/POSIX path normalization.
- Made SFTP paths selectable and copyable.
- Added local file management with navigation, drives, sorting, filtering, favorites, creation, copy, cut, paste, rename, delete, drag-and-drop, and context-menu actions.
- Added previews for supported text, source code, Markdown, images, audio, video, hexadecimal data, and fonts.
- Added font specimen and glyph coverage views for code fonts, CJK fonts, and Nerd Font symbols.
- Added a lightweight local and remote editor with project trees, multiple tabs, syntax highlighting, line wrapping, dirty-buffer tracking, save conflicts, safe writes, and workspace state.
- Added symbol indexing and completion support to remote-agent-backed project workflows.

### Port Forwarding and Network Tools

- Added local (`-L`), remote (`-R`), and dynamic SOCKS5 (`-D`) forwarding in the native runtime.
- Bound forwarding ownership to SSH nodes and exposed running, failed, stopped, paused, and restoring states.
- Added saved forwarding rules, optional connection-time startup, pause/resume, reconnect-aware restore, and actionable failure details.
- Added remote listening-port discovery and connection-topology entry points.
- Improved IPv4, IPv6, host-and-port normalization, local port conflict reporting, permission errors, and remote bind diagnostics.
- Added X11 forwarding infrastructure with DISPLAY allocation, Xauthority management, and remote `xauth` setup.
- Added update and SSH proxy settings without exposing proxy credentials in ordinary diagnostics.

### Telnet and Serial

- Added native Telnet sessions with option negotiation, binary mode, echo, terminal type, and window-size negotiation.
- Added local serial terminals with device enumeration or manual device paths, configurable baud rate, data bits, stop bits, parity, and flow control.
- Added saved, editable, importable, and exportable serial profiles with classified device, permission, busy-port, parameter, and disconnect errors.

### Host Tools and Runtime Views

- Added node-scoped Host Tools that remain available independently of any one terminal pane.
- Added CPU, memory, swap, disk, load, network, mount, interface, process, GPU-when-available, and RTT monitoring.
- Added process search, filtering, sorting, TERM/KILL, stop/continue, and nice-value actions where the remote platform permits them.
- Added service discovery and supported lifecycle operations for systemd, launchd, BSD services, and Windows services.
- Added Docker container status, metadata, ports, start, stop, restart, and log actions.
- Added host logs with presets, snapshots, and follow mode.
- Added tmux session, window, and pane discovery with create, attach, rename, close, and send-command operations.
- Added listening-port inspection with process association and public-exposure hints.
- Added filesystem and mount views with capacity, usage, read-only state, and low-space indicators.
- Added scheduled-task discovery and supported run, enable, disable, and log operations across Linux, macOS, and Windows.
- Added remote package-manager discovery, package lists, status, and package detail views.
- Isolated samplers and parsers by capability so one unsupported tool does not mark the SSH node itself as disconnected.
- Added responsive and virtualized tables that prioritize entity names at narrow sidebar widths.
- Host Tools degrade to partial or unavailable states when the remote operating system, command-line utilities, or privileges do not provide a capability.

### Remote Desktop and Graphics

- Added built-in RDP and VNC workspace sessions with separate helper-process boundaries.
- Added keyboard, mouse, clipboard, scaling, reconnect, and viewport-aware rendering paths.
- Added dynamic remote resolution handling for supported RDP sessions.
- Added VNC decoding for Raw, CopyRect, Hextile, and ZRLE server updates.
- Added a Windows WSL Graphics connection flow for discovering and opening WSLg graphical sessions.
- Added workspace graphics surfaces for terminal-owned images and supported remote graphical workflows.

### OxideSens AI

- Moved OxideSens into the Rust workspace with access to user-selected terminal, file, connection, and workspace context.
- Kept the BYOK model with OpenAI, Anthropic, Gemini, DeepSeek, Ollama, and custom OpenAI-compatible providers.
- Added a unified workspace tool layer for target selection, terminal observation, command execution, file operations, transfers, navigation, and preference changes.
- Added risk classes for read, write, execute, interactive, destructive, and credential-related operations.
- Added command-policy detection for destructive filesystem operations, formatting, reboot, privilege escalation, container deletion, and Kubernetes resource deletion.
- Read-only tools may execute directly; other actions follow the user's configured approval and safety policy.
- Added streaming output, conversation persistence, message branching, follow-up suggestions, tool-result compaction, and context-window budgeting.
- Added ACP agent integration with configurable external processes and presets for supported coding-agent CLIs.
- Added provider-bound context redaction for common private keys, authorization headers, database URLs, tokens, and credential-like values as a defense-in-depth measure.

### MCP and Knowledge

- Added native MCP transports for local stdio, Streamable HTTP, and Legacy SSE servers.
- Added MCP tool discovery and invocation, resource listing and reading, authentication headers, custom headers, environment variables, retry, and runtime status.
- Redacted MCP authentication values, headers, and environment secrets from ordinary debug output.
- Added document collections, document editing, scopes, index rebuilds, and knowledge search.
- Added BM25 and persistent HNSW vector retrieval with Reciprocal Rank Fusion and duplicate-reduction ranking.
- Added BM25 fallback when no embedding provider is available.
- Added character-bigram tokenization for Chinese, Japanese, and Korean retrieval.

### Plugins

- Introduced the 2.0 plugin model with manifest-only, Wasm, and external process runtimes.
- Bundled the Wasm executor in standard desktop packages.
- Added manifest contributions for custom tabs, sidebars, settings, terminal hooks, connection hooks, AI tools, and scoped host API access.
- Added host-rendered declarative plugin UI instead of loading plugin React, CSS, or WebView pages.
- Added capability and namespace checks for terminal, SFTP, forwarding, IDE, settings, sync, application state, and plugin-secret APIs.
- Added plugin discovery, install, enable, disable, update, settings, compatibility, health, and runtime status flows.
- Added protocol, guest ABI, WASI profile, host channel, host version, platform target, and checksum compatibility checks for Wasm runtimes.
- Added stable, validated keychain account identifiers for plugin secrets.
- Legacy Tauri/Web plugins can be discovered for information or removal, but their JavaScript entry points do not execute in 2.0.

### Oxide Cloud Sync

- Moved cloud sync from an optional 1.x plugin into the built-in 2.0 workspace.
- Added WebDAV, HTTP JSON, Dropbox, OneDrive, Google Drive, GitHub Gist, S3, and Git backends.
- Added manual upload, remote inspection, pull preview, conflict handling, automatic upload, history, and rollback backups.
- Added independent sync scopes for connections, forwards, Quick Commands, serial profiles, application settings, and plugin settings.
- Sensitive credentials and local-terminal environment variables remain excluded by default and require explicit opt-in.
- Added partition revisions, baselines, and tombstones for incremental updates and deletion tracking.
- Added pre-apply checkpoints and best-effort whole-operation rollback when connection, setting, forwarding, or plugin-setting writes fail.
- Added local rollback retention and bounded sync history.
- Fixed managed SSH keys blocking GitHub Gist upload preflight.
- Tightened upload, pull, conflict, tombstone, delivery-state, and rollback transitions.

### Encrypted `.oxide` Bundles and Portable Workflows

- Expanded and rebuilt `.oxide` import/export for connections, forwarding rules, application settings, Quick Commands, serial profiles, plugin settings, managed SSH keys, and optional portable secrets.
- Added content preview and per-resource selection before import.
- Added rename, skip, replace, and merge conflict policies, with rename as the conservative default.
- Added managed-key fingerprint reuse and explicit choices for restoring managed keys and passphrases.
- Kept saved server passwords, portable secrets, and managed-key passphrases out of ordinary exports unless the user explicitly includes them.
- Added validation and storage checkpoints before applying imports, with rollback when later stages fail.
- Continued ChaCha20-Poly1305 payload encryption and added the current Argon2id KDF profile while retaining support for older `.oxide` KDF files.
- Added portable profile locking, status, keystore, and recovery workflows.

### Standalone `oxideterm` CLI

- Replaced the 1.x `oxt` desktop JSON-RPC client with the standalone `oxideterm` command.
- The new CLI links directly to Rust domain modules and does not require the desktop app to be running.
- Added commands for settings, connections, temporary SSH, forwarding, Quick Commands, plugins, portable profiles, secrets, `.oxide`, cloud sync, paths, diagnostics, doctor checks, backups, batches, reports, completion, and error lookup.
- Added structured JSON output and machine-readable error codes for scripts and CI.
- Added dry-run plans and `--yes` guards to state-changing and high-impact operations where supported.
- Added redacted diagnostic reports and support bundles.
- Added shell completion for Bash, Zsh, Fish, PowerShell, and Elvish.

### Security and Secret Handling

- Unified passwords, key passphrases, AI keys, cloud credentials, plugin secrets, and portable secrets behind the OS keychain or portable keystore boundaries.
- Added encrypted local storage for saved connection metadata, with the local encryption key protected by the platform credential store.
- Added `SecretString`, `Zeroizing`, and redacted `Debug` handling across major secret-owning Rust boundaries.
- Kept credential values out of connection diagnostics, plugin status, cloud-sync summaries, CLI reports, and structured logs.
- Added standard-input and environment-based CLI secret input so scripts do not need to place secrets in process arguments.
- Continued strict SSH host-key verification with rejection of unexpected key changes.
- Added risk-aware AI tools and command-policy checks while keeping approval behavior user-configurable.

### Appearance, Settings, and Internationalization

- Rebuilt settings with native controls, categorized navigation, virtualized long pages, validation, and search-oriented organization.
- Added custom theme editing, interface fonts, terminal fonts, separate CJK font selection, application icon selection, and terminal highlight rules.
- Added background image libraries, opacity, blur, fit modes, per-surface selection, and content-only or full-window background scope.
- Added platform visual-material settings where supported.
- Added configurable shortcuts and native keybinding recording.
- Added update proxy, SSH proxy, SFTP, reconnect, terminal, AI, plugin, cloud-sync, and privacy-oriented settings surfaces.
- Added 11 shipped interface languages across the major 2.0 workflows.
- Added reduced and disabled animation modes; disabling motion removes transition delays instead of scheduling zero-duration exits.

### Packaging, Installation, and Updates

- Added six release targets: macOS arm64/x64, Windows arm64/x64, and Linux arm64/x64.
- Added macOS DMG, app archive, and portable archive outputs.
- Added Windows NSIS installers and portable ZIP outputs.
- Added Linux AppImage, DEB, RPM, and portable archive outputs.
- Added signed updater metadata and SHA-256 release checksums.
- Added Windows installer options for Start Menu and optional desktop shortcuts.
- Added a dedicated Windows update helper that stages the installer, waits for OxideTerm to exit, uses Restart Manager on a best-effort basis, keeps an `old` rollback directory, and completes replacement outside the running app.
- Added no-window process creation for Windows shell discovery, Git helpers, PowerShell, updater helpers, and other background commands.
- Added stable, beta, and GPUI Preview update-channel boundaries.
- Stable 2.0 updates use the GitHub Latest manifest; the old Preview-facing stable manifest remains frozen to prevent unintended cross-channel replacement.

### Important Fixes Since the GPUI Previews

- Restored Ubuntu MOTD, login banners, and last-login output during SSH shell integration startup.
- Fixed initial remote directory metadata reporting `~` instead of the actual directory.
- Fixed remote directory awareness becoming unavailable after the next prompt.
- Fixed remote Git and project detection ordering and bounded slow status scans.
- Fixed Host Tools showing counts while rows remained empty.
- Fixed Host Tools becoming impossible to resize after monitoring or process data arrived.
- Fixed tab and Host Tools scrollbars that were visible but could not be dragged.
- Fixed Windows background shell and Git discovery repeatedly opening console windows.
- Fixed Windows auto-update uninstall/reinstall sequencing with the dedicated update helper.
- Fixed Windows system-tray interaction after minimizing the app.
- Fixed saved connections failing to switch from key or Agent authentication to a newly entered password.
- Fixed keychain-backed passwords being read before the user explicitly requested to reveal them.
- Fixed SFTP path selection, Windows home-directory handling, remote extraction, transfer short reads, and several progress-state stalls.
- Fixed terminal IME focus, text-selection drag, Windows editing shortcuts, duplicate paste handling, pane-close cleanup, and duplicate reconnect output.
- Fixed remote desktop frame updates, sizing, clipboard, and reconnect edge cases.
- Fixed plugin runtime packaging so standard builds include Wasm execution again.
- Fixed cloud-sync managed-key preflight, conflict accounting, tombstone handling, and rollback state.
- Fixed multiple modal, toolbar, dropdown, toast, sidebar, and narrow-window interaction regressions across the GPUI workspace.

### Breaking Changes

- **CLI:** `oxt`, its JSON-RPC protocol, Unix socket, Windows named pipe, and old command syntax are not compatible with 2.0. Automation must move to the standalone `oxideterm` subcommands.
- **CLI scope:** the new CLI focuses on configuration, automation, diagnostics, migration, and recovery; not every live desktop-session RPC operation from `oxt` has a direct replacement.
- **Plugins:** Tauri/Web plugins that depend on `main.js`, React components, CSS injection, WebView APIs, or arbitrary Tauri commands do not execute in 2.0.
- **Plugin migration:** plugins must move to the 2.0 manifest, declarative UI, Wasm, or process protocol and request explicit host capabilities.
- **Cloud sync:** cloud sync is now built in; the old cloud-sync plugin is no longer the feature owner.
- **Preview updates:** GPUI Preview builds do not update directly to Stable 2.0 through the Stable channel.

### Upgrading to 2.0

#### Before You Upgrade

- Close active terminals, transfers, port forwards, Host Tools actions, and remote desktop sessions before installing the update. Active runtimes and in-progress operations do not survive the required application restart.
- Keep a current backup or encrypted export of important connections and settings.
- On first launch, OxideTerm creates a one-time snapshot of the existing data directory before loading and migrating mutable settings and connection data.
- The migration snapshot is a recovery copy, not an automatic rollback mechanism.
- OxideTerm continues to use the existing default data directory and honors a custom data directory selected through `bootstrap.json`.

#### From OxideTerm 1.x Stable

- Installed macOS releases can use the Stable update after 2.0 is promoted, using a compatibility archive understood by the 1.x updater.
- Current-user Windows installations can use the Stable update; the 2.0 installer detects the existing per-user installation and upgrades it in place.
- Linux AppImage installations can use the application update path, which replaces the AppImage after OxideTerm exits.
- Linux DEB or RPM users should install the matching 2.0 package manually. OxideTerm 2.0 publishes both package formats alongside AppImage and portable archives.
- Portable installations do not update themselves. Extract the 2.0 portable package separately and preserve the existing portable data directory before replacing files.
- If a GPUI Preview is installed alongside 1.x, verify that the 1.x stable application is the one performing an automatic Stable upgrade.
- Existing connection and settings data is migrated into the 2.0 storage model where supported, but review connections, authentication, cloud sync, plugins, and AI provider settings after first launch.
- Legacy keychain entries may be migrated to protected 2.0 entries on first read; the operating system may display a one-time credential access prompt.
- Existing keychain passwords remain unloaded in edit forms until the user explicitly reveals them.
- Strict host-key verification remains active after upgrade.
- Third-party connection imports may report fields that cannot be represented exactly; review the import preview before applying it.
- Data written by 2.0 is not guaranteed to remain fully understandable to a subsequently launched 1.x application.

#### From a GPUI Preview

- GPUI Preview cannot update directly to Stable 2.0 through the Stable update channel.
- Install the final 2.0 package manually from the stable GitHub Release, or use an installed 1.x stable build as the supported automatic-upgrade origin.
- Older Preview builds use a frozen `updater-stable` manifest and will not receive 2.0 Stable in place.
- Preview and Stable use separate application identities and can remain installed side by side while Stable is verified, but they share the same OxideTerm data directory.
- After confirming that Stable opens the existing data correctly, the GPUI Preview application can be removed.

### Compatibility and Known Boundaries

- Release packages are provided for macOS, Windows, and Linux on x64 and arm64.
- The optional remote project agent is packaged only for Linux x86_64 and Linux aarch64. OxideTerm asks before deployment; other remote architectures require a separately built agent or SFTP-compatible fallback behavior.
- Host Tools depend on the remote operating system, installed command-line tools, service manager, and privileges. Unsupported capabilities are shown as partial or unavailable.
- Grace Period reconnect is best-effort and depends on the original SSH runtime recovering or supported consumers successfully acquiring a replacement transport; it is not a guarantee of lossless recovery for every network failure.
- Unsaved editor buffers still require an explicit save, reload, or discard decision and should not be treated as remotely persisted state.
- Port-forward restore can fail when local ports are occupied, privileges are insufficient, or the remote server rejects binding.
- RDP and VNC support common interactive workflows but do not claim parity with every platform-specific enterprise client or extension.
- VNC uses the server framebuffer and scales it into the local viewport; dynamic remote resolution behavior primarily applies to supported RDP sessions.
- File preview supports selected text, code, Markdown, image, audio, video, hexadecimal, and font formats. PDF preview is not included in 2.0.
- Configurable keyboard shortcuts are included; vi-mode is not a 2.0 feature.
- Shell directory, Git, and project awareness is available through supported shell integration or explicit probing. Restricted shells, unusual startup files, or custom environments may reduce available metadata.
- Wasm plugins run inside Wasmtime; external process plugins are separate executables and should not be described as OS-sandboxed.
- Sensitive cloud-sync sections are disabled by default but can be explicitly included by the user in the encrypted sync payload.
- `.oxide` payload content is encrypted, but non-secret file metadata used to identify and describe a bundle is not a secret-storage boundary.
- OxideSens context redaction is defense in depth, not a formal guarantee that arbitrary user content can never contain an undiscovered secret pattern.
- AI conversation persistence is application-wide in 2.0; it is not guaranteed to remain semantically bound to the lifetime of an individual tab or workspace surface.
