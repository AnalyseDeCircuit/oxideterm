// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{RemoteDesktopFrameSnapshot, state::FrameComposition};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::{Notify, oneshot};

struct SnapshotRequest {
    after_generation: Option<u64>,
    reply: oneshot::Sender<Option<RemoteDesktopFrameSnapshot>>,
}

/// A session owns one long-lived task per helper generation. Neither an idle
/// session nor a hidden desktop without observers occupies an executor thread.
pub(super) struct DesktopCompositor {
    input: Arc<Notify>,
    output: async_channel::Receiver<FrameComposition>,
    snapshots: tokio::sync::mpsc::Sender<SnapshotRequest>,
    shared: Arc<Signals>,
    _task: Task<()>,
}

#[derive(Default)]
struct Signals {
    notice: AtomicBool,
    display_waiting: AtomicBool,
    visible: AtomicBool,
    stopped: AtomicBool,
    generation: AtomicU64,
}

impl Signals {
    fn publish(
        &self,
        tx: &async_channel::Sender<FrameComposition>,
        mut packet: FrameComposition,
    ) -> bool {
        if self.display_waiting.load(Ordering::Acquire) {
            packet.reserve_refresh();
        }
        let changed = packet.lineage_changed;
        let version = packet.generation();
        // There is a single sender. A consumer can only make more room.
        tx.try_send(packet)
            .expect("single-writer presentation slot must be available");
        self.generation.store(version, Ordering::Release);
        (changed || self.visible.load(Ordering::Acquire))
            && !self.notice.swap(true, Ordering::AcqRel)
    }

    fn take_latest(
        &self,
        output: &async_channel::Receiver<FrameComposition>,
        display_tick: bool,
    ) -> Option<FrameComposition> {
        // Clear first so a publication during an empty-slot race can rearm the notice.
        let notified = self.notice.swap(false, Ordering::AcqRel);
        let packet = output.try_recv().ok();
        // Repainting an existing texture on activation is not a missed publication.
        if packet.is_none() && notified && display_tick && self.visible.load(Ordering::Acquire) {
            self.display_waiting.store(true, Ordering::Release);
        }
        packet
    }
}

impl Drop for DesktopCompositor {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.input.notify_one();
        // Dropping the owned Task cancels the waiter. An already executing
        // quantum checks stopped before it can enqueue another UI notice.
    }
}

impl DesktopCompositor {
    pub(super) fn start(
        session: &RemoteDesktopSessionEntity,
        generation: u64,
        slot: RemoteDesktopFrameDeliverySlot,
        wake: &mut RemoteDesktopWorkerWake,
        cx: &Context<RemoteDesktopSessionEntity>,
    ) -> Self {
        let input = Arc::new(Notify::new());
        wake.route_frames(input.clone());
        let (tx, output) = async_channel::bounded::<FrameComposition>(1);
        // Dropping the sole receiver must drop queued replies even when a
        // waiting capture still owns a sender during helper replacement.
        let (snapshots, mut requests) = tokio::sync::mpsc::channel::<SnapshotRequest>(1);
        let shared = Arc::new(Signals::default());
        shared
            .visible
            .store(session.ui_frame_visible, Ordering::Release);
        let signals = shared.clone();
        let unread = output.clone();
        let frames = input.clone();
        let mut work = session.state.new_stream();
        let delivery = session.delivery_tx.clone();
        let tab_id = session.tab_id;
        let wake = wake.clone();
        let task = cx.background_spawn(async move {
            // Normally empty. After a missed tick the window gets one stable
            // packet while newer edits continue into a single bounded tail.
            let mut deferred: Option<FrameComposition> = None;
            loop {
                tokio::select! {
                    _ = frames.notified() => {},
                    request = requests.recv() => {
                        let Some(SnapshotRequest { after_generation, reply }) = request else { break };
                        // Snapshot only complete batches, and only on demand.
                        if !reply.is_closed() && !signals.stopped.load(Ordering::Acquire) {
                            let _ = reply.send(work.snapshot(after_generation));
                        }
                        continue;
                    }
                }
                if signals.stopped.load(Ordering::Acquire) || wake.is_stopped() {
                    break;
                }
                let reserved =
                    !unread.is_empty() && signals.display_waiting.load(Ordering::Acquire);
                let packet = if !reserved && let Some(mut tail) = deferred.take() {
                    // Cancellation (hide or handoff) can leave the reserved
                    // prefix unread. Rejoin it before publishing the tail.
                    if let Ok(prefix) = unread.try_recv() {
                        tail.absorb(prefix);
                    }
                    tail
                } else {
                    if !slot.is_visible() {
                        continue;
                    }
                    let packet = if reserved {
                        work.compose_deferred(&slot, &mut deferred)
                    } else {
                        work.compose_latest(&slot, &unread)
                    };
                    packet.route_surface_failure(&frames);
                    if packet.stats.native_recovery_required {
                        crate::worker::send_remote_desktop_worker_delivery(
                            &delivery, &wake,
                            RemoteDesktopWorkerDelivery::FrameRecoveryRequired { tab_id, generation },
                        );
                    }
                    work = packet.successor();
                    packet
                };
                if signals.stopped.load(Ordering::Acquire) || wake.is_stopped() {
                    break;
                }
                if packet.stats.events != 0 {
                    if reserved {
                        signals
                            .generation
                            .store(packet.generation(), Ordering::Release);
                        deferred = Some(packet);
                    } else if signals.publish(&tx, packet) {
                        if delivery
                            .send(RemoteDesktopWorkerDelivery::FrameReady { tab_id, generation })
                            .is_err()
                        {
                            break;
                        }
                        wake.mark();
                    }
                }
                // Clear then recheck: an arrival either owns the next wake
                // or belongs to this continuation. No window callback rearms us.
                if slot.complete_delivery() && slot.is_visible() && slot.mark_frame_ready_queued() {
                    frames.notify_one();
                    tokio::task::yield_now().await;
                }
            }
        });
        Self {
            input,
            output,
            snapshots,
            shared,
            _task: task,
        }
    }

    pub(super) fn has_output(&self) -> bool {
        !self.output.is_empty()
    }

    pub(super) fn take_latest(&self, display_tick: bool) -> Option<FrameComposition> {
        let packet = self.shared.take_latest(&self.output, display_tick);
        if packet.is_some() {
            self.release_display();
        }
        packet
    }

    pub(super) fn release_display(&self) {
        if self.shared.display_waiting.swap(false, Ordering::AcqRel) {
            // A final deferred update still needs publishing if input has stopped.
            self.input.notify_one();
        }
    }

    pub(super) fn set_visible(&self, visible: bool, resume: bool) {
        self.shared.visible.store(visible, Ordering::Release);
        if !visible {
            self.release_display();
        }
        if resume {
            self.input.notify_one();
        }
    }

    pub(super) fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    pub(super) fn snapshot(
        &self,
        after_generation: Option<u64>,
        cx: &App,
    ) -> Task<Result<RemoteDesktopFrameSnapshot, String>> {
        let requests = self.snapshots.clone();
        let signals = self.shared.clone();
        cx.background_spawn(async move {
            if signals.stopped.load(Ordering::Acquire) {
                return Err("Desktop session closed".into());
            }
            let (reply, receive) = oneshot::channel();
            requests
                .send(SnapshotRequest {
                    after_generation,
                    reply,
                })
                .await
                .map_err(|_| "Desktop session closed")?;
            let snapshot = receive.await.map_err(|_| "Desktop session closed")?;
            if signals.stopped.load(Ordering::Acquire) {
                return Err("Desktop session closed".into());
            }
            snapshot.ok_or_else(|| "The remote desktop has not produced a framebuffer".into())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_remote_desktop::{
        RemoteDesktopFrame, RemoteDesktopFrameFormat::Bgra8, RemoteDesktopFrameUpdate,
        RemoteDesktopHelperEvent as Event, RemoteDesktopRect,
    };

    #[gpui::test]
    async fn missed_display_tick_reserves_one_upload_while_composition_continues(
        cx: &mut gpui::TestAppContext,
    ) {
        use oxideterm_remote_desktop::graphics::Draw;

        let window = cx.add_window(|_, _| gpui::EmptyView);
        let protocol = RemoteDesktopProtocol::Vnc;
        let slot = RemoteDesktopFrameDeliverySlot::new();
        let mut wake = RemoteDesktopWorkerWake::default();
        let session = cx.new(|_| {
            RemoteDesktopSessionEntity::new(
                TabId(41),
                preview_remote_desktop_profile(protocol),
                oxideterm_remote_desktop::builtin_preview_provider_manifest(protocol).unwrap(),
                None,
                PathBuf::new(),
                slot.clone(),
                window.into(),
            )
        });
        let compositor = session.update(cx, |s, cx| {
            s.set_frame_visibility(true, cx);
            DesktopCompositor::start(s, 1, slot.clone(), &mut wake, cx)
        });
        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        let base = |value| Event::Frame {
            frame: RemoteDesktopFrame::new(size, Bgra8, [value, 2, 3, 255].repeat(2)),
        };
        let submit = |cx: &mut gpui::TestAppContext, event| {
            assert!(slot.push(event).frame_ready);
            compositor.input.notify_one();
            cx.run_until_parked();
        };
        let miss = || {
            // Hold the producer's end of the slot empty across the tick.
            // The next full frame supersedes the withdrawn packet.
            let _withdrawn = compositor.output.try_recv().unwrap();
            assert!(compositor.take_latest(true).is_none());
        };
        submit(cx, base(1));
        assert!(wake.take());
        miss();
        submit(cx, base(4));
        assert!(wake.take());
        let fill = Draw::SolidFill {
            bgra: [7, 8, 9, 255],
        };
        let copy = Draw::CopyRect { x: 0, y: 0 };
        for (x, draw) in [(0, fill), (1, copy)] {
            submit(
                cx,
                Event::FrameUpdate {
                    update: draw.update(size, RemoteDesktopRect::new(x, 0, 1, 1)),
                },
            );
        }
        let snapshot = cx.read(|app| compositor.snapshot(None, app)).await.unwrap();
        assert_eq!(snapshot.bgra_bytes, [7, 8, 9, 255].repeat(2));
        assert!(!wake.take());
        let present = |cx: &mut gpui::TestAppContext| {
            let packet = compositor.take_latest(true).unwrap();
            session.update(cx, |s, _| {
                s.state.publish_composition(packet);
                s.state.frame_surface().unwrap()
            })
        };
        let surface = present(cx);
        let uploads = surface.pending_texture_uploads(1);
        assert_eq!(uploads[0].bytes.as_slice(), [4, 2, 3, 255].repeat(2));
        surface.acknowledge_texture_uploads(&uploads);

        // No further network input: consuming the prefix must flush the tail.
        cx.run_until_parked();
        assert!(wake.take());
        let tail = present(cx).pending_texture_uploads(1);
        assert_eq!(
            tail.iter().map(|u| u.draw).collect::<Vec<_>>(),
            [Some(fill), Some(copy)]
        );

        // Hiding before the next tick must release the slot, even with MCP active.
        submit(cx, base(5));
        miss();
        submit(cx, base(6));
        submit(cx, base(7));
        compositor.set_visible(false, false);
        cx.run_until_parked();
        let newest = compositor.take_latest(false).unwrap();
        assert_eq!(newest.generation(), compositor.generation());
        assert_eq!(
            newest.snapshot(None).unwrap().bgra_bytes,
            [7, 2, 3, 255].repeat(2)
        );
    }

    #[gpui::test]
    fn hidden_epoch_notice_survives_an_empty_slot_during_folding(cx: &mut gpui::TestAppContext) {
        let window = cx.add_window(|_, _| gpui::EmptyView);
        let protocol = RemoteDesktopProtocol::Vnc;
        let slot = RemoteDesktopFrameDeliverySlot::new();
        let mut session = RemoteDesktopSessionEntity::new(
            TabId(40),
            preview_remote_desktop_profile(protocol),
            oxideterm_remote_desktop::builtin_preview_provider_manifest(protocol).unwrap(),
            None,
            PathBuf::new(),
            slot.clone(),
            window.into(),
        );
        let signals = Signals::default();
        let (tx, output) = async_channel::bounded(1);
        let mut work = session.state.new_stream();
        let base = |width, epoch| Event::Frame {
            frame: RemoteDesktopFrame::new(
                RemoteDesktopSize { width, height: 1 },
                Bgra8,
                [1, 2, 3, 255].repeat(width as usize),
            )
            .with_graphics_epoch(epoch),
        };
        slot.push(base(1, 1));
        let initial = work.compose(&slot, false);
        work = initial.successor();
        assert!(signals.publish(&tx, initial));
        session
            .state
            .publish_composition(signals.take_latest(&output, false).unwrap());
        assert_eq!(session.input_frame_size(1).unwrap().width, 1);

        let size = RemoteDesktopSize {
            width: 2,
            height: 1,
        };
        slot.push(base(2, 2));
        let resized = work.compose(&slot, false);
        work = resized.successor();
        assert!(signals.publish(&tx, resized));
        let delta = || Event::FrameUpdate {
            update: RemoteDesktopFrameUpdate::new(
                size,
                RemoteDesktopRect::new(1, 0, 1, 1),
                Bgra8,
                vec![7, 8, 9, 255],
            )
            .with_graphics_epoch(2),
        };
        slot.push(delta());
        let mut next = work.compose(&slot, false);
        work = next.successor();

        // The producer has taken the base. Deliver the first notice before
        // returning the merged result, without relying on sleeps or thread timing.
        let unread = output.try_recv().unwrap();
        assert!(signals.take_latest(&output, false).is_none());
        next.absorb(unread);
        assert!(
            signals.publish(&tx, next),
            "the hidden consumer needs a replacement notice"
        );
        session
            .state
            .publish_composition(signals.take_latest(&output, false).unwrap());
        assert_eq!(session.input_frame_size(2).unwrap(), size);
        assert!(session.input_frame_size(1).is_err());
        assert_eq!(
            session.state.frame_snapshot().unwrap().bgra_bytes,
            [1, 2, 3, 255, 7, 8, 9, 255]
        );

        slot.push(delta());
        assert!(
            !signals.publish(&tx, work.compose(&slot, false)),
            "ordinary hidden updates stay silent"
        );
    }
}
