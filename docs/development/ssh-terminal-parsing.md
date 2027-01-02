# SSH Terminal Background Parsing

[简体中文](zh-Hans/ssh-terminal-parsing.md)

Desktop SSH terminals run stream processing on one dedicated parser thread per terminal. GPUI submits controls, drains events and reads coherent snapshots; it does not parse SSH output. The browser's portable terminal has its own emulator and transport delivery and does not use this desktop worker.

## Trace a byte and a control

| Boundary | Owner |
| --- | --- |
| Physical transport and terminal lease | [SSH connection registry and routing](runtime-ownership.md); the [SSH transport](../../crates/connection/oxideterm-ssh/src/transport.rs) publishes ordered raw chunks. |
| Startup, controls and cancellation | [`SshPtySession` worker](../../crates/terminal/oxideterm-terminal/src/session/ssh_worker.rs) owns the sequencing loop; [`SshPtyCore`](../../crates/terminal/oxideterm-terminal/src/session/ssh_pty.rs) retains startup, the consumer, the receiver and partially consumed output. |
| Stream protocols and display | [`SshParser`](../../crates/terminal/oxideterm-terminal/src/session/ssh_parser.rs) drives decoding, modem/trzsz, OxideTerm's self-hosted batched byte parser ([`TerminalParser` / `ByteParser`](../../crates/terminal/oxideterm-terminal-engine/core/src/parser.rs) via [`oxideterm-terminal-engine`](../../crates/terminal/oxideterm-terminal-engine/src/lib.rs)), private OSC filtering, graphics, triggers, prompts and tmux. |
| Recording delivery | The [recording output path](../../crates/terminal/oxideterm-terminal/src/recording_output.rs) handles recording pressure separately from painting. |
| Snapshot and presentation | [Worker snapshot access](../../crates/terminal/oxideterm-terminal/src/session/ssh_worker.rs) captures grid, graphics, mode and selection together; the [terminal frontend](../../crates/terminal/oxideterm-gpui-terminal/src/app.rs) owns interaction, prompts and painting decisions. |

Transport batching preserves raw bytes. Modem and trzsz see them before text transforms; only the text path buffers incomplete UTF-8. A transfer CRC ending in a UTF-8-looking suffix must reach the transfer consumer without waiting for another packet. Recording filters private OSC content and publishes output events only when requested by its consumer.

The workspace has retired external `vte` and `vt100` crates in favor of the self-hosted batched byte parser in [`oxideterm-terminal-engine-core`](../../crates/terminal/oxideterm-terminal-engine/core/src/parser.rs) (contract documented in [`PARSER_CONTRACT.md`](../../crates/terminal/oxideterm-terminal-engine/PARSER_CONTRACT.md) and shared with Mosh). Contiguous ground/SGR spans process in batches without per-byte overhead, and idle synchronized-output buffers can be released between bursts.

- **Lazy rows, ASCII scrollback, and write-time timestamps:** [`grid/row.rs`](../../crates/terminal/oxideterm-terminal-engine/core/src/grid/row.rs) and [`history/text.rs`](../../crates/terminal/oxideterm-terminal-engine/core/src/history/text.rs) keep screen and packed history rows compact without materializing blank rows on read-only access, fast-path unchanged plain ASCII scrollback (`plain_ascii` / `ascii_prefix`), and stamp local millisecond write-time timestamps onto rows through a synchronous thread-local `OutputBatch` clock so idle or control-only batches never read the wall clock.
- **Command outline and shell-free boundary inference:** [`oxideterm-terminal-lens`](../../crates/terminal/oxideterm-terminal-lens/src/lib.rs) powers command-family parsing and the toggleable [command outline](../../crates/terminal/oxideterm-gpui-terminal/src/app/command_outline.rs). When shell integration (`OSC 133`/`633`) is absent, [`shell_integration/inference.rs`](../../crates/terminal/oxideterm-terminal/src/shell_integration/inference.rs) provides opt-in command boundary inference and folding by matching verified grid echoes (`LiteralEcho`) without retaining raw keystrokes.
- **OSC UI surfaces:** As specified in [`CONTROL_SEQUENCES.md`](../../crates/terminal/oxideterm-terminal-engine/CONTROL_SEQUENCES.md), the parser and frontend support `OSC 7501` and `OSC 9;4` task/progress activity pills (with `OSC 133`/`633` C/D fallback when a program does not emit `7501`), `OSC 7577` token-verified program recovery restricted to manually opened local PTYs ([`resume.rs`](../../crates/terminal/oxideterm-terminal/src/resume.rs)), `OSC 8` hyperlink hover previews, `OSC 3008` display-only context pills (bounded to 32 layers), and rate-limited `OSC 9` / `99` / `777` background tab highlights and notifications.
- **Unified keyboard protocols and tmux isolation:** Kitty keyboard protocol, CSI-u, and Win32 input mode share a unified key routing and encoding path in [`app/interactions.rs`](../../crates/terminal/oxideterm-gpui-terminal/src/app/interactions.rs), replacing manual TUI allowlists with DEC alt-screen focus handoff. Tmux control mode isolates per-pane state, defers hidden pane captures, restores outer focus, and records composed incremental screen rows and graphics placements as ordinary cast output via [`tmux/recording.rs`](../../crates/terminal/oxideterm-terminal/src/tmux/recording.rs) rather than raw tmux control traffic.

Parser-affecting controls such as resize, encoding, recording and clearing capture the output publication sequence when accepted. The worker consumes that finite prefix before applying the change, including every slice of a partially read chunk. A continuous stream cannot move a captured boundary. Pre-startup controls apply before parsing startup output. Deferred shell start and post-connect input retain their layout and shell-start prerequisites.

Resize orders local grid changes and remote PTY resize submission; SSH provides no byte marker showing when the remote process adopted the new size. An encoding change completes pending decoding with the old decoder first. User input, terminal replies and transfer/tmux writes share an ordered writer; retain a pending write until the writer can accept it. When a tmux mouse action needs asynchronous pane selection, replay held mouse events in order only after selection completes.

## Distinguish ingress pressure from a stalled view

| Pressure point | What to check |
| --- | --- |
| SSH output | The 1 MiB queue budget charges each chunk until its 4 KiB parse slices are fully consumed or the chunk is discarded. Queue receipt alone does not release the permit. |
| Control submission | The queue accepts at most 256 controls and 1 MiB of ordinary payload. One oversized input can be accepted when no payload is queued; further input has an explicit queue-full error. |
| Events or recording | Ordered UI events have a 1 MiB high-water mark; one bounded parse turn can cross it. When events or recording stall, eligible immediate input can still execute against the displayed state so Ctrl-C is not stranded behind parser controls. |
| Trzsz and transport writer | The transfer high-water mark is twice `MAX_TRANSFER_CHUNK_SIZE` (2 MiB), with up to one parse slice of overhang. Reading or cancelling wakes the parser. A retained writable-notification task wakes a blocked transport writer. |
| Final visible frame | UI drains do no parsing. Snapshot tries the shared core lock while deferral is allowed and switches to a fair lock after bounded deferral. Keep the final activity wake sufficient to paint the last screen even when no more packets follow. Tmux uses its multi-grid compositor. |

The worker sleeps until activity or a pending protocol deadline; it does not periodically poll idle sessions. A session whose last frame never paints has a different failure boundary from one that never consumes the final packet.

## Retire the worker without retiring the node

Close has its own atomic signal and wake path. Receiver cancellation unblocks both byte-capacity and message-slot waiters, even for a partly parsed chunk. Cleanup clears retained output and events, interrupts transfers and recording, and retires the writer. It releases the render lock before cancelling/awaiting startup and sending channel close with a five-second deadline. The terminal lease survives through cleanup; other registry consumers are left attached.

Application terminals borrow a retained runtime; standalone users share a process-owned runtime. A completion task waits for the parser completion signal before scheduling the thread join. GPUI does not join a parser thread or block on runtime shutdown. Failure emits a localized processing error without resuming parsing on the UI thread. Replacement sessions retain distinct identities so an old worker cannot publish into or release a successor.

## Pick a regression that crosses the relevant boundary

[Loopback SSH worker fixtures](../../crates/terminal/oxideterm-terminal/src/session/ssh_worker_tests.rs) cover parsing/replies without UI drains, packet-split grid and graphics state, backpressure and cancellation, transfer writer wakeups, final snapshot readiness, and a live forward surviving parser closure. Use the exact fixture that exercises the ownership or ordering at risk. For a graphics symptom, isolate the parser/placement behavior from visual paint geometry using the [Sixel guide](sixel-graphics-compatibility.md). See [verification](verification.md) for package-scoped checks.

## Performance comparison

The [September 2026 benchmark](benchmarks/ssh-background-2026-09-11.md) compares the worker with the synchronous parser core using the same real loopback SSH transport, terminal configuration and workloads. Its measurements are historical, not a result for the current checkout. The benchmark keeps actual adaptive synchronous drain budgets and targets 120 Hz snapshot requests separately. A fixed 120 Hz foreground drain would exaggerate the comparison.

Run the two manual modes sequentially when changing parser/queue performance:

```sh
OXIDETERM_SSH_BENCH_MODE=sync cargo test --release -p oxideterm-terminal --lib ssh_background_performance -- --ignored --nocapture
OXIDETERM_SSH_BENCH_MODE=worker cargo test --release -p oxideterm-terminal --lib ssh_background_performance -- --ignored --nocapture
```

Record producer completion (submission to the russh server API), parser completion and final snapshot readiness separately. UI callback P95 covers the drain, input probe and any snapshot in the callback; it is not end-to-end frame time. Probe latency ends when the server receives input. CPU and RSS are whole-process measurements, including the server and fixture buffers; the loopback results do not measure WAN or physical display latency.
