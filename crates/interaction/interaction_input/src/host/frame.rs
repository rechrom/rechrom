//! Input's claim on BeginFrame. The window owns output backpressure.
//! A touch ACK can release a pending pulse but never a swap slot.
use super::input_event::{TouchArbitrationChange, TouchEvent, TouchEventType, WebGestureEvent};
use crate::{
    base::time::time::TimeTicks,
    components::input::fling_controller::FlingControllerOutput,
    components::input::gesture_event_queue::{
        DebounceEffect, ForwardedGesture, GestureEventAck, GestureEventQueue,
    },
    platform::widget::input::{
        cursor_control_handler::{CursorControlDisposition, CursorControlHandler},
        frame_aligned_input_queue::{
            OwnedInputPacket, TouchDisposition, TouchInputRouter, TouchScrollNotification,
        },
    },
    public::mojom::input::input_event_result::{InputEventResultSource, InputEventResultState},
    ui::events::gesture_detection::filtered_gesture_provider::{
        GestureTouchActionFilterHandle, TouchAction,
    },
};
use foundation::begin_frame::BeginFrameArgs;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};

// The route reads one atomic snapshot. Bit zero is the impl subscription;
// every queued host batch owns one independent ticket (two units). A stale
// SetNeedsBeginFrame(false) cannot erase input on its way to a sleeping cc.
#[derive(Default)]
pub struct FrameSubscription(AtomicU64);

impl FrameSubscription {
    pub fn subscribe(&self, active: bool) {
        if active {
            self.0.fetch_or(1, Ordering::Release);
        } else {
            self.0.fetch_and(!1, Ordering::Release);
        }
    }

    pub fn admit(self: &Arc<Self>) -> PendingInput {
        self.0.fetch_add(2, Ordering::Release);
        PendingInput {
            subscription: self.clone(),
        }
    }

    pub fn expected(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }
}

pub struct PendingInput {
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
pub struct HostPanFrame<F> {
    pending: Option<(u64, u32, PendingInput)>,
    deferred: Option<F>,
}

impl<F> Default for HostPanFrame<F> {
    fn default() -> Self {
        Self {
            pending: None,
            deferred: None,
        }
    }
}

// Keep the embedding's frame intact, including any display metadata.
// Admission needs only the common BeginFrame timing.
impl<F: std::ops::Deref<Target = BeginFrameArgs> + Copy> HostPanFrame<F> {
    // Return the ticket for normal RAII release unless the move still
    // needs a blocking ACK. A newer move replaces only the ticket, never
    // the deadline of an already deferred frame.
    pub fn admit(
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

    pub fn supersede(&mut self) -> Option<F> {
        self.deferred.take()
    }

    pub fn reset(&mut self) -> Option<F> {
        self.pending = None;
        self.supersede()
    }

    pub fn ack(&mut self, generation: u64, event_id: u32) -> Option<PendingInput> {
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
    fn deadline(frame: F) -> Instant {
        (frame.frame_time + frame.interval / 5).min(frame.deadline)
    }

    pub fn defer(&mut self, frame: F, now: Instant) -> bool {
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

    pub fn poll(&mut self, now: Instant) -> FrameWait<F> {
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

pub enum FrameWait<F> {
    Idle,
    Until(Instant),
    Ready(F),
}

/// Per-widget input on the compositor sequence. The embedding supplies
/// hit testing, compositor mutations and transport to the document.
pub struct WidgetInputRouter {
    state: WidgetState,
}

/// Only the router owns this value. Message implementations cannot be
/// invoked with a widget handle in place of its private state.
pub struct WidgetState {
    generation: u64,
    touch: Option<(TouchInputRouter, GestureTouchActionFilterHandle)>,
    cursor: CursorControlHandler,
    gestures: GestureEventQueue,
    touch_scroll_started_sent: bool,
}

pub struct TouchAdmission {
    pub packet: OwnedInputPacket,
    pub ack: TouchDisposition,
    pub contact: Option<(bool, Instant)>,
    pub cancel_fling: Option<WebGestureEvent>,
}

pub enum GestureRoute {
    MainThread,
    Compositor,
    Drop,
}

impl WidgetInputRouter {
    pub fn new(generation: u64) -> Self {
        Self {
            state: WidgetState {
                generation,
                touch: None,
                cursor: Default::default(),
                gestures: GestureEventQueue::ForWidget(),
                touch_scroll_started_sent: false,
            },
        }
    }

    pub fn generation(&self) -> u64 {
        self.state.generation
    }

    /// The only mutable entry. Each message determines its own reply so a
    /// caller cannot mistake a deferred gesture for an acknowledgement.
    pub fn input<I: RouterInput>(&mut self, message: I) -> I::Output {
        message.apply(&mut self.state)
    }

    pub fn deadline(&self, ready: Instant, now: TimeTicks) -> Option<Instant> {
        let deadline = self.state.gestures.NextDebounceDeadline()?;
        let micros = deadline
            .ToInternalValue()
            .saturating_sub(now.ToInternalValue());
        Some(ready + std::time::Duration::from_micros(micros.max(0) as u64))
    }

    pub fn needs_begin_frames(&self) -> bool {
        self.state.gestures.fling_in_progress()
    }

    pub fn fling_velocity(&self) -> gfx::Vector2dF {
        self.state.gestures.CurrentFlingVelocity()
    }
}

impl WidgetState {
    fn observe_acks(&mut self, acks: &[GestureEventAck]) {
        if let Some((router, _)) = &mut self.touch {
            for ack in acks {
                router.OnGestureAck(
                    &ack.event,
                    ack.source == InputEventResultSource::kCompositorThread
                        && ack.result == InputEventResultState::kConsumed,
                );
            }
        }
    }

    fn detach(&mut self, generation: u64) -> Vec<GestureEventAck> {
        self.generation = generation;
        self.touch_scroll_started_sent = false;
        if let Some((router, _)) = &mut self.touch {
            router.Reset();
        }
        self.cursor = Default::default();
        // Retire the old gestures without posting WheelEnd to a new document.
        let acks = self.gestures.DocumentDetached();
        self.observe_acks(&acks);
        acks
    }
}

/// Borrowed messages complete synchronously. The router never retains a
/// hit-test callback, a document notification or a borrowed compositor result.
pub trait RouterInput {
    type Output;
    fn apply(self, router: &mut WidgetState) -> Self::Output;
}

pub enum WidgetUpdate<'a> {
    Bind(TouchInputRouter, GestureTouchActionFilterHandle),
    Arbitration(TouchArbitrationChange),
    WheelAck(u64, InputEventResultState),
    PanAck(&'a ForwardedGesture<()>, &'a [(u64, bool)]),
    PanEnd(&'a TouchDisposition, [Option<f64>; 2], bool),
}

impl RouterInput for WidgetUpdate<'_> {
    type Output = ();

    fn apply(self, input: &mut WidgetState) {
        match self {
            Self::Bind(router, filter) => input.touch = Some((router, filter)),
            Self::Arbitration(change) => {
                if let Some((router, _)) = &input.touch {
                    router.TouchArbitrationChanged(change, input.generation);
                }
            }
            Self::WheelAck(generation, result) => {
                if generation == input.generation {
                    input.gestures.OnWheelEventAck(result);
                }
            }
            Self::PanAck(dispatch, acks) => {
                // A direct pan can stop blocking before an earlier DOM callback.
                if dispatch.event.data.scroll_update.host_pan
                    && acks.contains(&(dispatch.dispatch_id, true))
                {
                    if let Some((router, _)) = &mut input.touch {
                        router.OnGestureAck(&dispatch.event, true);
                    }
                }
            }
            Self::PanEnd(ack, travel, stretched) => {
                if ack.document_generation == input.generation {
                    input
                        .gestures
                        .TouchPanEnded(ack.unique_touch_event_id, travel, stretched);
                }
            }
        }
    }
}

pub struct AdmitTouch<'a, F> {
    pub touch: &'a mut TouchEvent,
    pub queued_at: Instant,
    pub scale: f32,
    pub nonblocking_action_at: F,
}

impl<F: FnOnce(f64, f64) -> Option<TouchAction>> RouterInput for AdmitTouch<'_, F> {
    type Output = Option<TouchAdmission>;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        let Self {
            touch,
            queued_at,
            scale,
            nonblocking_action_at,
        } = self;
        let (router, _) = input.touch.as_mut()?;
        router.HitTestTouchEvent(touch, nonblocking_action_at);
        let (packet, ack) = router.Admit(touch, queued_at, scale, input.generation)?;
        let contact = contact(touch, queued_at);
        // A new primary contact can stop the old curve before the DOM ACK.
        let cancel_fling =
            if matches!(contact, Some((true, _))) && input.gestures.fling_in_progress() {
                router.TakePendingFlingCancel(ack.document_generation, scale)
            } else {
                None
            };
        Some(TouchAdmission {
            packet,
            ack,
            contact,
            cancel_fling,
        })
    }
}

pub struct AckTouch<F>(pub TouchDisposition, pub f32, pub F);

impl<F: FnOnce(u32, bool)> RouterInput for AckTouch<F> {
    type Output = Vec<WebGestureEvent>;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        let Self(ack, scale, notify_start) = self;
        if ack.document_generation != input.generation {
            return Vec::new();
        }
        if ack.notify_start {
            notify_start(ack.unique_touch_event_id, ack.consumed);
        }
        input
            .touch
            .as_mut()
            .map_or_else(Vec::new, |(router, _)| router.Ack(ack, scale))
    }
}

pub enum GestureDisposition {
    Ack(u64, InputEventResultSource, InputEventResultState),
    Detach(u64),
}

impl RouterInput for GestureDisposition {
    type Output = Vec<GestureEventAck>;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        match self {
            Self::Ack(id, source, result) => {
                let acks = input.gestures.ProcessGestureAck(id, source, result);
                input.observe_acks(&acks);
                acks
            }
            Self::Detach(generation) => input.detach(generation),
        }
    }
}

pub struct BeginGesture<F>(pub WebGestureEvent, pub bool, pub F);

impl<F: FnOnce(Instant) -> TimeTicks> RouterInput for BeginGesture<F> {
    // Fling output can generate gestures synchronously. Queue the original
    // event only after delivering that output, preserving its lift time.
    type Output = (FlingControllerOutput, Option<(WebGestureEvent, TimeTicks)>);

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        let Self(gesture, viewport_valid, clock) = self;
        use crate::public::common::input::web_input_event::Type;
        let instant = if gesture.GetType() == Type::kGestureFlingStart {
            gesture
                .data
                .fling_start
                .lift_time
                .unwrap_or_else(Instant::now)
        } else {
            Instant::now()
        };
        let now = clock(instant);
        let output = input
            .gestures
            .PassToFlingController(&gesture, now, !viewport_valid);
        let pending = (!output.consumed).then_some((gesture, now));
        (output, pending)
    }
}

pub enum QueueGesture {
    Generated(WebGestureEvent, TimeTicks),
    Pending(WebGestureEvent, TimeTicks),
}

#[derive(Default)]
pub struct QueuedGesture {
    pub notification: Option<Box<TouchScrollNotification>>,
    pub dispatch: Option<ForwardedGesture<()>>,
}

impl RouterInput for QueueGesture {
    type Output = QueuedGesture;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        let (event, now) = match self {
            Self::Generated(mut gesture, now) => {
                if input
                    .touch
                    .as_ref()
                    .is_some_and(|(_, filter)| filter.FilterGeneratedGesture(&mut gesture))
                {
                    return QueuedGesture::default();
                }
                (gesture, now)
            }
            Self::Pending(event, now) => (event, now),
        };
        // components/input/input_router_impl.cc:192-251. GestureScrollBegin
        // alone is insufficient: the page can consume every touch move.
        // Notify Blink before debounce, only on the first unfiltered update.
        use crate::public::common::input::web_gesture_event::GestureDevice;
        use crate::public::common::input::web_input_event::Type;
        let mut notification = None;
        if event.SourceDevice() == GestureDevice::kTouchscreen {
            match event.GetType() {
                Type::kGestureScrollBegin => input.touch_scroll_started_sent = false,
                Type::kGestureScrollUpdate if !input.touch_scroll_started_sent => {
                    input.touch_scroll_started_sent = true;
                    if let Some((router, _)) = &mut input.touch {
                        notification = router.PrependTouchScrollNotification(
                            event.primary_unique_touch_event_id,
                            input.generation,
                        );
                    }
                }
                _ => {}
            }
        }
        QueuedGesture {
            notification,
            dispatch: input.gestures.DebounceOrForwardEvent(event, (), now),
        }
    }
}

pub struct RouteGesture<'a>(pub &'a WebGestureEvent);

impl RouterInput for RouteGesture<'_> {
    type Output = GestureRoute;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        let event = self.0;
        match input.cursor.ObserveInputEvent(event) {
            Some(CursorControlDisposition::Drop) => GestureRoute::Drop,
            Some(CursorControlDisposition::MainThread) => GestureRoute::MainThread,
            None if event.IsScrollEvent() => GestureRoute::Compositor,
            None => GestureRoute::MainThread,
        }
    }
}

pub struct ExpireDebounce(pub TimeTicks, pub bool);

impl RouterInput for ExpireDebounce {
    type Output = Vec<DebounceEffect<()>>;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        input.gestures.ExpireDebounce(self.0, !self.1)
    }
}

pub enum FlingInput<'a> {
    Frame(TimeTicks, &'a BeginFrameArgs, bool),
    Stop(TimeTicks),
}

impl RouterInput for FlingInput<'_> {
    type Output = FlingControllerOutput;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        match self {
            Self::Frame(now, frame, tick) => input.gestures.ProgressFlingOnFrame(now, frame, tick),
            Self::Stop(now) => input.gestures.StopFling(now),
        }
    }
}

pub struct GestureFeedback<F> {
    pub interrupted: Option<TimeTicks>,
    pub target_changed: bool,
    pub transfer: Option<u64>,
    pub now: F,
}

impl<F: FnOnce() -> TimeTicks> RouterInput for GestureFeedback<F> {
    type Output = Option<FlingControllerOutput>;

    fn apply(self, input: &mut WidgetState) -> Self::Output {
        let Self {
            interrupted,
            target_changed,
            transfer,
            now,
        } = self;
        if let Some(sample) = interrupted {
            input.gestures.TouchReturnInterrupted(sample);
        }
        if target_changed {
            input.gestures.ResetTouchFlingGain();
        }
        input.gestures.OnTouchFlingTransferred(transfer?, now())
    }
}

fn contact(touch: &TouchEvent, queued_at: Instant) -> Option<(bool, Instant)> {
    let down = match touch.r#type {
        TouchEventType::kStart if touch.points.len() == 1 => true,
        TouchEventType::kEnd if touch.points.len() == 1 => false,
        TouchEventType::kCancel => false,
        _ => return None,
    };
    // Start elastic return at delivery. Preserve hardware time for the DOM.
    let stamp = if down {
        touch.timestamp.unwrap_or(queued_at)
    } else {
        touch.delivery.map_or(queued_at, |delivery| delivery.time)
    };
    Some((down, stamp))
}

#[test]
fn cancelable_host_pan_keeps_one_pulse_until_its_ack_or_input_deadline() {
    let start = Instant::now();
    let ms = std::time::Duration::from_millis;
    let frame = &BeginFrameArgs {
        source_id: 1,
        sequence_number: 17,
        frame_time: start,
        deadline: start + ms(10),
        interval: ms(10),
    };
    let subscription = Arc::new(FrameSubscription::default());
    let mut pan = HostPanFrame::default();
    let mut touch = TouchEvent {
        r#type: TouchEventType::kMove,
        moved_beyond_slop_region: true,
        delivery: Some(crate::host::TouchDelivery {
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
fn lift_uses_delivery_without_retiming_the_touch() {
    let start = Instant::now();
    let ms = std::time::Duration::from_millis;
    let mut touch = TouchEvent {
        r#type: TouchEventType::kEnd,
        points: vec![Default::default()],
        timestamp: Some(start + ms(11)),
        delivery: Some(crate::host::TouchDelivery {
            time: start + ms(39),
            refresh_rate: 100.,
        }),
        ..Default::default()
    };
    assert_eq!(
        contact(&touch, start + ms(52)),
        Some((false, start + ms(39)))
    );
    touch.r#type = TouchEventType::kStart;
    assert_eq!(
        contact(&touch, start + ms(52)),
        Some((true, start + ms(11)))
    );
    touch.points.push(Default::default());
    assert_eq!(contact(&touch, start + ms(52)), None);
    touch.r#type = TouchEventType::kCancel;
    touch.delivery = None;
    assert_eq!(
        contact(&touch, start + ms(52)),
        Some((false, start + ms(52)))
    );
    assert_eq!(touch.timestamp, Some(start + ms(11)));
}
