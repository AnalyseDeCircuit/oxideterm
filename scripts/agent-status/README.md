# Optional CLI status adapters

Use these only for clients without [native OSC 7501](https://www.superlogical.com/rex/docs/build/program-status).
OxideTerm does not install them or change agent settings. They run in local
OxideTerm terminals (`OXIDETERM_TERM=true`) and send fixed status codes, not
command text, prompts, answers, tool arguments or approval decisions. No
background service is required. Hooks need a controlling terminal; multiplexers
may filter OSC sequences. Run installation commands from the repository root.

## Gemini CLI

With [extensions](https://geminicli.com/docs/extensions/reference/) and
[hooks](https://geminicli.com/docs/hooks/reference/) enabled and Node.js on PATH:

```sh
gemini extensions install ./scripts/agent-status/gemini
```

Restart the CLI. Submitting a prompt shows working, a tool permission request
shows blocked, tool completion resumes working and the final response shows done.
Session end clears the indicator. Remove with
`gemini extensions uninstall oxideterm-status`.

## OpenCode 1

For versions exposing the [TUI plugin API](https://github.com/anomalyco/opencode/blob/v1.14.20/packages/plugin/src/tui.ts),
copy `opencode-v1.mjs` to a stable location and append its absolute file URL
to the `plugin` array in `~/.config/opencode/tui.json` (not the server configuration).
For example, if the file is in `/opt/oxideterm/`:

```json
{ "plugin": ["file:///opt/oxideterm/opencode-v1.mjs"] }
```

The adapter follows activity, questions, permission requests and errors for
the selected session. Remove the entry and restart before switching to OpenCode 2.

## GitHub Copilot CLI before native reporting

Prefer [native reporting](https://github.com/github/copilot-cli/releases/tag/v1.0.106).
On older builds with [user hooks](https://docs.github.com/en/copilot/reference/hooks-reference),
install Node.js and copy these two files to unused paths in your home directory:

| Source | Destination |
| --- | --- |
| `gemini/status.cjs` (shared hook runner) | `~/.copilot/oxideterm-status.cjs` |
| `copilot.json` | `~/.copilot/hooks/oxideterm-status.json` |

If you use a custom Copilot home, put the JSON in its hooks directory.
The runner location stays the same. Restart Copilot. This adapter reports
prompt submission, turn completion, errors and session end, not permission
decisions. Remove both files to uninstall.
