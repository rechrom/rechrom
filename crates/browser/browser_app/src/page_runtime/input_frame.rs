//! Input's claim on BeginFrame. The window owns output backpressure.
//! A touch ACK can release a pending pulse but never a swap slot.
use super::{BeginFrame, TouchEvent, TouchEventType};
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

// The route reads one atomic snapshot. Bit zero is the impl subscription;
// every queued host batch owns one independent ticket (two units). A stale
// SetNeedsBeginFrame(false) cannot erase input on its way to a sleeping cc.
#[derive(Default)]
pub(super) struct FrameSubscription(AtomicU64);

impl FrameSubscription {
    pub(super) fn subscribe(&self, active: bool) {
        if active {
            self.0.fetch_or(1, Ordering::Release);
        } else {
            self.0.fetch_and(!1, Ordering::Release);
        }
    }

    pub(super) fn admit(self: &Arc<Self>) -> PendingInput {
        self.0.fetch_add(2, Ordering::Release);
        PendingInput {
            subscription: self.clone(),
        }
    }

    pub(super) fn expected(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }
}

pub(crate) struct PendingInput {
    subscription: Arc<FrameSubscription>,
}

impl Drop for PendingInput {
    fn drop(&mut self) {
        self.subscription.0.fetch_sub(2, Ordering::Release);
    }
}

#[test]
fn idle_subscription_cannot_clear_an_admitted_batch() {
    let subscription = Arc::new(FrameSubscription::default());
    let first = subscription.admit();
    let second = subscription.admit();
    subscription.subscribe(false);
    drop(first);
    assert!(subscription.expected());
    subscription.subscribe(true);
    drop(second);
    assert!(subscription.expected());
    subscription.subscribe(false);
    assert!(!subscription.expected());
    drop(subscription.admit());
    assert!(!subscription.expected());
}

// The first host pan may still need a cancelable DOM touchmove ACK
// when its pulse arrives. Keep Viz's input ticket alive until that ACK
// or the input deadline, without blocking the impl sequence. Only the
// newest pending move and the newest physical pulse can affect the draw.
#[derive(Default)]
pub(super) struct HostPanFrame {
    pending: Option<(u64, u32, PendingInput)>,
    deferred: Option<BeginFrame>,
}

impl HostPanFrame {
    // Return the ticket for normal RAII release unless the move still
    // needs a blocking ACK. A newer move replaces only the ticket, never
    // the deadline of an already deferred frame.
    pub(super) fn admit(
        &mut self,
        touch: &TouchEvent,
        generation: u64,
        event_id: u32,
        ticket: Option<PendingInput>,
    ) -> Option<PendingInput> {
        if touch.r#type == TouchEventType::kCancel
            || (touch.r#type == TouchEventType::kStart && touch.points.len() == 1)
        {
            self.pending = None;
        } else if touch.r#type == TouchEventType::kMove
            && !touch.compositor_nonblocking
            && touch.moved_beyond_slop_region
            && touch.delivery.is_some()
        {
            self.pending = Some((generation, event_id, ticket?));
            return None;
        }
        ticket
    }

    pub(super) fn supersede(&mut self) -> Option<BeginFrame> {
        self.deferred.take()
    }

    pub(super) fn reset(&mut self) -> Option<BeginFrame> {
        self.pending = None;
        self.supersede()
    }

    pub(super) fn ack(&mut self, generation: u64, event_id: u32) -> Option<PendingInput> {
        if self
            .pending
            .as_ref()
            .is_some_and(|(g, id, _)| (*g, *id) == (generation, event_id))
        {
            return self.pending.take().map(|(_, _, ticket)| ticket);
        }
        None
    }

    // input_handler_proxy.cc:238-269 bounds late scroll dispatch by a
    // fraction of the interval. The measured host path reserves the last
    // four fifths for cc, Viz and presentation. Never restart this timer
    // when another touch arrives, or wait again on a missed opportunity.
    fn deadline(frame: BeginFrame) -> Instant {
        (frame.frame_time + frame.interval / 5).min(frame.deadline)
    }

    pub(super) fn defer(&mut self, frame: BeginFrame, now: Instant) -> bool {
        if self.pending.is_none() {
            return false;
        }
        if now >= Self::deadline(frame) {
            self.pending = None;
            return false;
        }
        self.deferred = Some(frame);
        true
    }

    pub(super) fn poll(&mut self, now: Instant) -> FrameWait {
        let Some(frame) = self.deferred else {
            return FrameWait::Idle;
        };
        let deadline = Self::deadline(frame);
        if self.pending.is_some() && now < deadline {
            return FrameWait::Until(deadline);
        }
        self.reset();
        FrameWait::Ready(frame)
    }
}

pub(super) enum FrameWait {
    Idle,
    Until(Instant),
    Ready(BeginFrame),
}

// The touch timestamp belongs to DOM and the velocity tracker. A stationary
// spring starts on the update which received the lift, even if the hardware
// sampled it earlier. Preserve the phase of the last real display update.
pub(super) fn lift_frame_time(
    touch: &TouchEvent,
    queued_at: Instant,
    last: Option<BeginFrame>,
) -> Instant {
    let delivery = touch.delivery.map_or(queued_at, |delivery| delivery.time);
    let Some(frame) = last.filter(|f| !f.interval.is_zero()) else {
        return delivery;
    };
    let elapsed = delivery.saturating_duration_since(frame.frame_time);
    let periods = (elapsed.as_secs_f64() / frame.interval.as_secs_f64()).round();
    frame.frame_time + frame.interval * periods as u32
}

#[test]
fn cancelable_host_pan_keeps_one_pulse_until_its_ack_or_input_deadline() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let frame: BeginFrame = foundation::begin_frame::BeginFrameArgs {
        source_id: 1,
        sequence_number: 17,
        frame_time: start,
        deadline: start + ms(10),
        interval: ms(10),
    }
    .into();
    let subscription = Arc::new(FrameSubscription::default());
    let mut pan = HostPanFrame::default();
    let mut touch = TouchEvent {
        r#type: TouchEventType::kMove,
        moved_beyond_slop_region: true,
        delivery: Some(interaction::input_events::TouchDelivery {
            time: start,
            refresh_rate: 100.,
        }),
        ..Default::default()
    };
    assert!(pan
        .admit(&touch, 3, 8, Some(subscription.admit()))
        .is_none());
    assert!(pan.defer(frame, start));
    assert!(pan.ack(2, 8).is_none());
    assert!(pan.ack(3, 7).is_none());
    assert!(matches!(pan.poll(start + ms(1)), FrameWait::Until(t) if t == start + ms(2)));
    assert!(subscription.expected());
    let ticket = pan.ack(3, 8).unwrap();
    assert!(matches!(pan.poll(start + ms(1)), FrameWait::Ready(f) if f.sequence_number == 17));
    assert!(matches!(pan.poll(start + ms(1)), FrameWait::Idle));
    drop(ticket);
    assert!(!subscription.expected());

    // A late reply must not replay the tick or reserve another interval.
    assert!(pan
        .admit(&touch, 3, 9, Some(subscription.admit()))
        .is_none());
    assert!(pan.defer(frame, start + ms(1)));
    assert!(pan
        .admit(&touch, 3, 10, Some(subscription.admit()))
        .is_none());
    assert!(pan.ack(3, 9).is_none());
    assert!(matches!(pan.poll(start + ms(2)), FrameWait::Ready(_)));
    assert!(!subscription.expected());
    assert!(pan.ack(3, 10).is_none());
    assert!(!pan.defer(frame, start + ms(2)));
    // A replacement tick retires only the old pulse. Detachment retires both.
    assert!(pan
        .admit(&touch, 3, 11, Some(subscription.admit()))
        .is_none());
    assert!(pan.defer(frame, start));
    assert_eq!(pan.supersede().unwrap().sequence_number, 17);
    assert!(subscription.expected());
    assert!(pan.defer(frame, start));
    assert!(pan.reset().is_some());
    assert!(pan.ack(3, 11).is_none());
    assert!(!subscription.expected());
    touch.compositor_nonblocking = true;
    drop(pan.admit(&touch, 3, 12, Some(subscription.admit())));
    assert!(!pan.defer(frame, start));
    assert!(!subscription.expected());
}

#[test]
fn lift_uses_delivery_phase_without_retiming_the_touch() {
    let start = Instant::now();
    let ms = Duration::from_millis;
    let frame = foundation::begin_frame::BeginFrameArgs {
        source_id: 1,
        sequence_number: 1,
        frame_time: start,
        deadline: start + ms(10),
        interval: ms(10),
    }
    .into();
    let touch = TouchEvent {
        timestamp: Some(start + ms(11)),
        delivery: Some(interaction::input_events::TouchDelivery {
            time: start + ms(39),
            refresh_rate: 100.,
        }),
        ..Default::default()
    };
    assert_eq!(
        lift_frame_time(&touch, start + ms(52), Some(frame)),
        start + ms(40)
    );
    assert_eq!(
        lift_frame_time(&touch, start + ms(52), None),
        start + ms(39)
    );
    assert_eq!(touch.timestamp, Some(start + ms(11)));
}
