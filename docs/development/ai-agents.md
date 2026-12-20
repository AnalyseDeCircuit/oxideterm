# OxideSens Agents and Public MCP

[简体中文](zh-Hans/ai-agents.md)

Choose the boundary that matches the caller. OxideSens runs the app's own model/tool loop; Public MCP is a desktop automation endpoint for external clients. Both route permitted work to existing runtime owners, but they authenticate, scope and approve it independently.

| Caller | Entry point | Authority |
| --- | --- | --- |
| OxideSens native parent or child | [Shared tool loop](../../crates/ai/oxideterm-ai/src/tool_loop/), [desktop tool adapter](../../crates/app/oxideterm-gpui-app/src/workspace/sidebar/ai/actions/tools.rs) | Conversation safety mode, enabled tools, and scoped runtime handles |
| OxideSens calling a configured MCP server | [Outbound MCP registry](../../crates/ai/oxideterm-ai/src/mcp.rs), [provider settings and actions](../../crates/app/oxideterm-gpui-app/src/workspace/settings/ai/mcp.rs) | Configured server, per-tool policy and native tool approval |
| External client calling OxideTerm | [Public MCP server](../../crates/ai/oxideterm-public-mcp/src/service.rs), [host crate](../../crates/ai/oxideterm-public-mcp-host/src/lib.rs), [workspace bridge](../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs) | Per-client bearer credential, tool groups, approval mode and opaque references |

ACP agent sessions use their own [host bridge](../../crates/app/oxideterm-gpui-app/src/workspace/acp_workspace.rs). They are not a backend for native child runs. The browser does not host native child agents or local MCP server processes.

## Native Run Ownership and Delegation

Enable **Allow subagents** under **Settings → OxideSens → Tools**. [The settings](../../crates/settings/oxideterm-gpui-settings-view/src/ai/subagents.rs) are application-wide; delegation is off by default. The [agent runtime](../../crates/ai/oxideterm-ai/src/agent/) owns group, agent and run identities, mailboxes, budgets, runnable permits and resource leases. [GPUI agent state](../../crates/ai/oxideterm-gpui-ai/src/state/agents.rs) retains task state and UI records, and the application-wide services share a runnable child limit across workspaces (1–4, default 2).

- Only the parent delegates, messages or stops children; a child reports progress or asks its parent. Final model text completes the run. Follow-up to a completed child reuses context in the active group but allocates a new run ID so old callbacks and approvals cannot complete the new run.
- Grant only the terminal, SFTP or IDE handles the task needs. A node inspection handle is not authority over its consumers. Child discovery and execution both enforce the same scope, and children receive fresh handles rather than the parent's authority. Settings, credentials, schedulers and opaque MCP tools remain parent operations.
- Inherit snapshots the parent model configuration; an explicit default selects a configured model. A queued child's model is editable until it first takes a runnable permit. Requeueing for approval or a resource wait does not unlock it. Missing model configuration or credentials fail that run.
- Approval, parent-reply and resource waits release the runnable permit. The group shares tool rounds across delegation, supplementation and follow-ups. At exhaustion, unfinished children stop and the parent can give a tools-disabled summary. Provider token usage is tracked by request and run; missing counts stay unknown. Progress updates the UI without waking the parent model; child questions and completion wake a waiting parent. Receipt and consumption of messages are distinct.

## Native Approval, Terminal Control and History

Default, ReadOnly, Auto and Bypass are native tool-policy modes. ReadOnly rejects writes; disabled tools are unavailable in every mode. Credential-sensitive actions still require approval in Bypass. A tool result may provide bounded PNG, JPEG or WebP attachments; the shared loop separates them from text before delivery to a model that supports image input.

The [runtime context bridge](../../crates/app/oxideterm-gpui-app/src/workspace/ai_runtime_context/mod.rs) resolves handles to existing owners. Commands on an interactive terminal serialize through leases. A timeout or settled screen does not establish completion: the lease survives until the command boundary closes and output has been read, or until takeover/disconnect. The owning run can send further interactive input without releasing it. User input takes priority, including on broadcast destinations. Takeover invalidates earlier queued work and does not promise to stop an unknown remote command.

The [composer queue](../../crates/ai/oxideterm-gpui-ai/src/state/conversation_queue.rs) handles three paths: normal send while busy queues a follow-up; steer supplies the active native run without changing model or authority; interrupt-and-send cancels the turn and sends the replacement before older queued turns. Plain Stop and failure leave pending messages for explicit continuation. Each queued item keeps its model and context and remains attached to its conversation when the user navigates. Drafts and pending messages live in workspace memory and are not replayed after restart.

Closing the AI panel or changing conversations does not cancel runs. Stop applies to the selected group or child. Conversation deletion and workspace shutdown cancel the relevant runs and revoke their tool sessions, leaving unrelated SSH, SFTP and forwarding consumers alone. [History](../../crates/ai/oxideterm-gpui-ai/src/state/history.rs) stores child summaries and details below the parent, without runtime handles or internal reasoning. Unfinished runs reopen as interrupted, without executable approvals. Child details reuse the transcript UI and do not offer code-block insertion into whichever terminal happens to be selected.

## Public MCP: Follow a Call from the Wire to Its Owner

1. **Listener and credentials.** [The protocol runtime](../../crates/ai/oxideterm-public-mcp/src/runtime.rs) serves Streamable HTTP on IPv4 loopback at `/mcp`, with explicit Host/Origin restrictions. [The host endpoint](../../crates/ai/oxideterm-public-mcp-host/src/endpoint.rs) owns startup, port selection and replacement. Automatic mode may choose a different port if the previous port is busy; an explicitly configured port must bind as requested. `public-mcp-endpoint.json` records the port; the client registry `public-mcp-clients.json` persists credential digests, not bearer tokens. Both files live beside the settings file. Register, rotate, revoke, set groups or change modes in the [Public MCP settings view](../../crates/settings/oxideterm-gpui-settings-view/src/mcp_page.rs).
2. **Catalog and admission.** [The service](../../crates/ai/oxideterm-public-mcp/src/service.rs) authenticates the client and filters visible tools by group; execution checks all required groups again. Arguments and results use typed calls/envelopes. Pass opaque public references, not internal node, tab, or pane IDs. The host resolves references within the correct client and runtime scope; listing a reference does not grant a tool group.
3. **Approval and delivery.** Standard mode waits for applicable in-app approval and returns the domain result on the original call. Unattended mode skips that prompt only for enabled groups; authentication, application lock, resource scope, secret boundaries and audit still apply. [Approval state](../../crates/ai/oxideterm-public-mcp/src/approval.rs) and the [domain broker](../../crates/ai/oxideterm-public-mcp/src/broker.rs) track request identity and cancellation. The [workspace bridge](../../crates/app/oxideterm-gpui-app/src/workspace/public_mcp.rs) connects calls to live owners; [host policy](../../crates/ai/oxideterm-public-mcp-host/src/policy.rs) invalidates affected work when client permissions change. Never use approval as an excuse to duplicate a command in the bridge or skip revalidation at the owner.

When diagnosing a call, separate discovery from execution: confirm the live port and enabled client first, then the catalog/group, reference scope, pending approval and live workspace owner. A stale reference needs fresh discovery; an approval already waiting belongs to its original request. Use the [audit integration](audit-integration.md) for evidence, without logging credentials, payloads or private terminal content.

## Focused Verification

Choose the check for the changed boundary; see [Verification](verification.md) for when to run it.

- Native delegation: `cargo test -p oxideterm-ai --lib agent::tests` exercises the [runtime contracts](../../crates/ai/oxideterm-ai/src/agent/tests.rs), including permit release, scoped cancellation and terminal takeover.
- Queue/stop behavior: `cargo test -p oxideterm-gpui-ai --lib message_queue_is_fifo_scoped_and_retained_on_stop` follows the queue's owning state.
- Public endpoint: `cargo test -p oxideterm-public-mcp --test http_server` uses the [loopback fixture](../../crates/ai/oxideterm-public-mcp/tests/http_server.rs) to check bearer authentication, approval on the original request and typed results.

For interaction changes, exercise a parent with a completed child, an approval waiter and a question; reject one approval and switch conversations with work still running. For Public MCP policy changes, exercise the affected group with a registered client, including denied access and cancellation or lock. For stream rendering work, compare the same terminal workload with agents disabled, two visible streaming children, and details hidden; mailbox throughput alone cannot explain window frame work.
