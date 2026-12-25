# OxideSens, ACP, and Public MCP

Use OxideSens to explain a terminal error, inspect files in the current workspace, or answer from your runbooks. It can call a model provider directly or start a local Agent Client Protocol (ACP) process. [Public MCP](#public-mcp) goes the other way: an external client on your computer calls tools in the running OxideTerm app.

## OxideSens Conversations

### Start a chat with the right context

1. Turn on **Settings → OxideSens → General → Enable AI Capabilities**. Configure a [provider and model](#providers-and-models) or an [ACP agent](#acp-external-agents).
2. Open **OxideSens** on the right activity bar. Click **New chat** in the header and use the model picker at the bottom of the sidebar. Send a short text question first to check that the backend replies.
3. Return to the tab that contains the evidence, then write a question that names the problem and target. For a first investigation, use [Read-only mode](#safety-modes-and-approvals).

| What you want to share | What to do before sending |
| --- | --- |
| A specific terminal error or command output | Focus the right pane, select the relevant lines, and type `#selection` in the prompt. Use `#buffer` for the active pane’s captured output or `#error` for the latest error the app can extract. Start with `#` to see references in the composer. |
| A directory or selected entries in SFTP | Keep the SFTP tab active, open the remote directory, select the relevant entries, and start your question with `@sftp`. The workspace snapshot can supply the directory and selected paths, not the contents of every selected file. Name the file explicitly if you want it read. |
| Code in the IDE | Keep the IDE tab and the relevant editor active, then start the question with `@ide`. The app can include project and active-file details and a code excerpt. Include the file name and symbol or line range when the question is narrower than the current editor view. |

For example: “`#selection` Explain why the earlier command failed. Use the selected output only; don’t run anything.” `@sftp` and `@ide` tell the assistant which kind of target to prefer; neither gives it permission to write. If the selection or file is missing, switch back to the correct tab or pane before submitting, then attach a smaller excerpt. Review it for sensitive data before sending.

### Inspect images and long replies

- In the composer, click **Add images** or paste an image from the clipboard. Use a model that accepts images. You can attach up to eight PNG, JPEG, or WebP images per message; each must be at most 10 MB and 40 megapixels. Images are resized to fit within 2000 px before sending.
- Click an image thumbnail in the draft or conversation to open the lightbox, which displays the image and its dimensions. Click the **×** or outside the preview to close it. Use **Remove** on a draft thumbnail if it should not be sent.
- If you switch to a text-only model and the conversation contains images, select **Continue with text only** to keep them in the history while omitting them from the request, or switch back to an image-capable model.
- Use **Show more** / **Show less** on a long message. This only changes the display. To reduce what must fit in the next request, check **Context Window** below the composer. Its **Prompt Cache** section distinguishes the last request from the session total. When available for a provider chat, use **Compress Dialog** or `/compact` to summarize older messages; start a new chat if an ACP session is near its limit.

### Manage chat history

Click the conversation title in the header to reopen a previous chat. Double-click a title in the list to rename it. Use **Archive conversation** to remove it from the active list without deleting it. Open **More options → Archived conversations** and use **Restore conversation** to bring it back. **Delete conversation** affects one conversation; **More options → Clear all** deletes the chat history after confirmation.

Use a new chat when switching to a different host or task that should not inherit the old transcript. While a reply is running, **Queue** sends a follow-up after the current turn; **Steer**, when available, adds instructions to the running turn; **Interrupt and send** stops it and submits the new message. If the history database is locked by another instance, close the other instance and retry instead of deleting the database.

## Providers and Models

### Add a provider and choose a model

1. Open **Settings → OxideSens → Providers**, choose a **Provider Protocol** matching the service, and click **Add Provider**. For an OpenAI-style relay or gateway, choose **OpenAI-compatible / Relay** and give it a recognizable **Display Name**. Keep multiple entries if you use different credentials or endpoints for the same service.
2. Expand the provider entry and set **Base URL** to the service’s API base, not its web app page or an address ending in a request path such as `/chat/completions`. For example, an OpenAI-compatible gateway with an API rooted at `https://models.example.com/v1` uses that base. If **API protocol** is shown, select **Chat Completions** or **Responses** according to what the gateway actually serves.
3. Enter the key in **API Key** and click **Save**. Native desktop stores it in the operating system’s secret store, or the encrypted portable vault when the portable keystore is enabled. If saving or fetching a key fails, unlock that store and retry. A keyless local endpoint does not need a fabricated key. See [Plugins and Secrets](plugins-and-secrets.md).
4. Click **Refresh Models**. If discovery is unavailable but the endpoint serves a known model ID, enter that exact ID under **Available Models** and choose **Add Model**. In the OxideSens sidebar, open the model picker, search the provider or model name, and choose the model. To switch providers, pick a model under the other provider. If an entry is disabled, re-enable it in **Providers** first.
5. Send a short text-only request before testing context, images, or tools. If it fails, check the key and model access for an authentication error, the URL and protocol for a missing endpoint, and provider quota or balance for limits. Desktop provider requests use the application route under **Settings → Network & Access → Application Network**.

### Adjust supported request settings

- Use **Thinking Effort** next to the model picker when the model and provider offer it. Known models expose supported levels. For an unknown model, choose only a level supported by its provider. ACP uses session settings instead of this native request field.
- For a model that reports the wrong context size, use **Settings → OxideSens → Context → Model context capacity (advanced)**. Refresh its provider’s model list first, then set the model’s actual context limit. A user override takes precedence over discovered and built-in values. Use **Reset to automatic** to remove it.
- To change response guidance, open **Settings → OxideSens → Context → System Prompt → Edit system prompt**. Clear the custom text to return to the default instructions. These controls configure supported options; the provider editor does not accept an arbitrary request-body JSON object.

## Safety Modes and Approvals

Open **Safety mode** in the bar next to the model picker. Select a mode for the current conversation before asking OxideSens to use tools:

| Mode | What runs |
| --- | --- |
| **Default mode** (`Default`) | Enabled read-only tools run automatically. Execution, writes, interactive input, destructive actions, and credential management ask first. |
| **Read-only mode** (`ReadOnly`) | Allows reads and rejects other actions. This includes rejecting a command-execution tool even if the shell command itself would only read; use a read tool or run the command yourself. |
| **Auto mode** (`Auto`) | Clearly read-only shell commands can run without asking. The native provider path can separately assess other execution, write, or interactive requests and allow low-risk actions; uncertain or high-risk requests still ask. Destructive and credential actions always ask. |
| **Bypass mode** (`Bypass`) | After **Enable bypass**, enabled non-credential tools skip per-action approval in this chat, including destructive actions. Disabled tools remain blocked, calls are still recorded, and credentials remain manual. |

To prevent a specific action across conversations, open **Settings → OxideSens → Tools → Tool Use**, ensure **Enable Tool Use** is on, and expand **Enabled tools**. To block terminal input, uncheck **Send text, Enter, and control sequences**; to block file edits, uncheck **Write remote/local files**. The checkbox determines availability; the chat safety mode determines approval. Read-only discovery entries marked **Fixed policy** have no individual switch. Turn off **Enable Tool Use** to stop offering OxideTerm tools to the model.

When a tool card requests approval, check the target, path or command, and scope shown before choosing **Approve** or **Reject**. Answer questions or selections in the conversation to resume the turn. A saved connection is not a live terminal target; connect and select the correct pane before approving an action meant for it.

Handle passwords, sudo prompts, private-key passphrases, and credential entry in the app or terminal yourself, including in Bypass mode. Credential management actions such as deleting a saved value or opening its management UI require confirmation when allowed by the mode. Don’t put a secret in the approval text, a chat prompt, or an automated terminal input.

## Subagents

Use subagents for independent parts of a task, such as reviewing a sanitized terminal excerpt and searching runbooks in parallel.

1. Under **Settings → OxideSens → Tools**, turn on **Enable Tool Use**, then **Subagents → Allow subagents**. This applies to new subtasks across conversations; switching it off lets already running work finish.
2. Under **Concurrent subagents**, choose **1–4** (default **2**). All conversations share this limit. More tasks queue; tasks awaiting approval, replies, or resources release their active slots.
3. Under **Model**, leave **Inherit parent model** or select a configured provider/model for new subtasks. In a native provider conversation, ask the parent to delegate independent tasks and specify the scope of each. This setting is for OxideSens native subtasks, separate from any delegation implemented by an ACP agent.
4. Open a task under **Parallel tasks** to see its state, context, and history. Use **Change queued model** before it starts; once a task has run, its model is fixed. Use **Stop task** for one run or **Stop all** for the task group.
5. If a task shows **Awaiting approval** or **Awaiting reply**, open its details and handle the displayed approval or question. It resumes when a slot is available. A subagent uses the parent’s allowed targets and approval rules; increasing concurrency does not widen that scope.

## ACP External Agents

ACP lets OxideSens converse with a local agent process. Use this path when you want the agent’s own login, model choices, or session settings rather than a native provider API key.

### Choose the adapter or executable

| Agent | Setup | Executable and arguments |
| --- | --- | --- |
| Claude Code | Install and enable the Claude Code ACP plugin from **Plugin Manager → Plugin Marketplace**. The agent is registered automatically. | OxideTerm resolves the packaged adapter executable. Keep the plugin’s launch settings; the resolved model may appear only after the first message. |
| Codex | Install and enable the Codex ACP plugin from **Plugin Manager → Plugin Marketplace**. The agent is registered automatically. | OxideTerm resolves the packaged adapter executable. Its ACP session can report model choices at startup. |
| Gemini CLI | Install the Gemini CLI locally and authenticate it, then add a custom ACP entry. | **Command:** `gemini`; **Arguments:** `--acp`. |
| OpenCode | Install OpenCode locally and configure its provider, then add a custom ACP entry. | **Command:** `opencode`; **Arguments:** `acp`. |
| Custom ACP program | Add an entry for a program that implements ACP over stdio. | Use the program’s executable path and its documented ACP arguments. An ordinary interactive chat CLI is not an ACP server. |

### Configure, test, and select an agent

1. In the chat model picker, choose **Manage ACP agents** to open **Plugin Manager** filtered to installed ACP agents. Open the installed plugin’s settings to configure its entry. For a custom executable, choose **Add custom agent** in the picker, or **Add ACP agent** under **Custom ACP agents** on that page.
2. Enter a **Display name**. For a custom executable, enter **Command** as a program name or absolute path; put one parameter per line in **Arguments**, without shell quoting. Set **Working directory** to a local project directory if the process should start there; leave it blank to use the app’s current directory. **Environment** accepts one `KEY=value` per line; use it for non-secret overrides. Use the agent’s own login or credential mechanism for secrets.
3. Keep **Host capabilities** off unless that agent needs them. Enable only the necessary **Read files**, **Write files**, or **Use terminal** capabilities for a trusted process. These control requests handled by OxideTerm; a locally installed agent also has its own access and permissions outside that bridge.
4. Click **Test**. For **Command not found**, set the absolute executable path because the desktop app may have a different `PATH` than your shell. For **Initialization failed**, verify the working directory and ACP arguments. If authentication is required, follow the agent’s reported method; for interactive terminal authentication, complete it outside ACP and test again.
5. Return to the OxideSens picker and choose the enabled agent. Use its model and session settings if it exposes them; if it chooses automatically, send the first message before assuming the model list is broken. Approve or reject agent permission prompts in the chat. OxideTerm tools offered to the agent use the app’s tool settings; the bridge is separate from Public MCP.

## Knowledge and Agent Skills

### Turn a runbook into searchable notes

1. Open **Knowledge** from the activity bar. Choose **More → New notebook**, name it after the task or service, and set its scope when creating it. Use **Global** for material useful across hosts, or pick a saved connection for a connection-specific runbook.
2. Select the notebook, then choose **New Document** in its document list or **More → Import Files** for existing Markdown or text files. Search the notebook by title and text. Use **Rename note** or **Move note** when reorganizing a notebook.
3. Edit in **Source**, or view the same draft in **Preview** or **Source | Preview**. Switching modes preserves the draft and undo history. Click **Save**; wait for **AI search ready**. If the note changed elsewhere, retain your edits, reload the latest version, and reconcile the two before saving. The app asks you to save or discard dirty drafts when switching away, closing, or quitting.
4. In chat, enable tool use and start your question with `@knowledge`. Name the notebook or host so the assistant knows which runbook to look for: “In the staging runbook, find the health-check instructions and tell me which note they came from.”

Keyword search works without an embedding provider. For semantic matching, open **Settings → Knowledge Base → Embedding Configuration**, choose a supported **Embedding Provider** and **Embedding Model**, then run **Generate Embeddings** from the notebook menu. The embedding model is separate from the chat model; the configured endpoint receives document chunks for embedding. If keyword indexing fails, use **Rebuild Index**. If embeddings fail, check the selected model, provider key, and provider access, then generate them again.

### Use a repeatable workflow from Agent Skills

1. Put the workflow in a directory with a `SKILL.md` whose frontmatter includes matching `name` and a `description`. For a project skill, use `<workspace>/.agents/skills/<name>/SKILL.md`; for an OxideTerm data-directory skill, use `<data directory>/skills/<name>/SKILL.md`.
2. Open **Settings → OxideSens → Tools → Agent Skills**. Turn on **Enable Agent Skills**, click **Refresh**, and check that the desired skill is enabled. If the catalog reports an invalid skill or one overridden by another with the same name, inspect its source and fix the file or the naming conflict. Changing the shell’s current directory does not change the window’s skill-discovery root.
3. Type `/` and select the skill, or describe a task that matches its description. `oxideterm-skills` discovers the catalog; the initial prompt advertises metadata, and the model can call `load_skill` on demand when tool use is enabled. An explicit slash selection loads the instructions for that request. `read_skill_resource` reads bounded text resources relative to the skill directory. If the skill changed, reload it before asking for its resources.
4. Review any resulting tool action as usual. A skill supplies instructions, not permissions. OxideTerm exposes its catalog to ACP through the host-tools bridge when available; an agent’s own skill discovery is separate.

See the [Agent Skills reference](../../agent-skills.md) for discovery priority, compatible directories, and resource limits.

For example, save this as `report-summary/SKILL.md` inside a discovery directory. After refreshing the catalog, type `/report-summary` and add a short, sanitized report excerpt.

```markdown
---
name: report-summary
description: Summarize a maintenance report in plain language.
---

List the observation, the impact, and one next check.
If the excerpt does not identify a cause, say what evidence is missing.
```

## External MCP Tool Servers

OxideSens can connect outbound to external Model Context Protocol (MCP) tool servers when **Settings → OxideSens → General → Enable AI Capabilities** and **Settings → OxideSens → Tools → Enable Tool Use** are enabled. This goes in the opposite direction from [Public MCP](#public-mcp), where external clients call OxideTerm.

### Add a local stdio MCP server

1. Open **Settings → OxideSens → MCP** and click **Add Server**.
2. Enter a **Server Name** using only ASCII letters, digits, and `-`, then choose `stdio` under **Transport**.
3. Enter the executable under **Command** and put one argument per line under **Arguments (one per line)**. Add **Environment Variables** only when the server requires them.
4. Click **Add**, then click **Connect** on the server card to discover its tools. Use **Refresh tools** if the server updates its tool list.

If **Connect** fails because `npx` or another tool cannot be found, enter its absolute executable path under **Command**, since the desktop app's `PATH` can differ from your interactive shell. If the launcher cannot find `node`, `env: 'node': No such file or directory` is written to `stderr` (`[MCP:...] stderr:`) at debug log level rather than shown as the UI connection error (which may instead report a closed stream). Because **Standard** logging does not write MCP `stderr` directly to the log file and logging may be **Off**, open **Settings → Help → Diagnostics**, set **Logging** to **Debug** (note that an explicit `RUST_LOG` filter set at launch takes precedence), retry **Connect**, and open **Log Directory** to inspect `logs/oxideterm-native.log` (turning **Logging** back to **Standard** or **Off** afterward). If `node` is missing from the desktop environment, add `PATH` under **Environment Variables** with the directory that contains `node` followed by your system entries (for example, `/opt/homebrew/bin:/usr/bin:/bin`), because setting an environment variable overrides the host value.

### Example: querying Claude-Mem over `stdio`

[Claude-Mem](https://github.com/thedotmack/claude-mem) is an optional local `stdio` MCP server (`npx -y claude-mem@17.18.1 mcp`) that lets OxideSens search existing memories stored in local SQLite/FTS5 by Claude-Mem's own host integrations (such as `npx -y claude-mem@17.18.1 install` on supported coding agents) with zero API key required for MCP reads (requires Node `^20.19.0 || >=22.12.0` and Bun `>=1.2.16`). Connecting over `stdio` does **not** automatically record OxideSens sessions by itself. Because OxideTerm's `Streamable HTTP` transport currently uses static auth headers rather than OAuth 2.1 DCR, use local `stdio` (if `claude-mem@17.18.1` is not cached locally yet, pre-cache it once with `npx -y claude-mem@17.18.1 --version` on slower networks, since OxideTerm's initial 3-second discovery probe and 30-second legacy initialization timeout can expire while `npx` downloads the package):

- **Server Name:** `claude-mem`
- **Transport:** `stdio`
- **Command:** `npx`
- **Arguments (one per line):**

```text
-y
claude-mem@17.18.1
mcp
```

- **Environment Variables:** leave empty (or set `PATH` if the desktop app cannot locate `node`)

After clicking **Add** and **Connect**, OxideSens can call Claude-Mem's progressive-disclosure recall tools (`search`, `timeline`, and `get_observations`) as well as explicit `save_memory` (verified in `claude-mem@17.18.1`) alongside OxideTerm's own tools, subject to your active [safety mode and approvals](#safety-modes-and-approvals).

## Public MCP

### Authorize a client and choose tool groups

The desktop app starts a loopback MCP endpoint automatically. To enable access for a particular client, create a client credential and grant the tools it needs:

1. Keep OxideTerm running and open **Settings → Network & Access → External MCP Control**. Check for **Running**. **Listening port** is `0` for automatic selection; enter `1`–`65535` and choose **Apply Port** only if you need a fixed local port. Applying a change can restart the endpoint. Get the current address with **Copy Endpoint**.
2. Under **Approval for new client**, choose **Approve on demand** and click **Create client**. Save the one-time credential with **Copy Credential**, or copy the command configuration with **Copy stdio JSON**.
3. Under **External Clients**, open **Manage permissions** for the new entry. New clients start with all tool groups selected; before connecting the external client, uncheck any groups it does not need. For listing profiles, start with **Connection directory** and add **Connection details** only if needed. **Basic protocol and access control (always enabled)** stays on.
4. Connect the client and test with `mcp_access_state` or `connections_browse`. If a call needs confirmation, go to **Pending Actions**, check the client and frozen action, then choose **Approve** to resume the original call or **Reject** to return an error. **Automatic approval** applies to enabled tools. Opening a discovery target and sending input to a borrowed or discovery terminal still require confirmation in OxideTerm. Borrowed local PTY, SSH, and Telnet panes support input and interrupt. Borrowed Mosh, ET, Serial, BLE, and Container panes are observe-only.

Tool groups distinguish reading from changing terminal, files, IDE workspaces, Host Tools, and other resources. Grant only the reading groups for diagnosis. **Credential management** tools can report presence, set a new value, or forget a saved slot; they cannot return the stored secret. A client in on-demand mode can request additional groups through `mcp_request_access`; in automatic mode, add groups in the app. Use `mcp_revoke_access` to drop groups immediately, or **Disable** / **Revoke** in the app to stop access for the whole client and release its capabilities.

### Inspect an open terminal or open a discovery target

Enable terminal observation and select **Include terminals I open manually** for the client to diagnose a manual session. This grants access to retained output, including lines printed before pairing the client. Existing clients keep their previous scope until you change it. Saved and discovered connections use the same setting.

Use `terminals_browse` to choose the exact window, tab and pane. Read its viewport with `terminals_read`. For an error that has scrolled away, use `terminals_find` with `buffer: "primary"` and `context_lines: 2` to get the newest matches and nearby lines. Use `terminals_history` for paged history. After inspection, `terminals_release` releases your reference and leaves the pane open. Sending text or an interrupt requires terminal input permission, a current `input_state` from a live viewport read, and confirmation. If it has expired, read again without a cursor.

To open a discovered host, enable the connection directory (`connection_directory`) and terminal sessions (`terminal_session`) for the client. Use `connections_browse` with `origin: "all"`. If a source is loading, repeat the search after it finishes. Pass the chosen `target_ref` to `terminals_open` with source kind `discovery`. Complete any account selection or authentication in OxideTerm. Poll `mcp_operation` with the returned `operation_ref` for the terminal. Native SSH also requires node-session permission. The resulting reference gives access to that terminal only.

### Connect with stdio or Streamable HTTP

Install the CLI from **Settings → General** and keep OxideTerm running. For an external client that accepts a top-level `mcpServers` object, use:

```json
{
  "mcpServers": {
    "oxideterm": {
      "command": "oxideterm",
      "args": ["mcp", "bridge"],
      "env": {
        "OXIDETERM_MCP_TOKEN": "<client credential>"
      }
    }
  }
}
```

For CC Switch or another client that expects just `command`, `args`, and `env`, use the inner object, as provided by **Copy stdio JSON**. Replace the placeholder through the client’s secret settings; keep any JSON containing the real credential out of project files and logs. If the client cannot find `oxideterm`, use the installed binary’s absolute path.

The bridge discovers the running endpoint. If discovery fails, check that the CLI and app are using the same settings location, or specify the current loopback `/mcp` URL with `--endpoint` (equivalently `OXIDETERM_MCP_ENDPOINT`). To read from a different variable, pass `--token-env NAME`; its argument is the variable name, not the credential. For a client with Streamable HTTP, use the copied URL and the header `Authorization: Bearer <client credential>` instead. Public MCP listens on the local computer, and OxideTerm stores only a digest of the client credential. The endpoint, grants, and client credentials are device-local and are not included in settings exports, `.oxide` bundles, or Cloud Sync. See [CLI Companion](cli.md) for endpoint discovery and [the Public MCP architecture](architecture.md#public-mcp-host-approval-and-local-takeover) for approval routing.

### Open a test desktop and take back local control

For a desktop you administer, save and test an RDP or VNC profile in OxideTerm first. Install and enable the matching [remote desktop plugin](desktop.md#remote-desktop). For RDP, the tool requires a password saved in the app’s device-local credential store. A profile with a local pre-connect command must be opened in the desktop app. If you intend to test input, choose a test profile that is not read-only.

1. Enable **Connection directory**, **Remote desktop sessions**, **Remote desktop frames**, and **Artifacts and file transfers** for this client. Enable **Remote desktop input** only for the click test.
2. Call `connections_browse` with a query such as `{"query":"Test Desktop"}`. Use the matching `connection_ref` from that response with `desktops_open`:

   ```json
   {"connection_ref":"<connection_ref>"}
   ```

   Approve the request when asked. It opens a visible tab for the saved profile; read `desktop_ref` from the returned `desktop` object and keep the tab visible for the local takeover test.
3. Call `desktops_frame` with `{"desktop_ref":"<desktop_ref>"}`. Wait for the first frame if necessary. The response includes its dimensions, `graphics_epoch`, and a PNG artifact. To read its bytes, pass the returned `artifact_ref` to `artifacts_read`; use `offset` and `length` to fetch the image in chunks of up to 256 KiB.
4. Identify a harmless target in that image, such as an empty area of a test window. Call `desktops_act` with the current epoch and framebuffer pixel coordinates, not coordinates in a scaled preview. For example, if that area is at (120, 80) in epoch 7:

   ```json
   {
     "desktop_ref": "<desktop_ref>",
     "graphics_epoch": 7,
     "action": {"kind":"click","x":120,"y":80,"button":"left"}
   }
   ```

   Approve the action if prompted. On success, the tool returns a PNG image directly with the result, even if the desktop didn’t repaint. If the frame is stale after a reconnect or resize, request a fresh frame, inspect it, then use its epoch and coordinates.
5. To test takeover, use a harmless drag in the test viewer rather than trying to beat a quick click. Send an action with `kind: "drag"`, `from_x`, `from_y`, `to_x`, `to_y`, and `button: "left"`, keeping both ends in an area where dragging has no effect. While the gesture is in progress, move the local mouse or press a key **inside the remote desktop viewer**. The tool reports an interrupted gesture. To block further client input, turn off **Remote desktop input** in its permissions. Close the test viewer tab when finished.

### Follow or cancel a background operation

For a batch of saved SSH hosts, pass `background: true` to each `nodes_connect` call. A ready node returns its `node_ref` immediately. If the response contains an `operation_ref`, poll it until `stage` is `ready` and use the returned `node_ref`. Background connections wait up to five minutes. Synchronous calls wait up to 30 seconds.

**Settings → Credentials → TOTP credentials** enables **Prevent code reuse** by default. Concurrent SSH logins sharing a credential wait their turn so that only one code is filled per period. You can turn this off for a credential if the server accepts repeated use of the same code.

Keep `operation_ref` from a background connection, command or SFTP transfer. It is scoped to the client that started it and to that operation’s enabled tool group.

1. Call `mcp_operation` with `{"operation_ref":"<operation_ref>"}`. Read `stage` and `cancellable`; transfers also report byte counts and speed when available. For bounded stdout and stderr, use the separate `command_ref` with `commands_output`.
2. When `cancellable` is true, call `mcp_cancel_operation` with the same arguments. Check `cancel_requested` and query the operation again for its final state. Cancellation is not rollback: inspect the result if `side_effects_may_remain` is true, and check for `remote_residue` on a transfer.

For background transfers, use an authorized SFTP root; transfer artifacts are temporary and limited to 64 MiB per file. An interrupted transfer can be started again. To finish with a shared SSH node, use `nodes_release` to release the client’s lease instead of disconnecting the whole node with `nodes_disconnect`. For Cloud Sync, preview before applying; a returned `undo_ref` can be used with `mcp_revert` if the local version still matches and the Cloud Sync group remains enabled.

For a remote IDE task, mount a workspace from an authorized SFTP session. **IDE workspace reading** and **IDE workspace editing** are separate permissions. Read the file first (up to 4 MiB of text) and use the returned revision when submitting an edit.

When a client cannot connect or a call stays blocked, see [OxideSens, ACP and Public MCP troubleshooting](troubleshooting.md#oxidesens-acp-and-public-mcp).
