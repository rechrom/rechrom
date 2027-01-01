use super::*;
use interaction_input::host::{
    host_event_clock::HostEventClock,
    input_event::{TouchEvent, TouchEventType},
};
use interaction_input::platform::widget::input::frame_aligned_input_queue::FrameAlignedInputQueue;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn touch_batch_preserves_timing_and_requires_scroll_ack_before_async_dispatch() {
    use interaction_input::host::input_event::{TouchPoint, TouchPointState};
    let queue = FrameAlignedInputQueue::new(
        Arc::new(HostEventClock),
        ScrollPreferences::default(),
        Some(Box::new(GestureDetectionEngine::default())),
    );
    let mut router = queue.TouchRouter();
    let now = Instant::now();
    let touch = |id, kind, ms, x| TouchEvent {
        timestamp: Some(now + Duration::from_millis(ms)),
        unique_touch_event_id: id,
        r#type: kind,
        points: vec![TouchPoint {
            position: interaction_input::host::input_event::Offset { x, y: 40. },
            state: match kind {
                TouchEventType::kStart => TouchPointState::kPressed,
                TouchEventType::kEnd => TouchPointState::kReleased,
                _ => TouchPointState::kMoved,
            },
            radius_x: 5.,
            radius_y: 5.,
            ..Default::default()
        }],
        ..Default::default()
    };
    // A stale router cannot consume the caller's native contact.
    let mut stale = touch(9, TouchEventType::kStart, 0, 0.);
    assert!(router.Admit(&mut stale, now, 2., 0).is_none());
    assert_eq!(stale.unique_touch_event_id, 9);
    assert_eq!(stale.points.len(), 1);

    let mut down = touch(1, TouchEventType::kStart, 0, 0.);
    let mut first = touch(2, TouchEventType::kMove, 10, 40.);
    let (_, start_ack) = router.Admit(&mut down, now, 2., 1).unwrap();
    let (_, first_ack) = router.Admit(&mut first, now, 2., 1).unwrap();
    assert!(!first.compositor_nonblocking);
    assert!(router.Ack(first_ack, 2.).is_empty());
    let gestures = router.Ack(start_ack, 2.);
    let update = gestures.last().unwrap();
    assert_eq!(update.GetType(), Type::kGestureScrollUpdate);
    router.OnGestureAck(update, true);
    let mut batch = touch(3, TouchEventType::kMove, 50, 81.);
    batch.coalesced = vec![
        touch(3, TouchEventType::kMove, 20, 60.),
        touch(3, TouchEventType::kMove, 40, 80.),
    ];
    let (packet, ack) = router.Admit(&mut batch, now, 2., 1).unwrap();
    assert!(batch.compositor_nonblocking);
    assert_eq!(packet.Borrow().CoalescedEvents().len(), 3);
    let updates = router.Ack(ack, 2.);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].data.scroll_update.delta_x, 41.);
    let mut up = touch(4, TouchEventType::kEnd, 55, 81.);
    let (_, ack) = router.Admit(&mut up, now, 2., 1).unwrap();
    let release = router.Ack(ack, 2.);
    let fling = release.last().unwrap();
    assert_eq!(fling.GetType(), Type::kGestureFlingStart);
    assert!((fling.data.fling_start.velocity_x - 1555.).abs() < 0.1);
    let mut down = touch(5, TouchEventType::kStart, 200, 0.);
    let (_, old) = router.Admit(&mut down, now, 2., 1).unwrap();
    router.OnGestureAck(update, true);
    let mut next = touch(6, TouchEventType::kMove, 210, 1.);
    let _ = router.Admit(&mut next, now, 2., 1).unwrap();
    assert!(!next.compositor_nonblocking);
    assert!(!down.compositor_nonblocking);
    let brake = router.TakePendingFlingCancel(1, 2.).unwrap();
    assert_eq!(brake.GetType(), Type::kGestureFlingCancel);
    assert_eq!(brake.unique_touch_event_id, 5);
    assert!(router.TakePendingFlingCancel(1, 2.).is_none());
    queue.ResetGestureDetectionForDocumentCommit();
    assert!(router.Ack(old, 2.).is_empty());
}
