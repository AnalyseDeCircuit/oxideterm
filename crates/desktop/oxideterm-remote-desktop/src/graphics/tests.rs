// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

const BGRA: RemoteDesktopFrameFormat = RemoteDesktopFrameFormat::Bgra8;
const BASE: RemoteDesktopRect = RemoteDesktopRect::new(0, 0, 8, 4);
const DELTA: RemoteDesktopRect = RemoteDesktopRect::new(6, 1, 2, 3);

fn offer() -> PoolOffer {
    serde_json::from_str(
        r#"{"version":1,"poolId":42,"graphicsEpoch":7,"size":{"width":8,"height":4},"format":"bgra8","slots":2}"#,
    )
    .unwrap()
}

fn pool() -> (FramePublisher, FrameReceiver) {
    let layout = PoolOffer::negotiate(Some(offer()), &[BGRA], 256)
        .unwrap()
        .unwrap();
    let (ack, publisher) = layout.accept(256).unwrap();
    (
        publisher,
        FrameReceiver::activate(layout, Some(ack)).unwrap(),
    )
}

fn read(receiver: &mut FrameReceiver, frame: FrameReady) -> ReadLease {
    match receiver.receive(frame).unwrap() {
        FrameDecision::Read(lease) => lease,
        decision => panic!("expected a readable frame, got {decision:?}"),
    }
}

#[test]
fn binary_transport_remains_active_until_a_matching_pool_is_mapped() {
    for (candidate, formats, budget) in [
        (None, &[BGRA][..], 256),
        (
            Some(PoolOffer {
                version: 2,
                ..offer()
            }),
            &[BGRA],
            256,
        ),
        (Some(offer()), &[RemoteDesktopFrameFormat::Rgba8], 256),
        (Some(offer()), &[BGRA], 255),
    ] {
        assert_eq!(PoolOffer::negotiate(candidate, formats, budget), Ok(None));
    }

    let layout = PoolOffer::negotiate(Some(offer()), &[BGRA], 256)
        .unwrap()
        .unwrap();
    assert_eq!(layout.mapping_bytes(), 256);
    assert!(matches!(
        layout.accept(255),
        Err(GraphicsError::MappingLength)
    ));
    assert!(FrameReceiver::activate(layout, None).is_none());
    let stale = PoolAccepted {
        version: 1,
        pool_id: NonZeroU64::new(41).unwrap(),
    };
    assert!(FrameReceiver::activate(layout, Some(stale)).is_none());

    let oversized = PoolOffer {
        size: RemoteDesktopSize {
            width: u32::MAX,
            height: 4,
        },
        ..offer()
    };
    assert_eq!(
        PoolOffer::negotiate(Some(oversized), &[BGRA], usize::MAX),
        Err(GraphicsError::InvalidPool)
    );
}

#[test]
fn invalid_batch_cannot_cross_slots_or_advance_the_frame_chain() {
    let (_, mut receiver) = pool();
    let ticket = FrameTicket {
        pool_id: offer().pool_id,
        slot: 1,
        sequence: NonZeroU64::MIN,
    };
    for regions in [
        vec![],
        vec![DELTA, RemoteDesktopRect::new(u32::MAX, 0, 2, 1)],
        vec![BASE, DELTA],
        vec![RemoteDesktopRect::new(0, 0, 1, 1); REMOTE_DESKTOP_MAX_FRAME_UPDATE_BATCH_REGIONS + 1],
    ] {
        assert!(matches!(
            receiver.receive(FrameReady { ticket, regions }),
            Err(GraphicsError::InvalidRegions)
        ));
    }
    assert!(matches!(
        receiver.receive(FrameReady {
            ticket: FrameTicket { slot: 2, ..ticket },
            regions: vec![BASE],
        }),
        Err(GraphicsError::InvalidSlot)
    ));
    let lease = read(
        &mut receiver,
        FrameReady {
            ticket,
            regions: vec![BASE],
        },
    );
    assert_eq!(lease.payload_range(), 128..256);
}

#[test]
fn outstanding_reads_block_reuse_and_late_releases_cannot_free_new_pixels() {
    let (mut publisher, mut receiver) = pool();
    let base = publisher.begin(&[BASE]).unwrap().unwrap().publish();
    let first = read(&mut receiver, base);
    let regions = [DELTA, RemoteDesktopRect::new(0, 0, 1, 1)];
    let write = publisher.begin(&regions).unwrap().unwrap();
    assert_eq!(write.payload_range(), 128..156);
    let second = read(&mut receiver, write.publish());
    assert_eq!(second.regions(), regions);
    assert_eq!(second.payload_range(), 128..156);
    assert!(publisher.begin(&[DELTA]).unwrap().is_none());

    let released = receiver.complete(second).unwrap();
    publisher.release(released).unwrap();
    drop(publisher.begin(&[BASE]).unwrap().unwrap());
    let next = publisher.begin(&[DELTA]).unwrap().unwrap().publish();
    assert_eq!((next.ticket.slot, next.ticket.sequence.get()), (1, 3));
    let third = read(&mut receiver, next);
    assert_eq!(
        publisher.release(released),
        Err(GraphicsError::InvalidLease)
    );
    assert!(publisher.begin(&[BASE]).unwrap().is_none());
    let forged = FrameReady {
        ticket: FrameTicket {
            sequence: NonZeroU64::new(4).unwrap(),
            ..third.ticket()
        },
        regions: vec![BASE],
    };
    assert!(matches!(
        receiver.receive(forged),
        Err(GraphicsError::SlotBusy)
    ));
    publisher
        .release(receiver.complete(first).unwrap())
        .unwrap();
    assert_eq!(
        publisher.begin(&[BASE]).unwrap().unwrap().payload_range(),
        0..128
    );
}

#[test]
fn missing_delta_requires_one_new_base_without_releasing_old_reads() {
    let (_, mut receiver) = pool();
    let frame = |sequence, slot, rect| FrameReady {
        ticket: FrameTicket {
            pool_id: offer().pool_id,
            slot,
            sequence: NonZeroU64::new(sequence).unwrap(),
        },
        regions: vec![rect],
    };
    let first = read(&mut receiver, frame(1, 0, BASE));
    let mut retired = frame(9, 0, BASE);
    retired.ticket.pool_id = NonZeroU64::new(41).unwrap();
    assert!(matches!(
        receiver.receive(retired),
        Ok(FrameDecision::Stale)
    ));
    for (sequence, expected) in [(3, true), (4, false)] {
        let delta = frame(sequence, 1, DELTA);
        let ticket = delta.ticket;
        assert!(matches!(
            receiver.receive(delta),
            Ok(FrameDecision::Discard { request_base, release })
                if request_base == expected && release == ticket
        ));
    }
    let recovered = read(&mut receiver, frame(7, 1, BASE));
    assert_eq!(receiver.complete(first).unwrap().sequence.get(), 1);
    let next = read(&mut receiver, frame(8, 0, DELTA));
    assert_eq!(next.payload_range(), 0..24);
    assert_eq!(receiver.complete(recovered).unwrap().sequence.get(), 7);
}
