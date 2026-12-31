//! Host input values -> cc impl input (S1b-7 follow-up). These conversions
//! are shared by every owner of a `compositor::CompositorEngine`: the
//! embedding's impl-thread runner and the Page's synchronous presenter.
//! Chromium performs them in InputRouter (ui::ScaleWebInputEvent) and
//! InputHandlerProxy before cc's InputHandler sees the event.
use super::*;
use compositor::{input::CompositorInput, CompositorExecutor};

/// The move-only frame an impl owner presents (CompositorEngine output).
pub type PageCompositorFrame = compositor::frame::CompositorFrameSubmission;

/// The impl half's injected task runner and clock (LayerTreeHostImpl's
/// TaskRunnerProvider, cc/trees/layer_tree_host_impl.cc Create) over the
/// Page's executor and its TimeTicks domain.
impl CompositorExecutor for PageCompositorExecutor {
    fn Now(&self) -> CompositorTimeTicks {
        PageCompositorExecutor::Now(self)
    }

    fn Execute(&self, task: Box<dyn FnOnce() + Send>) {
        PageCompositorExecutor::Execute(self, task)
    }

    fn ExecuteAfter(&self, delay: CompositorTimeDelta, task: Box<dyn FnOnce() + Send>) {
        let delay = delay.InMicroseconds().max(0) as u64;
        self.PostDelayed(std::time::Duration::from_micros(delay), task);
    }

    fn RunsTasksInCurrentSequence(&self) -> bool {
        std::thread::current().id() == self.sequence
    }
}

/// The InputHandlerProxy call of an input-queue message, made by the impl
/// owner when the compositor task runner runs it (InputHandlerProxy::
/// ContinueScrollBeginAfterMainThreadHitTest, the wheel DOM
/// acknowledgement, the injected scrollbar gesture).
pub fn ImplInput(input: InputToImpl) -> CompositorInput {
    match input {
        InputToImpl::ScrollbarGesture {
            scroll_element_id,
            delta,
            granularity,
            event_timestamp,
            phase,
        } => CompositorInput::ScrollbarGesture {
            scroll_element_id,
            delta,
            granularity,
            event_timestamp,
            phase,
        },
        InputToImpl::WheelDOMAcknowledgement {
            request,
            default_prevented,
        } => CompositorInput::WheelDOMAcknowledgement {
            request,
            default_prevented,
        },
        InputToImpl::ContinueWheelScroll {
            request,
            scroll_element_id,
        } => CompositorInput::ContinueWheelScroll {
            request,
            scroll_element_id,
        },
    }
}

/// Rejects a gesture the impl input handler cannot take, on the sender's
/// side, before it is queued.
pub(crate) fn ValidateGestureCompositorInput(
    gesture: &interaction::input_events::WebGestureEvent,
) -> io::Result<()> {
    GestureCompositorInput(gesture).map(drop)
}

/// InputHandlerProxy's request for a main-thread hit test of a wheel scroll
/// at the root-widget `position` (WidgetInputHandlerManager::
/// FindScrollTargetOnMainThread, widget_input_handler_manager.cc:504-520):
/// the main thread answers with `InputToImpl::ContinueWheelScroll` on the
/// compositor thread's input-blocking runner
/// (`Page::FindScrollTargetsOnMainThread`).
#[derive(Clone, Copy, Debug)]
pub struct FindScrollTargetRequest {
    pub request: u64,
    pub position: CompositorPointF,
}

/// The synchronous InputHandlerProxy results of one impl input call, sorted
/// for the input owner, plus the main-thread hit tests the caller posts to
/// the Page.
#[derive(Default)]
pub struct CompositorWheelResult {
    /// Newest transfer in the ordered batch drained after a hit test.
    pub touch_fling_transfer: Option<u64>,
    pub touch_target_changed: bool,
    pub touch_pan_end: Option<compositor::output::TouchPanEnd>,
    pub touch_return_interrupted: Option<interaction::events::TimeTicks>,
    pub dom_ack: Option<u64>,
    /// Original gesture completions, including deferred hit-test dispatches.
    pub gesture_acks: Vec<(u64, bool)>,
    pub compositor_owned: bool,
    pub submitted: bool,
    pub effects: Vec<FindScrollTargetRequest>,
}
impl CompositorWheelResult {
    pub fn AddInputEffect(&mut self, effect: compositor::output::CompositorInputEffect) {
        use compositor::output::CompositorInputEffect as E;
        match effect {
            E::TouchReturnInterrupted { time } => {
                self.touch_return_interrupted = Some(interaction::events::TimeTicks::FromInternalValue(
                    time.since_origin().InMicroseconds(),
                ));
            }
            E::TouchTargetChanged => self.touch_target_changed = true,
            E::TouchPanEnded(end) => self.touch_pan_end = Some(end),
            E::TouchFlingTransferred { dispatch_id } => {
                self.touch_fling_transfer = Some(dispatch_id);
            }
            E::GestureDisposition {
                dispatch_id,
                handled,
            } => self.gesture_acks.push((dispatch_id, handled)),
            E::WheelDisposition { compositor_owned } => self.compositor_owned |= compositor_owned,
            E::WheelRequiresDOMAcknowledgement { request } => {
                assert!(
                    self.dom_ack.replace(request).is_none(),
                    "one original wheel acknowledgement"
                );
            }
            // WidgetInputHandlerManager's main-thread hit test.
            E::WheelRequiresMainThreadHitTest { request, position } => self
                .effects
                .push(FindScrollTargetRequest { request, position }),
        }
    }
}

/// Chromium's InputRouter scales host CSS/DIP coordinates before the
/// renderer sees a WebInputEvent. The active compositor tree corresponds to
/// the last committed artifact's layout zoom (`scale`).
pub fn InputWidgetScale(scale: f64) -> f32 {
    if scale.is_finite() && scale > 0.0 && scale <= f32::MAX as f64 {
        scale as f32
    } else {
        1.0
    }
}

/// Source-generated wheel retains its original TimeTicks through both the
/// compositor boundary and the document's canonical input packet. Returns
/// the host wheel and its impl input.
pub fn CanonicalFlingWheelInput(
    scroll: platform::ScrollPreferences,
    event: &interaction::input_events::web::WebMouseWheelEvent,
) -> (interaction::input_events::WheelEvent, CompositorInput) {
    let wheel = interaction::input_events::WheelHostSidecar(event);
    let timestamp = CompositorTimeTicks::FromMicroseconds(event.TimeStamp().ToInternalValue());
    // FlingController's canonical WebMouseWheelEvent already carries the
    // root-widget position produced by InputRouter's one-time scaling.
    let (input, _) = WheelCompositorInput(&wheel, timestamp, 1.0, scroll);
    (wheel, input)
}

/// InputRouterImpl::ScaleEvent (input_router_impl.cc:65-70,667) and
/// ui::TranslateAndScaleWebInputEvent (blink_event_util.cc:554-629).
/// PublishGeneratedGestures carries the DIP-to-widget conversion as an
/// inverse frame scale. Consume it on the forwarded copy, after browser
/// gesture filtering and fling generation, before cc or Blink can replace
/// the transform with the visual viewport's scale and offset.
pub fn ScaleGestureForRenderer(event: &mut interaction::input_events::WebGestureEvent) {
    use interaction::input_events::web::{ScrollGranularity::*, Type};
    let scale = event.FrameScale();
    if event.GetType() == Type::kGestureScrollBegin && event.data.scroll_begin.host_pan {
        event.data.scroll_begin.widget_scale = scale.recip();
    }
    if scale == 1.0 {
        return;
    }
    if matches!(event.GetType(), Type::kGestureScrollBegin | Type::kGestureScrollUpdate) {
        if !matches!(event.DeltaUnits(), kScrollByPixel | kScrollByPrecisePixel) {
            // Line, page and document units have no device pixel scale.
            event.SetPositionInWidget(event.PositionInRootFrame());
            event.SetFrameTranslate(Default::default());
            event.SetFrameScale(1.0);
            return;
        }
        if event.GetType() == Type::kGestureScrollUpdate {
            event.data.scroll_update.delta_x_unconstrained /= scale;
            event.data.scroll_update.delta_y_unconstrained /= scale;
        }
    }
    event.FlattenTransform();
}

/// The gesture with its input owner's dispatch identity.
pub fn GestureCompositorInputWithDispatchId(
    gesture: &interaction::input_events::WebGestureEvent,
    dispatch_id: u64,
) -> io::Result<CompositorInput> {
    let mut input = GestureCompositorInput(gesture)?;
    match &mut input {
        CompositorInput::ScrollGesture(gesture) => gesture.dispatch_id = dispatch_id,
        CompositorInput::PinchGesture {
            dispatch_id: id, ..
        } => *id = dispatch_id,
        _ => unreachable!(),
    }
    Ok(input)
}

/// The Page's presentation feedback as cc FrameTimingDetails for the impl
/// half (`CompositorMutation::DidPresentCompositorFrame`); None for a
/// presentation without a timestamp, which reports nothing to cc.
pub fn PresentationFeedbackDetails(
    feedback: PageFramePresentationFeedback,
    clock: PageCompositorClockMapping,
) -> Option<(u32, viz_common::frame_timing_details::FrameTimingDetails)> {
    let PageFramePresentationFeedback {
        frame_token,
        frame_id,
        outcome,
        ..
    } = feedback;
    let PagePresentationOutcome::Presented {
        timestamp,
        interval,
        flags,
    } = outcome
    else {
        return None;
    };
    let mut details = viz_common::frame_timing_details::FrameTimingDetails::default();
    details.frame_id = frame_id;
    details.presentation_feedback.timestamp = clock.TimeTicks(timestamp);
    details.presentation_feedback.interval =
        CompositorTimeDelta::Microseconds(interval.as_micros().min(i64::MAX as u128) as i64);
    details.presentation_feedback.flags = flags;
    Some((frame_token, details))
}

/// The impl half's injected services (`IImplCompositorEngine::Initialize`) for an
/// embedding: the impl task runner and raster worker executors, and a
/// RasterEngine as raster and UI resource provider. Returns the clock
/// mapping of the impl task runner.
pub fn NewCompositorServices(
    compositor: Arc<dyn executor::Executor>,
    raster: Arc<dyn executor::Executor>,
    font_render: raster::FontRenderSettings,
) -> (compositor::CompositorServices, PageCompositorClockMapping) {
    NewCompositorServicesIn(compositor, raster, font_render, Default::default())
}

pub fn NewCompositorServicesIn(
    compositor: Arc<dyn executor::Executor>,
    raster: Arc<dyn executor::Executor>,
    font_render: raster::FontRenderSettings,
    allocator: crate::MemoryAllocator,
) -> (compositor::CompositorServices, PageCompositorClockMapping) {
    let engine = NewPageRasterEngine(raster::default_raster_components(font_render), allocator);
    CompositorServices(compositor, raster, engine)
}

/// Share the same command buffer between tile work and UI resource uploads.
pub fn CompositorServices(
    compositor: Arc<dyn executor::Executor>,
    raster: Arc<dyn executor::Executor>,
    engine: Arc<dyn IRasterEngine>,
) -> (compositor::CompositorServices, PageCompositorClockMapping) {
    let executor = Arc::new(PageCompositorExecutor::new(compositor));
    let clock = executor.clock;
    (
        CompositorServicesFor(
            executor,
            Arc::new(PageCompositorExecutor::new(raster)),
            &engine,
        ),
        clock,
    )
}

/// Separate UI allocator for the window producer. No Page raster state crosses
/// the producer boundary, even if their resource ids coincide.
pub fn NewWindowFrameSink(font_render: raster::FontRenderSettings) -> compositor::slim::FrameSink {
    NewWindowFrameSinkIn(font_render, Default::default())
}

pub fn NewWindowFrameSinkIn(
    font_render: raster::FontRenderSettings,
    allocator: crate::MemoryAllocator,
) -> compositor::slim::FrameSink {
    let engine = NewPageRasterEngine(raster::default_raster_components(font_render), allocator);
    compositor::slim::FrameSink::new(engine)
}

/// A Page's RasterEngine (one command-buffer identity per engine).
pub fn NewPageRasterEngine(
    components: raster::RasterComponents,
    allocator: crate::MemoryAllocator,
) -> Arc<dyn IRasterEngine> {
    static NEXT_COMMAND_BUFFER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let command_buffer = NEXT_COMMAND_BUFFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Arc::new(raster::RasterEngine::new(command_buffer, allocator, components))
}

pub(super) fn CompositorServicesFor(
    executor: Arc<PageCompositorExecutor>,
    raster_executor: Arc<PageCompositorExecutor>,
    raster_engine: &Arc<dyn IRasterEngine>,
) -> compositor::CompositorServices {
    let raster_provider = raster_engine.clone();
    let ui_raster = raster_provider.clone();
    compositor::CompositorServices {
        compositor: executor,
        raster: raster_executor,
        raster_provider,
        ui_raster,
    }
}

/// The impl wheel input of `wheel` and whether it carries a scroll delta.
pub fn WheelCompositorInput(
    wheel: &interaction::input_events::WheelEvent,
    event_timestamp: CompositorTimeTicks,
    position_scale: f32,
    scroll: platform::ScrollPreferences,
) -> (CompositorInput, bool) {
    use compositor::input::ScrollPhaseSource;
    use interaction::input_events::{ScrollGranularity, WheelPhase};
    let phase = match wheel.phase {
        WheelPhase::kBegan => ScrollPhase::Begin,
        WheelPhase::kEnded | WheelPhase::kCancelled => ScrollPhase::End,
        WheelPhase::kNone | WheelPhase::kChanged => ScrollPhase::Update,
    };
    let (mut delta, mut unconstrained) = wheel.GestureScrollDelta(scroll.native_shift_wheel);
    let granularity = match wheel.delta_units {
        ScrollGranularity::kScrollByPrecisePixel => {
            compositor::input::ScrollGranularity::kScrollByPrecisePixel
        }
        ScrollGranularity::kScrollByPixel => {
            compositor::input::ScrollGranularity::kScrollByPixel
        }
        ScrollGranularity::kScrollByLine => {
            compositor::input::ScrollGranularity::kScrollByLine
        }
        ScrollGranularity::kScrollByPage => {
            compositor::input::ScrollGranularity::kScrollByPage
        }
        ScrollGranularity::kScrollByDocument => {
            compositor::input::ScrollGranularity::kScrollByDocument
        }
    };
    // InputRouter::ScaleEvent delegates to ui::ScaleWebInputEvent, which
    // scales both the widget position and pixel/precise-pixel wheel
    // deltas before the renderer and cc see the event.  The resident cc
    // scroll tree is expressed in the same LayoutZoomFactor coordinates
    // as Paint's scroll property nodes, so scaling only the position made
    // an impl scroll advance in CSS pixels and then jump when the main
    // thread committed the corresponding Layout offset.
    //
    // Page/document granularity is deliberately scale independent, and
    // Chromium also leaves line/document deltas unchanged here.
    if matches!(
        wheel.delta_units,
        ScrollGranularity::kScrollByPrecisePixel | ScrollGranularity::kScrollByPixel
    ) {
        let scale = f64::from(position_scale);
        delta.x *= scale;
        delta.y *= scale;
        unconstrained.x *= scale;
        unconstrained.y *= scale;
    }
    let input = CompositorInput::Wheel {
        position: CompositorPointF::new(
            wheel.position.x as f32 * position_scale,
            wheel.position.y as f32 * position_scale,
        ),
        delta: Vector2dF::new(delta.x as f32, delta.y as f32),
        unconstrained_delta: Vector2dF::new(unconstrained.x as f32, unconstrained.y as f32),
        granularity,
        is_inertial: wheel
            .native
            .is_some_and(|native| native.momentum_phase != 0),
        // components/input/mouse_wheel_event_queue.cc:237-267. Keep
        // synthesized latches distinct from gestures released on idle.
        phase_source: if wheel.has_synthetic_phase {
            ScrollPhaseSource::Synthetic
        } else if scroll.wheel_gesture_timeout.is_some() {
            ScrollPhaseSource::InferredGesture
        } else {
            ScrollPhaseSource::Platform
        },
        event_timestamp,
        phase,
    };
    (input, delta.x != 0. || delta.y != 0.)
}

/// Widget input gestures are already recognized; only values cross into cc.
pub fn GestureCompositorInput(
    gesture: &interaction::input_events::WebGestureEvent,
) -> io::Result<CompositorInput> {
    use compositor::input::ScrollInputType;
    use interaction::input_events::web::{GestureDevice, InertialPhaseState, Type};
    let input_type = match gesture.SourceDevice() {
        GestureDevice::kTouchpad => ScrollInputType::kWheel,
        GestureDevice::kTouchscreen => ScrollInputType::kTouchscreen,
        GestureDevice::kSyntheticAutoscroll => ScrollInputType::kAutoscroll,
        GestureDevice::kScrollbar => ScrollInputType::kScrollbar,
        GestureDevice::kUninitialized => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "gesture source device is uninitialized",
            ));
        }
    };
    let phase = match gesture.GetType() {
        Type::kGestureScrollBegin | Type::kGesturePinchBegin => ScrollPhase::Begin,
        Type::kGestureScrollUpdate | Type::kGesturePinchUpdate => ScrollPhase::Update,
        Type::kGestureScrollEnd | Type::kGesturePinchEnd => ScrollPhase::End,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "gesture requires its source main-thread or browser fling owner",
            ));
        }
    };
    let anchor = gesture.PositionInWidget();
    let position = CompositorPointF::new(anchor.x(), anchor.y());
    if matches!(
        gesture.GetType(),
        Type::kGesturePinchBegin | Type::kGesturePinchUpdate | Type::kGesturePinchEnd
    ) {
        return Ok(CompositorInput::PinchGesture {
            dispatch_id: 0,
            anchor: position,
            scale: if phase == ScrollPhase::Update {
                gesture.data.pinch_update.scale
            } else {
                1.0
            },
            input_type,
            phase,
        });
    }
    let delta = match phase {
        ScrollPhase::Begin => Vector2dF::new(
            gesture.data.scroll_begin.delta_x_hint,
            gesture.data.scroll_begin.delta_y_hint,
        ),
        ScrollPhase::Update => Vector2dF::new(
            gesture.data.scroll_update.delta_x,
            gesture.data.scroll_update.delta_y,
        ),
        ScrollPhase::End => Vector2dF::new(
            gesture.data.scroll_end.delta_x_compensated,
            gesture.data.scroll_end.delta_y_compensated,
        ),
    };
    let granularity = match gesture.DeltaUnits() {
        interaction::input_events::web::ScrollGranularity::kScrollByPrecisePixel => {
            compositor::input::ScrollGranularity::kScrollByPrecisePixel
        }
        interaction::input_events::web::ScrollGranularity::kScrollByPixel => {
            compositor::input::ScrollGranularity::kScrollByPixel
        }
        interaction::input_events::web::ScrollGranularity::kScrollByLine => {
            compositor::input::ScrollGranularity::kScrollByLine
        }
        interaction::input_events::web::ScrollGranularity::kScrollByPage => {
            compositor::input::ScrollGranularity::kScrollByPage
        }
        interaction::input_events::web::ScrollGranularity::kScrollByDocument => {
            compositor::input::ScrollGranularity::kScrollByDocument
        }
    };
    let mut reasons = compositor::input::MainThreadHitTestReasons::default();
    if phase == ScrollPhase::Begin {
        use compositor::input::MainThreadHitTestReason;
        for reason in [
            MainThreadHitTestReason::kScrollbarScrolling,
            MainThreadHitTestReason::kMainThreadScrollHitTestRegion,
            MainThreadHitTestReason::kFailedHitTest,
        ] {
            if gesture.data.scroll_begin.main_thread_hit_tested_reasons & (1 << reason as u32)
                != 0
            {
                reasons.Put(reason);
            }
        }
    }
    Ok(CompositorInput::ScrollGesture(
        compositor::input::CompositorScrollGesture {
            dispatch_id: 0,
            position,
            delta,
            granularity,
            input_type,
            unconstrained_delta: if phase == ScrollPhase::Update {
                Vector2dF::new(
                    gesture.data.scroll_update.delta_x_unconstrained,
                    gesture.data.scroll_update.delta_y_unconstrained,
                )
            } else {
                delta
            },
            is_inertial: gesture.InertialPhase() == InertialPhaseState::kMomentum,
            host_pan: match phase {
                ScrollPhase::Begin => gesture.data.scroll_begin.host_pan,
                ScrollPhase::Update => gesture.data.scroll_update.host_pan,
                ScrollPhase::End => false,
            },
            widget_scale: gesture.data.scroll_begin.widget_scale,
            fling_step: gesture.data.scroll_update.fling_step.map(|step| compositor::input::TouchFlingStep {
                duration: step.duration,
                gain: step.gain,
                release_velocity_ratio: step.release_velocity_ratio,
                deceleration_rate: step.deceleration_rate,
            }),
            synthetic: phase != ScrollPhase::Update && gesture.Synthetic(),
            target_viewport: phase == ScrollPhase::Begin
                && gesture.data.scroll_begin.target_viewport,
            scroll_element_id: compositor::input::ElementId::new(
                if phase == ScrollPhase::Begin {
                    gesture.data.scroll_begin.scrollable_area_element_id
                } else {
                    0
                },
            ),
            main_thread_hit_tested_reasons: reasons,
            event_timestamp: CompositorTimeTicks::FromMicroseconds(
                gesture.data.scroll_update.fling_step
                    .map_or_else(|| gesture.TimeStamp(), |step| step.frame_time)
                    .ToInternalValue(),
            ),
            phase,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use interaction::input_events::{EventModifiers, Offset, WheelEvent};

    #[test]
    fn touch_samples_and_begin_frames_share_ticks_across_executors() {
        use interaction::input_events::HostInputClock;
        use std::time::{Duration, Instant};

        let document = PageCompositorExecutor::new(Arc::new(executor::InlineExecutor));
        let sample = Instant::now();
        let input = document.TimeForInstant(sample);
        // The impl sequence can start after the host has already sampled
        // input. Its startup time must never enter the resampling interval.
        let clock = std::thread::spawn(|| {
            PageCompositorExecutor::new(Arc::new(executor::InlineExecutor)).clock
        })
        .join()
        .unwrap();
        let touch = CompositorTimeTicks::FromMicroseconds(input.ToInternalValue());
        assert_eq!(clock.TimeTicks(sample), touch);
        let frame = clock.TimeTicks(sample + Duration::from_micros(8_333));
        assert_eq!((frame - touch).InMicroseconds(), 8_333);
        assert!(sample.duration_since(clock.Instant(touch).unwrap()) < Duration::from_micros(1));
    }

    #[test]
    fn shift_wheel_uses_the_widgets_host_convention_before_scaling() {
        let wheel = WheelEvent {
            modifiers: EventModifiers { shift: true, ..Default::default() },
            delta: Offset { x: 0., y: 12. },
            ..Default::default()
        };
        for (native_shift_wheel, expected) in [(false, (24., 0.)), (true, (0., 24.))] {
            let scroll = platform::ScrollPreferences { native_shift_wheel, ..Default::default() };
            let (input, has_delta) = WheelCompositorInput(
                &wheel, CompositorTimeTicks::FromMicroseconds(1), 2., scroll,
            );
            assert!(has_delta);
            let CompositorInput::Wheel { delta, unconstrained_delta, .. } = input else {
                panic!("expected a wheel input");
            };
            assert_eq!((delta.x(), delta.y()), expected);
            assert_eq!((unconstrained_delta.x(), unconstrained_delta.y()), expected);
        }
    }
}
