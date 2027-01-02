# Testing And Fixtures

[简体中文](zh-Hans/testing-and-fixtures.md)

Put regression coverage where the contract is owned. For example, the frame queue can prove how it recovers after losing a base frame; only a live remote-desktop session can prove that the plugin supplies the new base and the native viewer presents it. Choose the test and the manual run for the evidence each can provide.

## Test The Owning Boundary

| Change | Locate coverage here | Assert the observable contract |
| --- | --- | --- |
| Node routing, consumer leases and SSH transport | [`oxideterm-ssh` router tests](../../crates/connection/oxideterm-ssh/src/router/tests.rs), [registry](../../crates/connection/oxideterm-ssh/src/connection_registry.rs) and [transport](../../crates/connection/oxideterm-ssh/src/transport.rs) | Close or cancel the intended consumer; verify the correct shared connection, surviving consumer, or cleanup. |
| Terminal view, selection, layout and painting | [`oxideterm-gpui-terminal-view` tests](../../crates/terminal/oxideterm-gpui-terminal-view/src/tests) and [paint tests](../../crates/terminal/oxideterm-gpui-terminal-view/src/element/paint/tests.rs) | Drive the visible interaction and check selection content, viewport positions or paint output. |
| Terminal session integration and Windows key delivery | [`oxideterm-gpui-terminal` SSH worker tests](../../crates/terminal/oxideterm-gpui-terminal/src/app/ssh_worker_tests.rs) and [terminal input tests](../../crates/terminal/oxideterm-gpui-terminal/src/terminal_view/tests/input_tests.rs) | Check the session's output, dispatch or encoded input; use the real ConPTY fixture for message delivery. |
| Settings views and workspace routing | [Settings entity ownership tests](../../crates/settings/oxideterm-gpui-settings-view/src/entity.rs) and [workspace root tests](../../crates/app/oxideterm-gpui-app/src/workspace/root/tests.rs) | Check feature state in its entity. Keep shell tests for real integration such as modal routing, not a second call to the same feature helper. |
| Remote desktop wire and base-frame recovery | [Wire model](../../crates/desktop/oxideterm-remote-desktop/src/model.rs) and [frame queue](../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs) | Assert encoded protocol values or the accepted base, rejected stale deltas and recovery request. |
| Database workbench and `db.*` plugin protocol | [`oxideterm-db-core` tests](../../crates/database/oxideterm-db-core/src/tests.rs) and [`PluginDatabaseBackend`](../../crates/plugin/oxideterm-gpui-plugins/src/database_backend.rs) | Assert structured `DbError` codes, transactional/read-only contracts, credential zeroization, and error scrubbing on failed connections. |
| Bounded user regex budgets | [`oxideterm-user-regex` tests](../../crates/foundation/oxideterm-user-regex/src/tests.rs) | Exercise lookaround/backreference profiles against backtrack, haystack, eval, and soft-deadline bounds rather than testing `fancy-regex` internals. |
| Editor syntax or media decoding | [Editor fixture notes](../../crates/editor/oxideterm-editor-syntax/tests/fixtures/README.md) and [media fixture notes](../../crates/media/oxideterm-background-media/tests/fixtures/README.md) | Use the existing fixture type and cover the language, format or decoder path that changed. |

GPUI tests can drive focus, modal key routing, selection and view state. Native IME, AppKit/Win32 events, Wayland/X11 behavior and GPU presentation require a host run. Use the feature crate's GPUI test context where one exists; do not replace an application-owned dialog with a fake operating-system prompt. Browser verification requires the Wasm target even if a native unit test covers a shared helper. Test the standalone remote agent with [`agent/Cargo.toml`](../../agent/Cargo.toml), not the desktop binary.

Repository automation coverage lives in [`scripts/tests/`](../../scripts/tests/), [`scripts/quality/tests/`](../../scripts/quality/tests/) and [`scripts/automation/tests/`](../../scripts/automation/tests/). Run the matching module for script-only work.

## Fixtures That Distinguish A Regression

Before adding a case, name the intended behavior, a plausible error, and the assertion that would fail. Extend the closest test unless a separate integration, security, protocol or persistence contract needs coverage. Use independently stated expected values rather than computing the only expected value with the implementation under test. If testing a filter, include something it should reject; if testing ordering, use distinct sort keys; if testing redaction, pass an actual synthetic secret through the affected boundary.

Keep test assertions focused on observable behavior rather than surface phrasing or redundant duplication:

- **Assert actions and state, not translated copy:** Behavior tests should assert action targets, resource IDs, state transitions, or side effects rather than hardcoding English prompts, toast text, or button labels. Assert exact wording only when product copy or localization itself is the acceptance target.
- **Keep representative coverage across shared protocol branches:** When multiple protocols or plugins execute the same shared code path, keep one representative test per distinct behavior instead of duplicating identical assertions and fixtures per protocol. Retain dedicated tests for protocol-specific parsing, permissions, and failure paths.
- **Avoid vacuous or tautological assertions:** Checking only non-empty, `Ok`, or `Some` does not prove content, ordering, identity, or cleanup. Keep focused assertions for security defaults, persistence formats, protocol boundaries, and lifecycle guarantees even when those assertions are concise.

Use small deterministic files, temporary directories, and existing fixture builders. For protocol tests, prefer a controlled server or an existing harness over public services, a personal SSH agent, or physical security hardware. Keep real credentials, hostnames, prompts and terminal transcripts out of fixtures, output and test names. In concurrent cases, wait for the event, task completion, or controllable clock that represents the condition. A stale-result test must deliver the old result after the relevant owner or generation changes. Verify cleanup at the affected boundary: a listener, subprocess, lease or temporary directory left behind is a failure even when the operation returns the expected error.

### Windows Console Integration

The ignored Ctrl+J/Enter test launches an isolated console reader and exercises native ConPTY. On Windows x64, the script uses Cargo's reported test executable path to stage the runtime beside it.

```powershell
./scripts/ci/test-conpty.ps1
```

The [platform workflow](../../.github/workflows/platform-checks.yml) runs both the simulated key tests and this console check.

## Run The Intended Test

Complete the implementation, callers and tests before starting the focused run. For a lower-layer change, use that crate only; for a needed desktop test, run the app type check first and then one precise binary-target test. For example:

```sh
cargo test -p oxideterm-remote-desktop --lib saturation_requests_one_base_frame_before_accepting_more_deltas
cargo test -p oxideterm-gpui-app --bin oxideterm-native <filter>
cargo test --manifest-path agent/Cargo.toml -p oxideterm-agent <filter>
```

Pick the applicable command, not the whole list. Check that the intended test actually ran; a zero-match result does not validate the change. If a test fails, check the assertion and real production call path before changing the expectation. A released format or public behavior remains the expected contract unless deliberately changed.

When adding or editing a `#[test]` or `#[gpui::test]`, read the [test-audit skill](../../.agents/skills/oxideterm-test-audit/SKILL.md) before editing and run [`python3 scripts/quality/audit_tests.py`](../../scripts/quality/audit_tests.py) once at handoff. The default audit reads the diff against HEAD; `--show-new-tests` lists new test locations, and `--max-new-tests 0` is useful when moving coverage without adding cases. Explain the concrete regression each new test guards. Static audit and runtime evidence serve different purposes; use the [verification matrix](verification.md) for the required checks.
