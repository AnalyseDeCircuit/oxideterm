# Remote Desktop Host and Helpers

[简体中文](zh-Hans/remote-desktop.md)

The desktop host owns saved profiles, credentials, certificate decisions, SSH gateway leases, and the interactive viewer. RDP, VNC and SPICE protocol engines run out of tree as marketplace helpers. Put framing and profile behavior in `oxideterm-remote-desktop`, cross-platform shared-memory and native GPU surface handles in `oxideterm-remote-surface`, shared SIMD pixel transforms in `oxideterm-pixels`, session and viewer behavior in `oxideterm-gpui-remote-desktop`, and reusable native PCM capture or playback in `oxideterm-pcm-audio`. The main app mounts the feature and bridges window, settings and plugin lifecycle.

## Find the owner

| Change | Start here |
| --- | --- |
| Connection options or external profile import | [Desktop model](../../crates/desktop/oxideterm-remote-desktop/src/model.rs), [RDP import](../../crates/desktop/oxideterm-remote-desktop/src/rdp_file.rs), [SPICE `.vv` import](../../crates/desktop/oxideterm-remote-desktop/src/spice_vv.rs) |
| Plugin discovery and capabilities | [Registry projection](../../crates/plugin/oxideterm-plugin-registry/src/registry.rs), [workspace activation gate](../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs), [provider model](../../crates/desktop/oxideterm-remote-desktop/src/provider.rs) |
| Helper launch, shutdown and wire framing | [Worker](../../crates/desktop/oxideterm-remote-desktop/src/worker.rs), [child process](../../crates/desktop/oxideterm-remote-desktop/src/helper_process.rs), [requests/events](../../crates/desktop/oxideterm-remote-desktop/src/helper_protocol.rs), [codec](../../crates/desktop/oxideterm-remote-desktop/src/codec.rs) |
| Shared surfaces and SIMD pixels | [Shared memory and native GPU surfaces](../../crates/desktop/oxideterm-remote-surface/src/lib.rs), [SIMD BGRA/RGBA transforms](../../crates/media/oxideterm-pixels/src/lib.rs) |
| Session state, viewport, decode and input | [Feature session and workspace registry](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session.rs), [session lifecycle](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs), [video decode policy](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/decode.rs), [interaction](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/interaction.rs), [panel](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/panel.rs) |
| Clipboard, transfers and devices | [Clipboard](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/clipboard.rs), [VNC vendor files](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/vendor_files.rs), [SPICE controls](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/spice.rs) |
| Desktop mount and window requests | [Main-app integration](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop.rs), [window/session bridge](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs) |

## Resolve the provider before starting a session

The [plugin marketplace](https://github.com/AnalyseDeCircuit/oxideterm-plugins) owns helper engines and packages. SPICE adapts the separately maintained [OxideSpice](https://github.com/AnalyseDeCircuit/OxideSpice) helper. The host resolves a trusted, enabled and compatible installed provider for the requested protocol. Published `remote-desktop` manifests and `helper` manifests resolve to the same helper plan; new manifests use feature `remote-desktop`, protocol `oxideterm-remote-desktop` and version 1. The host also validates the contributed `remoteDesktop.protocolVersion`. Generic helper manifests require host 2.2.2 or newer. Read the [plugin compatibility contract](../../.agents/skills/oxideterm-plugin-compatibility/SKILL.md) before changing this path.

The desktop session launches the helper over its binary stdio protocol outside the ordinary plugin supervisor. Do not treat the built-in preview provider registry as a production engine. Provider declarations describe possible features, session options opt into them, and the server or guest agent may still need to negotiate them. Diagnose a missing control at all three boundaries.

On replacement or removal, stop and reap the matching helper before touching its executable. `RemoteDesktopWorkspaceEntity::stop_plugins` returns worker handles for that purpose. Session teardown cancels retry, serializes helper retirement (`retired.await` before replacing the active worker generation), releases audio routing, drops retired GPU frame textures and images (`take_retired_textures` / `take_retired_images`), and drops the gateway lease. A stale worker event must not update a replacement session. A hidden or detached viewer keeps the existing helper alive while suspending UI frame delivery (`frame_slot.set_visible(effective_visible)`) and requesting one fresh base frame on return if updates were skipped; mounting and frame visibility do not decide session lifetime.

## Keep credentials and endpoints distinct

`StartConnect` tells the worker whether credentials are available; the password is sent separately in response to a challenge. The [certificate path](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/certificate.rs) keeps validation and user decisions in the host. Through an SSH gateway the dial endpoint may be loopback while the verified server identity remains the original host. A SPICE `.vv` can carry an expiring ticket and TLS or proxy settings; treat those contents as sensitive and preserve the requested route and verification settings during import. See [secrets and sensitive data](secrets-and-sensitive-data.md).

## Diagnose resize, frames and input in that order

1. **Check negotiation.** Each connection can persist a startup launch resolution (`default_resolution` / `effective_default_resolution` in [`model.rs`](../../crates/desktop/oxideterm-remote-desktop/src/model.rs): fit-to-window or 5 presets from 1280×720 to 3840×2160). “Fit current window” asks the helper to resize the remote display when supported, normalizing RDP resize requests. “Follow window size” debounces layout-driven requests. A fixed resolution disables following; active multi-monitor configuration owns the display layout. “Stretch to fill” changes local paint bounds only.
2. **Check the next base frame.** The [frame queue](../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs) tracks epochs and full/delta frames. After a reset or broken delta chain, keep the last complete picture until a new base arrives. A hidden viewer must not accumulate an unbounded delta chain; a visible viewer or active Public MCP observer can consume the current frame. If a guest reports a new resolution but the picture freezes, inspect the helper's protocol reactivation and next base frame before debugging GPUI. In the RDP helper, new-size graphics can arrive before the final xrdp Font Map message.
3. **Check paint and targeting.** [State](../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs) applies deltas to the CPU buffer and [painting](../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs) uploads changed regions to a reusable dynamic texture. Framebuffer size changes recreate the matching texture; renderer reset requires a full upload. Routine frame updates invalidate the panel, not the workspace. Map absolute input through the same painted bounds, including stretch. Relative pointer capture follows the reported mode and releases on Escape, blur or teardown along with held buttons.

## Shared desktop frames (P1)

[The frame transport](../../crates/desktop/oxideterm-remote-desktop/src/graphics/stream.rs)
is local to the worker, not a capability of the remote server. Decoding still
runs in the helper. `protocolVersion: 1` and `binaryFrames: true` remain required.
Only a provider advertising `sharedFrames: true` gets a private return channel
in `StartConnect.frameChannel`. With either old peer there is no handshake:
the existing binary stdio format (L0) is sufficient.

1. On the first complete frame the helper proposes the **actual** format,
   dimensions, graphics epoch and a fresh pool ID. The host validates the offer
   and grants an anonymous mapping, never opening a path supplied by a plugin.
   An allocation refusal, unsupported layout or mapping timeout falls back to
   L0. The request writer never waits for slot releases.
2. [Native resources](../../crates/desktop/oxideterm-remote-surface/src/lib.rs):
   Linux uses sealed memfd, macOS uses immediately unlinked POSIX shm. A
   private Unix socket carries descriptors via SCM_RIGHTS. Windows duplicates
   an unnamed page-file section into the helper, sending the child-local
   handle over a private pipe. The host caps pixel reservations at 256 MiB per
   pool and 512 MiB across workers. Two slots are preferred, one for large
   surfaces. A separate 64-byte header holds atomic slot counters.
3. Keep one ordered output writer. After opt-in, a record separator (0x1e)
   introduces bounded JSON control records (64 KiB including newline).
   Accepted pools can carry packed BGRA8/RGBA8 rectangles, up to 256 per
   publication. No pointers, row offsets or host handles come from the helper.
   Producer reservations can be dropped before the writer assigns a sequence.
   If slots are busy, an ordinary inline frame at the same stream position
   preserves delta order. Reset and resize retire the old pool before reuse.
4. The helper publishes the sequence with release ordering. The reader acquires
   it, validates the full batch, copies into recycled private storage while
   normalizing opaque BGRA, and releases the slot **before** queueing.
   This keeps GPU uploads, hidden sessions and MCP snapshots independent of
   helper memory. A broken delta chain requests one fresh base. Invalid control
   framing is a transport error, not a reason to reinterpret bytes as pixels.

## Ordered desktop drawing (P2)

Keep protocol version 1. Only a provider advertising both shared frames and
`graphicsCommands` receives `frameChannel.commands: true`. Without this opt-in
the helper emits ordinary pixel frames. A command header carries a per-connection
sequence, epoch, size and indexed CopyRect/SolidFill operations. For mixed batches,
exactly one pixel packet follows (shared or inline) and fills the remaining positions.
Never substitute the final pixels of a rectangle for an earlier source.

The host validates the complete batch before delivery. A copy reads the pre-copy
image, including for overlapping scrolls. Metal, D3D11 and WGPU stage through a
separate reusable texture; fills clear a renderable scratch surface, then copy
the requested area. The CPU mirror serves synchronous MCP snapshots and restores
the final image after renderer loss or partial submission failure. No per-frame
GPU readback is required. Paint diagnostics distinguish GPU draws from pixel uploads.

## Background composition and presentation (P2.5)

The [session compositor](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/compositor.rs)
is a long-lived, event-driven task per helper generation. The worker bridge wakes
it directly and requests a fresh base on broken delta chains. Each turn applies
ordered CPU updates, prepares immutable uploads, then rearms the input slot
without consulting the window. An idle or hidden, unobserved session parks.

The panel reads one output slot without waiting at each scheduled GPUI frame
callback. Normally the writer replaces unread packets, preserving dependent
edits or requesting a full texture refresh if the backlog exceeds the budget.
If a visible callback finds the notified packet being merged, the writer leaves
the next packet in the slot and folds newer edits into one bounded batch.
Consumption, hiding or window handoff releases that batch even if no more input
arrives. A renderer reset never blocks paint on an in-progress CPU batch.

Public MCP requests a snapshot between completed batches. A hidden observer
can capture frames without a window refresh. Shutdown and reconnection cancel
the old task and pending captures; a replacement starts with a fresh backing.

## Native desktop surfaces (P3)

Protocol v1 still starts with a conventional base. Only a helper advertising
`binaryFrames`, `sharedFrames` and `nativeSurfaces` receives
`frameChannel.nativeSurfaces`. After another independent BGRA desktop of at
least 1 MiB, the ordered writer can request two host-owned resources for the
current pool. The writer acknowledges both imports before using them. Small
updates, mixed draw batches and SPICE multi-display composition stay on P1/P2.
This transports decoded pixels; it does not change codec negotiation.

- macOS transfers IOSurface send rights to a temporary Mach inbox. GPUI
  retains the ticket with the Metal scene and every submitted command buffer.
- Windows duplicates DXGI NT handles into the child. The renderer opens the
  texture on its own device and holds the keyed mutex through scene replay.
  The normalized upload source in the L1 slot also serves snapshot requests.
- Linux passes linear DMA-BUFs over the private socket. Vulkan samples the
  image only if format, pitch, extent and import capabilities match. Otherwise
  the existing GPU buffer-to-texture copy is shared with background video.

The P1 slot sequence now covers the lifetime of a native read. A full pool
spills inline. A renderer rejection disables native writes for that pool and
wakes the compositor, even without new input. The first dependent CPU update
materializes the base once before applying ordered operations. MCP reads pixels
only for requested captures. A reset retires the old pool without reclaiming
in-flight resources. Run `cargo test -p oxideterm-gpui-remote-desktop --test native_desktop`
for the two-process fixture; on macOS it also renders the shared image with Metal.

### Next implementation gates

| Boundary | Required evidence before enabling |
| --- | --- |
| L1: shared pixels | Compare against L0 on macOS and Windows x64/ARM64 and Linux x64/ARM64/LoongArch64/RISC-V64. Test both mixed-version directions, helper exit, hidden views, resize and stalled consumers. |
| GPU commands | Compare overlapping VNC CopyRect in both directions, fills and ordered dirty batches against the CPU image. Use scratch storage for overlapping copies. Keep MCP snapshots tied to a completed frame, not permanent per-frame readback. |
| L2: decoded planes | Negotiate codec, format, plane offsets, strides and color metadata per stream. Measure GPU readback before preferring this route to software decode. |
| L3: shared native surfaces | Validate adapter identity, actual import and synchronization: IOSurface/Metal, DXGI/D3D11 or DMA-BUF/WGPU with matching modifiers. Probe at runtime; an architecture or decoder name alone is insufficient. Exercise GPU reset, sleep and fallback. |

### Compare L0 and L1

```sh
cargo test --locked -p oxideterm-remote-desktop --lib -- graphics::
cargo bench --locked -p oxideterm-remote-desktop --bench frame_ipc
cargo bench --locked -p oxideterm-remote-desktop --bench frame_ipc -- --verify-helper vnc /path/to/oxideterm-vnc-helper
```

The [benchmark](../../crates/desktop/oxideterm-remote-desktop/benches/frame_ipc.rs)
launches itself as a child through the production worker. It measures one
`RequestFrame` round trip at a time through stdio, BGRA normalization, delivery
and CPU surface application. CSV reports the equivalent L0 response size (including header), actual
out-of-band pixel bytes per sample and p50/p95 microseconds after five warmups
and 40 samples. It also checks resize, busy-slot spill, staged regions and
multi-display gaps outside timed samples. The fixtures exclude networking,
decoding, GPUI pacing and GPU presentation. Use `--verify-helper` with
`rdp`, `vnc` or `spice` and a matching executable to exercise its preview
path with sharing both disabled and enabled, checking every pixel after resize.

Initial L0 reference (Apple M5, macOS 26.6.2, Rust 1.100.1, optimized bench):

| Fixture | Response bytes | p50 | p95 |
| --- | ---: | ---: | ---: |
| RDP · 1920×1080 full RGBA | 8,294,536 | 1,482 µs | 1,583 µs |
| VNC · 3840×2160, eight 128×64 BGRA regions | 263,509 | 61 µs | 71 µs |
| SPICE · 3840×2160 full BGRA | 33,177,737 | 5,327 µs | 5,595 µs |

## Video decode policy and diagnostics

[`session/decode.rs`](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/decode.rs) coordinates `VideoDecodePreference` (`Automatic`, `Prefer hardware`, and `Software only`) across global defaults, per-connection RDP/VNC/SPICE forms, and the live display menu. Changing policy updates the active helper request ID so stale `VideoDecodeStatus` events from earlier preferences are ignored. Live diagnostics surface the actual active backend (`VideoToolbox`, `D3D11`, `VA-API`, `NVDEC`, `V4L2`, `CPU`, or `Mixed`), negotiated codec (`H.264`, `H.265`, `VP8`, `VP9`, `MJPEG`), hardware vs. software frame counts, fallback count, and attention states (`Unavailable`, `ResourceLimit`, `Failed`, `ReconnectRequired`).

## Separate playback, capture and routing

The [PCM crate](../../crates/media/oxideterm-pcm-audio/src/lib.rs) provides native [playback](../../crates/media/oxideterm-pcm-audio/src/playback.rs), [bounded whole-frame queuing](../../crates/media/oxideterm-pcm-audio/src/queue.rs), and [capture](../../crates/media/oxideterm-pcm-audio/src/capture.rs). Playback opens the output device off the protocol reader thread and pushes complete interleaved PCM frames into `BoundedPcmQueue`, discarding stale frames on overload rather than stalling protocol reads. Desktop protocol channels and their opt-ins are separate from the host's output routing. On macOS the session takes a lease from the shared [routing arbiter](../../crates/media/oxideterm-pcm-audio/src/host_routing.rs) when the helper requests it and releases it on shutdown or reset. Match routing replies to the active generation. Do not couple microphone permission to playback or grant clipboard, file or device operations as a side effect of enabling audio.

## Route approved MCP actions through the feature

The [Public MCP host](../../crates/ai/oxideterm-public-mcp-host/src/desktops.rs) registers client-scoped desktop references for saved profiles and bounds frame and clipboard observations. [Session gesture handling](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/gesture.rs) validates frame lineage and bounds, stops on local takeover and releases held input. Approval, capability revocation and gesture ownership belong above the codec. A returned PNG shows observed desktop state; it does not establish that an interaction achieved its intent.

## Verify the changed boundary

Use the [verification matrix](verification.md). Framing, base-frame recovery and provider option behavior belong in the protocol crate. Session teardown, stale delivery, geometry and input takeover belong in the GPUI feature crate. For a real resize, verify the server's negotiated resolution, the next base frame's size and resumed mouse/keyboard input. Run helper-specific checks in the [plugin repository](https://github.com/AnalyseDeCircuit/oxideterm-plugins); its release is separate from the [main-app release](release-process.md).
