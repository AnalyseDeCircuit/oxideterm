# WASM parity audit appendix: pages, settings, and shortcuts

[简体中文](zh-Hans/wasm-desktop-parity-inventory.md)

This routing reference accompanies the [main audit](wasm-desktop-parity.md). It keeps the audit context from `4b7ada080` and uses the entry points and shared components at `4130c6e88`. For each host, check whether a menu can reach the feature, whether the UI has a data source, and who executes the actual operation.

## All workspace tab types

Sources: [tab types](../../crates/oxideterm-workspace/src/lib.rs), [desktop tab content dispatch](../../crates/oxideterm-gpui-app/src/workspace/tabs/detach.rs), [Web action, page, and pane mounting](../../crates/oxideterm-gpui-web/src/host.rs), [Web terminal creation](../../crates/oxideterm-gpui-web/src/terminal.rs), and [file page dispatch](../../crates/oxideterm-gpui-web/src/files.rs). “No entry point” refers to ordinary page actions; exceptions are listed separately. The welcome empty state, right sidebar, and dialogs are not additional tab types.

| TabKind | Desktop use | Browser Demo | Browser WSS |
|---|---|---|---|
| `Workspace` | Pane tree that combines different content | Drag into a target pane or merge from the tab menu; pages and terminals can move back to tabs | Same as Demo, but terminals come from the gateway or a device |
| `LocalTerminal` | PTY/local terminal on the user's machine | “local” is a simulated terminal; BLE uses the same type with a different icon | “local” is a gateway node name, not the user's machine; BLE connects directly and independently |
| `SshTerminal` | Session bound to an authenticated node | Sample nodes, a command interpreter, and the actual terminal canvas | Open/Input/Output go through the gateway; the client does not perform desktop SSH authentication negotiation |
| `MoshTerminal` | Mosh session | Draft support, but no Mosh connection path | No standalone Mosh session entry point |
| `FileManager` | Local files and volumes, preview, and operations | The sample drive and each authorized local directory open separately; bookmarks are restored by directory identity. Browse, preview, copy, drag in, download, compress, and extract files | Can also open local folders without a live gateway; cannot use this to read remote gateway files |
| `Graphics` | Graphics content page | No standalone graphics page | No standalone graphics page |
| `Runtime` | Node runtime status and consumers | Summarizes the actual nodes, terminals, and file pages in the Demo workspace; switch between overview and connection matrix | No gateway runtime snapshot |
| `ConnectionPool` | Connection pool and node lifecycle | No standalone page | No standalone page |
| `Topology` | Standalone topology tab | The standalone tab shares a view with the Runtime matrix and shows current Demo nodes and file endpoints | No gateway topology service; the entry point is hidden |
| `NotificationCenter` | Notifications, event logs, and related actions | Connection and transfer notifications can return to the originating pane or file page. Event logs without a data source are hidden | View notifications and return to the terminal where an error occurred; no gateway audit log |
| `Sftp` | Node sidebar and standalone single- or dual-endpoint SFTP | The sidebar follows or pins a node. Standalone tabs retain both endpoints. A single-node tab can select an authorized local folder to transfer, edit, or compare files between panes and check version conflicts | No remote file page; the Copy message does not provide directory reads or writes |
| `Ide` | Projects, files, editor, Quick Open, and file operations on the current backend | Node directories and browser-authorized local projects open separately. They share codecs, Quick Open, search, and save conflict handling | Can edit authorized local projects when directory selection is supported; no remote IDE file bridge |
| `Forwards` | Create rules, start listening, and stop forwarding | Each node owns a draft page that supports adding, editing, and deleting rules without opening ports | No forwarding service; execution entry points are hidden |
| `SessionManager` | Persistent, multi-protocol connection catalog | Sample SSH, standalone SFTP, and BLE profiles are stored in the site's IndexedDB. Add, edit, delete, group, and connect | Stores this mode's BLE profiles separately. The command palette opens a device without routing to the Demo catalog |
| `PluginManager` | Plugin marketplace, installation, approval, and enable/disable | Browse, search, and filter the official v2 marketplace; no simulated installation or running state | Same as Demo; the catalog does not depend on the gateway |
| `Plugin` | Contributed page identified by plugin ID and tab ID | No plugin page rendering | No plugin page rendering |
| `CloudSync` | Sync, versions, backups, and conflict handling | Configuration preview only; no actual sync, backups, or claims of a successful save. History is empty | Normal actions are blocked |
| `Knowledge` | Persistent knowledge base, indexing, and retrieval | In-memory collections and keyword search | Normal actions are blocked |
| `RemoteDesktop` | Installed RDP/VNC/SPICE helpers and local viewer | Does not mount a viewer or start a helper | No page or frame, input, or audio protocol |
| `Settings` | Full host settings | Filtered by portable settings, as listed below | Same portable settings; these do not modify gateway configuration |
| `Onboarding` | First-run guide and completion state | Appears on the first visit. After accepting the disclaimer and finishing, a reload leaves it closed and keeps the sample terminal | Shares onboarding and completion state; does not create a gateway terminal for onboarding |

## Settings: all sections across 14 tabs

Sources: [section enum and dynamic routing](../../crates/oxideterm-settings-model/src/navigation.rs), [Web allowlist and navigation](../../crates/oxideterm-gpui-settings-view/src/surface/portable.rs), and [individual card implementations](../../crates/oxideterm-gpui-settings-view/src/surface/portable/pages.rs). **Listed** means the browser workspace provides an entry point; terminal and AI subpages and shortcut scopes must also match the current route. **Not listed** means the section has no normal page or search entry point, not that the browser cannot support the operation.

| Section ID | Web page | Actual behavior or gap |
|---|---|---|
| `GeneralStartup` | Not listed | Startup and restore: Web rebuilds the workspace. Demo opens a sample automatically instead of using desktop startup settings. |
| `GeneralWindowBehavior` | Not listed | Staying in the system tray is a desktop window behavior. |
| `GeneralAppLock` | Not listed | App lock: a Web session lock and system authentication need different implementations. |
| `GeneralLanguage` | Listed | Uses the browser language on the first visit, then restores manual changes per site. |
| `GeneralExternalConnectionUris` | Not listed | System URI handling is desktop-only; in-app connection links are a separate feature. |
| `GeneralDataDirectory` | Not listed | Data directory: the browser should not offer to migrate the desktop data directory. |
| `GeneralCliCompanion` | Not listed | CLI: the browser does not offer to install the command-line companion on the user's machine. |
| `PortableRuntime` | Not listed | The browser does not activate portable desktop installations. |
| `AppearanceTheme` | Listed | Select and edit a theme and update the shell. The title bar opens Appearance settings if light and dark assignments are missing. |
| `AppearanceBackground` | Listed | Built-in backgrounds and the site gallery share on/off, opacity, and scope controls. Splits apply them by pane type. PNG, JPEG, GIF, and WebP images can be imported, selected, and deleted, even while the gateway is offline. For video, effects, and remaining controls, see W05c. |
| `AppearanceLayout` | Listed | Display preferences, including workspace density, fonts, corner radius, and sidebar width, are restored after a reload. |
| `AppearanceEffects` | Listed | The effects card is present. Parts of the Web shell with fixed colors do not receive desktop transparency effects. |
| `AppearanceAppIcon` | Listed | App icon: changes the favicon, not the visitor's system app icon. |
| `TerminalPageSwitcher` | Listed | The terminal subpage switcher is shared; the cards below are listed according to the current subpage. |
| `TerminalDisplayFont` | Listed | Previews and terminals use the same font stack, CJK fallbacks, weight, ligatures, and metrics. Font preferences survive a reload. |
| `TerminalDisplayBehavior` | Listed | Displays the shared card. The host passes the theme, metrics, horizontal and vertical padding, bidirectional text, and other preferences to the terminal canvas. |
| `TerminalDisplayCursor` | Listed | Shape and blinking apply to already-open terminals. The cursor still stays hidden when the terminal application hides it. |
| `TerminalDisplayCommandMarks` | Listed | The command marks card is present, but Web does not mount the full desktop command region. |
| `TerminalDisplayBuffer` | Listed | The scrollback line setting controls the actual buffer; lowering the limit removes the oldest lines. |
| `TerminalInputClipboard` | Listed | Copy on selection, smart Ctrl+C, the OSC 52 write toggle, and multiline paste confirmation are connected. The terminal cannot read the browser clipboard to answer a remote OSC 52 query. |
| `TerminalInputMouseLinks` | Listed | Configure Shift selection, a link modifier, and middle- or right-click paste. Right click can honor terminal mouse reporting. HTTP(S) links can open; remote paths are not treated as local file links. |
| `TerminalInputKeyboard` | Listed | Shared keyboard cards and terminal protocol input are available. A card does not imply Web workspace shortcuts with the same name are wired. |
| `TerminalLocalShell` | Not listed | The browser does not start a local shell on the visitor's machine. |
| `TerminalLocalShellProfile` | Not listed | The page does not load local shell profiles. |
| `TerminalLocalPrivilegeCredentials` | Not listed | The browser does not manage system elevation credentials. |
| `TerminalTransferInBand` | Not listed | Browser terminals have no in-band file transfer, so its settings are hidden. |
| `TerminalTransferXmodem` | Not listed | Browser terminals do not send or receive XMODEM transfers. |
| `TerminalCommandBarControls` | Listed | The browser uses the shared command sender; its visibility toggle survives a reload. |
| `TerminalCommandBarFocusHandoff` | Listed | The focus handoff card is present, but the workspace lacks the desktop focus handoff path between the command bar and terminal. |
| `TerminalCommandBarQuickCommands` | Listed | Demo quick commands can be inserted into a draft or run. The terminal command bar uses the shared scheduler and expanded panel. |
| `TerminalAwarenessControls` | Listed | Directory awareness and its visibility toggle apply to Demo sessions with directory data. See E07 for Git and project tasks. |
| `TerminalAwarenessShellIntegration` | Listed | The Shell Integration settings section is present; the host does not provide full desktop shell integration. |
| `TerminalAwarenessTriggers` | Listed | The Triggers settings section is present, but the corresponding desktop trigger actions have no Web entry point. |
| `TerminalLoggingSession` | Not listed | The browser offers no service to keep writing to desktop log files. |
| `TerminalHighlightSelection` | Listed | The selection highlighting card is present; compare it separately from ordinary terminal selection behavior. |
| `TerminalHighlightSemantic` | Listed | Semantic highlighting options can be edited. The terminal canvas determines where they take effect. |
| `TerminalHighlightRules` | Listed | Highlighting rules can be edited. Web settings do not have desktop's persistence contract across reloads. |
| `ConnectionsDefaults` | Not listed | Connection defaults: the ordinary Web SSH form is not connected to the full desktop connection runtime. |
| `ConnectionsIdleTimeout` | Not listed | The gateway that owns the connection should enforce idle timeouts; page timers cannot establish them. |
| `ConnectionsRetention` | Not listed | Connection retention requires the gateway to distinguish a node from a single tab before applying the policy. |
| `ConnectionsReconnect` | Not listed | Web messages do not implement the full desktop node reconnect state machine. |
| `ConnectionsSshKeys` | Not listed | There is no desktop keychain or key file management. Gateway-authorized identities can be connected separately. |
| `ConnectionsKnownHosts` | Not listed | Identify the gateway as owner and connect to its trust records. |
| `ConnectionsSshConfigImport` | Not listed in Settings | The Demo welcome page and session catalog can select one OpenSSH file and preview, select, and import hosts from it. They do not scan the home directory. |
| `DiscoverySources` | Not listed | Desktop can configure discovery sources provided by plugins. Portable settings explicitly filter out the entire Discovery tab. |
| `ConnectionsImporters` | Not listed | Importers are not mounted; selecting a file, parsing it, and previewing the result need not be hidden. |
| `PrivilegeCredentials` | Not listed | Desktop services manage system elevation credentials. |
| `PrivilegeTotp` | Not listed | The desktop credentials section is not mounted. Do not store TOTP seeds in ordinary browser preferences. |
| `NetworkSharedProxy` | Not listed | Browser requests do not use desktop proxy settings; gateway probing is not connected. |
| `NetworkRouting` | Not listed | WebSocket and fetch currently use the browser network stack. |
| `NetworkPublicMcp` | Not listed | [Public MCP](ai-agents.md) is a desktop service for external clients. Web has no local listener or approval flow. |
| `SftpOpening` | Listed | Demo supports Ask Every Time, sidebar, and tab. It reuses an existing tab for the same node. The preference is saved per site. WSS has no file service. |
| `SftpPerformance` | Listed | The transfer performance card is present. Sample in-memory copies cannot demonstrate actual concurrency, rate limits, or throughput. |
| `SftpConflict` | Listed | Demo dual-pane transfers, the browser picker, and dropped files share the naming-conflict policy. The user can choose per item or apply a choice to the remaining conflicts. The site stores a default; gateway transfers are not connected yet. |
| `IdeEditing` | Listed | Autosave and line wrapping apply to new and open Demo projects. |
| `IdeTypography` | Listed | Font, weight, size, CJK fallbacks, and line height apply. Settings inherit from the terminal unless overridden. |
| `IdeAgent` | Not listed | No service manages remote IDE agents. |
| `IdeAgentPrivacy` | Not listed | Without the corresponding agent, its settings are hidden. |
| `AiPageSwitcher` | Listed | AI subpage switching is shared. The host mode still controls whether to mount the assistant sidebar. |
| `AiGeneralSettings` | Listed | Basic AI settings are editable. Both Demo and WSS can open the assistant from the right sidebar, and WSS does not require a live gateway. |
| `AiGeneralPrivacy` | Listed | AI privacy settings are editable. Actual browser model requests must be distinguished from sample replies. |
| `AiProvidersSettings` | Listed | Configure endpoints, session-only keys, and models. Chats use the endpoint for the selected model. The browser hides the unavailable model refresh button. Third-party endpoints must allow cross-origin requests. |
| `AiContextControls` | Listed | Context source toggles are editable. Web does not provide active context from terminals, the IDE, or SFTP. |
| `AiContextSystemPrompt` | Listed | The system prompt card has a field. Web Anthropic requests filter system messages and do not include the system field in their body. |
| `AiContextMemory` | Listed | Memory settings are separate from chat history. Current browser chat history is kept in memory. |
| `AiContextModelWindows` | Listed | Model context-window budgets are editable, but desktop context collection is not connected. |
| `AiToolsToolUse` | Not listed | No tools are registered for the current chat. |
| `AiToolsWebSearch` | Not listed | No web search tool is available to the current chat. |
| `AiToolsAgents` | Not listed | No runnable agents are connected. |
| `AiToolsSkills` | Not listed | The browser workspace has no skill loader. |
| `AiToolsMcpServers` | Not listed | The browser does not start local MCP subprocesses. |
| `KnowledgeError` | Not listed | The portable knowledge base state never reports an error, so this section does not appear. |
| `KnowledgeCollections` | Listed | Reuses the collection list from knowledge base navigation. A gateway without a knowledge base does not display Demo data. |
| `KnowledgeEmbeddingConfig` | Listed | Demo shows keyword index status and supports only keyword search. There is no action that starts an embedding job. |
| `KnowledgeDocuments` | Not listed | The settings route has no selected collection. Sample documents can still be edited on the main Knowledge page. |
| `KeybindingsToolbar` | Listed | Rebindings and unbindings survive a reload. Recording a key combination does not trigger workspace actions. See the next section for execution by scope. |
| `KeybindingsScope(usize)` | Listed | Lists only actions and scopes with handlers. The gateway does not list remote SFTP. Local file manager and preview actions remain listed when the browser supports authorized directory selection. |
| `HelpVersion` | Listed | Shows the current Web build version, without the desktop update channel. |
| `HelpDiagnostics` | Listed | Exports workspace mode, connection status, session count, and viewport and rendering information. The report does not read terminal text, paths, connection addresses, or credentials. |
| `HelpTechStack` | Listed | Lists only what the Web build actually uses: Rust, GPUI, WebAssembly, wgpu, and alacritty_terminal. |
| `HelpResources` | Listed | The browser can open resource URLs. |
| `HelpSafety` | Listed | Safety information remains available and does not grant local system privileges. |
| `HelpLegal` | Listed | License and third-party documents can open within the page. |

## Shortcuts: shared action catalog and actual Web entry points

Sources: the [shared catalog](../../crates/oxideterm-gpui-shell/src/shortcuts/definitions.rs), [Web root keyboard handler](../../crates/oxideterm-gpui-web/src/host.rs), and [Web command palette](../../crates/oxideterm-gpui-web/src/palette.rs). The catalog includes actions that depend on the platform or terminal state. This comparison covers the **Web workspace root handler**, not browser defaults or internal control events. For example, terminals can paste and the IDE can edit even if the root handler does not consume the corresponding IDs.

**Dispatched by the Web workspace:** New Terminal/Connection, close the current tab or other tabs, previous/next tab and `app.goToTab1…9`, Settings, command palette, left sidebar, Zen Mode, fullscreen, back/forward, horizontal and vertical splits, switch and close panes, terminal search, increase/decrease/reset font size, shortcut settings, and the AI sidebar. File pages and previews resolve rebindings in the active control for actions including opening, previewing, paging, zooming, and rotating. The palette and shortcuts run the same actions. Connections, splits, and the assistant depend on the host and current session.

**The remaining catalog entries are grouped by scope.** Action IDs below omit the prefix in the first column. `goToTab1…9` represents nine actual actions, not a placeholder.

| Scope | Actions not dispatched by ID at the root | How to check actual availability |
|---|---|---|
| `app.` | `shellLauncher` | A Web page cannot start a local shell on the visitor's machine. |
| `terminal.` | `copy`, `cut`, `paste`, `clearScreen`, `aiPanel`, `recording`, `toggleFreeTypeMode`, `closePanel`, `suggestPrevious`, `suggestNext`, `wordBackward`, `wordForward`, `scrollPageUp`, `scrollPageDown`, `scrollLineUp`, `scrollLineDown`, `scrollTop`, `scrollBottom`, `pasteAlternate`, `copyAlternate`, `terminateTask`, `killTask`, `aiSubmit`, `aiInsert` | The terminal view uses effective bindings for copy, paste, six scrollback actions, and word movement on the normal screen. Recording, suggestions, AI, and task actions depend on what the workspace mounts. |
| `palette.` | `eventLog`, `broadcast` | The palette can show Notifications and the Demo assistant. Event log and broadcast availability cannot be inferred from candidate names alone. |
| `editor.` | `save`, `copy`, `cut`, `paste`, `selectAll`, `undo`, `redo`, `addNextMatch`, `find` | The focused shared editor handles user bindings. For example, rebinding Select All also changes the shortcut in the expanded command draft. |
| `sftp.` | The file view dispatches `revealTerminalDirectory` | File actions use the selected pane. Demo can jump to the directory of the same node's most recently active terminal or sync the browsed location to that session. Standalone profiles and connections without a directory source do not offer sync. |
| `fileManager.` | Current file page | Paths, filters, and dialogs support selection, paste, and IME. Selecting, copying, cutting, pasting, previewing, renaming, and confirming deletion act on the current file page. Cutting or renaming in an authorized directory depends on browser support for moving the selected item type. |
| `preview.` | None | File manager previews handle previous/next, metadata, Markdown source, and image zoom, reset, and rotation according to type. |
| `remoteDesktop.` | `copy`, `paste` | Web does not mount a remote desktop page, so there is no remote clipboard destination. |
