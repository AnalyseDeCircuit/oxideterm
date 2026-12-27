# Remote Desktop Host and Helpers

[简体中文](zh-Hans/remote-desktop.md)

The desktop host owns saved profiles, credentials, certificate decisions, SSH gateway leases, and the interactive viewer. RDP, VNC and SPICE protocol engines run out of tree as marketplace helpers. Put framing and profile behavior in `oxideterm-remote-desktop`, session and viewer behavior in `oxideterm-gpui-remote-desktop`, and reusable native PCM capture or playback in `oxideterm-pcm-audio`. The main app mounts the feature and bridges window, settings and plugin lifecycle.

## Find the owner

| Change | Start here |
| --- | --- |
| Connection options or external profile import | [Desktop model](../../crates/desktop/oxideterm-remote-desktop/src/model.rs), [RDP import](../../crates/desktop/oxideterm-remote-desktop/src/rdp_file.rs), [SPICE `.vv` import](../../crates/desktop/oxideterm-remote-desktop/src/spice_vv.rs) |
| Plugin discovery and capabilities | [Registry projection](../../crates/plugin/oxideterm-plugin-registry/src/registry.rs), [workspace activation gate](../../crates/plugin/oxideterm-gpui-plugins/src/plugin_entity.rs), [provider model](../../crates/desktop/oxideterm-remote-desktop/src/provider.rs) |
| Helper launch, shutdown and wire framing | [Worker](../../crates/desktop/oxideterm-remote-desktop/src/worker.rs), [child process](../../crates/desktop/oxideterm-remote-desktop/src/helper_process.rs), [requests/events](../../crates/desktop/oxideterm-remote-desktop/src/helper_protocol.rs), [codec](../../crates/desktop/oxideterm-remote-desktop/src/codec.rs) |
| Session state, viewport and input | [Feature session and workspace registry](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session.rs), [session lifecycle](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/lifecycle.rs), [interaction](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/interaction.rs), [panel](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/panel.rs) |
| Clipboard, transfers and devices | [Clipboard](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/clipboard.rs), [VNC vendor files](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/vendor_files.rs), [SPICE controls](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/spice.rs) |
| Desktop mount and window requests | [Main-app integration](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop.rs), [window/session bridge](../../crates/app/oxideterm-gpui-app/src/workspace/remote_desktop/session.rs) |

## Resolve the provider before starting a session

The [plugin marketplace](https://github.com/AnalyseDeCircuit/oxideterm-plugins) owns helper engines and packages. SPICE adapts the separately maintained [OxideSpice](https://github.com/AnalyseDeCircuit/OxideSpice) helper. The host resolves a trusted, enabled and compatible installed provider for the requested protocol. Published `remote-desktop` manifests and `helper` manifests resolve to the same helper plan; new manifests use feature `remote-desktop`, protocol `oxideterm-remote-desktop` and version 1. The host also validates the contributed `remoteDesktop.protocolVersion`. Generic helper manifests require host 2.2.2 or newer. Read the [plugin compatibility contract](../../.agents/skills/oxideterm-plugin-compatibility/SKILL.md) before changing this path.

The desktop session launches the helper over its binary stdio protocol outside the ordinary plugin supervisor. Do not treat the built-in preview provider registry as a production engine. Provider declarations describe possible features, session options opt into them, and the server or guest agent may still need to negotiate them. Diagnose a missing control at all three boundaries.

On replacement or removal, stop and reap the matching helper before touching its executable. `RemoteDesktopWorkspaceEntity::stop_plugins` returns worker handles for that purpose. Session teardown cancels retry, retires the worker generation, releases audio routing and drops the gateway lease. A stale worker event must not update a replacement session. A hidden or detached viewer can keep the existing helper; mounting and frame visibility do not decide session lifetime.

## Keep credentials and endpoints distinct

`StartConnect` tells the worker whether credentials are available; the password is sent separately in response to a challenge. The [certificate path](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/certificate.rs) keeps validation and user decisions in the host. Through an SSH gateway the dial endpoint may be loopback while the verified server identity remains the original host. A SPICE `.vv` can carry an expiring ticket and TLS or proxy settings; treat those contents as sensitive and preserve the requested route and verification settings during import. See [secrets and sensitive data](secrets-and-sensitive-data.md).

## Diagnose resize, frames and input in that order

1. **Check negotiation.** “Fit current window” asks the helper to resize the remote display when supported. “Follow window size” debounces layout-driven requests. A fixed resolution disables following; active multi-monitor configuration owns the display layout. “Stretch to fill” changes local paint bounds only.
2. **Check the next base frame.** The [frame queue](../../crates/desktop/oxideterm-remote-desktop/src/frame_queue.rs) tracks epochs and full/delta frames. After a reset or broken delta chain, keep the last complete picture until a new base arrives. A hidden viewer must not accumulate an unbounded delta chain; a visible viewer or active Public MCP observer can consume the current frame. If a guest reports a new resolution but the picture freezes, inspect the helper's protocol reactivation and next base frame before debugging GPUI. In the RDP helper, new-size graphics can arrive before the final xrdp Font Map message.
3. **Check paint and targeting.** [State](../../crates/desktop/oxideterm-gpui-remote-desktop/src/state.rs) applies deltas to the CPU buffer and [painting](../../crates/desktop/oxideterm-gpui-remote-desktop/src/view.rs) uploads changed regions to a reusable dynamic texture. Framebuffer size changes recreate the matching texture; renderer reset requires a full upload. Routine frame updates invalidate the panel, not the workspace. Map absolute input through the same painted bounds, including stretch. Relative pointer capture follows the reported mode and releases on Escape, blur or teardown along with held buttons.

## Accelerated graphics: protocol foundation

**Current runtime: L0.** All three helpers still use binary stdio. The
[graphics module](../../crates/desktop/oxideterm-remote-desktop/src/graphics.rs)
defines the first shared-memory contract, not an enabled transport. Its version
is independent of the marketplace protocol. Transport support is local to a
worker, separate from the remote server's `NegotiatedCapabilities`.

### How to add L1 without changing v1

1. Keep `StartConnect` and the existing event stream usable without a handshake.
   Only explicitly compatible peers may open a private, worker-scoped resource
   channel. Never send an unknown message to an old peer, wait for an old
   peer to reply, or accept an arbitrary path or process-local handle as a mapping.
   Limit control messages **before** deserialization. Do not put native handles,
   credentials or pixel contents in metadata or traces.
2. The host proposes a unique `poolId` for one graphics epoch, one format and
   1–4 slots. Both sides check `PoolOffer::negotiate` against their own formats
   and **total** byte budget before allocation. Use checked dimensions, never
   clamp a peer's metadata. The helper compares the OS mapping length with
   `mapping_bytes()` before accepting. Only a matching `PoolAccepted` activates
   the receiver. Missing support, insufficient budget or no acknowledgment
   leaves both sides on L0.
3. Each slot fits one full surface. Pack up to 256 BGRA8 or RGBA8 rectangles
   contiguously in command order, with no row padding. The receiver derives
   offsets and validates the entire batch before reading. A single full-size
   rectangle is a base. The first shared frame must be a base; keep the last
   good image visible until it arrives. Serialize the cutover with the last
   L0 frame; never interleave two independent delta streams.
4. The helper calls `begin`, writes the indicated range, synchronizes and
   publishes. If all slots are busy, retain damage or regenerate a base;
   never stall input or audio. Apply frames in sequence. A gap or discarded
   delta requires one base request. Return discarded tickets immediately.
   Call `complete` for reads only after the last CPU user or GPU fence finishes,
   then send the exact ticket back to `release`. Completion may be out of order.
   A ticket is flow control, not a memory fence or proof of immutable bytes.
5. On resize, reconnect, device loss or a protocol violation, retire the pool.
   Keep mappings alive for outstanding reads and count them against the budget.
   Reject old notifications. Recover with a fresh base on a new pool or L0.
   The native transport owns synchronization, mapping lifetime and teardown.

### Next implementation gates

| Boundary | Required evidence before enabling |
| --- | --- |
| L1: shared pixels | Compare against L0 on macOS and Windows x64/ARM64 and Linux x64/ARM64/LoongArch64/RISC-V64. Test both mixed-version directions, helper exit, hidden views, resize and stalled consumers. |
| GPU commands | Compare overlapping VNC CopyRect in both directions, fills and ordered dirty batches against the CPU image. Use scratch storage for overlapping copies. Keep MCP snapshots tied to a completed frame, not permanent per-frame readback. |
| L2: decoded planes | Negotiate codec, format, plane offsets, strides and color metadata per stream. Measure GPU readback before preferring this route to software decode. |
| L3: shared native surfaces | Validate adapter identity, actual import and synchronization: IOSurface/Metal, DXGI/D3D11 or DMA-BUF/WGPU with matching modifiers. Probe at runtime; an architecture or decoder name alone is insufficient. Exercise GPU reset, sleep and fallback. |

### Reproduce the L0 baseline

```sh
cargo test --locked -p oxideterm-remote-desktop --lib -- graphics::
cargo bench --locked -p oxideterm-remote-desktop --bench frame_ipc
```

The [benchmark](../../crates/desktop/oxideterm-remote-desktop/benches/frame_ipc.rs)
launches itself as a child through the production worker. It measures one
`RequestFrame` round trip at a time through stdio, BGRA normalization, delivery
and CPU surface application. CSV reports encoded response bytes (header
included) and p50/p95 microseconds after five warmups and 40 samples. The
protocol names identify synthetic post-decode fixtures, not live servers.
Compare **the same fixture** across transports. This excludes connection
startup, network, decoding, GPUI pacing, GPU upload and display latency.

Initial L0 reference (Apple M5, macOS 26.6.2, Rust 1.100.1, optimized bench):

| Fixture | Response bytes | p50 | p95 |
| --- | ---: | ---: | ---: |
| RDP · 1920×1080 full RGBA | 8,294,536 | 1,482 µs | 1,583 µs |
| VNC · 3840×2160, eight 128×64 BGRA regions | 263,509 | 61 µs | 71 µs |
| SPICE · 3840×2160 full BGRA | 33,177,737 | 5,327 µs | 5,595 µs |

## Separate playback, capture and routing

The [PCM crate](../../crates/media/oxideterm-pcm-audio/src/lib.rs) provides native [playback](../../crates/media/oxideterm-pcm-audio/src/playback.rs) and [capture](../../crates/media/oxideterm-pcm-audio/src/capture.rs). Desktop protocol channels and their opt-ins are separate from the host's output routing. On macOS the session takes a lease from the shared [routing arbiter](../../crates/media/oxideterm-pcm-audio/src/host_routing.rs) when the helper requests it and releases it on shutdown or reset. Match routing replies to the active generation. Do not couple microphone permission to playback or grant clipboard, file or device operations as a side effect of enabling audio.

## Route approved MCP actions through the feature

The [Public MCP host](../../crates/ai/oxideterm-public-mcp-host/src/desktops.rs) registers client-scoped desktop references for saved profiles and bounds frame and clipboard observations. [Session gesture handling](../../crates/desktop/oxideterm-gpui-remote-desktop/src/session/gesture.rs) validates frame lineage and bounds, stops on local takeover and releases held input. Approval, capability revocation and gesture ownership belong above the codec. A returned PNG shows observed desktop state; it does not establish that an interaction achieved its intent.

## Verify the changed boundary

Use the [verification matrix](verification.md). Framing, base-frame recovery and provider option behavior belong in the protocol crate. Session teardown, stale delivery, geometry and input takeover belong in the GPUI feature crate. For a real resize, verify the server's negotiated resolution, the next base frame's size and resumed mouse/keyboard input. Run helper-specific checks in the [plugin repository](https://github.com/AnalyseDeCircuit/oxideterm-plugins); its release is separate from the [main-app release](release-process.md).
