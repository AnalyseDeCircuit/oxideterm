# Runtime Ownership

[简体中文](zh-Hans/runtime-ownership.md)

Start with the identity whose lifetime you intend to change. A saved profile describes how to connect; a `NodeId` identifies a logical route; a connection ID identifies a physical SSH transport; a terminal session identifies one channel consumer. A pane or window is where a session is shown. Closing or moving a pane must not disconnect a node still in use by SFTP, forwarding, an IDE, or a jump-host child.

## Follow a connection to its runtime owner

| Resource | Owner and entry point | Release or replacement |
| --- | --- | --- |
| Authenticated transport and registered consumers | [`SshConnectionRegistry`](../../crates/connection/oxideterm-ssh/src/connection_registry.rs) stores the physical connection and consumer leases. [`NodeRouter`](../../crates/connection/oxideterm-ssh/src/router/node_router.rs) resolves a logical route against the current transport; [router events](../../crates/connection/oxideterm-ssh/src/router/events.rs) publish node state. | Release the specific consumer. Explicit disconnect ends the route; keep-alive and idle cleanup are registry policy. |
| Node setup, probes and reconnect | The shared registry/router are assembled in [`root/init.rs`](../../crates/app/oxideterm-gpui-app/src/workspace/root/init.rs). [`WorkspaceRuntimeEntity`](../../crates/connection/oxideterm-gpui-ssh-runtime/src/runtime.rs) owns active probes, retries, grace work and reconnect restoration. | Cancel work on the affected node or subtree. Compare the job identity before applying a completion; stale work must not bind a replacement. |
| Terminal channel | [Tab creation](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/create.rs) works with the mapped node; the [SSH PTY worker](ssh-terminal-parsing.md) retains its channel and lease. | Pane closure retires its terminal session and lease. A policy requesting isolation can use a dedicated connection rather than a shared route. |
| SFTP browsing and transfers | [Workspace SFTP bridge](../../crates/app/oxideterm-gpui-app/src/workspace/sftp.rs) and [SFTP browser](../../crates/transfer/oxideterm-gpui-sftp/src/browser.rs) use node-backed SFTP. `NodeRouter::acquire_sftp` returns a routed session with its own lease; transfer sessions have a separate acquisition path. | Shared channel readiness has its own generation and events. Explicit node disconnect revokes SFTP before publishing disconnected; link loss can retain logical state for reconnect. |
| Port forwards and standalone SSH tunnels | [Forwarding runtime service](../../crates/connection/oxideterm-forwarding/src/service.rs) and [forwarding managers](../../crates/connection/oxideterm-forwarding/src/manager.rs) own listeners and channel bridges. [Standalone tunnel entry](../../crates/app/oxideterm-gpui-app/src/workspace/ssh_tunnels.rs) acquires a tunnel consumer without a terminal. | Stop the relevant rule or tunnel, or tear down the owning node/application. Main-window tab state does not define forwarding lifetime. |
| Jump-host child | The registry records a parent connection ID; the router tracks the logical topology. | The child retains its parent dependency while its route uses the transport. Reconnect and disconnect cascades follow recorded identities, not host names. |
| Remote desktop | [Remote desktop session and worker](remote-desktop.md) own the helper and, when configured, the SSH gateway lease. | Close or reconnect the viewer without disconnecting unrelated SSH consumers. A detached-window move changes where the session is mounted, not who owns it. |
| Mosh | [`MoshPluginSessions`](../../crates/connection/oxideterm-mosh/src/session.rs) registers the session before SSH bootstrap; the bootstrap consumer is released before the UDP engine starts. | On plugin retirement, block new sessions, cancel startup and active engines, and wait for their leases to be released before replacing the package. |
| WSL graphics | [`WslGraphicsState`](../../crates/terminal/oxideterm-wsl-graphics/src/session.rs) owns the VNC and desktop/app processes; the viewer connects to VNC. | Reconnect uses the existing session; stop or application shutdown tears down the backend processes. |
| Host Tools | [`HostToolsEntity`](../../crates/connection/oxideterm-gpui-host-tools/src/entity.rs) owns the selected connection and view state. The [lifecycle](../../crates/connection/oxideterm-gpui-host-tools/src/lifecycle.rs) manages sampling with page visibility; [delivery](../../crates/connection/oxideterm-gpui-host-tools/src/delivery.rs) separates snapshots from reliable results. | Hiding a surface can stop sampling; it must not discard a submitted action's result. The [window bridge](../../crates/app/oxideterm-gpui-app/src/workspace/root/host_tools.rs) handles intents that need tabs or windows. |

When a feature needs SSH, resolve the node through the router and acquire the specific `ConnectionConsumer` or lease. Looking up the first terminal on a node confuses presentation with authority and fails when no terminal is open. Do not open an unmanaged SSH transport to bypass an acquisition failure. Pass terminal, SFTP and forwarding data through their owning paths.

### Close a consumer, lose the link, or disconnect the node

These are distinct transitions:

1. **Consumer close:** cancel its work, close its channel or listener and release its lease. Leave unrelated consumers attached.
2. **Transport loss:** feed the registry/router event into the runtime. The runtime owns probes, retry and consumer restoration; a page renders the typed state and does not launch a competing retry loop.
3. **Explicit disconnect or shutdown:** stop affected jobs and dependent child routes. Invalidate old results before they can update the route. For partial startup failure, release any new consumer, task and pending UI state that did not become active. Authentication rejection, host-key rejection and cancellation are not reasons to schedule a new global reconnect.

For a task that outlives the current call, put its handle on the object whose lifetime should end it. Retain a cancellation path and account for late delivery; terminating a dialog or dropping a one-shot runtime is not cleanup. See [backend session invariants](../SYSTEM_INVARIANTS.md#backend-sessions).

## Keep the IDE's file authority with its surface

The [workspace IDE registry](../../crates/app/oxideterm-gpui-app/src/workspace/ide.rs) maps content tabs to `IdeSurface` entities. The [surface lifecycle](../../crates/editor/oxideterm-gpui-ide/src/surface/lifecycle.rs) owns project state and worker lifetimes; [IDE FS](../../crates/editor/oxideterm-ide-fs/src/lib.rs) provides the file backends. Local files, node-backed files and a terminal converted to IDE share the editor/file workflow, but not the same file authority:

- A local surface uses [local file access](../../crates/editor/oxideterm-ide-fs/src/local.rs). A node surface has an independent IDE consumer with [node-backed SFTP](../../crates/editor/oxideterm-ide-fs/src/node_sftp.rs) or the selected file-agent backend. Hiding the surface stops visibility-bound watch/sampling work while retaining buffers and the lease.
- A [terminal-converted surface](../../crates/app/oxideterm-gpui-app/src/workspace/ide/shell_ide.rs) retains its selected shell binding, including user, container and directory. Do not replace that binding with node SFTP or include it in the node IDE's reconnect snapshot. It has its own return-to-terminal flow.
- [Save completion](../../crates/editor/oxideterm-gpui-ide/src/surface/editor_actions.rs) acknowledges the submitted text/revision and expected file version. More recent edits stay dirty; failure leaves a pending close unresolved. A reconnect snapshot restores project and in-memory editor state, not remote writes; newer local dirty text wins over snapshot text.

## Pages, panes, and window mounts

The [workspace model](../../crates/foundation/oxideterm-workspace/src/lib.rs) distinguishes a `PaneNode::Leaf` for a `TerminalSessionId`, a `PaneNode::Page` for a content `TabId`, and a group with child size shares. [`WorkspaceTabHostEntity`](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/entity.rs) owns the correspondence:

| Identity | Resolve this when the operation needs… |
| --- | --- |
| Content `TabId` | A page descriptor and its feature state, even inside a combined workspace tab |
| Container `TabId` | A top-level layout or tab-strip selection |
| `PaneId` | Split geometry, focus or the view mounted there |
| `TerminalSessionId` | An active terminal channel and its consumer |
| `TabMountId` and window identity | The currently valid detached-window mount and callbacks |

- Resolve embedded pages through `container_tab_id`, `focused_page_id` and `focus_content_page` as appropriate. Reopening a singleton focuses that content, even in a detached window. Root dialogs also resolve the focused content page; see [product UI](gpui-product-ui.md).
- Split, combination and tiling enforce `MAX_PANES_PER_TAB` (16) before modifying trees or session locations. [Split-drop handling](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/split_drop.rs) chooses the actual destination. When a group shrinks to one page, derive the visible title from that page.
- [Detach](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/detach.rs) reserves a mount, creates the window, then commits or rolls back the reservation. Release callbacks must match the current mount so an old window cannot close a newer one.
- [Tab scope](../../crates/app/oxideterm-gpui-app/src/workspace/tabs/scope.rs) filters the visible list without moving or closing resources. Window scope, page affinity, and the connection selected in a tool are different inputs. Navigation and bulk tab operations use the same visible list.

## Diagnose at the boundary that changed

For “closing one terminal breaks SFTP or a forward,” check consumer acquisition and release against the same connection ID. Hold SFTP or a forward open while closing the last unrelated terminal; verify it still transfers data. Then disconnect the owning node and verify it stops. For a jump chain, verify the recorded parent dependency and cascade order. For a detached drop, separately verify that both panes keep their identities and that a stale window callback cannot release the new mount.

Use [router lifecycle cases](../../crates/connection/oxideterm-ssh/src/router/tests.rs), the [real loopback forwarding fixture](../../crates/connection/oxideterm-forwarding/tests/ssh_forwarding_e2e.rs) or the [verification matrix](verification.md) for the affected behavior. A layout assertion alone cannot establish that the backend stayed usable.
