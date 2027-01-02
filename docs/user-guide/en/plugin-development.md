# Native Plugin Development

This guide covers plugins for the native desktop app. The former Tauri app ran JavaScript plugins in its WebView; the native desktop uses `plugin.json` and its own runtime and UI contracts. These desktop plugin runtimes are separate from the `oxideterm-gpui-web` frontend build target.

Specialized packages also use `language`, `acp`, `remote-desktop`, `terminal-transport`, and `helper` runtimes. RDP, VNC, and SPICE engines are marketplace plugins; the host retains saved profiles and the viewer. Process connection providers can supply independent connection instances and live workbenches.

## Contents

1. [Build A Running Plugin](#build-a-running-plugin)
2. [Runtime Conversation](#runtime-conversation)
3. [Host Calls In Plugin Code](#host-calls-in-plugin-code)
4. [UI And Event Recipes](#ui-and-event-recipes)
5. [Common Failure Checks](#common-failure-checks)
6. [Native Plugin Model](#native-plugin-model)
7. [Native Versus Tauri Plugins](#native-versus-tauri-plugins)
8. [Plugin Directory](#plugin-directory)
9. [Minimal Manifest-Only Plugin](#minimal-manifest-only-plugin)
10. [Background Material Packs](#background-material-packs)
11. [Editor Language Plugins](#editor-language-plugins)
12. [Process Runtime Plugin](#process-runtime-plugin)
13. [Protocol Frames](#protocol-frames)
14. [Runtime Registrations](#runtime-registrations)
15. [Connection providers](#connection-providers)
16. [Declarative Native UI](#declarative-native-ui)
17. [Host API Calls](#host-api-calls)
18. [Permissions And Capabilities](#permissions-and-capabilities)
19. [Settings, Storage, And Secrets](#settings-storage-and-secrets)
20. [Terminal, SFTP, Forwarding, IDE, And AI](#terminal-sftp-forwarding-ide-and-ai)
21. [Packaging And Installation](#packaging-and-installation)
22. [Interface Reference](#interface-reference)
23. [Host API Reference](#host-api-reference)
24. [Events Reference](#events-reference)
25. [Debugging](#debugging)
26. [Migration Notes](#migration-notes)

---

## Build A Running Plugin

Start with a process plugin. It is the easiest runtime to debug because every message is visible as JSON Lines over stdio.

Create this directory inside the user plugin directory:

```text
hello-native/
  plugin.json
  bin/
    hello.js
```

The JavaScript runner below requires Node.js on macOS/Linux and an executable shebang script inside the plugin directory. The host starts `runtime.entry` directly with piped stdio; it does not invoke Node.js or a shell automatically. On Windows, package a real `.exe` entry, such as a native runner or a packaged Node application, and point the Windows package manifest at it. A `.js` file association is not sufficient. On macOS/Linux, give the script an executable bit:

```sh
chmod +x hello-native/bin/hello.js
```

Use this manifest:

```json
{
  "id": "com.example.hello-native",
  "name": "Hello Native",
  "version": "0.1.0",
  "description": "Minimal native process plugin.",
  "runtime": {
    "kind": "process",
    "entry": "bin/hello.js"
  },
  "permissions": {
    "capabilities": [
      "legacy.invoke",
      "ui.write"
    ]
  },
  "contributes": {
    "sidebarPanels": [
      {
        "id": "hello-panel",
        "title": "Hello",
        "icon": "panel-left",
        "position": "top"
      }
    ],
    "settings": [
      {
        "id": "message",
        "type": "string",
        "default": "Hello from a native plugin",
        "title": "Message"
      }
    ],
    "apiCommands": [
      "get_app_version"
    ]
  }
}
```

Use this process runner:

```js
#!/usr/bin/env node

const readline = require("node:readline");

const pluginId = "com.example.hello-native";
let nextHostRequest = 1;
const pendingHostCalls = new Map();

// Keep stdout reserved for protocol frames.
function writeFrame(payload, requestId = null) {
  process.stdout.write(JSON.stringify({
    protocolVersion: 1,
    requestId,
    payload
  }) + "\n");
}

function respondOk(requestId, value) {
  writeFrame({
    requestId,
    result: {
      status: "ok",
      value
    }
  }, requestId);
}

function respondError(requestId, code, message) {
  writeFrame({
    requestId,
    result: {
      status: "error",
      error: {
        code,
        message,
        recoverable: false
      }
    }
  }, requestId);
}

function registerPanel() {
  writeFrame({
    type: "registerContribution",
    registration: {
      registrationId: "hello-panel-view",
      pluginId,
      kind: "sidebar-panel",
      metadata: {
        panelId: "hello-panel",
        schema: {
          kind: "form",
          title: "Hello Native",
          sections: [
            {
              id: "main",
              controls: [
                {
                  kind: "markdown",
                  text: "This panel was registered by a native process plugin."
                },
                {
                  kind: "button",
                  id: "refresh",
                  label: "Refresh"
                }
              ]
            }
          ]
        }
      }
    }
  });
}

// Returnable host calls are matched by requestId.
function callHost(namespace, method, args = {}, onAuthorization) {
  const requestId = `host-${nextHostRequest++}`;
  writeFrame({
    type: "callHostApi",
    requestId,
    namespace,
    method,
    args
  });
  return new Promise((resolve, reject) => {
    pendingHostCalls.set(requestId, { resolve, reject, onAuthorization });
  });
}

// Host-call responses arrive on stdin like normal host requests.
function handleHostResponse(payload) {
  const pending = pendingHostCalls.get(payload.requestId);
  if (payload.type === "hostCallProgress") {
    pending?.onAuthorization?.(payload.phase);
    return true;
  }
  if (!pending || !payload.result) {
    return false;
  }
  pendingHostCalls.delete(payload.requestId);
  if (payload.result.status === "ok") {
    pending.resolve(payload.result.value);
  } else {
    pending.reject(new Error(payload.result.error.message));
  }
  return true;
}

// Host requests and host-call responses share the same input stream.
async function handleRequest(envelope) {
  const request = envelope.payload;
  if (handleHostResponse(request)) {
    return;
  }

  const requestId = request.requestId;
  switch (request.kind.type) {
    case "activate":
      registerPanel();
      writeFrame({
        type: "runtimeReady"
      });
      respondOk(requestId, { activated: true });
      break;
    case "sendEvent":
      respondOk(requestId, { received: request.kind.event.name });
      break;
    case "health":
      respondOk(requestId, { ok: true });
      break;
    case "deactivate":
    case "kill":
      respondOk(requestId, { stopped: true });
      process.exit(0);
      break;
    case "dispatchCommand":
      try {
        const version = await callHost("api", "invoke", {
          command: "get_app_version",
          args: {}
        });
        respondOk(requestId, { version });
      } catch (error) {
        respondError(requestId, "command_failed", error.message);
      }
      break;
    default:
      respondError(requestId, "unsupported_request", `Unsupported request ${request.kind.type}`);
  }
}

readline.createInterface({
  input: process.stdin,
  crlfDelay: Infinity
}).on("line", (line) => {
  if (!line.trim()) {
    return;
  }
  handleRequest(JSON.parse(line)).catch((error) => {
    process.stderr.write(`Plugin error: ${error.stack || error.message}\n`);
  });
});
```

This example demonstrates the important contract:

- `stdout` is reserved for protocol frames, one JSON object per line.
- `stderr` is for human diagnostics.
- The plugin must answer the activation request with the same `requestId`.
- Runtime UI is not React. It is a declarative schema registered through a `sidebar-panel` or `tab` contribution.
- A returnable host call is sent as an outbound `callHostApi` frame; the host writes the response back on stdin.

For a complete repository example that registers both a tab and a left activity-bar panel, discovers an active node, and runs a manifest-declared custom Host Tools monitor, see [Host Tools Dashboard](https://github.com/AnalyseDeCircuit/oxideterm-plugins/tree/main/plugins/host-tools-dashboard).

## Runtime Conversation

The process runtime has one line-oriented conversation.

```mermaid
sequenceDiagram
    participant Host as OxideTerm Host
    participant Plugin as Plugin Process
    Host->>Plugin: activate request with effective permissions on stdin
    opt Optional host call during activation
        Plugin->>Host: callHostApi on stdout with its own requestId
        Host-->>Plugin: Allowed host call result on stdin with that requestId
    end
    opt Optional activation events
        Plugin-->>Host: registerContribution or runtimeReady on stdout
    end
    Plugin-->>Host: activate response with the activation requestId on stdout
    Host->>Plugin: Later sendEvent, dispatchCommand or health request on stdin
    Plugin-->>Host: response with the same requestId on stdout
```

Activation request from host to plugin. The `manifest` and `allowedHostApis` values are shortened here; the real request carries the parsed `plugin.json` and the complete effective allowlist:

```json
{
  "protocolVersion": 1,
  "requestId": "activate:com.example.hello-native",
  "payload": {
    "requestId": "activate:com.example.hello-native",
    "kind": {
      "type": "activate",
      "manifest": {
        "id": "com.example.hello-native",
        "name": "Hello Native",
        "version": "0.1.0"
      },
      "permissions": {
        "capabilities": [
          "legacy.invoke",
          "runtime.process.trusted",
          "ui.write"
        ],
        "allowedHostApis": [
          "api.invoke",
          "app.getVersion",
          "connections.getSummaries",
          "settings.get",
          "ui.registerSidebarPanel",
          "ui.registerActivityBarItem"
        ]
      }
    },
    "timeoutMs": 5000
  }
}
```

Activation response from plugin to host:

```json
{
  "protocolVersion": 1,
  "requestId": "activate:com.example.hello-native",
  "payload": {
    "requestId": "activate:com.example.hello-native",
    "result": {
      "status": "ok",
      "value": {
        "activated": true
      }
    }
  }
}
```

Error response:

```json
{
  "protocolVersion": 1,
  "requestId": "activate:com.example.hello-native",
  "payload": {
    "requestId": "activate:com.example.hello-native",
    "result": {
      "status": "error",
      "error": {
        "code": "invalid_config",
        "message": "Missing required plugin setting",
        "recoverable": false
      }
    }
  }
}
```

Host-call request from plugin to host:

```json
{
  "protocolVersion": 1,
  "requestId": null,
  "payload": {
    "type": "callHostApi",
    "requestId": "host-1",
    "namespace": "app",
    "method": "getVersion",
    "args": {}
  }
}
```

Host-call response from host to plugin:

```json
{
  "protocolVersion": 1,
  "requestId": "host-1",
  "payload": {
    "requestId": "host-1",
    "result": {
      "status": "ok",
      "value": "0.1.0"
    }
  }
}
```

The process bridge rejects malformed frames before they reach the workspace. Common rejection causes are unsupported `protocolVersion`, missing `requestId` on responses, mismatched response ids, invalid registration ownership, and stdout text that is not JSON.

## Host Calls In Plugin Code

Host calls are not global JavaScript functions. They are protocol messages. A call is accepted only when its name appears in the effective `allowedHostApis`. Baseline, redacted reads are included automatically; sensitive reads and side effects are included after the matching manifest capabilities are approved.

`api.invoke` has one additional check: `args.command` must also be listed in `contributes.apiCommands`.

Read a plugin setting:

```json
{
  "type": "callHostApi",
  "requestId": "host-2",
  "namespace": "settings",
  "method": "get",
  "args": {
    "key": "message"
  }
}
```

Read redacted terminal metadata without requesting a capability:

```json
{
  "type": "callHostApi",
  "requestId": "host-3",
  "namespace": "terminal",
  "method": "getMetadata",
  "args": {}
}
```

Write text to the active terminal:

```json
{
  "type": "callHostApi",
  "requestId": "host-4",
  "namespace": "terminal",
  "method": "writeToActive",
  "args": {
    "text": "pwd\n"
  }
}
```

That write requires `terminal.write`. Reading terminal text or the active target requires `terminal.content.read`.

Read a remote file through SFTP:

```json
{
  "type": "callHostApi",
  "requestId": "host-5",
  "namespace": "sftp",
  "method": "readFile",
  "args": {
    "nodeId": "node-1",
    "path": "/etc/hostname"
  }
}
```

That SFTP call also requires the `filesystem.read` capability. Write operations require `filesystem.write`. Legacy SCP transfers use the same capability pair and must target an online node. Port forwarding mutations require `network.forward`.

Import an `.oxide` bundle:

```json
{
  "type": "callHostApi",
  "requestId": "host-6",
  "namespace": "sync",
  "method": "importOxide",
  "args": {
    "fileData": [1, 2, 3],
    "password": "user-entered-password",
    "conflictStrategy": "rename",
    "importAppSettings": true,
    "importPluginSettings": true
  }
}
```

Do not log or echo passwords, secret values, terminal buffers, connection config, or raw import/export payloads.

## UI And Event Recipes

Register a tab view:

```json
{
  "type": "registerContribution",
  "registration": {
    "registrationId": "hello-tab-view",
    "pluginId": "com.example.hello-native",
    "kind": "tab",
    "metadata": {
      "tabId": "hello-tab",
      "schema": {
        "componentVersion": 1,
        "kind": "form",
        "title": "Hello",
        "controls": [
          {
            "kind": "markdown",
            "text": "This tab is rendered by OxideTerm, not by plugin HTML."
          }
        ]
      }
    }
  }
}
```

Subscribe to terminal/session events by registering `event-subscription`:

```json
{
  "type": "registerContribution",
  "registration": {
    "registrationId": "watch-active-node",
    "pluginId": "com.example.hello-native",
    "kind": "event-subscription",
    "metadata": {
      "namespace": "sessions",
      "method": "onNodeStateChange",
      "nodeId": "node-1"
    }
  }
}
```

When the event fires, the host sends a normal `sendEvent` request to the process:

```json
{
  "protocolVersion": 1,
  "requestId": "event:sessions.nodeStateChanged",
  "payload": {
    "requestId": "event:sessions.nodeStateChanged",
    "kind": {
      "type": "sendEvent",
      "event": {
        "name": "sessions.nodeStateChanged",
        "payload": {
          "nodeId": "node-1"
        }
      }
    }
  }
}
```

The plugin must still respond:

```json
{
  "protocolVersion": 1,
  "requestId": "event:sessions.nodeStateChanged",
  "payload": {
    "requestId": "event:sessions.nodeStateChanged",
    "result": {
      "status": "ok",
      "value": {
        "handled": true
      }
    }
  }
}
```

Custom plugin events use `events.emit` and `events.on`. They are scoped by plugin id, so one plugin cannot take ownership of arbitrary global event names.

## Common Failure Checks

If the plugin never activates:

- Check that `runtime.entry` points to an existing executable file inside the plugin directory.
- Check that the process prints only JSON Lines to stdout.
- Check that the activation response has both envelope `requestId` and payload `requestId`.
- Check that `protocolVersion` is `1`.
- Check stderr for plugin diagnostics.

If UI does not appear:

- `contributes.tabs` or `contributes.sidebarPanels` must declare the surface id.
- Runtime registration must use the same `tabId` or `panelId`.
- `registration.pluginId` must match the manifest `id`.
- `metadata.schema.kind` should be `form` or `workbench`.
- Interactive controls such as `button`, `text`, `password`, `number`, `checkbox`, and `select` need stable `id` values.

If a standalone activity-bar action does not appear or run:

- `contributes.activityBarItems` must declare the item id, title, icon, command, and placement.
- Runtime registration must use `kind: "activity-bar-item"` with the same `itemId`.
- The plugin must request `ui.write` and handle the declared `dispatchCommand` value.
- Runtime metadata cannot override the manifest-declared icon or command.

If a Host API call fails:

- Confirm the call is in `allowedHostApis`.
- Confirm the method name and argument names match the reference tables below.
- For `api.invoke`, confirm the command is listed in `contributes.apiCommands`.
- For SFTP or forwarding, confirm the required capability is present.
- For secrets and passwords, confirm the plugin is not trying to send secret values through logs or UI text.

## Native Plugin Model

```mermaid
flowchart TB
    Manifest["plugin.json"]
    Registry["oxideterm-plugin-registry<br/>validate manifest, compatibility and permissions"]
    Contributions["Eligible manifest contributions"]
    RuntimePlan["Runtime plan"]
    ManifestOnly["manifest-only<br/>no executable runtime"]
    Process["process"]
    Wasm["wasm<br/>when supported by the desktop build"]
    Language["language<br/>grammar and queries consumed by the editor"]
    Helper["Specialized helper<br/>ACP, remote desktop, terminal transport or helper"]
    Feature["Feature owner launches the helper"]
    Legacy["legacy-js<br/>listed for migration, not executed"]
    Stdio["Process stdin and stdout<br/>JSON Lines envelopes"]
    Abi["Wasmtime guest ABI<br/>JSON in Wasm memory"]
    Protocol["oxideterm-plugin-protocol<br/>shared request, response and contribution types"]
    HostApi["Capability-scoped host API"]
    RuntimeRegs["Validated runtime registrations"]
    Discovery["Declared process discovery provider<br/>device-local sources and targets"]
    UI["Native GPUI surfaces"]
    Domains["Application domains<br/>SSH, SFTP, terminal, IDE, AI, sync and settings"]

    Manifest --> Registry
    Registry --> Contributions
    Registry --> RuntimePlan
    Contributions --> UI
    RuntimePlan --> ManifestOnly
    RuntimePlan --> Process
    RuntimePlan --> Wasm
    RuntimePlan --> Language
    RuntimePlan --> Helper
    RuntimePlan --> Legacy
    Helper --> Feature
    Process --> Stdio
    Wasm --> Abi
    Stdio --> Protocol
    Abi --> Protocol
    Process -->|"declared provider"| Discovery
    Protocol --> HostApi
    Protocol --> RuntimeRegs
    RuntimeRegs --> UI
    HostApi --> Domains
```

The host owns every durable and security-sensitive boundary:

- Manifest parsing and validation.
- Runtime startup and timeout handling.
- Contribution registration and cleanup.
- Host API permission checks.
- Plugin settings, storage, and secrets.
- UI rendering through native GPUI controls.

The host API does not expose raw GPUI elements, DOM nodes, React instances, or SSH transport handles. Native process plugins run with their user's operating-system permissions; host API checks do not sandbox the executable's own filesystem or network access.

## Native Versus Tauri Plugins

| Area | Legacy Tauri WebView Plugin | Native Plugin |
|---|---|---|
| Runtime | ESM `main.js` loaded through dynamic import | General extensions use `process`, `wasm`, or `manifest-only`; specialized runtimes are listed above |
| UI | React components and CSS | Declarative native UI schema rendered by GPUI |
| Shared modules | `window.__OXIDE__` | Not available |
| Styling | CSS and theme variables | Host-owned native controls only |
| Host API | Frozen `PluginContext` object | JSON protocol calls with namespace/method/args |
| Legacy JS | Executable in Tauri | Shown as `legacy-js`, not executed |
| Security boundary | Tauri WebView and its command bridge | Runtime bridge, permission gates, scoped storage/secrets |

If a plugin has `main` but no native `runtime` block, Native classifies it as legacy JS. It can appear in Plugin Manager for migration, but it is not executed.

## Plugin Directory

Plugins live under the app configuration directory:

```text
<config-dir>/plugins/<plugin-id>/
  plugin.json
  bin/
    plugin-runtime
  assets/
  locales/
```

Use `oxideterm paths --json` to find the active configuration directory. The CLI can enable, disable, and inspect plugin state for headless workflows, but interactive install/update/uninstall work is owned by the desktop Plugin Manager.

## Minimal Manifest-Only Plugin

Manifest-only plugins are useful for static metadata, declared settings, AI tool metadata, and future package migration. They do not execute code.

```json
{
  "id": "com.example.audit",
  "name": "Audit Helper",
  "version": "0.1.0",
  "description": "Adds audit-related settings and tool metadata.",
  "author": "Example",
  "contributes": {
    "settings": [
      {
        "id": "scanDepth",
        "type": "number",
        "default": 3,
        "title": "Scan depth",
        "description": "Maximum audit depth."
      }
    ],
    "aiTools": [
      {
        "name": "audit_summarize",
        "description": "Summarize visible connection and terminal state.",
        "capabilities": ["state.list", "terminal.observe"],
        "risk": "read",
        "targetKinds": ["ssh-node", "terminal-session"]
      }
    ]
  }
}
```

Supported setting types are `string`, `number`, `boolean`, and `select`. A `select` setting must provide `options`, and option values must be strings or numbers.

## Background Material Packs

Background packs use the same installer and declare only
`contributes.backgrounds`, an array of package-relative media paths. For example:

```json
{
  "id": "com.example.backgrounds",
  "name": "Backgrounds",
  "version": "1.0.0",
  "engines": { "oxideterm": ">2.2.2" },
  "tags": ["backgrounds"],
  "contributes": { "backgrounds": ["assets/day.mp4", "assets/night.mp4"] }
}
```

Omit `runtime`, `main`, capabilities, and other contributions. Set the host range
in `engines.oxideterm` to exclude 2.2.2, which cannot install this pack
type. Installation copies media into `backgrounds` beside the active settings
file, including portable profiles, without changing either appearance's selection.
Reinstalling a version reuses its copies. New versions add separate media; uninstalling
keeps imported files for the user to manage in the appearance library.

## Editor Language Plugins

The host keeps 15 grammar entries built in: Bash, Zsh, Fish, PowerShell, JSON,
YAML, TOML, Markdown, Dockerfile, Make, CMake, Diff, Python, Lua, and SQL.
Another 24 grammar entries use language plugins: C, C++, C#, CSS, Common Lisp, Elixir, Go,
HTML, Java, JavaScript, Objective-C, Perl, PHP, R, Ruby, Rust, Scala, Swift,
TypeScript, TSX, Zig, Nginx, Terraform/HCL, and Protobuf. TypeScript and TSX are separate plugin packages.
Nginx uses dedicated filenames such as `nginx.conf` or `.nginx` extensions, not
generic `.conf` files. HCL handles `.tf`, `.tfvars`, and `.hcl`; JSON variants
remain JSON. Protobuf uses `.proto`.
The host resolves file types from built-in associations and language-package declarations.
From host 2.2.2, packages can declare `displayName`, `grammarName`, `extensions` and literal
`fileNames` for dynamic language IDs. Exact filenames take precedence; extension matching
uses the longest matching suffix, while existing built-in core-language associations remain
the default. Installed definitions precede compatible marketplace hints. When support is
missing or disabled, the editor keeps the document editable and offers a link to Plugin Manager. Installing or enabling
support loads the parser on demand; updates and disabling refresh open documents
without discarding their text or undo history. The existing `.h` fallback selects C++
when no applicable package declaration overrides it.

A language package declares `runtime.kind: "language"` and `contributes.language`.
It contains a Tree-sitter WebAssembly parser, highlight queries, their SHA-256
checksums, a host version range, and the upstream licenses. It does not receive the
general-purpose WASI plugin host API. The marketplace repository maintains the
[pinned build recipes and release workflow](https://github.com/AnalyseDeCircuit/oxideterm-plugins/blob/main/docs/language-plugins.en.md).
Each language has its own directory under `plugins/`, version, and release asset.
Language plugin files use Apache-2.0, with upstream licenses retained separately.
Packages require a host strictly newer than 2.2.0 with the language loader.

The dynamic declaration fields and bundled embedded grammars require host 2.2.2 or later;
declare that minimum in `engines.oxideterm` when using them. Older published language
packages retain their existing fallback associations.

`contributes.language.injections` can bundle up to eight embedded grammars inside the
parent package. Each entry declares its `id`, optional `grammarName`, parser, highlight
query and parent selector query, with SHA-256 checksums for all three files. The selector
must capture `injection.content`. Child parsing and highlighting stay within the selected
regions and retain the original document's byte coordinates across edits. Embedded grammars
do not register independent file associations or require separately installed child packages.
Each document owns its embedded parser state and cancellation.

See the [manifest types](../../../crates/plugin/oxideterm-plugin-manifest/src/manifest.rs),
[file matching](../../../crates/editor/oxideterm-gpui-editor/src/languages.rs), and
[verified grammar loader](../../../crates/editor/oxideterm-editor-syntax/src/plugin.rs).


## Process Runtime Plugin

A process plugin is an executable inside the plugin directory. The host starts it with stdin/stdout pipes and exchanges newline-delimited JSON protocol frames.

```json
{
  "id": "com.example.native-dashboard",
  "name": "Native Dashboard",
  "version": "0.1.0",
  "runtime": {
    "kind": "process",
    "entry": "./bin/native-dashboard"
  },
  "permissions": {
    "capabilities": [
      "connections.read",
      "legacy.invoke",
      "ui.write"
    ]
  },
  "contributes": {
    "tabs": [
      { "id": "dashboard", "title": "Dashboard", "icon": "LayoutDashboard" }
    ],
    "sidebarPanels": [
      { "id": "dashboard-panel", "title": "Dashboard", "icon": "Activity", "position": "bottom" }
    ],
    "activityBarItems": [
      { "id": "refresh", "title": "Refresh Dashboard", "icon": "RefreshCw", "command": "dashboard.refresh", "position": "top" }
    ],
    "terminalHooks": {
      "shortcuts": [
        { "key": "Ctrl+Shift+D", "command": "dashboard.refresh" }
      ]
    },
    "apiCommands": [
      "get_app_version"
    ]
  }
}
```

Rules:

- `runtime.entry` must be a relative path inside the plugin directory.
- The entry must exist for `process` and `wasm` runtimes.
- A process plugin implicitly requests `runtime.process.trusted`. The Plugin Manager includes that trust decision in the enable-time approval because the process runs without an OS sandbox.
- The process must not write arbitrary human logs to stdout. Stdout is the protocol channel.
- Use stderr for diagnostic text.
- Every protocol frame is a single JSON object followed by `\n`.

## Protocol Frames

The host wraps every request and response in an envelope. This example shortens the baseline allowlist:

```json
{
  "protocolVersion": 1,
  "requestId": "activate-1",
  "payload": {
    "requestId": "activate-1",
    "kind": {
      "type": "activate",
      "manifest": {
        "id": "com.example.runtime",
        "name": "Example Runtime",
        "version": "0.1.0"
      },
      "permissions": {
        "capabilities": [],
        "allowedHostApis": [
          "app.getVersion",
          "connections.getSummaries",
          "sessions.getSummary",
          "terminal.getMetadata"
        ]
      }
    },
    "timeoutMs": 3000
  }
}
```

The plugin responds with a matching `requestId`:

```json
{
  "protocolVersion": 1,
  "requestId": "activate-1",
  "payload": {
    "requestId": "activate-1",
    "result": {
      "status": "ok",
      "value": { "activated": true }
    }
  }
}
```

The host may send request kinds such as `activate`, `deactivate`, `dispatchCommand`, `sendEvent`, `callHostApi`, `health`, and `kill`. A plugin may emit outbound frames such as `runtimeReady`, `registerContribution`, `disposeContribution`, `callHostApi`, `emitEvent`, `reportProgress`, `log`, and `runtimeError`.

## Runtime Registrations

Runtime registrations let a running process/WASM plugin add host-owned contributions:

```json
{
  "protocolVersion": 1,
  "requestId": null,
  "payload": {
    "type": "registerContribution",
    "registration": {
      "registrationId": "cmd-refresh",
      "pluginId": "com.example.native-dashboard",
      "kind": "command",
      "metadata": {
        "id": "dashboard.refresh",
        "label": "Refresh Dashboard",
        "icon": "RefreshCw",
        "section": "Dashboard"
      }
    }
  }
}
```

Common registration kinds:

| Kind | Purpose |
|---|---|
| `command` | Add a command-palette action dispatched back to the plugin |
| `keybinding` | Add a keybinding after built-in shortcuts miss |
| `context-menu` | Add context menu items for declared targets |
| `status-bar` | Add a host-owned status item |
| `tab` | Register declarative UI for a declared tab |
| `sidebar-panel` | Register declarative UI for a declared panel |
| `activity-bar-item` | Register a standalone left activity-bar action declared by the manifest |
| `event-subscription` | Subscribe to host events |
| `terminal-input-interceptor` | Transform or suppress terminal input |
| `terminal-output-processor` | Process terminal output before parser input |
| `terminal-shortcut` | Attach terminal shortcut handling to a command |
| `progress` | Create a host-owned progress reporter |

A registration must use the same plugin id as the plugin that emitted it. Disposal is idempotent and host-owned.

## Connection providers

Process plugins can declare connection types in `contributes.connections`. They appear in
the existing New Connection dialog and Connection Manager, including search, editing,
deletion, batch selection and groups. Each opening creates an independent instance even
when it uses the same saved profile. This API requires OxideTerm 2.2.5 or later; exclude
older hosts in `engines.oxideterm` and request `ui.write`.

```json
{
  "connections": [{
    "id": "device",
    "title": "Device",
    "icon": "plug",
    "badge": "DEV",
    "supportsReconnect": true,
    "keepAliveInSidebar": true,
    "terminalEntry": "bin/terminal",
    "form": {
      "controls": [
        {"kind": "text", "id": "address", "label": "@address"},
        {"kind": "password", "id": "token", "label": "@token"}
      ],
      "translations": {"en": {"address": "Address", "token": "Token"}}
    }
  }]
}
```

Optional Active Session and workbench metadata fields:

- `badge`: short protocol chip shown in the Active Sessions sidebar (1–16 printable characters, e.g. `"PG"`, `"MySQL"`, `"MQTT"`).
- `category`: optional placement category for the New Connection protocol rail (for example `"database"`).
- `workbench`: `"declarative"` (default) or `"database"` (v2.7.0+) to mount OxideTerm's native Database Workbench instead of a custom declarative schema.
- `supportsSshTunnel` (default `false`): enables host-managed ephemeral SSH tunneling for `"database"` workbenches.
- `database`: optional database driver configuration `{ protocolVersion?: 1, defaultPort?: number, commandPrefix?: string }` used when `workbench: "database"`.
- `supportsReconnect` (default `true`): exposes quick reconnect actions in the sidebar and workbench header when disconnected or failed.
- `keepAliveInSidebar` (default `true`): closing a live workbench tab detaches the tab while keeping the session alive in Active Sessions (clicking reopens the tab; explicit Disconnect sends `connection.close`).

Supply the usual 16-locale dictionary in production (`de`, `en`, `es-ES`, `fr-FR`, `id`, `it`, `ja`, `ko`, `pl`, `pt-BR`, `ru`, `tr`, `uk`, `vi`, `zh-CN`, `zh-TW`). Forms reuse the native controls:
all host declarative Native UI controls except `textWorkbench`, `dataGrid` and `data-grid`—including `text`, `password`,
`number`, `searchBar`, `textarea`, `codeEditor`, `checkbox`, `switch`, `select` (with optional `optionsSource: "sshConnections"` to append the host's saved/active SSH connection catalog), `radioGroup`,
`segmentedControl`, `slider`, `collapsible`, `card`, `tabs`, `split`, `stack`, `row`, `columns`,
`grid`, `scroll`, `divider`, `alert`, and `markdown`. The host adds name and group fields. Section and field IDs cannot contain
`/`; `__profile` is a reserved host section. Values use `sectionId/controlId` keys,
with `root` for top-level controls. Numeric text fields submit their text representation.

Password fields require approved `credentials.raw.read`. The host saves their values in
its secret store, with references in the connection profile. Blank password edits preserve
saved values; “Clear saved credentials” removes them before applying newly entered ones.
Drafts are not sent to the plugin. Saved profiles remain available when a provider is
disabled or removed; their metadata can still be edited and deleted. Profiles are stored
in Connection Manager and included in the connections scope of cloud sync and in
`.oxide` selection, previews and conflict handling. Sync identifies a provider by
`plugin_id` and `type_id`; importing metadata does not require the provider to be installed.
Unknown configuration fields remain in storage and subsequent exports, but `connection.open`
receives only fields declared by the installed provider's form. Editing on an older provider
therefore does not erase newer settings. Password slots are also matched to the current form.

Credentials travel only when sensitive-credential sync is enabled or passwords are included
in an encrypted `.oxide` export. Archive import additionally requires opting into stored
credentials. Local secret-store references never travel; restored values receive new local
references. Missing providers keep the connection unavailable until a compatible provider is
installed and enabled. Both devices need a host version supporting plugin connections.

After activation the host dispatches `connection.open` with:

```json
{
  "instanceId": "host-generated-uuid",
  "profileId": "saved-profile-uuid",
  "typeId": "device",
  "config": {"root/address": "device.local"},
  "credentials": {"root/token": "user-provided-secret"}
}
```

Key all live resources by `instanceId`, not `profileId`. Reply with one of these values:

- `{"kind":"workbench","schema":{...},"status":"connected"}`: a validated declarative UI, displayed in a
  normal plugin page that can share a split with terminals. Optional `status` accepts
  `"connecting"`, `"authenticating"`, `"connected"` (default), or `"degraded"` so long handshakes can mount
  the workbench first and push readiness asynchronously. Its `ui.event.surfaceId` is
  the instance ID. Update it with a `tab` registration whose metadata contains
  `connectionId: instanceId` and `schema`; use a distinct registration ID per instance.
- Live sessions can push runtime updates via `pluginConnection.updateState` (requires `ui.write`, scoped strictly to instances owned by the calling plugin):
  ```json
  {
    "instanceId": "host-generated-uuid",
    "status": "connected",
    "summary": "pg 16 · prod_db · 14ms",
    "error": null,
    "busy": false,
    "hasUnsavedChanges": true,
    "parentNodeId": "optional-ssh-node-id"
  }
  ```
  Supported `status` values: `connecting`, `authenticating`, `connected`, `reconnecting`, `degraded`, `disconnected`, `failed`, `unavailable`.
  When `busy` or `hasUnsavedChanges` is `true`, application quit prompts before closing to protect active queries or uncommitted transactions.
  Setting `parentNodeId` acquires an independent SSH consumer lease on that node, nests the session under the parent SSH node in Active Sessions, and cascades disconnect if the parent SSH link drops.
- Active plugin sessions appear as first-class entries in the Active Sessions sidebar (icon, badge, status dot, summary, busy indicator, reconnect/disconnect/remove actions), support in-place reconnect reusing the same `instanceId`, and are projected into `sessions.getTree` / `sessions.getActiveNodes` for OxideSens AI and other plugins.
- `{"kind":"terminal","args":[...]}`: launch the declared `terminalEntry` directly in
  the host's native PTY. The executable must resolve inside the plugin package. Arguments
  retain their boundaries; the host does not fall back to a shell. Keep credentials out
  of arguments and environment variables; the provider should retain them for its helper.
- `{"kind":"sshTerminal","shell":"posix","nodeId":"...","argv":["program","arg"]}`:
  with approved `terminal.write`, open a terminal consumer on an already connected node.
  The host quotes each argument for the explicitly selected POSIX shell and rejects control
  characters that could edit or submit its command line. No second unmanaged SSH connection is created.

Disconnecting or closing the connection's page or terminal sends `connection.close` with
`{"instanceId":"..."}`. Make this command idempotent, including for unknown IDs and
cancelled opens. Stop the instance's sockets, subscriptions and workers before replying.
Switching pages does not disconnect. Moving or splitting a terminal preserves its owner.
The provider must answer lifecycle commands within five seconds. A transport timeout or
failed cleanup retires the provider process and its terminal consumers. Disabling or
updating a provider also stops its instances while retaining saved profiles. Late results
and view updates cannot reopen closed instances.

### Native Database Workbench (`workbench: "database"`)

Starting in OxideTerm v2.7.0, a process connection provider can opt into OxideTerm's native Database Workbench (`oxideterm-db-core` / `oxideterm-gpui-database`) instead of assembling its own declarative schema. Declare `workbench: "database"` (and optionally `supportsSshTunnel: true` and `database`) on the connection type:

```json
{
  "connections": [{
    "id": "postgres",
    "title": "PostgreSQL",
    "icon": "database",
    "badge": "PG",
    "category": "database",
    "workbench": "database",
    "supportsSshTunnel": true,
    "database": {
      "protocolVersion": 1,
      "defaultPort": 5432,
      "commandPrefix": "db"
    },
    "form": {
      "controls": [
        {"kind": "text", "id": "host", "label": "@host"},
        {"kind": "number", "id": "port", "label": "@port"},
        {"kind": "select", "id": "sshNodeId", "label": "@sshTunnel", "optionsSource": "sshConnections"},
        {"kind": "password", "id": "password", "label": "@password"}
      ]
    }
  }]
}
```

Setting `category: "database"` alone keeps legacy declarative behavior; only `workbench: "database"` opts into the native workbench.

- **Host-managed SSH tunnel:** When `supportsSshTunnel` is `true` and non-secret form fields provide `sshNodeId` (or `parentNodeId`), `host`, and `port` (falling back to `database.defaultPort`), the host opens an ephemeral SSH port-forwarding tunnel on that connected SSH node before calling `<prefix>.connect`. The connect payload includes `"tunnel": { "localHost": "127.0.0.1", "localPort": <port> }`, and the host automatically releases the tunnel lease when the session closes or fails to connect.
- **Credential zeroization:** The host passes non-secret fields and approved secret fields under `"fields"` in `<prefix>.connect` (`{ connectionTypeId, readOnly, tunnel?, fields }`), zeroizes the parameter buffer in memory on every exit path, and scrubs driver error messages returned by `<prefix>.connect` so echoed DSNs or passwords cannot leak into notifications or logs.
- **Driver command protocol (`<prefix>.*`, default `db`):** Every command after `connect` includes `"sessionId"` (60-second driver timeout; 5-second lifecycle timeout for `query.cancel` and `disconnect`):

| Command | Purpose |
|---|---|
| `<prefix>.connect` | Opens a driver session; returns `{ sessionId, capabilities, overview? }` where `capabilities` follows `DbCapabilities` (`engineId`, `engineName`, `readOnly`, `hasCatalogs`, `hasSchemas`, `lazySchemaTree`, `inlineEdit`, `insertRow`, `deleteRow`, `ddlEdit`, `sqlConsole`, `multiStatement`, `explain`, `cancelQuery`, `erDiagram`, `importExport`, `transactions`, `dialect`, `maintenanceActions`) |
| `<prefix>.schema.list` | Lists catalogs, schemas, tables, views, indexes, or triggers (`{ sessionId, parent }`) |
| `<prefix>.table.structure` | Returns columns, primary keys, foreign keys, indexes, and constraints (`{ sessionId, table }`) |
| `<prefix>.table.browse` | Returns a paged `DbResultSet` with typed `DbValue` cells (`{ sessionId, ...DbTableBrowseRequest }`) |
| `<prefix>.cell.read` | Fetches full content on demand for a `Deferred` large text/BLOB cell (`{ sessionId, table, identity, column, token }`) |
| `<prefix>.query.execute` | Executes SQL with a host-generated `requestId` (`{ sessionId, requestId, ...DbQueryRequest }`); only one query runs at a time per session |
| `<prefix>.query.cancel` | Cancels the active query by `requestId` (`{ sessionId, requestId }`) without queueing behind its execution |
| `<prefix>.rows.mutate` | Applies a transactional batch of inserts, updates, or deletes (`{ sessionId, ...DbMutationBatch }`) |
| `<prefix>.explain` | Returns structured query plan rows (`{ sessionId, sql }`) |
| `<prefix>.action.run` | Runs a capability-declared maintenance action (`{ sessionId, actionId, params }`) |
| `<prefix>.overview` | Returns key/value engine metrics for the Overview tab (`{ sessionId }`) |
| `<prefix>.disconnect` | Closes the session and releases driver connections (`{ sessionId }`) |

- **Typed values & `Deferred` cells:** Result cells use tagged `DbValue` objects (`null`, `bool`, `integer`, `real`, `decimal`, `text`, `json`, `temporal`, base64 `blob`, and `deferred`). Use `{"kind": "deferred", "value": {"bytes": 1048576, "blob": true, "preview": "...", "token": "..."}}` for oversized text or BLOB fields so grid paging stays fast and full values load only when inspected via `<prefix>.cell.read`.
- **Structured error codes:** Return a `DbError` (`{ code, message, line?, column? }`) using `AUTH_FAILED`, `CONNECTION_LOST`, `CANCELLED`, `READ_ONLY`, `CONFLICT`, `UNSUPPORTED`, `SYNTAX_ERROR`, or `INTERNAL`. Returning `{ "error": { ... } }` as the command value preserves `line` and `column` syntax coordinates for the SQL editor.

## Declarative Native UI

### Live updates and message workbenches

After activation, process plugins can write protocol frames to stdout without waiting for
a user action. Re-register a `tab` or `sidebar-panel` with the same `registrationId` to
update its view. The host continuously reads output and delivers bounded batches through
the same permission checks as initial registration. Coalesce incoming messages and submit
only a bounded visible dataset instead of replacing the entire view for every message.
Keep stdout exclusively for JSON Lines protocol frames.

Switching or closing an ordinary contributed tab does not stop the plugin process. The plugin owns its network
connections and should provide an explicit disconnect action. Disabling, uninstalling or
closing the workspace stops its runtime and output readers; updates from a retired instance
are discarded. These capabilities require OxideTerm 2.2.5 or later. Exclude older hosts in
`engines.oxideterm` when using them.

Tables and lists with `id`, `selectable: true` and `rowKey` support mouse selection and, when focused,
arrow keys, Home and End. `rowKey` names a field containing a unique, nonempty scalar identity
(string, number, or boolean) in every row. `value` can set the selected row identity. Selection
emits `ui.event` with `type: "change"` and the row identity as `value`. Existing tables and lists
remain read-only by default. Object list rows may supply `label`/`title`, `subtitle`/`description`,
`icon`, `badge`, and `tone` for rich native rows.

```json
{
  "kind": "table",
  "id": "messages",
  "selectable": true,
  "rowKey": "id",
  "columns": ["topic", "preview"],
  "rows": [{"id": "message-1", "topic": "devices/status", "preview": "ready"}]
}
```

Tables and lists with stable IDs preserve their scroll position across updates. With
`rowKey`, insertion, deletion and reordering preserve the first visible row's identity;
if that row disappears, the host uses a nearby valid position. Removing the selected row
clears selection. Keep the plugin, surface, section and control IDs stable to retain state.

Use `textarea` or `codeEditor` for multiline text and code (with `language` syntax highlighting, `lineNumbers`, and `size` / `height` sizing):

```json
{"kind": "codeEditor", "id": "body", "label": "@payload", "language": "json", "lineNumbers": true, "value": "{\n  \"ok\": true\n}"}
```

This uses the native editor's IME, selection, undo, clipboard and scrolling behavior.
Edits emit `ui.event` with `type: "input"` and the complete text as `value`. Unrelated view
updates preserve the draft; explicitly changing `value` replaces it. `disabled` prevents
editing. Closing the owning surface releases editor state. Labels and placeholders use
the plugin's existing 16-language translation dictionary.

Native plugins select OxideTerm components through a versioned schema. Set `kind: "form"` (default) for scrollable form/section layouts, or `kind: "workbench"` (v2.7.0+) for a full-height adaptive declarative workbench that fills the available tab canvas without an outer form wrapper. The
plugin supplies data and receives events; the host supplies the real shared
components, theme tokens, density, typography, focus, IME behavior,
accessibility semantics, and responsive layout. Plugin runtimes never receive
raw GPUI objects and cannot inject HTML, CSS, closures, or drawing code.

```json
{
  "protocolVersion": 1,
  "requestId": null,
  "payload": {
    "type": "registerContribution",
    "registration": {
      "registrationId": "tab-dashboard",
      "pluginId": "com.example.native-dashboard",
      "kind": "tab",
      "metadata": {
        "tabId": "dashboard",
        "schema": {
          "componentVersion": 1,
          "kind": "form",
          "title": "Dashboard",
          "sections": [
            {
              "id": "overview",
              "title": "Overview",
              "controls": [
                { "kind": "markdown", "text": "Native plugin UI is host-rendered." },
                { "kind": "keyValue", "label": "Status", "value": "Ready" },
                { "kind": "progress", "label": "Sync", "value": 42 },
                { "kind": "button", "id": "refresh", "label": "Refresh" }
              ]
            }
          ]
        }
      }
    }
  }
}
```

Supported control kinds:

| Kind | Notes |
|---|---|
| `stack`, `row`, `card`, `toolbar` | Layout components; render nested `children` using host layouts; `card` renders built-in titles/descriptions inside its surface (`variant`: `panel` \| `inset` \| `inspector`), and `row` / `toolbar` flex-size and bottom-align horizontal form fields. Controls also accept optional `width`, `maxWidth`, `flexGrow`, `align`, and `justify` sizing properties (v2.7.0+). |
| `columns`, `grid`, `scroll`, `split` | `columns` renders equal-width wrapping columns; `grid` (v2.7.0+) renders a responsive multi-column grid (`minColWidth`, `colSpan`, `gap`); `scroll` (v2.7.0+) wraps overflowing children (`direction`: `horizontal` \| `vertical` \| `both`); `split` renders horizontal or vertical asymmetric panes (`direction`, `sidebarWidth`, or `ratio`, plus `resizable: true` with `minSize` / `maxSize` in v2.7.0+, emitting `resize` with `{ size }`). |
| `collapsible`, `disclosure` | Collapsible group (`collapsed` initial state); emits `toggle` events and requires a stable `id` |
| `tabs` | Shared in-workbench tab bar; requires a stable `id`, emits `change`, and optionally switches matching `children` client-side |
| `actionRow` | Flexible first child with trailing actions aligned to the right; a leading button fills its slot |
| `text`, `password`, `number`, `searchBar`, `search-bar`, `textarea`, `codeEditor`, `code-editor` | Shared text, search, and code editor controls; require stable `id` values; `codeEditor`/`textarea` support `language`, `lineNumbers`, and `size`/`height` |
| `checkbox`, `switch`, `select` | Shared boolean and dropdown controls; require stable `id` values; `select` allows empty `options` (rendering disabled with a placeholder) and supports `optionsSource: "sshConnections"` in connection forms (v2.7.0+) |
| `radioGroup`, `radio-group`, `segmentedControl`, `segmented-control`, `slider` | Shared choice/range controls; require stable `id` values |
| `button`, `iconButton`, `icon-button` | Shared actions; actionable only with `id` and while enabled/not loading; icon buttons also require `icon` and `label` |
| `menuButton`, `menu-button`, `contextMenu`, `context-menu` | Declarative UI 2.0 (v2.7.0+) host-rendered dropdown and context menus; require stable `id` and `menuItems` (`id`, `label`, `icon?`, `shortcut?`, `tone?`, `disabled?`, `divider?`); `contextMenu` wraps its `children` target; emit `menuAction` / `contextAction` with `{ itemId }` (plus `rowKey` when attached to a table row) |
| `modal`, `drawer` | Declarative UI 2.0 (v2.7.0+) host-rendered overlays; require stable `id`, controlled via `open: true` (`drawer` also accepts `side: "left" \| "right"`, `width`, `maxWidth`); render nested `children` and emit `close` when dismissed |
| `chart` | Declarative UI 2.0 (v2.7.0+) native chart control (`variant`: `line` \| `bar` \| `sparkline`); requires `series` (`[{ label, tone?, values }]`) and accepts optional `categories`, `unit`, and `height` |
| `alert` | Semantic host notice with `tone`, optional icon, title, and description |
| `markdown` | Parsed using OxideTerm's Markdown renderer; background images and local-file links are disabled |
| `code`, `codeBlock`, `code-block` | Code block |
| `statusBadge`, `status-badge`, `badge` | Shared status pill with semantic tone/strength |
| `progress` | Shared progress display; values may be `0..1` or `0..100` |
| `table`, `list`, `tree` | Virtualized tables/lists (`size`/`height`, `columnDefs` width & alignment, rich list rows, selection) and native guide-rail trees (`nodes`, `change` selection, `toggle` expand/collapse events) |
| `dataGrid`, `data-grid` | Read-only result grid with typed cells, resizable columns, range copy and plugin-controlled sorting |
| `emptyState`, `empty-state` | Shared empty state with optional icon/description |
| `divider`, `spacer` | Shared separator and flexible layout spacer |
| `readout` | Compact read-only metric with optional `icon` and `tooltip` |
| `keyValue`, `key-value`, `keyValueRow`, `key-value-row` | Key/value row; renders as a compact inline metric inside `row` / `toolbar` |

Component events are delivered only to the plugin that owns the surface:

```json
{
  "name": "ui.event",
  "payload": {
    "type": "change",
    "componentKind": "select",
    "surfaceKind": "tab",
    "surfaceId": "dashboard",
    "sectionId": "overview",
    "controlId": "environment",
    "value": "production"
  }
}
```

Buttons emit `click`, text fields emit `input`, choice/switch/tab/range controls emit
`change`, `collapsible`/`tree` nodes emit `toggle`, `menuButton`/`contextMenu` items emit `menuAction`/`contextAction` with `{ itemId }`, `modal`/`drawer` overlays emit `close`, and `resizable` `split` panes emit `resize` with `{ size }`. Password drafts are zeroized by the host. Without an explicitly
approved `credentials.raw.read` capability, password events contain only
`{ "present": boolean, "redacted": true }`; raw text is sent only to the
owning plugin after that sensitive-content approval. Password controls cannot
declare an initial `value`, so a credential is never retained in a registered
schema.

To guard against runaway allocation or stack overflow without restricting
real workbenches, component version 1 accepts up to 32 nested levels, 4,096
controls, 512 children per container, 4,096 options per choice, 50,000 rows per
data control, and 256 table columns. Control IDs must be unique within their
root or section, and `root` is reserved as a section ID. Unknown versions,
variants, tones, sizes, gaps, or child placements are rejected during
registration. The complete encoded schema is limited to 16 MiB (matching the
process plugin output frame cap).

### Read-only result grids

Use `dataGrid` (alias `data-grid`) for query results. Give it a stable `id` so column widths
survive updates. These two rows demonstrate the object and array formats:

```json
{
  "kind": "dataGrid", "id": "balances", "height": 320,
  "placeholder": "No results", "showRowNumbers": true,
  "selectable": true, "rowKey": "id",
  "sortBy": "amount", "sortDir": "desc",
  "columnDefs": [
    {"key": "id", "label": "ID", "sortable": false},
    {"key": "amount", "label": "Amount", "dataType": "DECIMAL", "width": 200, "align": "right", "sortable": true}
  ],
  "rows": [
    {"id": 7, "amount": {"$type": "decimal", "value": "123456789012345.6700"}},
    [8, null]
  ]
}
```

Use `columns: ["id", "amount"]` for plain headers, or `columnDefs` for separate keys and labels.
Keys must be unique. Object rows use keys; arrays follow column order. Missing cells are null.
`label`, `placeholder` and column labels accept translation tokens; row data such as `"@email"`
stays literal. `dataType` labels the header without converting values. `align` accepts `left`,
`center` or `right`. Columns are sortable and row numbers are visible by default.

Plain JSON cells work directly. For exact digits, send strings inside typed cells such as
`{"$type":"bigint","value":"9223372036854775807"}` or the decimal above. Other tags include
`int`, `uint`, `float`, `bool`, `text`, `timestamp`, `date`, `time` and `json` (pass the JSON value itself).
`{"$type":"null"}` and JSON `null` differ from both `""` and `"NULL"`. For `binary` or `blob`,
the grid uses a nonempty `preview` first, then a size such as `{"$type":"blob","byteLength":1536}`
→ `[BLOB 1.5 KiB]`, then `value` or `[BLOB]`.

Handle these `ui.event` types in the owning plugin:

| `type` | `value` and behavior |
|---|---|
| `sort` | Header clicks request `{"column":"amount","direction":"asc"}`, then `desc`, then `{"column":null,"direction":null}`. Sort in the plugin and send the updated rows with `sortBy` and `sortDir` (`asc` by default). Omit both to clear sorting. |
| `activate` | Double-clicking a cell sends `{"row":0,"col":1,"column":"amount","kind":"decimal","value":"123456789012345.6700"}`. Indices start at zero. The inner `value` is the untruncated cell text or JSON `null`. |
| `select` | With `selectable: true`, moving to another row sets the control value and sends the row key (e.g. `7`), or the zero-based row index without `rowKey`. Keys must be unique nonempty strings, numbers or booleans. For arrays, `rowKey` names the corresponding column. |

## Host API Calls

### Native text workbench

WASM plugins may register a `textWorkbench` control with a stable `id`. Its `options`
are tools: `{ label, value: { command, group?, description?, parameterLabel?, parameterDefault? } }`. Tools sharing a `group` appear under one sidebar entry; their operations appear above the editors. The optional parameter
uses another native input. Selecting an unrelated parameter applies its declared default; switching operations with the same parameter label retains the current value. The control's `value` supplies translated labels for
`input`, `output`, `execute`, `working`, `copy`, `useInput`, `clear`, `limit`, `failed`,
`line`, `column` and its supported error codes. A schema can bundle
`translations: { "en": { key: text }, "zh-CN": { key: text }, ... }`; strings prefixed
with `@` resolve against that catalog, including the page header and tool options.
Ship all 16 host locales with matching keys. This capability requires a host newer than 2.2.0.

The host owns input and read-only result editors, selection, clipboard writes and
draft lifetime. Run snapshots the input and starts a fresh WASM instance, invoking
the selected command with `{ input, parameter }`. The response value is either
`{ output: string }` or `{ error: { code, line?, column? } }`. Error codes resolve
through the control's labels; unknown codes use the generic `failed` label.
Input is limited to 256 KiB, parameter to 4 KiB, output to
2 MiB, and execution to five seconds. Failed executions keep both drafts. Input is
not sent in UI registration/events, saved in settings, or dispatched to a terminal.
Closing the tab drops editors and cancels result delivery; an executing WASM call
is bounded by its timeout. This isolated instance has no host-call resolver,
preopened directories or network permissions.

A runtime `contextMenu` contribution with `target: "terminal"` may declare an item
with `{ label, tabId, controlId }`. The host captures the selected text when clicked
and opens that plugin's declared text workbench. Later pane focus or output changes
cannot change the captured input. `@` menu labels use the target tab's translations.

### File preview providers

Process plugins can provide paginated document previews through the existing
file preview window. They do not need a tab or sidebar contribution:

```json
{
  "contributes": {
    "filePreviews": [{"mimeTypes": ["application/pdf"], "command": "preview.render"}]
  }
}
```

The host selects an enabled, compatible and approved provider by exact MIME type.
Local files and SFTP PDF, SQLite, certificate and binary downloads use the document asset path; the initial size
limit is 10 MiB. Other built-in preview types retain their existing renderers.
Each render uses a dedicated process instance and the ordinary `activate` and
`dispatchCommand` protocol. The command receives `{ path, page, width }`, where
`page` is zero-based and `width` is a requested bitmap width from 256 to 2048 pixels.
PDF providers return `{ pageCount, page, png }` with a base64 PNG. The host bounds the decoded
image to 8 million pixels and displays it through GPUI. Do not emit UI registrations
or host calls from a preview renderer; this instance only returns a rendered page.

SQLite preview note (v2.7.0+): starting in OxideTerm v2.7.0, local, SFTP, and Remote IDE previews for `.sqlite`, `.sqlite3`, and header-verified `.db` / `.db3` files open directly in OxideTerm's built-in read-only SQLite workbench (reusing SFTP's secure `SnapshotDir` and pre/post-transfer WAL/journal consistency checks), superseding the official `SQLite Preview` plugin (capped to `<2.7.0`). For compatibility with older hosts, external SQLite providers register `application/vnd.sqlite3` (and optionally `application/x-sqlite3`).
Requests also include `table: string | null` and `snapshot: boolean`. The latter is
true only for host-owned temporary downloads; SQLite opens these immutable copies
without creating WAL/SHM sidecars. Local files use ordinary read-only SQLite access.
Responses use `{ kind: "table", tables: string[], selectedTable: string | null,
columns: string[], rows: (string | null)[][], rowCount, page, pageCount }`.
Pages contain 50 rows except the last; empty tables/databases have one empty page.
The host validates table selection, row shape and bounds before rendering its
native table. Limits are 256 table names, 64 columns and 4 MiB of cell text per page.
Remote SQLite files with nonempty WAL/rollback journals or detected changes during
download are rejected; use a complete backup made after writes stopped.

Certificate providers register `application/pkix-cert`; binary inspectors register
`application/x-oxideterm-binary`. Extensions and file headers select these routes
before text preview. Inspection responses contain `{ kind, index, objects, fields }`,
where `index` echoes the requested `page`, `objects` lists up to 64 certificates or
architecture slices, and `fields` contains `{ key, value }` pairs using the host's
localized field keys. Certificate responses use `kind: "certificate"`, add `details`,
and require Unix-second `notBefore` and `notAfter`. Return only public certificate
fields; mixed PEM private-key blocks must never appear in the response. The host
labels validity dates separately from trust, chain, signature and revocation checks.

Binary responses use `kind: "binary"`, add whole-file `size` and up to 1024 `sections`
with `{ name, address, offset, size }`. File offsets are relative to the whole source,
including universal Mach-O files; `null` denotes sections without file-backed bytes.
The host rejects out-of-file ranges and uses its existing hex formatter and read-only
editor for 512-byte pages and offset jumps. Plugins only interpret the file and do
not edit it, disassemble it or register additional views.

The preview owns cancellation and the source-file lease. Closing it aborts the
render process and pending SFTP preview download; dropping the final lease removes
remote temporary files. It does not disconnect the shared SSH node. Process trust
is still required: this is crash isolation, not a filesystem sandbox. Disable or
uninstall removes the provider from selection and cancels its open preview.

This capability is new after 2.2.0. Release manifests must exclude older hosts;
local development variants must not weaken the published compatibility range.

Runtime plugins call host APIs by namespace, method, and JSON args:

```json
{
  "protocolVersion": 1,
  "requestId": null,
  "payload": {
    "type": "callHostApi",
    "requestId": "host-1",
    "namespace": "connections",
    "method": "getAll",
    "args": {}
  }
}
```

The host rejects calls that are not in the effective plugin permission set. Direct host APIs are derived from approved capabilities and do not need to be repeated in `contributes.apiCommands`. That list is only the second allowlist for commands sent through the legacy `api.invoke` adapter.

Common namespaces include:

| Namespace | Typical use |
|---|---|
| `connections` | Read and control saved/live connection lifecycle |
| `sessions` | Read node tree and active node state |
| `terminal` | Observe buffers or send approved input |
| `sftp` | List/read/write remote files through node-owned SFTP |
| `scp` | Transfer files through node-owned legacy SCP when SFTP is unavailable |
| `forward` | List/create/stop forwards |
| `sshStream` | Open, read, write, and close controlled direct-TCP streams through an existing SSH node (v2.7.0+) |
| `transfers` | Observe transfer state |
| `profiler` | Read node metrics |
| `hostTools` | Read cached host state, capture typed datasets, and run validated actions |
| `eventLog` | Read app event log |
| `notifications` | Read or manage notification-center entries |
| `quickCommands` | Read, manage, or execute saved quick commands |
| `cloudSync` | Read safe sync status/history and control sync operations |
| `theme` | Read full effective tokens and select an installed theme |
| `ide` | Observe and edit the active IDE project |
| `ai` | Read sanitized AI data and control conversations/generation |
| `app` | Theme, platform, version, settings snapshots |
| `settings` | Plugin and syncable settings |
| `storage` | Plugin-scoped JSON KV |
| `sync` | `.oxide`, saved connections, plugin settings, sync metadata |
| `secrets` | Plugin-scoped secret storage |
| `ui` | Toasts, confirm dialogs, layout, progress |

This table describes implemented namespaces. Call baseline `app.getApiCatalog` to discover the exact direct APIs supported by the running host, including each API's access tier, required capability, and introduction version. The catalog is authoritative for version and capability negotiation.

## Permissions And Capabilities

Declare sensitive reads and side effects in the top-level manifest field:

```json
{
  "permissions": {
    "capabilities": ["terminal.content.read", "terminal.write"]
  }
}
```

An empty or omitted `permissions.capabilities` does not produce an empty plugin. Every runtime plugin receives useful baseline, redacted calls, including `connections.getSummaries`, `sessions.getSummary`, `terminal.getMetadata`, `ai.getCatalog`, `ide.getSummary`, and `app.getApiCatalog`. Baseline metadata excludes raw terminal text, file contents, AI conversation text, credentials, and mutating operations.

Current capability names are:

| Capability | Meaning |
|---|---|
| `filesystem.read` | Read file metadata/content through approved host APIs |
| `filesystem.write` | Mutate files through approved host APIs |
| `filesystem.delete` | Delete files or directory trees through approved host APIs |
| `network.forward.read` | Read saved and active forwarding rules |
| `network.forward` | Create or manage forwarding/network bridge behavior |
| `network.ssh.stream` | Open and transfer bytes over controlled direct-TCP streams through an existing SSH node (`sshStream.*`, v2.7.0+) |
| `app.settings.read` | Read host settings categories |
| `app.sync.refresh` | Refresh host state after external synchronization |
| `connections.read` | Read full saved-connection and endpoint projections |
| `connections.control` | Connect, reconnect, or explicitly disconnect existing product-owned nodes |
| `sessions.read` | Read full session trees, active-node projections, and event logs |
| `terminal.content.read` | Read terminal targets, selection, scrollback, or search results |
| `terminal.write` | Write terminal input, clear a buffer, or open a Telnet transport |
| `ble.read` | Read GATT characteristics and subscribe to BLE notifications on BLE terminal sessions |
| `ble.write` | Write GATT characteristics on BLE terminal sessions |
| `credentials.raw.read` | Return raw plugin-scoped secret values |
| `credentials.manage` | Store, test, or delete plugin-scoped secrets through the host broker |
| `network.http` | Permit HTTP/HTTPS through the legacy request adapter |
| `sync.read` | Read/export synchronization data |
| `sync.write` | Refresh, apply, or import synchronization data |
| `transfers.read` | Read and subscribe to transfer state |
| `ide.read` | Read full IDE project and open-file projections |
| `ide.write` | Open, edit, save, close, or refresh files in an existing IDE project |
| `ai.content.read` | Read AI conversations and message content |
| `ai.write` | Create/select/delete conversations, send text, or cancel generation |
| `host_tools.read` | Read cached host state or capture typed Host Tools datasets |
| `host_tools.write` | Run validated non-destructive process/container/service/tmux/task actions |
| `host_tools.destructive` | Terminate processes or kill tmux resources |
| `host_tools.custom.execute` | Run a static custom monitor command declared by this plugin |
| `notifications.read` | Read notification title/body/scope projections |
| `notifications.manage` | Mark, remove, clear, or change do-not-disturb state |
| `quick_commands.read` | Read complete saved quick-command definitions |
| `quick_commands.manage` | Create, update, or remove quick commands |
| `quick_commands.execute` | Execute a saved quick command through normal risk confirmation |
| `theme.write` | Select an installed built-in or custom theme |
| `cloud_sync.read` | Read sanitized Cloud Sync history |
| `cloud_sync.control` | Check, upload, preview pull, or configure automatic upload |
| `cloud_sync.apply` | Apply the currently reviewed remote preview |
| `legacy.invoke` | Call the compatibility `api.invoke` adapter |
| `events.emit` | Emit a plugin-scoped custom event |
| `plugin.settings.write` | Change plugin settings or plugin-scoped storage |
| `ui.write` | Register/open plugin UI and show host UI effects |
| `runtime.process.trusted` | Trust an unsandboxed process runtime; added implicitly for process plugins |

The Plugin Manager presents all requested sensitive capabilities together when a plugin is enabled. Activation waits for approval, then the runtime receives the effective permission set in the `activate` request. Treat that request as the source of truth. A version-only update does not prompt again and does not expand access. Adding a capability or changing the runtime boundary requires a new review; removing capabilities narrows access without another prompt.

Process plugins deserve special care: `runtime.process.trusted` is implicit and cannot be removed from their approval. The process is not confined by an OxideTerm OS sandbox, so its executable can exercise the operating-system access of the current user independently of Host API gates. Install and approve process plugins only from trusted publishers. WASM and process plugins must not be described as having the same security boundary.

HTTP requests currently use the compatibility adapter. A plugin must request both `legacy.invoke` and `network.http`, and must list `plugin_http_request` in `contributes.apiCommands` before calling `api.invoke` with that command.

AI tool metadata can also declare semantic capabilities such as `terminal.observe`, `terminal.send`, `state.list`, `settings.read`, `settings.write`, and `plugin.invoke`. Those declarations describe tool behavior for the host and model-facing surfaces; they do not bypass runtime permission checks.

## Settings, Storage, And Secrets

Use the smallest storage boundary that fits the data:

| Data | Boundary | Notes |
|---|---|---|
| User-visible plugin option | `contributes.settings` and `settings.*` | Typed values; safe for export/import when not secret |
| Plugin internal cache | `storage.*` | Plugin-scoped JSON KV with size limits |
| Token/password/key | `secrets.*` | OS keychain-backed plugin-scoped storage; raw reads require `credentials.raw.read`, while set/has/delete require `credentials.manage` |
| Cross-machine plugin preferences | plugin settings import/export or `.oxide` | Do not include raw secrets unless the encrypted portable flow explicitly supports them |

Never put credentials in plugin ids, names, labels, logs, AI prompts, event payloads, or support bundles.

## Terminal, SFTP, Forwarding, IDE, And AI

Native plugins should target stable node ids where possible:

- Use node/session snapshots rather than terminal tab assumptions.
- Terminal input hooks must fail open on error or timeout.
- SFTP mutating calls require file-write capability and an online node.
- SCP calls share the node-owned SSH connection. They support live pause/cancel, but a failed or disconnected SCP transfer restarts from byte zero.
- Forward calls require network-forward capability and should handle suspended nodes.
- IDE APIs expose project/open-file metadata, not arbitrary editor internals.
- AI APIs expose sanitized metadata and avoid tool message content.

Destructive actions should be represented as host-visible commands or AI tools with clear risk metadata.

## Packaging And Installation

Use this package shape:

```text
com.example.native-dashboard/
  plugin.json
  bin/
    native-dashboard
  README.md
  LICENSE
```

Package rules:

- The plugin root or a single nested plugin directory must contain `plugin.json`.
- Archive entries must not escape the plugin directory.
- Keep packages below the host package size and entry-count limits.
- Prefer one plugin id per package.
- Use semantic versions so update checks can compare releases.
- Declare the supported host range in `engines.oxideterm`, for example `>=2.3.0, <3.0.0`, based on actual compatibility testing.
- Keep runtime binaries platform-specific unless the entry is portable.

The marketplace retains each release's host range and platform packages, and selects the
highest compatible version. Newer incompatible releases display their requirements without
replacing the installed plugin. Installation and startup both check the manifest range,
including after app upgrades and downgrades. Incompatible plugins keep their files and settings
but do not load. The official catalog is refreshed before startup activation and cached for
offline use. Recorded compatibility corrections take precedence without changing package files.
Unlisted older packages without a declared range remain permitted; older app builds
do not gain these checks retroactively. See the
[publishing guide](https://github.com/AnalyseDeCircuit/oxideterm-plugins/blob/main/docs/PUBLISHING.en.md)
for the catalog format and release workflow.

If the host range contains only stable versions, a prerelease is checked using its
`major.minor.patch` version. For example, `2.3.4-beta.1` satisfies `>2.2.0` but not
`<2.3.4`. A range that explicitly names a prerelease uses the full version and
standard SemVer prerelease matching rules.

During development:

1. Copy the plugin directory into `<config-dir>/plugins/`.
2. Open the desktop Plugin Manager.
3. Enable or reload the plugin.
4. Inspect state, errors, and permissions.
5. Use CLI only for headless state/settings checks:

```sh
oxideterm plugins list --json
oxideterm plugins enable com.example.native-dashboard --dry-run --json
oxideterm plugins settings export --json
```

## Interface Reference

### Manifest Interfaces

```ts
interface NativePluginManifest {
  id: string;
  name: string;
  version: string;
  description?: string;
  author?: string;
  main?: string; // Tauri legacy JS entry; visible but not executed by Native.
  engines?: { oxideterm?: string };
  manifestVersion?: number;
  format?: string;
  assets?: string;
  styles?: string[];
  sharedDependencies?: Record<string, string>;
  repository?: string;
  checksum?: string;
  contributes?: NativePluginContributes;
  locales?: string;
  runtime?: NativePluginRuntime;
  permissions?: NativePluginPermissions;
}

interface NativePluginPermissions {
  capabilities?: string[];
}

interface NativePluginRuntime {
  kind: 'wasm' | 'process' | 'manifest-only' | 'language' | 'acp' | 'remote-desktop' | 'terminal-transport' | 'helper';
  entry: string;
}

interface NativePluginContributes {
  backgrounds?: string[];
  language?: {
    id: string;
    displayName?: string;
    grammarName?: string;
    extensions?: string[];
    fileNames?: string[];
    highlights: string;
    parserSha256: string;
    highlightsSha256: string;
    injections?: Array<{
      id: string;
      grammarName?: string;
      parser: string;
      highlights: string;
      query: string;
      parserSha256: string;
      highlightsSha256: string;
      querySha256: string;
    }>;
  };
  tabs?: NativePluginTabDef[];
  sidebarPanels?: NativePluginSidebarDef[];
  activityBarItems?: NativePluginActivityBarItemDef[];
  connections?: NativePluginConnectionDef[];
  settings?: NativePluginSettingDef[];
  terminalHooks?: NativePluginTerminalHooksDef;
  terminalTransports?: string[];
  connectionHooks?: Array<'onConnect' | 'onDisconnect' | 'onReconnect' | 'onLinkDown'>;
  aiTools?: NativePluginAiToolDef[];
  apiCommands?: string[];
  hostMonitors?: NativePluginHostMonitorDef[];
}

interface NativePluginConnectionDef {
  id: string;
  title: string;
  icon: string;
  badge?: string;
  category?: string;
  workbench?: 'declarative' | 'database';
  supportsSshTunnel?: boolean;
  database?: {
    protocolVersion?: number;
    defaultPort?: number;
    commandPrefix?: string;
  };
  supportsReconnect?: boolean;
  keepAliveInSidebar?: boolean;
  form: NativePluginDeclarativeUiSchema;
  terminalEntry?: string;
}

interface NativePluginHostMonitorDef {
  id: string;
  title: string;
  description?: string;
  commands: Partial<Record<'linux' | 'macos' | 'bsd' | 'windows' | 'default', string>>;
  output?: {
    format?: 'json' | 'jsonLines' | 'tsv' | 'textLines';
    columns?: string[]; // Required only for tsv.
    maxRows?: number; // Default 1,000; maximum 2,000.
  };
  timeoutSeconds?: number; // Default 10; range 1-30.
  maxOutputBytes?: number; // Default 262,144; range 1 KiB-1 MiB.
}

interface NativePluginTabDef {
  id: string;
  title: string;
  icon: string;
}

interface NativePluginSidebarDef {
  id: string;
  title: string;
  icon: string;
  position?: 'top' | 'bottom';
}

interface NativePluginActivityBarItemDef {
  id: string;
  title: string;
  icon: string;
  command: string;
  position?: 'top' | 'bottom';
}

interface NativePluginSettingDef {
  id: string;
  type: 'string' | 'number' | 'boolean' | 'select';
  default: unknown;
  title: string;
  description?: string;
  options?: Array<{ label: string; value: string | number }>;
}

interface NativePluginTerminalHooksDef {
  inputInterceptor?: boolean;
  outputProcessor?: boolean;
  shortcuts?: Array<{ key: string; command: string }>;
}

interface NativePluginAiToolDef {
  name: string;
  description: string;
  parameters?: unknown;
  capabilities?: string[];
  risk?: 'read' | 'write-file' | 'execute-command' | 'interactive-input' | 'destructive' | 'network-expose' | 'settings-change' | 'credential-sensitive';
  targetKinds?: Array<'local-shell' | 'ssh-node' | 'terminal-session' | 'sftp-session' | 'ide-workspace' | 'app-tab' | 'mcp-server' | 'rag-index'>;
  resultSchema?: unknown;
}
```

Validation rules:

- `id`, `name`, `version`, contribution ids, titles, and icons must be non-empty text.
- Activity-bar item commands must be non-empty, item ids must be unique within the plugin, and `position` accepts only `top` or `bottom`.
- Tab, sidebar-panel, and activity-bar-item icons resolve against OxideTerm's bundled Lucide icons. Matching ignores ASCII case, hyphens, and underscores; unsupported names fall back to `Puzzle`.
- Relative paths must stay inside the plugin directory.
- `terminalTransports` currently accepts `telnet`.
- `apiCommands` entries are compatibility-adapter commands such as `get_app_version` or `plugin_http_request`; direct host APIs are not listed there.
- Omit `runtime` for a manifest-only plugin; an empty runtime entry is invalid.
- Legacy `main` without `runtime` produces `legacy-js` state and is not executed.

### Protocol Interfaces

```ts
interface PluginProtocolEnvelope<T> {
  protocolVersion: 1;
  requestId?: string | null;
  payload: T;
}

interface PluginRequest {
  requestId: string;
  kind:
    | { type: 'activate'; manifest: NativePluginManifest; permissions: PluginPermissionSet }
    | { type: 'deactivate' }
    | { type: 'callHostApi'; namespace: string; method: string; args?: unknown }
    | { type: 'dispatchCommand'; command: string; args?: unknown }
    | { type: 'sendEvent'; event: PluginEvent }
    | { type: 'cancelRequest'; requestId: string }
    | { type: 'health' }
    | { type: 'kill' };
  timeoutMs?: number;
}

interface PluginResponse {
  requestId: string;
  result:
    | { status: 'ok'; value: unknown }
    | { status: 'error'; error: PluginError };
}

interface PluginError {
  kind: string;
  code: string;
  message: string;
}

interface PluginPermissionSet {
  capabilities: string[];
  allowedHostApis: string[];
}

interface PluginEvent {
  name: string;
  payload?: unknown;
}
```

### Outbound Message Interfaces

```ts
type PluginOutboundMessage =
  | { type: 'registerContribution'; registration: PluginRegistration }
  | { type: 'disposeContribution'; registrationId: string }
  | { type: 'log'; level: 'debug' | 'info' | 'warn' | 'error'; message: string }
  | { type: 'reportProgress'; registrationId: string; value: unknown }
  | { type: 'runtimeReady' }
  | { type: 'runtimeError'; error: PluginError }
  | { type: 'emitEvent'; event: PluginEvent }
  | { type: 'callHostApi'; requestId: string; namespace: string; method: string; args?: unknown };

interface PluginRegistration {
  registrationId: string;
  pluginId: string;
  kind:
    | 'command'
    | 'keybinding'
    | 'context-menu'
    | 'status-bar'
    | 'tab'
    | 'sidebar-panel'
    | 'activity-bar-item'
    | 'terminal-input-interceptor'
    | 'terminal-output-processor'
    | 'terminal-shortcut'
    | 'event-subscription'
    | 'progress';
  metadata?: unknown;
}
```

### Registration Metadata

| Registration kind | Required metadata | Optional metadata |
|---|---|---|
| `command` | `id` or `command`, `label` | `icon`, `shortcut`, `section` |
| `keybinding` | `keybinding` or `key`, `command`, `label` | `when` |
| `context-menu` | `target`, `items` | target-specific item metadata |
| `status-bar` | `text` | `alignment`, `icon`, `tooltip` |
| `tab` | `tabId`, `schema` | `title` in schema |
| `sidebar-panel` | `panelId`, `schema` | `position`, `title` in schema |
| `activity-bar-item` | `itemId` | none; title, icon, position, and command come from the manifest |
| `event-subscription` | `event` or `namespace` + `method` | `nodeId` filter for some event families |
| `terminal-input-interceptor` | `command` or `id` | none |
| `terminal-output-processor` | `command` or `id` | none |
| `terminal-shortcut` | `command` or `id` | uses declared shortcut key from manifest |
| `progress` | `id` or generated id | `title`, `message` |

### Declarative UI Interfaces

```ts
interface NativePluginDeclarativeUiSchema {
  translations?: Record<string, Record<string, string>>;
  componentVersion?: 1;
  kind?: 'form' | 'workbench';
  title?: string;
  description?: string;
  sections?: NativePluginDeclarativeUiSection[];
  controls?: NativePluginDeclarativeUiControl[];
}

interface NativePluginDeclarativeUiSection {
  id: string;
  title?: string;
  description?: string;
  controls?: NativePluginDeclarativeUiControl[];
}

interface NativePluginDeclarativeUiControl {
  kind:
    | 'text'
    | 'textarea'
    | 'codeEditor'
    | 'code-editor'
    | 'searchBar'
    | 'search-bar'
    | 'textWorkbench'
    | 'password'
    | 'number'
    | 'checkbox'
    | 'switch'
    | 'select'
    | 'radioGroup'
    | 'radio-group'
    | 'slider'
    | 'segmentedControl'
    | 'segmented-control'
    | 'tabs'
    | 'button'
    | 'iconButton'
    | 'icon-button'
    | 'menuButton'
    | 'menu-button'
    | 'contextMenu'
    | 'context-menu'
    | 'modal'
    | 'drawer'
    | 'stack'
    | 'row'
    | 'columns'
    | 'grid'
    | 'scroll'
    | 'split'
    | 'actionRow'
    | 'card'
    | 'collapsible'
    | 'disclosure'
    | 'toolbar'
    | 'alert'
    | 'markdown'
    | 'code'
    | 'codeBlock'
    | 'code-block'
    | 'statusBadge'
    | 'status-badge'
    | 'badge'
    | 'progress'
    | 'chart'
    | 'table'
    | 'dataGrid'
    | 'data-grid'
    | 'list'
    | 'tree'
    | 'emptyState'
    | 'empty-state'
    | 'divider'
    | 'spacer'
    | 'readout'
    | 'keyValue'
    | 'key-value'
    | 'keyValueRow'
    | 'key-value-row';
  id?: string;
  label?: string;
  description?: string;
  placeholder?: string;
  icon?: string;
  tooltip?: string;
  variant?: 'default' | 'primary' | 'secondary' | 'outline' | 'ghost' | 'destructive' | 'danger' | 'link' | 'panel' | 'inset' | 'inspector' | 'line' | 'bar' | 'sparkline';
  tone?: 'neutral' | 'accent' | 'success' | 'warning' | 'error' | 'info';
  size?: 'small' | 'compact' | 'default' | 'large' | 'fill' | 'icon';
  gap?: 'none' | 'compact' | 'normal' | 'spacious';
  value?: unknown;
  text?: string;
  language?: string;
  options?: Array<{ label: string; value: unknown }>;
  optionsSource?: 'sshConnections';
  rows?: unknown[];
  nodes?: Array<{
    id: string;
    label?: string;
    title?: string;
    icon?: string;
    badge?: string | number;
    expandable?: boolean;
    expanded?: boolean;
    children?: unknown[];
  }>;
  rowKey?: string;
  selectable?: boolean;
  columns?: string[];
  columnDefs?: Array<{
    key: string;
    label: string;
    style?: 'primary' | 'meta' | 'mono' | 'narrow' | 'badge';
    width?: number;
    align?: 'left' | 'center' | 'right';
    dataType?: string;
    sortable?: boolean;
  }>;
  sortBy?: string;
  sortDir?: 'asc' | 'desc';
  showRowNumbers?: boolean;
  children?: NativePluginDeclarativeUiControl[];
  direction?: 'horizontal' | 'vertical' | 'both';
  ratio?: number;
  sidebarWidth?: number;
  height?: number;
  width?: number;
  maxWidth?: number;
  flexGrow?: number;
  align?: string;
  justify?: string;
  resizable?: boolean;
  minSize?: number;
  maxSize?: number;
  minColWidth?: number;
  colSpan?: number;
  open?: boolean;
  side?: 'left' | 'right';
  menuItems?: Array<{
    id: string;
    label: string;
    icon?: string;
    shortcut?: string;
    tone?: string;
    disabled?: boolean;
    divider?: boolean;
  }>;
  series?: Array<{
    label: string;
    tone?: string;
    values: number[];
  }>;
  categories?: string[];
  unit?: string;
  lineNumbers?: boolean;
  collapsed?: boolean;
  min?: number;
  max?: number;
  step?: number;
  indeterminate?: boolean;
  strong?: boolean;
  disabled?: boolean;
  loading?: boolean;
}
```

Interactive controls require a stable `id`: `text`, `textarea`, `codeEditor`,
`searchBar`, `password`, `number`, `checkbox`, `switch`, `select`, radio groups,
segmented controls, `tabs`, `collapsible`, `disclosure`, `tree`, `dataGrid`/`data-grid`, sliders, buttons, icon
buttons, `menuButton`/`menu-button`, `contextMenu`/`context-menu`, `modal`, and `drawer`. Use `collapsed` (not `expanded`, which is only for `tree` nodes) to control the initial state of `collapsible`/`disclosure` containers. Buttons are actionable only while `disabled` and `loading` are
both false. `componentVersion` defaults to `1` for compatibility, but plugins
should declare it explicitly so future component changes can be negotiated.

## Host API Reference

Choose the narrowest operation needed. A dashboard showing counts does not need the underlying records.

| Host call | Grant | Effect |
|---|---|---|
| `app.getSettingsSummary` | Baseline read | Returns only allowlisted settings. |
| `eventLog.getSummary` | Baseline read | Returns counts without event contents or sources. |
| `forward.getSummary` / `transfers.getSummary` | Baseline read | Rule or transfer-state counts; no endpoints, file paths or error details. |
| `ui.notify` | `ui.write` | Displays a notice without sending input to a session. |
| `terminal.writeLocal` | `terminal.write` | Displays `text` in the specified `terminalId`, or the active terminal if omitted. Nothing is sent to the transport or session log. |
| `toolbar.reportActionState` | `ui.write` | Reports the resolved `stateId` for an `actionId` and numeric `paneId`. |

The [host API catalog](../../../crates/plugin/oxideterm-plugin-host-api/src/catalog.rs) lists the access tier and capability for each direct call.

All host APIs use:

```ts
interface HostCall {
  requestId: string;
  namespace: string;
  method: string;
  args?: unknown;
}
```

Calls must be allowed by `allowedHostApis`. Exact names and namespace wildcards are supported, for example `connections.getAll` and `connections.*`.

`api.invoke` requires `legacy.invoke` and has an additional allowlist: `args.command` must also appear in `contributes.apiCommands`. The `plugin_http_request` command additionally requires `network.http`.

| `api.invoke` command | Native adapter |
|---|---|
| `ssh_get_pool_stats` | SSH pool statistics |
| `list_connections` | Saved/known connection snapshots |
| `get_app_version` | Application version |
| `get_system_info` | Platform, architecture, OS, and family |
| `sftp_cancel_transfer` | Cancel transfer by `transferId` |
| `sftp_pause_transfer` | Pause transfer by `transferId` |
| `sftp_resume_transfer` | Resume transfer by `transferId` |
| `sftp_transfer_stats` | Transfer queue statistics |
| `node_sftp_init` | `sftp.init` adapter |
| `node_sftp_list_dir` | `sftp.listDir` adapter |
| `node_sftp_stat` | `sftp.stat` adapter |
| `node_sftp_preview` | `sftp.preview` adapter |
| `node_sftp_write` | `sftp.write` adapter |
| `node_sftp_download` | `sftp.download` adapter |
| `node_sftp_upload` | `sftp.upload` adapter |
| `node_sftp_mkdir` | `sftp.mkdir` adapter |
| `node_sftp_delete` | `sftp.delete` adapter |
| `node_sftp_delete_recursive` | `sftp.deleteRecursive` adapter |
| `node_sftp_rename` | `sftp.rename` adapter |
| `node_sftp_download_dir` | `sftp.downloadDir` adapter |
| `node_sftp_upload_dir` | `sftp.uploadDir` adapter |
| `node_sftp_tar_probe` | `sftp.tarProbe` adapter |
| `node_sftp_tar_upload` | `sftp.tarUpload` adapter |
| `node_sftp_tar_download` | `sftp.tarDownload` adapter |
| `node_scp_probe` | `scp.capabilities` adapter |
| `node_scp_download` | `scp.download` adapter |
| `node_scp_upload` | `scp.upload` adapter |
| `node_scp_download_dir` | `scp.downloadDirectory` adapter |
| `node_scp_upload_dir` | `scp.uploadDirectory` adapter |
| `list_port_forwards` | `forward.list` adapter |
| `create_port_forward` | `forward.create` adapter |
| `stop_port_forward` | `forward.stop` adapter |
| `delete_port_forward` | `forward.delete` adapter |
| `restart_port_forward` | `forward.restart` adapter |
| `update_port_forward` | `forward.update` adapter |
| `get_port_forward_stats` | `forward.getStats` adapter |
| `stop_all_forwards` | `forward.stopAll` adapter |
| `plugin_http_request` | HTTP/HTTPS request adapter with a 10 MiB body limit |

### App, Layout, Settings, I18n

| Host API | Args | Result |
|---|---|---|
| `api.invoke` | `{ command: string, args?: object }` | Adapter-specific result for a command declared in `contributes.apiCommands` |
| `app.getTheme` | `{}` | `{ name, isDark }` |
| `app.getSettings` | `{ category: string }` | Settings section JSON |
| `app.getVersion` | `{}` | Version string |
| `app.getPlatform` | `{}` | Platform string |
| `app.getLocale` | `{}` | Locale string |
| `app.getApiCatalog` | `{}` | Implemented direct APIs with access tier, capability, and introduction version |
| `app.getPoolStats` | `{}` | `{ activeConnections, totalSessions }`-style stats |
| `app.getWorkspaceSummary` | `{}` | Requires `sessions.read`; open tab IDs/titles/kinds/recording states, node IDs/titles/states/active-forward counts, and plugin issue IDs/names. No terminal content, paths or diagnostic text. Introduced after 2.2.0. |
| `app.refreshAfterExternalSync` | `{}` | One-way workspace refresh effect |
| `ui.getLayout` | `{}` | Layout snapshot |
| `ui.registerTabView` | `{ tabId: string, schema: NativePluginDeclarativeUiSchema }` | Declarative tab registration result |
| `ui.registerSidebarPanel` | `{ panelId: string, schema: NativePluginDeclarativeUiSchema }` | Declarative sidebar registration result |
| `ui.registerActivityBarItem` | `{ itemId: string }` | Standalone activity-bar action registration result |
| `ui.openTab` | `{ tabId: string }` | Opens/focuses declared plugin tab |
| `ui.openWorkspace` | Tagged destination below | Requires `ui.write`; validates the destination and returns `{ queued: true }`. Introduced after 2.2.0. |
| `ui.showToast` | `{ title?: string, description?: string, variant?: string }` | One-way toast effect |
| `ui.showNotification` | `{ title?: string, body?: string, severity?: string }` | One-way notification effect |
| `ui.showConfirm` | `{ title: string, description: string }` | `boolean` |
| `ui.showProgress` | `{ title?: string, message?: string, registrationId?: string, id?: string }` | `{ id, registrationId }` |
| `events.emit` | `{ name: string, payload?: unknown }` | `{ emitted: true, event }` |
| `settings.get` | `{ key: string }` | Plugin setting value or `null` |
| `settings.set` | `{ key: string, value: unknown }` | One-way setting write |
| `settings.exportSyncableSettings` | `{}` | `{ revision, exportedAt, payload, warnings }` |
| `settings.applySyncableSettings` | `{ payload: object }` | `{ revision, appliedPayload, warnings }` |
| `i18n.getLanguage` | `{}` | Language string |
| `i18n.t` | `{ key: string }` | Translated string or fallback key |

### Connections And Sessions

Workspace destinations are `{ kind: "tab", id }`, `{ kind: "sftp", nodeId }`,
`{ kind: "forwards", nodeId }`, or `{ kind: "page", page }`. Page names are
`sessions`, `files`, `plugins`, `cloudSync`, `notifications`, and
`localTerminal`. Existing tabs retain their main/detached-window ownership.
Closed tab/node targets and unknown pages are rejected. Navigation does not expose
arbitrary command execution; saved connections use `connections.connect` and its
separate capability. The workspace summary is current state, not persisted project
or workspace history.

| Host API | Args | Result |
|---|---|---|
| `connections.getSummaries` | `{}` | Redacted connection summaries; baseline |
| `connections.getSavedSummaries` | `{}` | Redacted saved-connection IDs/names/groups for discovery; baseline |
| `connections.getAll` | `{}` | Connection snapshots |
| `connections.getSaved` | `{}` | Saved-connection projections without secrets, key paths, certificate paths, post-connect commands, or proxy credential references |
| `connections.get` | `{ connectionId: string }` | Connection snapshot or `null` |
| `connections.getState` | `{ connectionId: string }` | Connection state or `null` |
| `connections.getByNode` | `{ nodeId: string }` | Connection snapshot or `null` |
| `connections.connect` | `{ connectionId: string }` | `{ queued: true }`; uses the existing saved-connection and prompt flow |
| `connections.openForm` | `{ name: string, host: string, port: number, username?: string, group?: string }` | `{ queued: true }`; opens the native SSH form for review, without saving or connecting; requires `connections.control` |
| `connections.reconnect` | `{ nodeId: string }` | `{ queued: true }`; reuses the existing node runtime |
| `connections.disconnect` | `{ nodeId: string }` | `{ queued: true }`; opens the normal cascade confirmation before disconnecting the NodeRouter-owned subtree |
| `sessions.getTree` | `{}` | Node tree snapshot |
| `sessions.getSummary` | `{}` | Redacted session summary; baseline |
| `sessions.getActiveNodes` | `{}` | Active/connected node snapshots |
| `sessions.getNodeState` | `{ nodeId: string }` | Node state or `null` |
| `eventLog.getEntries` | `{ severity?: string, category?: string, limit?: number }` | Event-log entries |

### Product Data And Controls

`connections.openForm` requires a host newer than 2.2.0. Host-source plugins should
also check `app.getApiCatalog` before activation. Only plain connection metadata is
accepted: credentials, key paths, commands, and other fields are rejected. The user
sets authentication and any jump hosts in the existing form. A queued request will
not replace a form already being edited; its failure appears in the plugin manager.
Discovery owns no SSH transport and makes no persistent connection-store changes.

Workspace mutations return `{ queued: true }` after schema and permission preflight. They execute on the product owner and appear in subsequent snapshots/events. Host Tools calls are synchronous because they return typed remote results.

| Host API | Capability | Args | Result |
|---|---|---|---|
| `notifications.getSummary` | baseline | `{}` | Counts and DND state without content |
| `notifications.getAll` | `notifications.read` | `{}` | Notification title/body/status/scope projections |
| `notifications.markRead` | `notifications.manage` | `{ id: number }` | `{ queued: true }` |
| `notifications.markAllRead` | `notifications.manage` | `{}` | `{ queued: true }` |
| `notifications.setDnd` | `notifications.manage` | `{ enabled: boolean }` | `{ queued: true }` |
| `notifications.remove` / `notifications.clear` | `notifications.manage` | `{ id: number }` / `{}` | `{ queued: true }` |
| `quickCommands.getMetadata` | baseline | `{}` | Discovery metadata without command bodies |
| `quickCommands.getAll` | `quick_commands.read` | `{}` | Complete categories and command definitions |
| `quickCommands.execute` | `quick_commands.execute` | `{ id: string }` | `{ queued: true }`; normal command-risk confirmation still applies |
| `quickCommands.upsert` | `quick_commands.manage` | `{ id?, name, command, category?, description?, hostPattern?, hostPatterns?, parameters?, protocols?, confirmation? }` | `{ queued: true }` |
| `quickCommands.remove` | `quick_commands.manage` | `{ id: string }` | `{ queued: true }` |
| `theme.getTokens` | baseline | `{}` | Complete effective terminal/UI/metric/radius/spacing/motion tokens |
| `theme.getAvailable` | baseline | `{}` | Active, built-in, and custom theme identifiers |
| `theme.setActive` | `theme.write` | `{ themeId: string }` | `{ queued: true }` |
| `hostTools.getSnapshot` | `host_tools.read` | `{ nodeId: string }` | Cached system identity, metrics, processes, Docker sampling, and service state, plus the engine-agnostic `containers` inventory when container sampling is enabled; no full process arguments |
| `hostTools.getExtensions` | baseline | `{}` | This plugin's monitor metadata, with command strings omitted |
| `hostTools.capture` | `host_tools.read` | `{ nodeId, osType, resource, preset?, limit? }` | Typed snapshot for `docker`, `services`, `logs`, `tmux`, `ports`, `filesystems`, `packages`, or `scheduledTasks` |
| `hostTools.execute` | `host_tools.write` | `{ nodeId, osType, resource, action, target, ...actionArgs }` | `{ success, exitCode, truncated }` |

| `hostTools.terminate` | `host_tools.destructive` | `{ nodeId, osType, resource: 'process' \| 'tmux', action, target }` | `{ success, exitCode, truncated }` |
| `hostTools.runExtension` | `host_tools.custom.execute` | `{ nodeId, osType, monitorId }` | `{ monitorId, success, data, rowCount, exitCode, truncated }` |
| `cloudSync.getSummary` | baseline | `{}` | Safe status/progress/dirty/conflict metadata |
| `cloudSync.getHistory` | `cloud_sync.read` | `{}` | History without errors, remote revisions, destinations, credentials, or payloads |
| `cloudSync.check` | `cloud_sync.control` | `{}` | `{ queued: true }` |
| `cloudSync.upload` | `cloud_sync.control` | `{ force?: boolean }` | `{ queued: true }` |
| `cloudSync.pullPreview` | `cloud_sync.control` | `{}` | `{ queued: true }`; does not apply data or persist unsaved panel drafts |
| `cloudSync.applyPreview` | `cloud_sync.apply` | `{}` | `{ queued: true }`; applies only the currently reviewed preview |
| `cloudSync.setAutoUpload` | `cloud_sync.control` | `{ enabled: boolean, intervalMinutes?: number }` | `{ queued: true }`; interval is clamped to at least five minutes |

Quick Command parameters use `{ name, label, kind?, defaultValue?, choices?, required? }`; `kind` is `text` or `choice`. `protocols` accepts `local`, `ssh`, `mosh`, `telnet`, `serial`, and `tmux`, while `confirmation` is `inherit` or `always`. Templates insert `{{param.name}}` verbatim; use `{{param.name|sh}}` when the value must be quoted as one POSIX shell word.

Host Tools never creates a second SSH transport. It resolves the current `nodeId` through `NodeRouter`, uses the existing connection, validates every command argument with product command builders, and omits raw standard error. Capture errors are redacted before serialization.

`hostTools.getSnapshot` returns `null` if the node has no cached metrics. Otherwise `docker` holds the Docker sample and `containers` is `null` until the first inventory is published. Discovery failures can leave the last inventory in place; check `status`, `error` and `sampledAtMs` for freshness. Diagnostic strings are redacted.

```ts
type Status = "unknown" | "available"
  | { unavailable: { detail: string | null } }
  | { error: { message: string } };
type Transport = { kind: "cli" } | { kind: "socket"; endpoint: string }
  | { kind: "tcp"; endpoint: string; tls: boolean };
type Containers = null | {
  sampledAtMs: number;
  status: Status;
  error: string | null;
  engines: Array<{
    instance: {
      engine: "docker" | "podman" | "nerdctl" | "wslc";
      transport: Transport;
      serverVersion: string | null;
      nerdctlCommands: { manifestInspect: boolean; systemDf: boolean; import: boolean; export: boolean };
    };
    status: Status;
    containers: Array<{
      id: string; name: string; image: string; state: string; status: string;
      ports: string | null; created: string | null; pid: number | null;
    }>;
  }>;
};
```

Plugins can extend Host Tools beyond the built-in monitor set by declaring static monitor commands in `contributes.hostMonitors`:

```json
{
  "permissions": {
    "capabilities": ["host_tools.custom.execute"]
  },
  "contributes": {
    "hostMonitors": [{
      "id": "nginx-workers",
      "title": "Nginx workers",
      "description": "Reports worker PIDs and states",
      "commands": {
        "linux": "ps -C nginx -o pid=,stat= | awk '{printf \"{\\\"pid\\\":%s,\\\"state\\\":\\\"%s\\\"}\\n\", $1, $2}'"
      },
      "output": {
        "format": "jsonLines",
        "maxRows": 200
      },
      "timeoutSeconds": 10,
      "maxOutputBytes": 262144
    }]
  }
}
```

The command is selected from `linux`, `macos`, `bsd`, or `windows`, then falls back to `default`. Commands are static: runtime parameters and template substitution are intentionally unsupported, so a plugin cannot turn `runExtension` into an arbitrary-command endpoint. Manifest commands are plaintext package metadata and must never contain passwords, tokens, private keys, or other secrets. Because a shell command cannot be proven read-only, execution uses the separate high-risk `host_tools.custom.execute` capability even when the monitor is observational. The host limits execution time, captured bytes, and parsed rows; it never returns standard error or failed-command stdout. Successful output is parsed as `json`, `jsonLines`, `tsv`, or `textLines` before crossing the plugin boundary.

A declaration does not automatically add a built-in Host Tools page. The plugin owns presentation and polling through its declarative tab or sidebar, calling `getExtensions` for discovery and `runExtension` when it needs a fresh sample.

Host Tools action names are closed enums: `process` supports `stop`, `continue`, and `renice` (`nice`) through `execute`, plus `terminate` and `kill` through `terminate`; `docker` supports `start`, `stop`, and `restart`; `service` supports `start`, `stop`, `restart`, `reload`, `enable`, and `disable`; `tmux` supports `renameSession`, `renameWindow` (`name`), and `sendPaneCommand` (`command`), while `killSession`, `killWindow`, and `killPane` require `terminate`; `scheduledTask` supports `runNow` (`unit`), `enable`, and `disable` (`source`). `osType` selects the product's validated Linux, macOS/Darwin, BSD, or Windows command builder; it is not interpolated into a shell command.

### Terminal

| Host API | Args | Result |
|---|---|---|
| `terminal.getMetadata` | `{}` | Redacted terminal metadata; baseline |
| `terminal.getActiveTarget` | `{}` | Active terminal target snapshot |
| `terminal.getNodeBuffer` | `{ nodeId: string }` | Terminal buffer text or `null` |
| `terminal.getNodeSelection` | `{ nodeId: string }` | Selected text or `null` |
| `terminal.search` | `{ nodeId: string, query: string, regex?: boolean, caseSensitive?: boolean, wholeWord?: boolean, maxResults?: number }` | Search matches |
| `terminal.getScrollBuffer` | `{ nodeId: string, start?: number, limit?: number }` | Bounded scrollback rows |
| `terminal.getBufferSize` | `{ nodeId: string }` | Buffer size summary |
| `terminal.writeToActive` | `{ text: string }` | `boolean` |
| `terminal.writeToNode` | `{ nodeId: string, text: string }` | `boolean` |
| `terminal.clearBuffer` | `{ nodeId: string }` | Clear result |
| `terminal.openTelnet` | `{ host: string, port?: number }` | `{ sessionId, info }` |

### BLE Devices

BLE host calls operate on GATT characteristics of a BLE terminal session. BLE sessions own no SSH node and are absent from the sessions tree, so `sessionId` is the BLE terminal session id. A reconnect creates a new session id; stale ids fail with `ble_session_not_found` and the plugin reacquires the current id through `ble.sessions` (a focused plugin surface has no active terminal, so `terminal.getMetadata` cannot be relied on). Calls that need the link return `ble_not_connected` while the connection is down. GATT payloads never appear in logs, audit records, or error text.

| Host API | Capability | Args | Result |
|---|---|---|---|
| `ble.sessions` | baseline | `{}` | `{ sessions: [{ sessionId, deviceName, deviceAddress, serviceUuid, connected }] }` |
| `ble.describe` | baseline | `{ sessionId: string }` | `{ serviceUuid, negotiatedMtu, connected, services: [{ uuid, characteristics: [{ uuid, properties }] }] }` |
| `ble.read` | `ble.read` | `{ sessionId: string, characteristicUuid: string, serviceUuid?: string, encoding?: 'hex' \| 'base64' \| 'utf8', timeoutMs?: number, maxLength?: number }` | `{ data, encoding, length }` |
| `ble.write` | `ble.write` | `{ sessionId: string, characteristicUuid: string, data: string, dataEncoding?: 'hex' \| 'base64' \| 'utf8', writeType?: 'withResponse' \| 'withoutResponse', serviceUuid?: string, timeoutMs?: number }` | `null` |
| `ble.onNotification` | `ble.read` | `{ sessionId: string, characteristicUuid: string, serviceUuid?: string }` | `null` |
| `ble.offNotification` | `ble.read` | `{ sessionId: string, characteristicUuid: string }` | `null` |

`data` strings follow `encoding` / `dataEncoding`; `hex` is the default and `properties` is a bitmask of GATT property flags. `ble.sessions` owns device identity (advertised name, `null` when the device advertises none, and MAC address); `describe` reports the GATT surface only: the terminal service with all of its characteristics, the negotiated MTU, and the link state. An omitted `writeType` follows the connection profile. `timeoutMs` gives up the wait (default 5000, capped at 60000) without tearing the link down. A read exceeding `maxLength` fails with `ble_read_too_large` instead of truncating register data.

Notification subscriptions follow calls, not manifest declarations: `ble.onNotification` replaces the active route for the same characteristic, `ble.offNotification` is an idempotent removal, and deactivating the plugin or closing the session tears routes down. Notifications arrive as `ble.notification` events carrying `{ sessionId, characteristicUuid, data, encoding, length }` with fixed hex `data`; they cannot be subscribed through `event-subscription`. Routes do not survive reconnection — resubscribe after acquiring the new session id.

When a read or write times out, the worker stops waiting for that operation and skips expired queued requests. A write already submitted to the device cannot be rolled back. Notification setup has a five-second device-operation timeout. Because platform notifications identify characteristics by UUID alone, subscribing to a UUID present in multiple discovered services returns `ble_unsupported_characteristic`, even when `serviceUuid` is supplied.

### SFTP And Transfers

| Host API | Capability | Args | Result |
|---|---|---|---|
| `sftp.init` | `filesystem.read` | `{ nodeId: string }` | Session status |
| `sftp.listDir` | `filesystem.read` | `{ nodeId: string, path: string }` | Directory entries |
| `sftp.stat` | `filesystem.read` | `{ nodeId: string, path: string }` | File metadata |
| `sftp.readFile` | `filesystem.read` | `{ nodeId: string, path: string }` | File content payload |
| `sftp.preview` | `filesystem.read` | `{ nodeId: string, path: string }` | Preview payload |
| `sftp.download` | `filesystem.read` | `{ nodeId: string, remotePath: string, localPath: string }` | Transfer result |
| `sftp.downloadDir` | `filesystem.read` | `{ nodeId: string, remotePath: string, localPath: string }` | Transfer result |
| `sftp.tarProbe` | `filesystem.read` | `{ nodeId: string, path: string }` | Tar capability/probe result |
| `sftp.tarDownload` | `filesystem.read` | `{ nodeId: string, remotePath: string, localPath: string }` | Transfer result |
| `sftp.writeFile` | `filesystem.write` | `{ nodeId: string, path: string, content: string }` | Write result |
| `sftp.write` | `filesystem.write` | `{ nodeId: string, path: string, content: string }` | Write result |
| `sftp.upload` | `filesystem.write` | `{ nodeId: string, localPath: string, remotePath: string }` | Transfer result |
| `sftp.uploadDir` | `filesystem.write` | `{ nodeId: string, localPath: string, remotePath: string }` | Transfer result |
| `sftp.tarUpload` | `filesystem.write` | `{ nodeId: string, localPath: string, remotePath: string }` | Transfer result |
| `sftp.mkdir` | `filesystem.write` | `{ nodeId: string, path: string }` | Directory result |
| `sftp.delete` | `filesystem.write` | `{ nodeId: string, path: string }` | Delete result |
| `sftp.deleteRecursive` | `filesystem.write` | `{ nodeId: string, path: string }` | Recursive delete result |
| `sftp.rename` | `filesystem.write` | `{ nodeId: string, oldPath: string, newPath: string }` | Rename result |
| `scp.capabilities` | `filesystem.read` | `{ nodeId: string }` | `{ supported, recursive, restartResume: false }` |
| `scp.download` | `filesystem.read` | `{ nodeId: string, remotePath: string, localPath: string, transferId?: string }` | SCP transfer result |
| `scp.downloadDirectory` | `filesystem.read` | `{ nodeId: string, remotePath: string, localPath: string, transferId?: string }` | SCP transfer result |
| `scp.upload` | `filesystem.write` | `{ nodeId: string, localPath: string, remotePath: string, transferId?: string }` | SCP transfer result |
| `scp.uploadDirectory` | `filesystem.write` | `{ nodeId: string, localPath: string, remotePath: string, transferId?: string }` | SCP transfer result |
| `transfers.getAll` | read | `{}` | Transfer snapshots |
| `transfers.getByNode` | read | `{ nodeId: string }` | Transfer snapshots for node |

SCP is a POSIX compatibility transport, not a browsing API. Use `sftp.listDir`, `sftp.stat`, and previews when SFTP is available. A result reports `protocol: "scp"` and `restartResume: false`; a retry after channel or node loss starts the object again instead of continuing from a byte offset.

### Forwarding

| Host API | Capability | Args | Result |
|---|---|---|---|
| `forward.list` | read | `{ nodeId?: string }` | Active forward rules |
| `forward.listSavedForwards` | read | `{}` | Saved forward rules |
| `forward.exportSavedForwardsSnapshot` | read | `{}` | Saved-forward sync snapshot |
| `forward.applySavedForwardsSnapshot` | `network.forward` | `{ snapshot: object, strategy?: string }` | Apply result |
| `forward.create` | `network.forward` | `{ nodeId: string, type: 'local' \| 'remote' \| 'dynamic', localPort?: number, remoteHost?: string, remotePort?: number }` | Created rule |
| `forward.stop` | `network.forward` | `{ id: string }` | Stop result |
| `forward.delete` | `network.forward` | `{ id: string }` | Delete result |
| `forward.restart` | `network.forward` | `{ id: string }` | Restart result |
| `forward.update` | `network.forward` | `{ id: string, ...changes }` | Update result |
| `forward.stopAll` | `network.forward` | `{ nodeId?: string }` | Stop-all result |
| `forward.getStats` | read | `{}` | Forwarding stats |

### Controlled SSH Streams (`sshStream`, v2.7.0+)

Process plugins that need direct TCP access through an existing connected SSH node without opening an unmanaged SSH client or binding a local port can use `sshStream.*` (requires `network.ssh.stream`). Only opaque `streamId` handles cross stdio; the host owns the `direct-tcpip` channel and node lease, enforces a limit of 16 concurrent streams per plugin and 256 KiB per read/write chunk, zeroizes transient byte buffers, and closes all streams automatically when the plugin exits or is disabled.

| Host API | Capability | Args | Result |
|---|---|---|---|
| `sshStream.open` | `network.ssh.stream` | `{ nodeId: string, host: string, port: number, timeoutMs?: number }` | `{ streamId }`; `timeoutMs` defaults to 10,000 ms (max 30,000 ms) |
| `sshStream.write` | `network.ssh.stream` | `{ streamId: string, dataBase64: string }` | `{ streamId, bytesWritten }`; max 256 KiB decoded payload, 30 s write timeout |
| `sshStream.read` | `network.ssh.stream` | `{ streamId: string, maxBytes?: number, timeoutMs?: number }` | `{ streamId, dataBase64, eof, timedOut }`; `maxBytes` defaults to 64 KiB (max 256 KiB), `timeoutMs` defaults to 5,000 ms (max 30,000 ms) |
| `sshStream.close` | `network.ssh.stream` | `{ streamId: string }` | `{ streamId, closed }`; releases the SSH node lease and interrupts pending I/O |

### Sync, Storage, Secrets

| Host API | Args | Result |
|---|---|---|
| `storage.get` | `{ key: string }` | JSON value or `null` |
| `storage.set` | `{ key: string, value: unknown }` | One-way write |
| `storage.remove` | `{ key: string }` | One-way delete |
| `secrets.get` | `{ key: string, notifyAuthorization?: boolean }` | Secret string or `null`; requires `credentials.raw.read` |
| `secrets.getMany` | `{ keys: string[], notifyAuthorization?: boolean }` | Map of key to secret/null; requires `credentials.raw.read` |
| `secrets.set` | `{ key: string, value: string }` | Empty value deletes; requires `credentials.manage` |
| `secrets.has` | `{ key: string }` | `boolean`; requires `credentials.manage` |
| `secrets.delete` | `{ key: string }` | Delete result; requires `credentials.manage` |
| `sync.listSavedConnections` | `{}` | Saved connection snapshots |
| `sync.refreshSavedConnections` | `{}` | Saved connection snapshots after refresh |
| `sync.exportSavedConnectionsSnapshot` | `{}` | Saved connection sync snapshot |
| `sync.applySavedConnectionsSnapshot` | `{ snapshot: object, conflictStrategy?: 'rename' \| 'skip' \| 'replace' \| 'merge' }` | Apply result |
| `sync.getLocalSyncMetadata` | `{}` | Revision metadata |
| `sync.preflightExport` | `{ connectionIds?: string[], embedKeys?: boolean, includeManagedKeys?: boolean }` | Export preflight result. Managed keys are excluded by default for plugin-driven sync. |
| `sync.exportOxide` | `{ connectionIds?: string[], password: string, embedKeys?: boolean, includeManagedKeys?: boolean, includeManagedKeyPassphrases?: boolean, includeAppSettings?: boolean, selectedAppSettingsSections?: string[], includePluginSettings?: boolean, selectedPluginIds?: string[], progressRegistrationId?: string }` | `.oxide` bytes/metadata result. Managed keys are excluded by default for plugin-driven sync. |
| `sync.validateOxide` | `{ fileData: number[] }` | `.oxide` metadata |
| `sync.previewImport` | `{ fileData: number[], password: string, conflictStrategy?: string, progressRegistrationId?: string }` | Import preview |
| `sync.importOxide` | `{ fileData: number[], password: string, conflictStrategy?: string, progressRegistrationId?: string, selectedNames?: string[], selectedForwardIds?: string[], importForwards?: boolean, importPortableSecrets?: boolean, importAppSettings?: boolean, selectedAppSettingsSections?: string[], importPluginSettings?: boolean, selectedPluginIds?: string[], importQuickCommands?: boolean }` | Import result |

#### Show an authorization hint during a credential read

Process plugins can set `notifyAuthorization: true` on an individual read. With the `callHost` helper above:

```js
await callHost("secrets", "get", { key: "token", notifyAuthorization: true },
  phase => showAuthorizationHint(phase === "waitingForAuthorization"))
  .finally(() => showAuthorizationHint(false));
```

When macOS starts device-owner authentication for this request, the calling process receives this intermediate frame on stdin. When verification ends, including cancellation or failure, the phase changes to `authorizationFinished`. This only ends the wait. Use the final `result` for the same `requestId` to determine whether the read succeeded.

```json
{"protocolVersion":1,"requestId":"host-1","payload":{"type":"hostCallProgress","requestId":"host-1","phase":"waitingForAuthorization"}}
```

Use a distinct `requestId` for each outstanding call. Progress is never broadcast and carries no key name, value or authentication method. Cache hits, permission denials, coalesced waiters and reads without system authentication receive only the final response. Older hosts may also return only a final response. Clear the hint on timeout or disconnect.

### IDE, AI, Profiler

| Host API | Args | Result |
|---|---|---|
| `ide.isOpen` | `{}` | `boolean` |
| `ide.getSummary` | `{}` | Redacted IDE state summary; baseline |
| `ide.getProject` | `{}` | Project snapshot or `null` |
| `ide.getOpenFiles` | `{}` | Open-file snapshots |
| `ide.getActiveFile` | `{}` | Active file snapshot or `null` |
| `ide.openFile` | `{ path: string, nodeId?: string }` | `{ queued: true }` |
| `ide.replaceActiveText` | `{ text: string, nodeId?: string }` | `{ queued: true }` |
| `ide.insertActiveText` | `{ text: string, nodeId?: string }` | `{ queued: true }` |
| `ide.saveActive` | `{ nodeId?: string }` | `{ queued: true }`; preserves remote conflict checks |
| `ide.closeFile` | `{ path: string, nodeId?: string }` | `{ queued: true }`; preserves dirty-buffer confirmation |
| `ide.refreshProject` | `{ nodeId?: string }` | `{ queued: true }` |
| `ai.getConversations` | `{}` | Sanitized conversation summaries |
| `ai.getCatalog` | `{}` | Redacted provider and model catalog; baseline |
| `ai.getMessages` | `{ conversationId: string }` | Sanitized messages |
| `ai.getActiveProvider` | `{}` | Active provider summary or `null` |
| `ai.getAvailableModels` | `{}` | Model names |
| `ai.createConversation` | `{ title?: string }` | `{ queued: true }` |
| `ai.selectConversation` | `{ conversationId: string }` | `{ queued: true }` |
| `ai.sendMessage` | `{ content: string }` | `{ queued: true }`; credential-like text is redacted before model context is built |
| `ai.cancelGeneration` | `{}` | `{ queued: true }` |
| `ai.deleteConversation` | `{ conversationId: string }` | `{ queued: true }` |
| `ai.clearConversations` | `{}` | `{ queued: true }` |
| `profiler.getMetrics` | `{ nodeId: string }` | Metrics snapshot or `null`; `systemInfo` contains the remote system name, version, architecture, boot-time milliseconds, and uptime seconds when available |
| `profiler.getHistory` | `{ nodeId: string, limit?: number }` | Metrics history |
| `profiler.isRunning` | `{ nodeId: string }` | `boolean` |

## Events Reference

Subscribe by registering `event-subscription` with `event`, or with `namespace` + `method` for Tauri-style names.

| Namespace + method | Event key | Required capability |
|---|---|---|
| `app.onThemeChange` | `app.themeChanged` | — |
| `app.onSettingsChange` | `app.settingsChanged` | `app.settings.read` |
| `i18n.onLanguageChange` | `i18n.languageChanged` | — |
| `settings.onChange` | `settings.changed` | — |
| `ui.onLayoutChange` | `ui.layoutChanged` | — |
| `sessions.onTreeChange` | `sessions.treeChanged` | `sessions.read` |
| `sessions.onNodeStateChange` | `sessions.nodeStateChanged` | — |
| `eventLog.onEntry` | `eventLog.entry` | `sessions.read` |
| `forward.onSavedForwardsChange` | `forward.savedForwardsChanged` | `network.forward.read` |
| `transfers.onProgress` | `transfers.progress` | `transfers.read` |
| `transfers.onComplete` | `transfers.complete` | `transfers.read` |
| `transfers.onError` | `transfers.error` | `transfers.read` |
| `profiler.onMetrics` | `profiler.metrics` | — |
| `ide.onFileOpen` | `ide.fileOpen` | `ide.read` |
| `ide.onFileClose` | `ide.fileClose` | `ide.read` |
| `ide.onActiveFileChange` | `ide.activeFileChanged` | `ide.read` |
| `ai.onMessage` | `ai.message` | — (metadata only; no message content) |
| `events.onConnect` | `lifecycle.onConnect` | — |
| `events.onDisconnect` | `lifecycle.onDisconnect` | — |
| `events.onLinkDown` | `lifecycle.onLinkDown` | — |
| `events.onReconnect` | `lifecycle.onReconnect` | — |

Terminal input interceptors require both `terminal.content.read` and `terminal.write`. Terminal output processors require `terminal.content.read`.

Custom plugin events use the `events.on` / `events.emit` path and are scoped by plugin id so one plugin cannot claim arbitrary global event names.

## Debugging

Start with the Plugin Manager:

- Check whether the plugin is `ready`, `disabled`, `legacy-js`, `error`, or `auto-disabled`.
- Check manifest validation errors before debugging runtime code.
- Use stderr for process diagnostics.
- Keep stdout strictly JSON Lines protocol.
- Register one contribution at a time while developing.
- Confirm that `registrationId` values are stable and unique per plugin.
- Confirm that every host call is declared and allowed.
- Use `oxideterm plugins list --json` for headless state.
- Use `oxideterm plugins settings export --json` to inspect plugin settings.

If a process plugin activates but no UI appears, verify both sides:

- `contributes.tabs` or `contributes.sidebarPanels` declares the surface id.
- The runtime registration uses the same `tabId` or `panelId`.
- The schema `kind` is `form` or `workbench`.
- The schema contains at least one section or top-level control.
- Required controls have `id`.

For a standalone activity-bar action, verify `contributes.activityBarItems`, the runtime `itemId`, the `ui.write` capability, and the plugin's `dispatchCommand` handler instead of looking for a declarative UI schema.

## Migration Notes

Do not port Tauri plugins by copying `main.js` unchanged.

| Tauri concept | Native replacement |
|---|---|
| `main.js` ESM `activate(ctx)` | Process/WASM runtime using JSON protocol |
| React tab/sidebar components | Declarative native UI schema |
| CSS files | Host-rendered controls and theme |
| `window.__OXIDE__` | Host API calls and protocol frames |
| Direct JS event bus | `event-subscription` registration and `sendEvent` requests |
| Tauri command imports | Manifest-declared host API calls |
| Tauri WebView asset URL | Future host-owned asset handle |

Keep the public plugin intent, manifest ids, settings ids, and tool metadata where possible. Replace the legacy WebView implementation with calls over the native process/WASM protocol.
