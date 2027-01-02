//! Host queue boundary for Blink's translated main-thread event queue.
//!
//! Admission, filtering, the dispatch snapshot and acknowledgements belong to
//! `interaction_input`. Page supplies a synchronous borrowed dispatch port.

use super::gesture_detection::{GestureTouchInput, IGestureDetectionEngine};
use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::base::time::time::TimeTicks;
use crate::host::input_event::{
    HostOnlyInputKind, KeyEvent, MouseEvent, WebGestureEvent, WebInputConversionError, WheelEvent,
};
use crate::host::input_event::{
    ConvertedWebInputEvent, InputDispatchType, InputEvent, PointerEvent, PointerType, WheelPhase,
};
use crate::host::input_event::{TouchArbitrationChange, TouchEvent, TouchEventType};
use crate::host::input_preferences::ScrollPreferences;
use crate::platform::widget::input::main_thread_event_queue::{
    AsyncTouchMoveThrottlingPolicy, BeginMainFrameReason, DispatchType as QueueDispatchType,
    HandledEventCallback, InputEventResultState, IsRafAlignedInputEvent, MainThreadEventQueue,
    MainThreadEventQueueFeatures,
};
use crate::public::common::input::web_coalesced_input_event::WebCoalescedInputEvent;
use crate::public::common::input::web_input_event::{
    DispatchType, Type, WebInputEvent, WebInputEventPayload,
};
use crate::public::common::input::web_mouse_event::WebMouseEvent;
use crate::public::common::input::web_mouse_wheel_event::{Phase, WebMouseWheelEvent};
use crate::public::common::input::web_pointer_event::{TouchState, WebPointerEvent};
use crate::public::common::input::web_touch_event::WebTouchEvent;
use crate::ui::events::event_latency_metadata::EventLatencyMetadata;
use crate::ui::events::gesture_detection::filtered_gesture_provider::{
    GestureTouchActionFilterHandle, TouchAction,
};
use crate::ui::events::types::event_type::EventType;

#[derive(Clone, Debug)]
pub struct QueuedFrameInput {
    pub input: InputEvent,
    pub queued_at: Instant,
    pub samples: usize,
    pub browser_gesture_dispatch_id: Option<u64>,
}

/// Immutable source input borrowed from the queue's retained event owner.
/// No queue lock or mutable engine borrow crosses the synchronous callback.
#[derive(Clone, Copy)]
pub struct BorrowedInputPacket<'a> {
    event: &'a dyn WebInputEventPayload,
    coalesced: &'a [Box<dyn WebInputEventPayload>],
    predicted: &'a [Box<dyn WebInputEventPayload>],
    latency: &'a FrameLatency,
}
impl<'a> BorrowedInputPacket<'a> {
    fn Raw(event: &'a dyn WebInputEventPayload) -> &'a dyn WebInputEventPayload {
        event
            .AsAny()
            .downcast_ref::<HostPayload>()
            .map_or(event, |host| host.raw.as_ref())
    }
    pub fn Event(self) -> &'a dyn WebInputEventPayload {
        Self::Raw(self.event)
    }
    pub fn CoalescedEvents(self) -> impl ExactSizeIterator<Item = &'a dyn WebInputEventPayload> {
        self.coalesced.iter().map(|event| Self::Raw(event.as_ref()))
    }
    pub fn PredictedEvents(self) -> impl ExactSizeIterator<Item = &'a dyn WebInputEventPayload> {
        self.predicted.iter().map(|event| Self::Raw(event.as_ref()))
    }
    pub fn LatencyOwner(self) -> &'a dyn Any {
        self.latency
    }
}

/// Only these host values can enter the frame queue. A keyboard event is
/// converted by immediate dispatch, never by a queue admission query.
#[derive(Clone, Copy)]
pub enum QueueInput<'a> {
    Mouse(&'a MouseEvent),
    Pointer(&'a PointerEvent),
    Touch(&'a TouchEvent),
    Gesture(&'a WebGestureEvent),
    Wheel(&'a WheelEvent),
}

impl<'a> QueueInput<'a> {
    fn FromInput(input: &'a InputEvent) -> Option<Self> {
        match ImmediateInput::new(input).ok()? {
            ImmediateInput::Frame(frame) => Some(frame),
            ImmediateInput::Key(_) => None,
        }
    }

    // Keep conversion failures out of the queue without materializing a
    // WebTouchEvent or copying a gesture just to inspect its event type.
    fn WebType(self) -> Option<Type> {
        Some(match self {
            Self::Mouse(event) => event.WebType().ok()?,
            Self::Pointer(event) => event.WebTypeAndId().ok()?.0,
            Self::Touch(event) => {
                let kind = event.WebType().ok()?;
                if event.points.iter().any(|point| i32::try_from(point.pointer_id).is_err()) {
                    return None;
                }
                kind
            }
            Self::Gesture(event) => event.GetType(),
            Self::Wheel(event) => {
                event.WebPhases().ok()?;
                Type::kMouseWheel
            }
        })
    }

    fn IsQueueInput(self) -> bool {
        match self {
            Self::Gesture(event) => !event.IsScrollEvent(),
            Self::Pointer(_) | Self::Touch(_) => self.WebType().is_some(),
            Self::Mouse(_) | Self::Wheel(_) => self.IsFrameAligned(),
        }
    }

    fn IsFrameAligned(self) -> bool {
        self.WebType().is_some_and(|kind| IsRafAlignedInputEvent(kind, true, false, false, false))
    }
}

/// Widget ingress without a queued packet. A key stays borrowed until the
/// installed keyboard engine converts it. Only frame inputs carry samples.
pub enum ImmediateInput<'a> {
    Key(&'a KeyEvent),
    Frame(QueueInput<'a>),
}

impl<'a> ImmediateInput<'a> {
    pub fn new(input: &'a InputEvent) -> Result<Self, WebInputConversionError> {
        use WebInputConversionError::HostOnly;
        Ok(Self::Frame(match input {
            InputEvent::Mouse(event) => QueueInput::Mouse(event),
            InputEvent::Pointer(event) => QueueInput::Pointer(event),
            InputEvent::Touch(event) => QueueInput::Touch(event),
            InputEvent::Gesture(event) => QueueInput::Gesture(event),
            InputEvent::Wheel(event) => QueueInput::Wheel(event),
            InputEvent::Key(key) => return Ok(Self::Key(key)),
            InputEvent::Composition(_) => return Err(HostOnly(HostOnlyInputKind::Composition)),
            InputEvent::TextInput(_) => return Err(HostOnly(HostOnlyInputKind::TextInput)),
            InputEvent::Focus(_) => return Err(HostOnly(HostOnlyInputKind::Focus)),
        }))
    }
}

pub struct OwnedInputPacket {
    // The external widget has already recognized this touch on its input
    // sequence. Never re-admit it on the document sequence.
    touch_generation: Option<u64>,
    event: Box<dyn WebInputEventPayload>,
    coalesced: Vec<Box<dyn WebInputEventPayload>>,
    predicted: Vec<Box<dyn WebInputEventPayload>>,
    latency: FrameLatency,
}
impl OwnedInputPacket {
    /// Takes a generated source event without converting its position, time or
    /// dispatch flags through the host projection again (e.g. fling wheel).
    pub fn FromCanonical(event: ConvertedWebInputEvent) -> Self {
        let event: Box<dyn WebInputEventPayload> = match event {
            ConvertedWebInputEvent::Mouse(event) => Box::new(event),
            ConvertedWebInputEvent::Pointer(event) => Box::new(event),
            ConvertedWebInputEvent::Touch(event) => Box::new(event),
            ConvertedWebInputEvent::Gesture(event) => Box::new(event),
            ConvertedWebInputEvent::Wheel(event) => Box::new(event),
            ConvertedWebInputEvent::Keyboard(event) => Box::new(event),
        };
        Self::Single(event)
    }

    fn Single(event: Box<dyn WebInputEventPayload>) -> Self {
        Self {
            touch_generation: None,
            coalesced: vec![event.Clone()],
            event,
            predicted: Vec::new(),
            latency: Default::default(),
        }
    }
    pub fn FromInput(
        input: &InputEvent,
        time: TimeTicks,
        scale: f32,
    ) -> Result<Self, WebInputConversionError> {
        match ImmediateInput::new(input)? {
            ImmediateInput::Frame(frame) => Self::FromFrameInput(frame, time, scale),
            ImmediateInput::Key(key) => Ok(Self::Single(Box::new(key.ToWebEvent(time)?))),
        }
    }

    pub fn FromFrameInput(
        input: QueueInput<'_>,
        time: TimeTicks,
        scale: f32,
    ) -> Result<Self, WebInputConversionError> {
        let event: Box<dyn WebInputEventPayload> = match input {
            QueueInput::Mouse(e) => Box::new(e.ToWebEventWithWidgetScale(time, scale)?),
            QueueInput::Pointer(e) => Box::new(e.ToWebEventWithWidgetScale(time, scale)?),
            QueueInput::Touch(e) => Box::new(e.ToWebEventWithWidgetScale(time, scale)?),
            QueueInput::Gesture(e) => Box::new(e.clone()),
            QueueInput::Wheel(e) => Box::new(e.ToWebEventWithWidgetScale(time, scale)?),
        };
        let mut coalesced = Vec::new();
        let mut predicted = Vec::new();
        match input {
            QueueInput::Pointer(pointer) => {
                for sample in &pointer.coalesced {
                    coalesced.push(Box::new(sample.ToWebEventWithWidgetScale(time, scale)?)
                        as Box<dyn WebInputEventPayload>);
                }
                for sample in &pointer.predicted {
                    predicted.push(Box::new(sample.ToWebEventWithWidgetScale(time, scale)?)
                        as Box<dyn WebInputEventPayload>);
                }
            }
            QueueInput::Touch(touch) => {
                // Native coalesced samples precede the current touch. Keep
                // each timestamp in the same TimeTicks domain as the batch.
                let mut previous = None;
                for sample in &touch.coalesced {
                    let (Some(at), Some(latest)) = (sample.timestamp, touch.timestamp) else {
                        continue;
                    };
                    if at >= latest || previous.is_some_and(|last| at <= last) {
                        continue;
                    }
                    let age = i64::try_from((latest - at).as_micros()).unwrap_or(i64::MAX);
                    if age == 0 && sample.sample_time.is_none() {
                        continue;
                    }
                    let t =
                        TimeTicks::FromInternalValue(time.ToInternalValue().saturating_sub(age));
                    let mut point = sample.ToWebEventWithWidgetScale(t, scale)?;
                    point.unique_touch_event_id = touch.unique_touch_event_id;
                    coalesced.push(Box::new(point) as Box<dyn WebInputEventPayload>);
                    previous = Some(at);
                }
                coalesced.push(event.Clone());
                for sample in &touch.predicted {
                    predicted.push(Box::new(sample.ToWebEventWithWidgetScale(time, scale)?)
                        as Box<dyn WebInputEventPayload>);
                }
            }
            _ => return Ok(Self::Single(event)),
        }
        if coalesced.is_empty() {
            coalesced.push(event.Clone());
        }
        Ok(Self {
            touch_generation: None,
            event,
            coalesced,
            predicted,
            latency: FrameLatency::default(),
        })
    }
    pub fn Borrow(&self) -> BorrowedInputPacket<'_> {
        BorrowedInputPacket {
            event: self.event.as_ref(),
            coalesced: &self.coalesced,
            predicted: &self.predicted,
            latency: &self.latency,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DispatchedFrameInput {
    pub input: InputEvent,
    pub queued_at: Instant,
    pub samples: usize,
    pub default_prevented: bool,
    pub dispatch_started: Instant,
    pub dispatch_finished: Instant,
}
#[derive(Clone, Copy, Debug)]
pub struct TouchDisposition {
    pub document_generation: u64,
    pub notify_start: bool,
    latency: Option<EventLatencyMetadata>,
    pub unique_touch_event_id: u32,
    pub consumed: bool,
}
impl TouchDisposition {
    pub fn Latency(&self) -> Option<EventLatencyMetadata> {
        self.latency
    }
}
#[derive(Clone, Debug)]
pub struct WheelDisposition {
    pub document_generation: u64,
    pub requests: Vec<u64>,
    pub result: InputEventResultState,
}
#[derive(Clone, Copy, Debug)]
pub struct BrowserGestureDisposition {
    pub dispatch_id: u64,
    pub consumed: bool,
}
/// The main-thread acknowledgement of a queued event, handed over when
/// MainThreadEventQueue runs the event's callback.
#[derive(Clone, Debug)]
pub enum MainThreadEventAck {
    Wheel(WheelDisposition),
    BrowserGesture(BrowserGestureDisposition),
    /// The input sequence resolves the original touch packet in ACK order.
    Touch(TouchDisposition),
}
/// WidgetInputHandlerManager::DidHandleInputEventSentToMain
/// (third_party/blink/renderer/platform/widget/input/
/// widget_input_handler_manager.cc:1171-1230): the event's callback posts its
/// acknowledgement to the compositor thread's default task runner at once
/// (cc:1213-1218). The embedding binds the Page's compositor task runner
/// here; without one (single-thread compositing) no compositor-thread input
/// router consumes the acknowledgement.
pub type DidHandleInputEventSentToMain = Arc<dyn Fn(MainThreadEventAck) + Send + Sync>;

#[derive(Clone)]
pub struct FrameAlignedInputQueue {
    queue: Arc<MainThreadEventQueue>,
    ports: Arc<HostPorts>,
}

/// WidgetBaseInputHandler's borrow of the widget input stream. The owner
/// keeps the queue and its gesture generation across synchronous re-entry.
/// No queue clone, locks or additional allocation at this boundary.
#[derive(Clone, Copy)]
pub struct WidgetInput<'a>(&'a FrameAlignedInputQueue);

impl FrameAlignedInputQueue {
    pub fn WidgetInput(&self) -> WidgetInput<'_> {
        WidgetInput(self)
    }
}

impl WidgetInput<'_> {
    /// Apply current widget facts before deciding whether to queue. The
    /// impl CursorControlHandler can also forward gesture scroll packets.
    pub fn PrepareInput(
        self,
        input: &InputEvent,
        scale: f32,
        has_raw_handlers: bool,
        browser_gesture_dispatch_id: Option<u64>,
    ) -> bool {
        self.0.SetWidgetScale(scale);
        self.0.SetHasPointerRawUpdateEventHandlers(has_raw_handlers);
        FrameAlignedInputQueue::IsQueueInput(input)
            || (browser_gesture_dispatch_id.is_some()
                && matches!(input, InputEvent::Gesture(event) if event.IsGestureScroll()))
    }

    pub fn Enqueue(
        self,
        input: InputEvent,
        packet: Option<OwnedInputPacket>,
        queued_at: Instant,
        samples: usize,
        browser_gesture_dispatch_id: Option<u64>,
    ) {
        match (packet, browser_gesture_dispatch_id) {
            (Some(packet), Some(id)) => self.0.PushBrowserGesturePacket(input, packet, queued_at, samples, id),
            (Some(packet), None) => self.0.PushPacket(input, packet, queued_at, samples),
            (None, _) => self.0.Push(input, queued_at, samples),
        }
    }

    pub fn TryDispatchPacket<E>(
        self,
        raf_aligned: bool,
        dispatch: impl FnMut(QueuedFrameInput, BorrowedInputPacket<'_>) -> Result<bool, E>,
    ) -> Result<(), E> {
        self.0.TryDispatchPacket(raf_aligned, dispatch)
    }

    pub fn SetGestureDisplaySize(self, width: i32, height: i32) {
        self.0.SetGestureDisplaySize(width, height)
    }
    pub fn SetDidHandleInputEventSentToMain(self, post: DidHandleInputEventSentToMain) {
        self.0.SetDidHandleInputEventSentToMain(post)
    }
    pub fn InputDocumentGeneration(self) -> u64 {
        self.0.InputDocumentGeneration()
    }
    pub fn SetTouchAction(self, action: TouchAction) {
        self.0.SetTouchAction(action)
    }
    pub fn TouchRouter(self) -> TouchInputRouter {
        self.0.TouchRouter()
    }
    pub fn TouchActionFilterHandle(self) -> GestureTouchActionFilterHandle {
        self.0.TouchActionFilterHandle()
    }
    pub fn RunGestureTimeouts(self) {
        self.0.RunGestureTimeouts()
    }
    pub fn TakeGeneratedGestures(self) -> Vec<WebGestureEvent> {
        self.0.TakeGeneratedGestures()
    }
    pub fn ResetGestureDetectionForDocumentCommit(self) -> u64 {
        self.0.ResetGestureDetectionForDocumentCommit()
    }
    pub fn NextGestureDeadlineDelay(self) -> Option<Duration> {
        self.0.NextGestureDeadlineDelay()
    }
    pub fn RequestUnbufferedInputEvents(self) {
        self.0.RequestUnbufferedInputEvents()
    }
    pub fn DidDispatchImmediateInput(self, input: &InputEvent) {
        self.0.DidDispatchImmediateInput(input)
    }
    pub fn IsEmpty(self) -> bool {
        self.0.IsEmpty()
    }
    pub fn HasWheel(self) -> bool {
        self.0.HasWheel()
    }
    pub fn NeedsBeginFrame(self) -> bool {
        self.0.NeedsBeginFrame()
    }
    pub fn NeedsDispatchTask(self) -> bool {
        self.0.NeedsDispatchTask()
    }
}

impl FrameAlignedInputQueue {
    // widget_input_handler_manager.cc:284-312. Bind the clock and the
    // installed detector once, before either input sequence sees the queue.
    pub fn new(
        clock: Arc<dyn crate::host::host_event_clock::HostInputClock>,
        scroll: ScrollPreferences,
        mut detector: Option<Box<dyn IGestureDetectionEngine>>,
    ) -> Self {
        let action = detector.as_mut().map(|engine| engine.BindWidget(scroll)).unwrap_or_default();
        let ports = Arc::new(HostPorts {
            needs_main_frame: AtomicBool::new(false),
            owner_thread: std::thread::current().id(),
            needs_dispatch_task: AtomicBool::new(false),
            widget_scale: AtomicU32::new(1.0f32.to_bits()),
            clock: Mutex::new(clock),
            did_handle_input_event_sent_to_main: Mutex::new(None),
            touch: Mutex::new(TouchStream { detector, action, last: None, past_slop: false }),
            document_generation: AtomicU64::new(1),
            generated_gestures: Mutex::new(Vec::new()),
        });
        // The Page rendering-opportunity owner guarantees delivery, or drains
        // immediately when no BeginFrame source is attached. It does not use a
        // separate timer/task runner or enable input prediction.
        let queue = MainThreadEventQueue::new(
            Some(ports.clone()),
            ports.clone(),
            true,
            MainThreadEventQueueFeatures {
                resampling_input_events: false,
                eligible_for_throttle_main_frame_to_60hz: false,
                urgent_main_frame_for_input: false,
                unthrottle_async_touch_moves: false,
                async_touch_move_throttling_policy:
                    AsyncTouchMoveThrottlingPolicy::kUnthrottledAlways,
            },
        );
        Self { queue, ports }
    }
    pub fn SetClock(&self, clock: Arc<dyn crate::host::host_event_clock::HostInputClock>) {
        assert!(self.IsEmpty(), "bind the input clock before admission");
        *self.ports.clock.lock().unwrap() = clock;
    }
    pub fn SetGestureDisplaySize(&self, width: i32, height: i32) {
        if let Some(engine) = &mut self.ports.touch.lock().unwrap().detector {
            engine.SetDisplaySize(width, height);
        }
    }
    pub fn SetWidgetScale(&self, scale: f32) {
        assert!(scale.is_finite() && scale > 0.0);
        self.ports
            .widget_scale
            .store(scale.to_bits(), Ordering::Relaxed);
    }
    // main_thread_event_queue.cc:957-959,861-880. This policy is retained
    // on the same queue that performs admission and coalescing.
    pub fn SetNeedsLowLatency(&self, value: bool) {
        self.queue.SetNeedsLowLatency(value);
    }

    pub fn SetHasPointerRawUpdateEventHandlers(&self, value: bool) {
        self.queue.SetHasPointerRawUpdateEventHandlers(value);
    }
    /// Binds the compositor-thread poster of main-thread acknowledgements
    /// (WidgetInputHandlerManager's role).
    pub fn SetDidHandleInputEventSentToMain(&self, post: DidHandleInputEventSentToMain) {
        *self
            .ports
            .did_handle_input_event_sent_to_main
            .lock()
            .unwrap() = Some(post);
    }
    pub fn InputDocumentGeneration(&self) -> u64 {
        self.ports.document_generation.load(Ordering::Acquire)
    }
    pub fn SetTouchAction(&self, action: TouchAction) {
        self.ports.touch.lock().unwrap().action.SetTouchAction(action);
    }
    pub fn TouchRouter(&self) -> TouchInputRouter {
        TouchInputRouter {
            ports: self.ports.clone(),
            primary: None,
            pending_moves: Default::default(),
            asynchronous: false,
            touch_consumers: std::sync::Weak::new(),
            passive_start_or_move: std::sync::Weak::new(),
            nonblocking_start: false,
        }
    }
    pub fn TouchActionFilterHandle(&self) -> GestureTouchActionFilterHandle {
        self.ports.touch.lock().unwrap().action.clone()
    }
    pub fn TakeGeneratedGestures(&self) -> Vec<WebGestureEvent> {
        std::mem::take(&mut *self.ports.generated_gestures.lock().unwrap())
    }
    pub fn RunGestureTimeouts(&self) {
        let (generation, events) = {
            let mut touch = self.ports.touch.lock().unwrap();
            let Some(engine) = &mut touch.detector else { return };
            (
                self.ports.document_generation.load(Ordering::Acquire),
                engine.OnTimeout(self.ports.Now()),
            )
        };
        self.ports.PublishGeneratedGestures(generation, events);
    }
    pub fn ResetGestureDetection(&self) {
        let (generation, events) = {
            let mut touch = self.ports.touch.lock().unwrap();
            touch.ResetAdmission();
            let Some(engine) = &mut touch.detector else { return };
            (
                self.ports.document_generation.load(Ordering::Acquire),
                engine.ResetDetection(self.ports.Now()),
            )
        };
        self.ports.PublishGeneratedGestures(generation, events);
    }
    /// Commit detaches the old document client. Original source callbacks
    /// still complete, but their generations cannot mutate the new detector
    /// or deliver old input/timeout output to its DOM.
    pub fn ResetGestureDetectionForDocumentCommit(&self) -> u64 {
        let mut touch = self.ports.touch.lock().unwrap();
        self.ports
            .document_generation
            .fetch_add(1, Ordering::AcqRel);
        touch.ResetAdmission();
        if let Some(engine) = &mut touch.detector {
            engine.ResetForDocumentCommit();
        } else {
            touch.action.Reset();
        }
        self.ports.generated_gestures.lock().unwrap().clear();
        // Already completed ACK effects retain their original ids. Pending
        // ACK packets were detached above; stale callbacks below only finish
        // the original acknowledgement, never re-enter the new detector.
        self.ports.document_generation.load(Ordering::Acquire)
    }
    pub fn NextGestureDeadlineDelay(&self) -> Option<Duration> {
        let deadline = self.ports.touch.lock().unwrap().detector.as_ref()?.NextDeadline()?;
        Some(Duration::from_micros(
            deadline
                .ToInternalValue()
                .saturating_sub(self.ports.Now().ToInternalValue())
                .max(0) as u64,
        ))
    }
    pub fn RequestUnbufferedInputEvents(&self) {
        self.queue.RequestUnbufferedInputEvents();
    }
    /// Source main_thread_event_queue.cc clears the touch sequence's low
    /// latency request after the original synchronous pointer-up callback.
    pub fn DidDispatchImmediateInput(&self, input: &InputEvent) {
        use crate::host::input_event::{MouseEventType, PointerEventType, TouchEventType};
        let kind = match input {
            InputEvent::Mouse(event) if event.r#type == MouseEventType::kUp => Type::kMouseUp,
            InputEvent::Pointer(event) if event.r#type == PointerEventType::kUp => Type::kPointerUp,
            InputEvent::Pointer(event) if event.r#type == PointerEventType::kCancel => {
                Type::kPointerCancel
            }
            InputEvent::Touch(event) if event.r#type == TouchEventType::kEnd => Type::kTouchEnd,
            InputEvent::Touch(event) if event.r#type == TouchEventType::kCancel => {
                Type::kTouchCancel
            }
            _ => return,
        };
        self.queue.DidHandleInputEventType(kind);
    }
    pub fn SetNeedsUnbufferedInputForDebugger(&self, value: bool) {
        self.queue.SetNeedsUnbufferedInputForDebugger(value);
    }

    pub fn IsQueueInput(input: &InputEvent) -> bool {
        QueueInput::FromInput(input).is_some_and(QueueInput::IsQueueInput)
    }

    pub fn IsFrameAligned(input: &InputEvent) -> bool {
        QueueInput::FromInput(input).is_some_and(QueueInput::IsFrameAligned)
    }

    pub fn ShouldAlign(&self, input: &InputEvent) -> bool {
        QueueInput::FromInput(input)
            .and_then(QueueInput::WebType)
            .is_some_and(|kind| self.queue.ShouldAlignEventType(kind))
    }

    pub fn IsEmpty(&self) -> bool {
        self.queue.IsEmpty()
    }

    pub fn HasWheel(&self) -> bool {
        self.queue.HasPendingEventType(Type::kMouseWheel)
    }

    pub fn NeedsBeginFrame(&self) -> bool {
        self.ports.needs_main_frame.load(Ordering::Relaxed)
    }
    pub fn NeedsDispatchTask(&self) -> bool {
        self.ports.needs_dispatch_task.load(Ordering::Relaxed)
    }

    pub fn Dispatch(&self, mut dispatch: impl FnMut(QueuedFrameInput) -> bool) {
        let result = self.TryDispatch(|entry| Ok::<_, std::convert::Infallible>(dispatch(entry)));
        let Ok(()) = result;
    }

    pub fn TryDispatch<E>(
        &self,
        mut dispatch: impl FnMut(QueuedFrameInput) -> Result<bool, E>,
    ) -> Result<(), E> {
        self.TryDispatchPacket(true, |entry, _| dispatch(entry))
    }

    pub fn TryDispatchPacket<E>(
        &self,
        raf_aligned: bool,
        mut dispatch: impl FnMut(QueuedFrameInput, BorrowedInputPacket<'_>) -> Result<bool, E>,
    ) -> Result<(), E> {
        if !raf_aligned {
            self.ports
                .needs_dispatch_task
                .store(false, Ordering::Relaxed);
            return self.DispatchWith(false, dispatch);
        }
        if self
            .ports
            .needs_dispatch_task
            .swap(false, Ordering::Relaxed)
        {
            self.DispatchWith(false, &mut dispatch)?;
        }
        self.ports.needs_main_frame.store(false, Ordering::Relaxed);
        self.DispatchWith(true, dispatch)
    }

    pub fn TryDispatchImmediate<E>(
        &self,
        mut dispatch: impl FnMut(QueuedFrameInput) -> Result<bool, E>,
    ) -> Result<(), E> {
        self.TryDispatchPacket(false, |entry, _| dispatch(entry))
    }

    fn DispatchWith<E>(
        &self,
        raf_aligned: bool,
        mut dispatch: impl FnMut(QueuedFrameInput, BorrowedInputPacket<'_>) -> Result<bool, E>,
    ) -> Result<(), E> {
        let mut handle = |event: &WebCoalescedInputEvent<FrameLatency>,
                          _,
                          callback: HandledEventCallback| {
            let payload = event
                .Event()
                .AsAny()
                .downcast_ref::<HostPayload>()
                .expect("host input payload");
            if payload.document_generation != self.ports.document_generation.load(Ordering::Acquire)
            {
                callback(
                    InputEventResultState::kNoConsumerExists,
                    event.latency_info(),
                    None,
                    None,
                );
                return Ok(true);
            }
            let queued = payload.Project();
            let packet = BorrowedInputPacket {
                event: event.Event(),
                coalesced: event.GetCoalescedEventsPointers(),
                predicted: event.GetPredictedEventsPointers(),
                latency: event.latency_info(),
            };
            let consumed = dispatch(queued, packet)?;
            callback(
                if consumed {
                    InputEventResultState::kConsumed
                } else {
                    InputEventResultState::kNotConsumed
                },
                event.latency_info(),
                None,
                None,
            );
            Ok(true)
        };
        if raf_aligned {
            self.queue
                .DispatchRafAlignedInputWith(self.ports.Now(), &mut handle)
        } else {
            self.queue.DispatchEventsWith(&mut handle)
        }
    }

    pub fn Push(&self, input: InputEvent, queued_at: Instant, samples: usize) {
        let source = QueueInput::FromInput(&input)
            .filter(|source| source.IsQueueInput())
            .expect("host-only inputs use their explicit ingress");
        let widget_scale = f32::from_bits(self.ports.widget_scale.load(Ordering::Relaxed));
        let observed = match source {
            QueueInput::Mouse(mouse) => mouse.timestamp.unwrap_or(queued_at),
            QueueInput::Touch(touch) => touch.timestamp.unwrap_or(queued_at),
            _ => queued_at,
        };
        let packet = OwnedInputPacket::FromFrameInput(
            source, self.ports.TimeForInstant(observed), widget_scale,
        ).expect("representable host event");
        self.PushPacket(input, packet, queued_at, samples);
    }
    pub fn PushPacket(
        &self,
        input: InputEvent,
        packet: OwnedInputPacket,
        queued_at: Instant,
        samples: usize,
    ) {
        self.PushPacketWithGestureDispatch(input, packet, queued_at, samples, None);
    }
    pub fn PushBrowserGesturePacket(
        &self,
        input: InputEvent,
        packet: OwnedInputPacket,
        queued_at: Instant,
        samples: usize,
        dispatch_id: u64,
    ) {
        assert!(matches!(&input,InputEvent::Gesture(event) if !event.IsScrollEvent()));
        self.PushPacketWithGestureDispatch(input, packet, queued_at, samples, Some(dispatch_id));
    }
    fn PushPacketWithGestureDispatch(
        &self,
        mut input: InputEvent,
        mut packet: OwnedInputPacket,
        queued_at: Instant,
        samples: usize,
        browser_gesture_dispatch_id: Option<u64>,
    ) {
        let widget_scale = f32::from_bits(self.ports.widget_scale.load(Ordering::Relaxed));
        let external = packet.touch_generation.is_some();
        let document_generation = match packet.touch_generation {
            Some(generation) if generation != self.InputDocumentGeneration() => return,
            Some(generation) => generation,
            None => match &mut input {
                InputEvent::Touch(touch) => self.ports.AdmitTouch(touch, &mut packet, widget_scale),
                _ => self.InputDocumentGeneration(),
            },
        };
        let queued = QueuedFrameInput {
            input,
            queued_at,
            samples,
            browser_gesture_dispatch_id,
        };
        let (dispatch_type, ack) = match &queued.input {
            InputEvent::Touch(touch) => (
                if touch.dispatch_type == InputDispatchType::kBlocking {
                    QueueDispatchType::kBlocking
                } else {
                    QueueDispatchType::kNonBlocking
                },
                if touch.compositor_nonblocking_due_to_fling {
                    InputEventResultState::kSetNonBlockingDueToFling
                } else if touch.compositor_nonblocking {
                    InputEventResultState::kSetNonBlocking
                } else {
                    InputEventResultState::kNotConsumed
                },
            ),
            InputEvent::Wheel(wheel) if wheel.compositor_nonblocking => (
                QueueDispatchType::kBlocking,
                InputEventResultState::kSetNonBlocking,
            ),
            _ => (
                QueueDispatchType::kBlocking,
                InputEventResultState::kNotConsumed,
            ),
        };
        // Keep each original acknowledgement on MainThreadEventQueue's own
        // callback list, including events merged into a later touch move.
        let callback: Option<HandledEventCallback> = match &queued.input {
            InputEvent::Wheel(wheel) => {
                let requests = wheel.compositor_ack.clone();
                let ports = self.ports.clone();
                Some(Box::new(move |result, _, _, _| {
                    ports.DidHandleInputEventSentToMain(MainThreadEventAck::Wheel(
                        WheelDisposition {
                            document_generation,
                            requests,
                            result,
                        },
                    ));
                }))
            }
            InputEvent::Touch(touch)
                if packet.event.Event().GetType() != Type::kTouchScrollStarted
                    && !(external && touch.compositor_nonblocking) =>
            {
                let id = touch.unique_touch_event_id;
                let disposition = touch.touch_start_or_first_touch_move;
                let metadata = (dispatch_type == QueueDispatchType::kBlocking
                    && ack == InputEventResultState::kNotConsumed)
                    .then(|| *packet.event.Event().GetEventLatencyMetadata());
                let ports = self.ports.clone();
                Some(Box::new(move |result, _, _, _| {
                    let consumed = result == InputEventResultState::kConsumed;
                    let ack = TouchDisposition {
                        document_generation,
                        unique_touch_event_id: id,
                        consumed,
                        notify_start: disposition,
                        latency: metadata,
                    };
                    if !external {
                        let events = ports.AckTouch(ack);
                        ports.PublishGeneratedGestures(document_generation, events);
                    }
                    if external || disposition {
                        ports.DidHandleInputEventSentToMain(MainThreadEventAck::Touch(ack));
                    }
                }))
            }
            InputEvent::Gesture(_) if browser_gesture_dispatch_id.is_some() => {
                let dispatch_id = browser_gesture_dispatch_id.unwrap();
                let ports = self.ports.clone();
                Some(Box::new(move |result, _, _, _| {
                    ports.DidHandleInputEventSentToMain(MainThreadEventAck::BrowserGesture(
                        BrowserGestureDisposition {
                            dispatch_id,
                            consumed: result == InputEventResultState::kConsumed,
                        },
                    ));
                }))
            }
            _ => None,
        };
        self.queue.HandleEvent(
            WebCoalescedInputEvent::WithEvents(
                Box::new(HostPayload {
                    document_generation,
                    raw: packet.event,
                    queued,
                    widget_scale,
                }),
                packet.coalesced,
                packet.predicted,
                &packet.latency,
            ),
            dispatch_type,
            ack,
            &(),
            None,
            callback,
            false,
        );
    }
}

// No clock conversion is needed by filtering: source timestamps are opaque
// ordering values, and the original host Instant remains on every queued input.
// A queue adapter must not guess Chromium's TimeTicks epoch from Instant.
struct HostPayload {
    document_generation: u64,
    raw: Box<dyn WebInputEventPayload>,
    queued: QueuedFrameInput,
    widget_scale: f32,
}

impl HostPayload {
    fn Project(&self) -> QueuedFrameInput {
        let mut queued = self.queued.clone();
        match &mut queued.input {
            InputEvent::Pointer(pointer) => pointer.ProjectWebEvent(
                self.raw
                    .AsAny()
                    .downcast_ref::<WebPointerEvent>()
                    .expect("pointer payload"),
            ),
            InputEvent::Touch(touch) => touch.ProjectWebEvent(
                self.raw
                    .AsAny()
                    .downcast_ref::<WebTouchEvent>()
                    .expect("touch payload"),
            ),
            InputEvent::Gesture(gesture) => {
                *gesture = self
                    .raw
                    .AsAny()
                    .downcast_ref::<crate::host::input_event::WebGestureEvent>()
                    .expect("gesture payload")
                    .clone();
            }
            _ => {}
        }
        match &mut queued.input {
            InputEvent::Pointer(pointer) => {
                pointer.position.x /= f64::from(self.widget_scale);
                pointer.position.y /= f64::from(self.widget_scale);
                pointer.width /= self.widget_scale;
                pointer.height /= self.widget_scale;
            }
            InputEvent::Touch(touch) => {
                for point in &mut touch.points {
                    point.position.x /= f64::from(self.widget_scale);
                    point.position.y /= f64::from(self.widget_scale);
                    point.radius_x /= self.widget_scale;
                    point.radius_y /= self.widget_scale;
                }
            }
            _ => {}
        }
        queued
    }
}

impl WebInputEventPayload for HostPayload {
    fn Event(&self) -> &WebInputEvent {
        self.raw.Event()
    }

    fn EventMut(&mut self) -> &mut WebInputEvent {
        self.raw.EventMut()
    }

    fn AsAny(&self) -> &dyn Any {
        self
    }

    fn AsAnyMut(&mut self) -> &mut dyn Any {
        self
    }

    fn Clone(&self) -> Box<dyn WebInputEventPayload> {
        Box::new(Self {
            document_generation: self.document_generation,
            raw: self.raw.Clone(),
            queued: self.queued.clone(),
            widget_scale: self.widget_scale,
        })
    }

    fn CanCoalesce(&self, other: &dyn WebInputEventPayload) -> bool {
        let Some(other) = other.AsAny().downcast_ref::<Self>() else {
            return false;
        };
        if self.widget_scale != other.widget_scale
            || self.document_generation != other.document_generation
        {
            return false;
        }
        // These routing facts have no WebInputEvent representation. Everything
        // represented by Web events is compared by the source payload itself.
        let same_route = match (&self.queued.input, &other.queued.input) {
            (InputEvent::Mouse(a), InputEvent::Mouse(b)) => a.target_node_id == b.target_node_id,
            (InputEvent::Pointer(a), InputEvent::Pointer(b)) => {
                a.target_node_id == b.target_node_id
            }
            (InputEvent::Touch(_), InputEvent::Touch(_)) => true,
            (InputEvent::Wheel(a), InputEvent::Wheel(b)) => {
                a.target_node_id == b.target_node_id
                    && a.compositor_owned == b.compositor_owned
                    && a.compositor_nonblocking == b.compositor_nonblocking
                    && a.compositor_ack.is_empty() == b.compositor_ack.is_empty()
            }
            _ => false,
        };
        same_route && self.raw.CanCoalesce(other.raw.as_ref())
    }

    fn Coalesce(&mut self, other: &dyn WebInputEventPayload) {
        let other = other
            .AsAny()
            .downcast_ref::<Self>()
            .expect("host input payload");
        let acknowledgements = match (&self.queued.input, &other.queued.input) {
            (InputEvent::Wheel(a), InputEvent::Wheel(b)) => {
                let mut ids = a.compositor_ack.clone();
                ids.extend_from_slice(&b.compositor_ack);
                ids
            }
            _ => Vec::new(),
        };
        self.raw.Coalesce(other.raw.as_ref());
        let queued_at = self.queued.queued_at.min(other.queued.queued_at);
        let samples = self.queued.samples.saturating_add(other.queued.samples);
        self.queued = QueuedFrameInput {
            input: other.queued.input.clone(),
            queued_at,
            samples,
            browser_gesture_dispatch_id: other.queued.browser_gesture_dispatch_id,
        };
        if let InputEvent::Wheel(wheel) = &mut self.queued.input {
            wheel.compositor_ack = acknowledgements;
            let raw = self
                .raw
                .AsAny()
                .downcast_ref::<WebMouseWheelEvent>()
                .expect("wheel input payload");
            // Source wheel coalescing owns delta arithmetic and synthetic
            // Began+Changed phase retention. Project its result into host units.
            wheel.delta.x = -f64::from(raw.delta_x);
            wheel.delta.y = -f64::from(raw.delta_y);
            if raw.has_synthetic_phase {
                wheel.phase = match raw.phase {
                    Phase::kPhaseBegan => WheelPhase::kBegan,
                    Phase::kPhaseChanged => WheelPhase::kChanged,
                    Phase::kPhaseEnded => WheelPhase::kEnded,
                    Phase::kPhaseCancelled => WheelPhase::kCancelled,
                    _ => WheelPhase::kNone,
                };
            }
        }
    }
}

// Host tracing keeps the original Instant and sample count on HostPayload;
// these source-associated values preserve acknowledgement and metrics types.
#[derive(Clone, Default)]
pub struct FrameLatency {
    trace_id: i64,
    coalesced: bool,
}

// The ui::LatencyInfo facts MainThreadEventQueue reads and writes.
impl FrameLatency {
    pub(crate) fn trace_id(&self) -> i64 {
        self.trace_id
    }
    pub(crate) fn set_trace_id(&mut self, id: i64) {
        self.trace_id = id;
    }
    pub(crate) fn set_coalesced(&mut self) {
        self.coalesced = true;
    }
}

pub struct FrameMetrics;
// cc::EventMetrics: the host binding records no event metrics
// (main_thread_event_queue.cc:91-95 CreateFromExisting yields none).
impl FrameMetrics {
    pub(crate) fn CreateFromExistingForRawEvent(_: EventType, _: Option<&Self>) -> Option<Self> {
        None
    }
    pub(crate) fn IsScrollUpdate(&self) -> bool {
        false
    }
    pub(crate) fn CoalesceWith(&mut self, _: &Self) {}
}

// Admission and detection share the generation lock. A raw touch stream
// still tracks the first move when no recognizer is installed.
struct TouchStream {
    detector: Option<Box<dyn IGestureDetectionEngine>>,
    action: GestureTouchActionFilterHandle,
    last: Option<Type>,
    past_slop: bool,
}

impl TouchStream {
    fn ResetAdmission(&mut self) {
        self.last = None;
        self.past_slop = false;
    }
}

pub struct HostPorts {
    document_generation: AtomicU64,
    needs_main_frame: AtomicBool,
    owner_thread: std::thread::ThreadId,
    needs_dispatch_task: AtomicBool,
    widget_scale: AtomicU32,
    clock: Mutex<Arc<dyn crate::host::host_event_clock::HostInputClock>>,
    did_handle_input_event_sent_to_main: Mutex<Option<DidHandleInputEventSentToMain>>,
    touch: Mutex<TouchStream>,
    generated_gestures: Mutex<Vec<WebGestureEvent>>,
}
/// A synthetic notification uses the same document queue as a real
/// touch. The browser releases the outstanding moves after this gesture.
pub struct TouchScrollNotification {
    pub touch: TouchEvent,
    pub packet: OwnedInputPacket,
    pub ack: TouchDisposition,
    pub queued_at: Instant,
    pub ignored_moves: VecDeque<TouchDisposition>,
}

/// PassthroughTouchEventQueue (components/input/passthrough_touch_event_queue.cc:
/// 197-207,329-352,438-442). The external input sequence owns scroll
/// disposition. The document retains the same recognizer for touch-action,
/// timers and navigation. Never hold its lock across an executor post.
pub struct TouchInputRouter {
    ports: Arc<HostPorts>,
    primary: Option<u32>,
    // The detector already owns the packets. Keep only dispositions
    // still waiting for a blocking move ACK in the active sequence.
    pending_moves: VecDeque<TouchDisposition>,
    asynchronous: bool,
    touch_consumers: std::sync::Weak<AtomicBool>,
    passive_start_or_move: std::sync::Weak<AtomicBool>,
    nonblocking_start: bool,
}
impl TouchInputRouter {
    pub fn BindTouchConsumers(
        &mut self,
        consumers: std::sync::Weak<AtomicBool>,
        passive_start_or_move: std::sync::Weak<AtomicBool>,
    ) {
        self.touch_consumers = consumers;
        self.passive_start_or_move = passive_start_or_move;
    }

    // InputHandlerProxy::HitTestTouchEvent / HandleTouchStart / HandleTouchMove
    // (input_handler_proxy.cc:1411-1650). Keep dispatching the original
    // packet to Blink. A non-blocking disposition still has to respect
    // the hit region's pan and zoom restrictions. Keep the live local-root
    // guard until the new tree activates.
    pub fn HitTestTouchEvent(
        &mut self,
        touch: &mut TouchEvent,
        nonblocking_action_at: impl FnOnce(f64, f64) -> Option<TouchAction>,
    ) {
        let start = touch.r#type == TouchEventType::kStart;
        if !start && (touch.r#type != TouchEventType::kMove
            || !self.nonblocking_start || self.asynchronous)
        {
            return;
        }
        let eligible = touch.points.len() == 1
            && touch.points[0].pointer_type == PointerType::kTouch
            && self.touch_consumers.upgrade().is_some_and(|has| {
                !has.load(Ordering::Acquire)
                    || self.passive_start_or_move.upgrade()
                        .is_some_and(|passive| passive.load(Ordering::Acquire))
            });
        self.nonblocking_start = false;
        if !eligible {
            return;
        }
        let point = touch.points[0].position;
        if let Some(action) = nonblocking_action_at(point.x, point.y) {
            if action == TouchAction::kNone {
                return;
            }
            self.nonblocking_start = true;
            if start {
                self.ports.touch.lock().unwrap().action.SetTouchAction(action);
            }
            touch.dispatch_type = InputDispatchType::kNonBlocking;
            touch.compositor_nonblocking = true;
        }
    }

    pub fn Reset(&mut self) {
        self.primary = None;
        self.pending_moves.clear();
        self.asynchronous = false;
        self.nonblocking_start = false;
    }
    pub fn TouchArbitrationChanged(&self, change: TouchArbitrationChange, generation: u64) {
        let mut touch = self.ports.touch.lock().unwrap();
        if self.ports.document_generation.load(Ordering::Acquire) == generation {
            if let Some(engine) = &mut touch.detector {
                engine.TouchArbitrationChanged(change);
            }
        }
    }

    // components/input/passthrough_touch_event_queue.cc:124-169,320-322.
    // The scroll marker never enters the gesture detector. It changes the
    // dispatch type of queued moves and interrupts Blink's pointer stream.
    pub(crate) fn PrependTouchScrollNotification(
        &mut self,
        primary: u32,
        generation: u64,
    ) -> Option<Box<TouchScrollNotification>> {
        let queued_at = Instant::now();
        let mut touch = TouchEvent {
            r#type: TouchEventType::kScrollStarted,
            timestamp: Some(queued_at),
            dispatch_type: InputDispatchType::kNonBlocking,
            compositor_nonblocking: true,
            unique_touch_event_id: TouchEvent::NextSyntheticId(),
            ..Default::default()
        };
        let scale = f32::from_bits(self.ports.widget_scale.load(Ordering::Relaxed));
        let (packet, ack) = self.Admit(&mut touch, queued_at, scale, generation)?;
        self.asynchronous = true;
        let ignored_moves = if self.primary == Some(primary) {
            std::mem::take(&mut self.pending_moves)
        } else {
            VecDeque::new()
        };
        Some(Box::new(TouchScrollNotification { touch, packet, ack, queued_at, ignored_moves }))
    }

    pub fn OnGestureAck(&mut self, gesture: &WebGestureEvent, consumed: bool) {
        if self.primary != Some(gesture.primary_unique_touch_event_id) {
            return;
        }
        match gesture.GetType() {
            Type::kGestureScrollUpdate if consumed => self.asynchronous = true,
            Type::kGestureScrollEnd => self.asynchronous = false,
            _ => {}
        }
    }
    pub fn Admit(
        &mut self,
        touch: &mut TouchEvent,
        queued_at: Instant,
        scale: f32,
        generation: u64,
    ) -> Option<(OwnedInputPacket, TouchDisposition)> {
        if touch.r#type == TouchEventType::kStart {
            self.pending_moves.clear();
            self.primary = (touch.points.len() == 1).then_some(touch.unique_touch_event_id);
            // A new finger must be allowed to cancel or change touch-action.
            self.asynchronous = false;
        }
        if self.asynchronous && touch.r#type != TouchEventType::kStart {
            touch.dispatch_type = InputDispatchType::kNonBlocking;
            touch.compositor_nonblocking = true;
        }
        let time = self
            .ports
            .TimeForInstant(touch.timestamp.unwrap_or(queued_at));
        let mut packet = OwnedInputPacket::FromFrameInput(QueueInput::Touch(touch), time, scale).ok()?;
        packet.touch_generation = Some(generation);
        if generation != self.ports.AdmitTouch(touch, &mut packet, scale) {
            return None;
        }
        let ack = TouchDisposition {
            unique_touch_event_id: touch.unique_touch_event_id,
            document_generation: generation,
            notify_start: touch.touch_start_or_first_touch_move,
            consumed: false,
            latency: None,
        };
        if touch.r#type == TouchEventType::kCancel
            || (touch.r#type == TouchEventType::kEnd && touch.points.len() == 1)
        {
            self.Reset();
        } else if self.primary.is_some()
            && touch.r#type == TouchEventType::kMove
            && !touch.compositor_nonblocking
        {
            self.pending_moves.push_back(ack);
        }
        Some((packet, ack))
    }
    pub fn TakePendingFlingCancel(&self, generation: u64, scale: f32) -> Option<WebGestureEvent> {
        let mut touch = self.ports.touch.lock().unwrap();
        if self.ports.document_generation.load(Ordering::Acquire) != generation {
            return None;
        }
        let mut cancel = touch.detector.as_mut()?.TakePendingFlingCancel()?;
        cancel.SetFrameScale(1. / scale);
        cancel.SetFrameTranslate(Default::default());
        Some(cancel)
    }
    pub fn Ack(&mut self, ack: TouchDisposition, scale: f32) -> Vec<WebGestureEvent> {
        if let Some(i) = self.pending_moves.iter().position(|pending| {
            pending.document_generation == ack.document_generation
                && pending.unique_touch_event_id == ack.unique_touch_event_id
        }) {
            self.pending_moves.remove(i);
        }
        let mut events = self.ports.AckTouch(ack);
        for event in &mut events {
            event.SetFrameScale(1. / scale);
            event.SetFrameTranslate(Default::default());
        }
        events
    }
}
impl HostPorts {
    fn AckTouch(&self, ack: TouchDisposition) -> Vec<WebGestureEvent> {
        let mut stream = self.touch.lock().unwrap();
        if self.document_generation.load(Ordering::Acquire) != ack.document_generation {
            return Vec::new();
        }
        stream.detector.as_mut().map_or_else(Vec::new, |engine| engine.OnTouchEventAck(ack))
    }
    fn AdmitTouch(&self, touch: &mut TouchEvent, packet: &mut OwnedInputPacket, scale: f32) -> u64 {
        let raw = packet
            .event
            .AsAnyMut()
            .downcast_mut::<WebTouchEvent>()
            .unwrap();
        if raw.GetType() == Type::kTouchScrollStarted {
            return self.document_generation.load(Ordering::Acquire);
        }
        let mut stream = self.touch.lock().unwrap();
        let generation = self.document_generation.load(Ordering::Acquire);
        if packet
            .touch_generation
            .is_some_and(|expected| generation != expected)
        {
            return generation;
        }
        if let Some(engine) = &mut stream.detector {
            raw.moved_beyond_slop_region = engine.OnTouchEvent(GestureTouchInput {
                event: raw,
                widget_scale: scale,
                coalesced: &packet.coalesced,
            });
        }
        raw.touch_start_or_first_touch_move = false;
        if raw.GetType() == Type::kTouchStart {
            raw.touch_start_or_first_touch_move = true;
            stream.past_slop = false;
        } else if raw.GetType() == Type::kTouchMove
            && (stream.last == Some(Type::kTouchStart)
                || (stream.last == Some(Type::kTouchMove) && !stream.past_slop))
        {
            raw.touch_start_or_first_touch_move = true;
            stream.past_slop |= raw.moved_beyond_slop_region;
        }
        stream.last = Some(raw.GetType());
        touch.moved_beyond_slop_region = raw.moved_beyond_slop_region;
        touch.touch_start_or_first_touch_move = raw.touch_start_or_first_touch_move;
        generation
    }
    fn DidHandleInputEventSentToMain(&self, ack: MainThreadEventAck) {
        let post = self
            .did_handle_input_event_sent_to_main
            .lock()
            .unwrap()
            .clone();
        if let Some(post) = post {
            post(ack);
        }
    }
    fn PublishGeneratedGestures(&self, generation: u64, events: Vec<WebGestureEvent>) {
        let scale = f32::from_bits(self.widget_scale.load(Ordering::Relaxed));
        let mut generated = self.generated_gestures.lock().unwrap();
        if generation != self.document_generation.load(Ordering::Acquire) {
            return;
        }
        generated.extend(events.into_iter().map(|mut event| {
            event.SetFrameScale(1.0 / scale);
            event.SetFrameTranslate(Default::default());
            event
        }));
    }
    fn TimeForInstant(&self, instant: Instant) -> TimeTicks {
        self.clock.lock().unwrap().TimeForInstant(instant)
    }
}

// Source: main_thread_event_queue.h:40-64 (MainThreadEventQueueClient).
impl HostPorts {
    pub(crate) fn HandleInputEvent(
        &self,
        _: &WebCoalescedInputEvent<FrameLatency>,
        _: Option<FrameMetrics>,
        _: HandledEventCallback,
    ) -> bool {
        unreachable!("Page supplies the synchronous borrowed dispatch port")
    }
    pub(crate) fn InputEventsDispatched(&self, _: bool) {}
    pub(crate) fn SetNeedsMainFrame(&self, _: BeginMainFrameReason, _: bool) {
        self.needs_main_frame.store(true, Ordering::Relaxed);
    }
    pub(crate) fn RequestedMainFramePending(&self) -> bool {
        self.needs_main_frame.load(Ordering::Relaxed)
    }
}
// The injected main-thread task runner, clock and scheduler hooks.
impl HostPorts {
    pub(crate) fn Now(&self) -> TimeTicks {
        self.TimeForInstant(Instant::now())
    }
    pub(crate) fn MainThreadBelongsToCurrentThread(&self) -> bool {
        self.owner_thread == std::thread::current().id()
    }
    pub(crate) fn CompositorThreadBelongsToCurrentThread(&self) -> bool {
        self.MainThreadBelongsToCurrentThread()
    }
    pub(crate) fn PostTaskToMainThread(&self, _: Box<dyn FnOnce() + Send>) {
        // Page executes this queue's task through DispatchEventsWith so it can
        // borrow the document executor synchronously. Retain the task request,
        // rather than an Arc callback cycle back to this queue owner.
        debug_assert!(self.MainThreadBelongsToCurrentThread());
        self.needs_dispatch_task.store(true, Ordering::Relaxed);
    }
    pub(crate) fn WillPostInputEventToMainThread(&self, _: Type, _: &()) {}
    pub(crate) fn WillHandleInputEventOnMainThread(&self, _: Type, _: &()) {}
    pub(crate) fn DidHandleInputEventOnMainThread(&self, _: &WebInputEvent, _: bool, _: bool) {}
}

// Source: main_thread_event_queue.cc:380-383,468-510,543-554,693-696,897-901,
// 987-1000: the queue's projections of the host input payloads.
impl HostPorts {
    pub(crate) fn TouchEvent(event: &dyn WebInputEventPayload) -> &WebTouchEvent {
        event
            .AsAny()
            .downcast_ref::<HostPayload>()
            .expect("host input payload")
            .raw
            .AsAny()
            .downcast_ref::<WebTouchEvent>()
            .expect("touch payload")
    }
    pub(crate) fn TouchEventMut(event: &mut dyn WebInputEventPayload) -> &mut WebTouchEvent {
        event
            .AsAnyMut()
            .downcast_mut::<HostPayload>()
            .expect("host input payload")
            .raw
            .AsAnyMut()
            .downcast_mut::<WebTouchEvent>()
            .expect("touch payload")
    }
    pub(crate) fn PointerFromMouse(event: &dyn WebInputEventPayload) -> WebPointerEvent {
        let mouse = event
            .AsAny()
            .downcast_ref::<HostPayload>()
            .expect("host input payload")
            .raw
            .AsAny()
            .downcast_ref::<WebMouseEvent>()
            .expect("mouse payload");
        WebPointerEvent::FromMouse(Type::kPointerRawUpdate, mouse)
    }
    pub(crate) fn WrapPointerRawUpdate(
        event: &dyn WebInputEventPayload,
        pointer: WebPointerEvent,
    ) -> Box<dyn WebInputEventPayload> {
        let host = event
            .AsAny()
            .downcast_ref::<HostPayload>()
            .expect("host input payload");
        let pointer_id = u32::try_from(pointer.pointer_properties.id).expect("host pointer ID");
        let (pointer_type, modifiers, target_node_id) = match &host.queued.input {
            InputEvent::Mouse(mouse) => {
                (PointerType::kMouse, mouse.modifiers, mouse.target_node_id)
            }
            InputEvent::Touch(touch) => {
                let point = touch
                    .points
                    .iter()
                    .find(|point| point.pointer_id == pointer_id)
                    .expect("source touch ID");
                (point.pointer_type, touch.modifiers, None)
            }
            _ => unreachable!("source generates raw update from mouse or touch input"),
        };
        let mut input = PointerEvent {
            pointer_id,
            pointer_type,
            modifiers,
            target_node_id,
            ..Default::default()
        };
        input.ProjectWebEvent(&pointer);
        Box::new(HostPayload {
            document_generation: host.document_generation,
            raw: Box::new(pointer),
            widget_scale: host.widget_scale,
            queued: QueuedFrameInput {
                input: InputEvent::Pointer(input),
                queued_at: host.queued.queued_at,
                samples: host.queued.samples,
                browser_gesture_dispatch_id: None,
            },
        })
    }
    pub(crate) fn WheelDispatchType(event: &dyn WebInputEventPayload) -> DispatchType {
        event
            .AsAny()
            .downcast_ref::<HostPayload>()
            .expect("host input payload")
            .raw
            .AsAny()
            .downcast_ref::<WebMouseWheelEvent>()
            .expect("wheel payload")
            .dispatch_type
    }
    pub(crate) fn SetWheelDispatchType(event: &mut dyn WebInputEventPayload, value: DispatchType) {
        event
            .AsAnyMut()
            .downcast_mut::<HostPayload>()
            .expect("host input payload")
            .raw
            .AsAnyMut()
            .downcast_mut::<WebMouseWheelEvent>()
            .expect("wheel payload")
            .dispatch_type = value;
    }
    pub(crate) fn GestureScrollBeginCursorControl(event: &dyn WebInputEventPayload) -> bool {
        event
            .AsAny()
            .downcast_ref::<HostPayload>()
            .expect("host input payload")
            .raw
            .AsAny()
            .downcast_ref::<crate::host::input_event::WebGestureEvent>()
            .expect("gesture payload")
            .data
            .scroll_begin
            .cursor_control
    }
    pub(crate) fn TouchDispatchType(event: &dyn WebInputEventPayload) -> DispatchType {
        Self::TouchEvent(event).dispatch_type
    }
    pub(crate) fn SetTouchDispatchType(event: &mut dyn WebInputEventPayload, value: DispatchType) {
        Self::TouchEventMut(event).dispatch_type = value;
    }
    pub(crate) fn TouchStartOrFirstTouchMove(event: &dyn WebInputEventPayload) -> bool {
        Self::TouchEvent(event).touch_start_or_first_touch_move
    }
    pub(crate) fn IsTouchSequenceStart(event: &dyn WebInputEventPayload) -> bool {
        Self::TouchEvent(event).IsTouchSequenceStart()
    }
    pub(crate) fn TouchMovedBeyondSlopRegion(event: &dyn WebInputEventPayload) -> bool {
        Self::TouchEvent(event).moved_beyond_slop_region
    }
    pub(crate) fn TouchesLength(event: &dyn WebInputEventPayload) -> usize {
        Self::TouchEvent(event).touches_length
    }
    pub(crate) fn TouchPointState(event: &dyn WebInputEventPayload, index: usize) -> TouchState {
        Self::TouchEvent(event).touches[index].state
    }
    // Calls the source WebPointerEvent(touch_event, touch_point) constructor.
    pub(crate) fn PointerFromTouch(
        event: &dyn WebInputEventPayload,
        index: usize,
    ) -> WebPointerEvent {
        let event = Self::TouchEvent(event);
        WebPointerEvent::FromTouch(event, &event.touches[index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn raw_queue() -> FrameAlignedInputQueue {
        FrameAlignedInputQueue::new(
            Arc::new(crate::host::host_event_clock::HostEventClock),
            ScrollPreferences::default(),
            None,
        )
    }

    #[test]
    fn queue_admission_preserves_conversion_limits_and_immediate_keys() {
        use crate::host::input_event::{KeyEvent, PointerEventType, TouchPoint, WheelMetadata};
        let queue = raw_queue();
        let key = InputEvent::Key(KeyEvent { key: "Enter".into(), ..Default::default() });
        assert!(!FrameAlignedInputQueue::IsQueueInput(&key));
        assert!(matches!(ImmediateInput::new(&key), Ok(ImmediateInput::Key(k)) if k.key == "Enter"));
        let packet = OwnedInputPacket::FromInput(&key, TimeTicks::new(), 1.).unwrap();
        assert!(WebInputEvent::IsKeyboardEventType(packet.Borrow().Event().Event().GetType()));
        for input in [
            InputEvent::Pointer(PointerEvent { pointer_id: u32::MAX, ..Default::default() }),
            InputEvent::Pointer(PointerEvent { r#type: PointerEventType::kEnter, ..Default::default() }),
            InputEvent::Touch(TouchEvent {
                r#type: TouchEventType::kMove,
                points: vec![TouchPoint { pointer_id: u32::MAX, ..Default::default() }],
                ..Default::default()
            }),
            InputEvent::Wheel(WheelEvent {
                native: Some(WheelMetadata { timestamp_seconds: 0., phase: 0, momentum_phase: u64::MAX }),
                ..Default::default()
            }),
        ] {
            assert!(input.ToWebEvent(TimeTicks::new()).is_err());
            assert!(!queue.WidgetInput().PrepareInput(&input, 1., false, None));
            assert!(!queue.ShouldAlign(&input));
        }
    }

    #[test]
    fn first_touchscreen_scroll_update_notifies_blink_and_releases_pending_moves() {
        use crate::host::frame::{QueueGesture, WidgetInputRouter, WidgetUpdate};
        use crate::host::input_event::TouchPoint;
        use crate::public::common::input::web_gesture_event::GestureDevice;

        let queue = raw_queue();
        let mut touch = queue.TouchRouter();
        let mut contact = TouchEvent {
            r#type: TouchEventType::kStart,
            points: vec![TouchPoint::default()],
            unique_touch_event_id: 1,
            ..Default::default()
        };
        let now = Instant::now();
        let (_, start) = touch.Admit(&mut contact, now, 1., 1).unwrap();
        touch.Ack(start, 1.);
        contact.r#type = TouchEventType::kMove;
        for id in 2..=4 {
            contact.unique_touch_event_id = id;
            let (_, ack) = touch.Admit(&mut contact, now, 1., 1).unwrap();
            if id == 2 {
                touch.Ack(ack, 1.);
            }
        }
        let mut router = WidgetInputRouter::new(1);
        router.input(WidgetUpdate::Bind(touch, queue.TouchActionFilterHandle()));
        let mut send = |kind, device| {
            let mut event = WebGestureEvent::new(kind, 0, TimeTicks::default(), device);
            event.primary_unique_touch_event_id = 1;
            router.input(QueueGesture::Pending(event, TimeTicks::default())).notification
        };
        let screen = GestureDevice::kTouchscreen;
        assert!(send(Type::kGestureScrollUpdate, GestureDevice::kTouchpad).is_none());
        assert!(send(Type::kGestureScrollBegin, screen).is_none());
        let marker = send(Type::kGestureScrollUpdate, screen).unwrap();
        assert_eq!(marker.packet.Borrow().Event().Event().GetType(), Type::kTouchScrollStarted);
        assert!(marker.touch.points.is_empty());
        assert!(marker.touch.compositor_nonblocking);
        let ids: Vec<_> = marker.ignored_moves.iter().map(|ack| ack.unique_touch_event_id).collect();
        assert_eq!(ids, [3, 4]);
        assert!(send(Type::kGestureScrollUpdate, screen).is_none());
        assert!(send(Type::kGestureScrollEnd, screen).is_none());
        assert!(send(Type::kGestureScrollBegin, screen).is_none());
        assert!(send(Type::kGestureScrollUpdate, screen).unwrap().ignored_moves.is_empty());
    }

    #[test]
    fn widget_input_admits_only_browser_routed_scroll_and_defers_reentrant_input() {
        use crate::public::common::input::web_gesture_event::GestureDevice;
        let queue = raw_queue();
        let stream = queue.WidgetInput();
        let gesture = InputEvent::Gesture(WebGestureEvent::new(
            Type::kGestureScrollUpdate,
            0,
            TimeTicks::default(),
            GestureDevice::kTouchscreen,
        ));
        assert!(!stream.PrepareInput(&gesture, 1.0, false, None));
        assert!(stream.PrepareInput(&gesture, 1.0, false, Some(7)));
        assert!(stream.IsEmpty());

        let wheel = || InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kChanged,
            delta: crate::host::input_event::Offset { x: 0.0, y: 1.0 },
            ..Default::default()
        });
        let now = Instant::now();
        assert!(stream.PrepareInput(&wheel(), 1.0, false, None));
        stream.Enqueue(wheel(), None, now, 1, None);
        let mut batches = Vec::new();
        for turn in 0..2 {
            stream.TryDispatchPacket::<()>(true, |entry, _| {
                batches.push((turn, entry.samples));
                if batches.len() == 1 {
                    stream.Enqueue(wheel(), None, now + Duration::from_millis(1), 2, None);
                }
                Ok(false)
            }).unwrap();
        }
        assert_eq!(batches, [(0, 1), (1, 2)]);
        assert!(stream.IsEmpty());
    }

    #[test]
    fn raw_touch_keeps_admission_and_document_generation_without_a_detector() {
        use crate::host::input_event::TouchPoint;
        let queue = raw_queue();
        let mut router = queue.TouchRouter();
        let mut event = TouchEvent {
            unique_touch_event_id: 4,
            r#type: TouchEventType::kStart,
            points: vec![TouchPoint::default()],
            ..Default::default()
        };
        let generation = queue.InputDocumentGeneration();
        let (packet, ack) = router.Admit(&mut event, Instant::now(), 1., generation).unwrap();
        assert_eq!(packet.Borrow().Event().Event().GetType(), Type::kTouchStart);
        assert!(ack.notify_start);
        assert!(router.Ack(ack, 1.).is_empty());
        event.r#type = TouchEventType::kMove;
        event.moved_beyond_slop_region = true;
        event.unique_touch_event_id += 1;
        let (_, pending) = router.Admit(&mut event, Instant::now(), 1., generation).unwrap();
        assert!(pending.notify_start && event.moved_beyond_slop_region);
        assert_eq!(queue.NextGestureDeadlineDelay(), None);
        assert_eq!(queue.ResetGestureDetectionForDocumentCommit(), generation + 1);
        assert!(router.Ack(pending, 1.).is_empty());
        assert!(router.Admit(&mut event, Instant::now(), 1., generation).is_none());
        assert!(queue.TakeGeneratedGestures().is_empty());
    }

    #[test]
    fn source_queue_preserves_synthetic_phase_samples_and_dispatch_snapshot() {
        let mut queue = raw_queue();
        let first_time = Instant::now();
        let later_time = first_time + Duration::from_millis(1);
        let wheel = |phase, delta| {
            InputEvent::Wheel(WheelEvent {
                phase,
                has_synthetic_phase: true,
                delta: crate::host::input_event::Offset { x: 0.0, y: delta },
                ..Default::default()
            })
        };

        // Blink allows synthetic Began + Changed, retains Began, and searches
        // through another continuous event class. The former host algorithm
        // rejected this pair before reaching WebMouseWheelEvent::Coalesce.
        queue.Push(wheel(WheelPhase::kBegan, 10.0), first_time, 2);
        queue.Push(InputEvent::Mouse(MouseEvent::default()), later_time, 1);
        queue.Push(wheel(WheelPhase::kChanged, 20.0), later_time, 3);
        assert!(queue.HasWheel());
        let mut dispatched = Vec::new();
        queue.Dispatch(|entry| {
            dispatched.push(entry);
            false
        });
        let mut dispatched = dispatched.into_iter();
        let merged = dispatched.next().unwrap();
        assert_eq!(merged.queued_at, first_time);
        assert_eq!(merged.samples, 5);
        assert!(matches!(merged.input, InputEvent::Wheel(event)
            if event.phase == WheelPhase::kBegan && event.delta.y == 30.0));
        assert!(matches!(
            dispatched.next().unwrap().input,
            InputEvent::Mouse(_)
        ));
        assert!(queue.IsEmpty());

        queue.Push(wheel(WheelPhase::kChanged, 1.0), first_time, 1);
        let reentrant = queue.clone();
        queue.Dispatch(|entry| {
            assert_eq!(entry.samples, 1);
            // A newly admitted event belongs to the following source snapshot.
            let mut reentrant = reentrant.clone();
            reentrant.Push(wheel(WheelPhase::kChanged, 2.0), later_time, 1);
            false
        });
        assert!(!queue.IsEmpty());
        queue.Dispatch(|entry| {
            assert_eq!(entry.samples, 1);
            false
        });
        assert!(queue.IsEmpty());
    }
}
