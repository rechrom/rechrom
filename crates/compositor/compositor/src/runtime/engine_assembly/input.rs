//! Source: blink/platform/widget/input/input_handler_proxy.cc. The input
//! instance survives reattachment. Each attachment owns a fresh proxy.
mod gesture;

use super::{
    CompositorError, CompositorPackage, EngineAssembly, HostImplContext, Span,
};
use crate::engine::{CompositorInput, CompositorInputEffect};
use crate::runtime::input_client::QueuedInputHandlerClient;
use compositor_trees::cc::trees::layer_tree_host_impl::LayerTreeHostImpl;
use std::rc::Rc;
use std::sync::Arc;
use crate::input::{
    CompositorHitTestingEngine, ICompositorHitTestingEngine, ScrollPhaseSource, TouchAction,
};

/// Available once, before the scheduler starts driving this host.
pub struct CompositorInputInit<'a> {
    pub(crate) host: &'a mut LayerTreeHostImpl,
    pub(crate) services: &'a mut crate::runtime::host_services::CpuHostServices,
}

/// A synchronous borrow of the live impl sequence. No input event can
/// submit a frame or retain a reference to the tree through this context.
pub struct CompositorInputContext<'a>(pub(crate) &'a mut EngineAssembly);

impl CompositorInputContext<'_> {
    // input_handler_proxy.cc:1411-1450. Finger contacts use a 1 DIP
    // viewport rect. InputHandler owns the active-tree scale conversion.
    pub fn NonBlockingTouchActionAt(self, x: f64, y: f64) -> Option<TouchAction> {
        use compositor_input::event_listener_properties::{EventListenerClass, EventListenerProperties};
        use layerize_commit::geometry::Rect;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let host = self.0.core.host.as_mut()?;
        let _query = self
            .0
            .core
            .scheduler_queries
            .Enter(self.0.scheduler.IsReadyToActivate());
        let mut context = HostImplContext {
            services: &mut self.0.core.services,
        };
        let rect = Rect::FromXYWH(x as i32, y as i32, 1, 1);
        host.BaseMutable()
            .WithInputHandler(&mut context, |input, runtime| {
                let handler = input?;
                // InputHandlerProxy::HitTestTouchEvent (input_handler_proxy.cc:
                // 1441-1481). The handler writes kAuto on a miss. A hit may
                // still permit a subset of gestures, even when not cancelable.
                let mut action = TouchAction::kAuto;
                handler.EventListenerTypeForTouchStartOrMoveAt(runtime, rect, Some(&mut action));
                if action == TouchAction::kNone {
                    return None;
                }
                // Until blocking regions cover every target, keep the
                // conservative fallback for mixed and blocking trees.
                matches!(
                    handler.GetEventListenerProperties(runtime, EventListenerClass::kTouchStartOrMove),
                    EventListenerProperties::kNone | EventListenerProperties::kPassive
                )
                .then_some(action)
            })
    }
}

/// Input effects go back to the caller in dispatch order. The scheduler
/// retains ownership of frame production and commit state.
#[derive(Default)]
pub struct CompositorInputResult {
    pub effects: Vec<CompositorInputEffect>,
    pub work_pending: bool,
}

impl CompositorInputResult {
    pub fn Unhandled(event: CompositorInput) -> Self {
        use CompositorInputEffect::{GestureDisposition, WheelDisposition};
        let effect = match event {
            CompositorInput::ScrollGesture(gesture) => GestureDisposition {
                dispatch_id: gesture.dispatch_id,
                handled: false,
            },
            CompositorInput::PinchGesture { dispatch_id, .. } => GestureDisposition {
                dispatch_id,
                handled: false,
            },
            CompositorInput::Wheel { .. } => WheelDisposition {
                compositor_owned: false,
            },
            _ => return Self::default(),
        };
        Self {
            effects: vec![effect],
            work_pending: false,
        }
    }
}

// Kept: blink::InputHandlerProxy binds cc input and handles synchronous dispositions.
pub trait ICompositorInputEngine {
    fn Attach(&mut self, init: CompositorInputInit<'_>);
    /// Return the allowed action when the compositor can acknowledge this
    /// contact. None defers the decision to the document.
    fn NonBlockingTouchActionAt(
        &mut self,
        context: CompositorInputContext<'_>,
        x: f64,
        y: f64,
    ) -> Option<TouchAction>;
    fn Dispatch(
        &mut self,
        event: CompositorInput,
        context: CompositorInputContext<'_>,
    ) -> Result<CompositorInputResult, CompositorError>;
    fn Detach(&mut self);
}

pub struct CompositorInputEngine {
    hit_testing: Rc<dyn ICompositorHitTestingEngine>,
    proxy: Option<InputHandlerProxy>,
}

impl CompositorInputEngine {
    pub fn new(hit_testing: Rc<dyn ICompositorHitTestingEngine>) -> Self {
        Self { hit_testing, proxy: None }
    }
}

impl Default for CompositorInputEngine {
    fn default() -> Self {
        Self::new(Rc::new(CompositorHitTestingEngine))
    }
}

// InputHandlerProxy owns the exact scroll begin while a source DOM ack or
// main-thread hit-test callback crosses the sequenced package boundary.
struct PendingWheelInput {
    input: CompositorInput,
    stage: PendingWheelStage,
}
enum PendingWheelStage {
    DOMAcknowledgement,
    MainThreadHitTest(compositor_input::input_types::MainThreadHitTestReasons),
}

#[derive(Default)]
struct InputHandlerProxy {
    pending_wheel_inputs: std::collections::BTreeMap<u64, PendingWheelInput>,
    next_wheel_request: u64,
    waiting_wheel_hit_test: Option<u64>,
    deferred_wheel_inputs: std::collections::VecDeque<(CompositorInput, bool)>,
    wheel_gesture_in_progress: bool,
    active_scroll_gesture: Option<compositor_input::input_handler_types::ScrollInputType>,
    gesture_pinch_in_progress: bool,
    scrollbar_gesture_active: bool,
    // MouseWheelEventQueue::send_wheel_events_async_, source cc:246-247.
    wheel_events_async: bool,
    input_client: Arc<QueuedInputHandlerClient>,
}

impl ICompositorInputEngine for CompositorInputEngine {
    fn Attach(&mut self, init: CompositorInputInit<'_>) {
        assert!(self.proxy.is_none(), "one input proxy per host");
        let proxy = InputHandlerProxy::default();
        let mut context = HostImplContext {
            services: init.services,
        };
        // cc/input/input_handler.cc:101-107. The default engine selects the
        // concrete handler. End the facade borrow before binding the same Box.
        let (handler, _) = init.host.WithInputRuntime(&mut context, |host| {
            compositor_input::input_handler::InputHandler::CreateUnbound(host)
        });
        init.host.BindToInputHandler(handler, self.hit_testing.clone());
        init.host.WithInputHandler(&mut context, |input, runtime| {
            let input = input.expect("source bound InputHandler");
            input.BindToProxy(runtime, proxy.input_client.clone());
        });
        self.proxy = Some(proxy);
    }

    fn NonBlockingTouchActionAt(
        &mut self,
        context: CompositorInputContext<'_>,
        x: f64,
        y: f64,
    ) -> Option<TouchAction> {
        context.NonBlockingTouchActionAt(x, y)
    }

    fn Dispatch(
        &mut self,
        event: CompositorInput,
        context: CompositorInputContext<'_>,
    ) -> Result<CompositorInputResult, CompositorError> {
        let mut dispatch = InputDispatch {
            assembly: context.0,
            proxy: self.proxy.as_mut().expect("input attached before dispatch"),
            result: CompositorInputResult::default(),
        };
        dispatch.InputOnce(event, false)?;
        while dispatch.proxy.waiting_wheel_hit_test.is_none() {
            let Some((event, acknowledged)) = dispatch.proxy.deferred_wheel_inputs.pop_front()
            else {
                break;
            };
            dispatch.InputOnce(event, acknowledged)?;
        }
        Ok(dispatch.result)
    }

    fn Detach(&mut self) {
        self.proxy = None;
    }
}

struct InputDispatch<'a> {
    assembly: &'a mut EngineAssembly,
    proxy: &'a mut InputHandlerProxy,
    result: CompositorInputResult,
}

impl InputDispatch<'_> {
    // Deliver delegate effects before the next physical BeginFrame without
    // draining unrelated scheduler, tile or raster tasks in the callback.
    fn FlushLifecycle(&mut self) -> Result<(), CompositorError> {
        while let Some(effect) = self.assembly.lifecycle.Pop() {
            self.assembly.Lifecycle(effect)?;
        }
        if let Some(error) = self.assembly.core.failure.take() {
            return Err(error);
        }
        self.result.work_pending = true;
        Ok(())
    }

    fn WheelContinuationError(message: &str) -> CompositorError {
        CompositorError::Backend(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            message,
        ))
    }
    fn RetainWheelInput(&mut self, input: CompositorInput, stage: PendingWheelStage) -> u64 {
        self.proxy.next_wheel_request = self
            .proxy
            .next_wheel_request
            .checked_add(1)
            .expect("source wheel request identity exhausted");
        self.proxy.pending_wheel_inputs.insert(
            self.proxy.next_wheel_request,
            PendingWheelInput { input, stage },
        );
        self.proxy.next_wheel_request
    }
    fn InputOnce(
        &mut self,
        input: CompositorInput,
        acknowledged: bool,
    ) -> Result<(), CompositorError> {
        // InputHandlerProxy.cc:497-548 keeps the original event, then either
        // reinjects its source hit id/reasons or drops an invalid hit result.
        let (input, dom_acknowledged, main_thread_hit_test) = match input {
            CompositorInput::WheelDOMAcknowledgement {
                request,
                default_prevented,
            } => {
                let pending = self
                    .proxy
                    .pending_wheel_inputs
                    .remove(&request)
                    .ok_or_else(|| Self::WheelContinuationError("unknown wheel acknowledgement"))?;
                if !matches!(pending.stage, PendingWheelStage::DOMAcknowledgement) {
                    return Err(Self::WheelContinuationError(
                        "wheel acknowledgement stage mismatch",
                    ));
                }
                if default_prevented {
                    self.result
                        .effects
                        .push(CompositorInputEffect::WheelDisposition {
                            compositor_owned: false,
                        });
                    return Ok(());
                }
                (pending.input, true, None)
            }
            CompositorInput::ContinueWheelScroll {
                request,
                scroll_element_id,
            } => {
                let pending = self
                    .proxy
                    .pending_wheel_inputs
                    .remove(&request)
                    .ok_or_else(|| {
                        Self::WheelContinuationError("unknown wheel hit-test continuation")
                    })?;
                let PendingWheelStage::MainThreadHitTest(reasons) = pending.stage else {
                    return Err(Self::WheelContinuationError(
                        "wheel hit-test stage mismatch",
                    ));
                };
                if self.proxy.waiting_wheel_hit_test != Some(request) {
                    return Err(Self::WheelContinuationError(
                        "wheel hit-test identity mismatch",
                    ));
                }
                self.proxy.waiting_wheel_hit_test = None;
                let Some(id) = scroll_element_id else {
                    let effect = match pending.input {
                        CompositorInput::ScrollGesture(gesture) => {
                            CompositorInputEffect::GestureDisposition {
                                dispatch_id: gesture.dispatch_id,
                                handled: false,
                            }
                        }
                        _ => CompositorInputEffect::WheelDisposition {
                            compositor_owned: false,
                        },
                    };
                    self.result.effects.push(effect);
                    return Ok(());
                };
                (pending.input, true, Some((id, reasons)))
            }
            input => (input, acknowledged, None),
        };
        if matches!(
            input,
            CompositorInput::TouchContact { .. }
                | CompositorInput::ScrollGesture(_)
                | CompositorInput::PinchGesture { .. }
        ) {
            return self.GestureInput(input, main_thread_hit_test);
        }
        let mut input_trace = Span(CompositorPackage::Input, "Compositor.Input.Dispatch");
        input_trace.set(
            "kind",
            match &input {
                CompositorInput::TouchContact { .. }
                | CompositorInput::ScrollGesture(_)
                | CompositorInput::PinchGesture { .. } => {
                    unreachable!()
                }
                CompositorInput::Wheel { .. } => 0.0,
                CompositorInput::ScrollbarGesture { .. } => 4.0,
                CompositorInput::PinchBegin { .. } => 1.0,
                CompositorInput::PinchUpdate { .. } => 2.0,
                CompositorInput::PinchEnd { .. } => 3.0,
                CompositorInput::SetPageScaleFactorAndLimits { .. }
                | CompositorInput::WheelDOMAcknowledgement { .. }
                | CompositorInput::ContinueWheelScroll { .. }
                | CompositorInput::SetHaveScrollEventHandlers(_)
                | CompositorInput::SetEventListenerProperties { .. } => {
                    unreachable!("continuation unwrapped above")
                }
            },
        );
        use crate::cc::input::input_handler::ScrollThread;
        use crate::cc::input::scroll_state::ScrollState;
        use crate::cc::input::scroll_state_data::ScrollStateData;
        use crate::engine::ScrollPhase;
        use compositor_input::input_handler_types::ScrollInputType;
        use compositor_scheduler::TimeDelta;
        use layerize_commit::geometry::Point;
        let point = |p: layerize_commit::geometry::PointF| -> Result<Point, CompositorError> {
            if !p.x().is_finite() || !p.y().is_finite() {
                return Err(CompositorError::Backend(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "nonfinite input position",
                )));
            }
            Ok(Point::new(p.x().round() as i32, p.y().round() as i32))
        };
        let query = self
            .assembly
            .core
            .scheduler_queries
            .Enter(self.assembly.scheduler.IsReadyToActivate());
        let host = self
            .assembly
            .core
            .host
            .as_mut()
            .expect("resident Host")
            .BaseMutable();
        let mut context = HostImplContext {
            services: &mut self.assembly.core.services,
        };
        // InputHandlerProxy::HandleMouseWheel, cc:1132-1154: only the
        // canonical DOM acknowledgement admits the default gesture through a
        // blocking wheel region. Native hit-test/scroll policy remains in cc.
        if !dom_acknowledged && !self.proxy.wheel_events_async {
            if let CompositorInput::Wheel { position, .. } = input {
                let point = point(position)?;
                let blocked = host.WithInputHandler(&mut context, |input, runtime| {
                    input
                        .expect("source bound InputHandler")
                        .HasBlockingWheelEventHandlerAt(runtime, point)
                });
                if blocked {
                    drop(query);
                    let request =
                        self.RetainWheelInput(input, PendingWheelStage::DOMAcknowledgement);
                    self.result
                        .effects
                        .push(CompositorInputEffect::WheelRequiresDOMAcknowledgement { request });
                    return Ok(());
                }
            }
        }
        if self.proxy.waiting_wheel_hit_test.is_some()
            && matches!(input, CompositorInput::Wheel { .. })
        {
            self.proxy
                .deferred_wheel_inputs
                .push_back((input, dom_acknowledged));
            drop(query);
            self.result
                .effects
                .push(CompositorInputEffect::WheelDisposition {
                    compositor_owned: false,
                });
            return Ok(());
        }
        // MouseWheelEventQueue.cc:237-267 synthesizes GSB for the first
        // nonzero acknowledged wheel, including phase-less and cancelled-Began
        // streams. Native cc still selects the scrolling element.
        let begin_gesture = main_thread_hit_test.is_some()
            || matches!(input,
            CompositorInput::Wheel { unconstrained_delta, .. }
            if !self.proxy.wheel_gesture_in_progress && (unconstrained_delta.x() != 0. || unconstrained_delta.y() != 0.));
        if begin_gesture {
            self.proxy.scrollbar_gesture_active = false;
        }
        if matches!(input, CompositorInput::Wheel { phase: ScrollPhase::Begin, unconstrained_delta, .. }
            if unconstrained_delta.x() != 0. || unconstrained_delta.y() != 0.)
        {
            self.proxy.wheel_events_async = true;
        }
        let mut hit_test_reasons = None;
        let mut gesture_in_progress = self.proxy.wheel_gesture_in_progress;
        // A new wheel-generated GSB shares the proxy's single scroll latch
        // with host touchscreen/autoscroll gestures.
        let previous_scroll_gesture = if begin_gesture {
            self.proxy.active_scroll_gesture.take()
        } else {
            None
        };
        // A gesture phase boundary cannot overtake scroll updates that were
        // queued for the previous BeginImplFrame. InputHandlerProxy preserves
        // this ordering in its compositor event queue before dispatching the
        // next GestureScrollBegin/End. Flushing only at End lets a rapid new
        // finger gesture relatch first, so the previous gesture's queued
        // momentum is then applied to the new latch and visibly snaps the
        // page.
        if begin_gesture
            || matches!(
                input,
                CompositorInput::Wheel {
                    phase: ScrollPhase::Begin | ScrollPhase::End,
                    ..
                }
            )
        {
            let pending = self.proxy.input_client.TakeQueued();
            if !pending.is_empty() {
                host.WithInputHandler(&mut context, |input, runtime| {
                    let input = input.expect("source bound InputHandler");
                    for update in pending {
                        input.ScrollUpdateWithElasticOverscroll(
                            runtime,
                            ScrollState::new(update.data),
                            TimeDelta::default(),
                            update.event_timestamp,
                        );
                    }
                });
            }
        }
        if begin_gesture {
            self.proxy.input_client.BeginGesture();
        }
        if let CompositorInput::Wheel {
            position,
            delta,
            unconstrained_delta,
            granularity,
            is_inertial,
            event_timestamp,
            phase: ScrollPhase::Update,
            ..
        } = input
        {
            let compositor_owned = host.WithInputHandler(&mut context, |input, runtime| {
                input.is_some_and(|input| input.IsCurrentlyScrolling(runtime))
            });
            if compositor_owned {
                // ProxyImpl::RenewTreePriority (proxy_impl.cc:615-643)
                // owns the high-resolution requirement for scrolling.
                let position = point(position)?;
                if !delta.x().is_finite() || !delta.y().is_finite() {
                    return Err(CompositorError::Backend(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "nonfinite wheel delta",
                    )));
                }
                let mut data = ScrollStateData::default();
                data.position_x = position.x();
                data.position_y = position.y();
                data.delta_x = f64::from(delta.x());
                data.delta_y = f64::from(delta.y());
                data.delta_x_unconstrained = f64::from(unconstrained_delta.x());
                data.delta_y_unconstrained = f64::from(unconstrained_delta.y());
                data.is_in_inertial_phase = is_inertial;
                data.delta_granularity = granularity;
                data.from_user_input = true;
                let route = self
                    .proxy
                    .input_client
                    .RouteUpdate(data, event_timestamp, || context.Core().MonotonicTimeNow());
                if !matches!(
                    route,
                    crate::runtime::input_client::ScrollUpdateRoute::Dispatch(_)
                ) {
                    // Source: blink InputHandlerProxy::RouteToTypeSpecificHandler.
                    // The transition from an empty compositor event queue to a
                    // non-empty queue requests one BeginImplFrame through cc's
                    // resident InputHandler/LayerTreeHostImpl/Scheduler chain.
                    // The output bit below mirrors the current subscription to
                    // the embedder; it is not a substitute for this cc state.
                    if matches!(
                        route,
                        crate::runtime::input_client::ScrollUpdateRoute::EnqueueAndRequestAnimation
                    ) {
                        host.WithInputHandler(&mut context, |input, runtime| {
                            input
                                .expect("source bound InputHandler")
                                .SetNeedsAnimateInput(runtime)
                        });
                    }
                    drop(query);
                    // Source: cc/trees/proxy_impl.cc:469-471. The native
                    // InputHandler calls SetNeedsOneBeginImplFrame through
                    // LayerTreeHostImpl::SetNeedsAnimateInput, and ProxyImpl
                    // updates Scheduler synchronously on the impl sequence.
                    // Our delegate stores that callback while Host is
                    // borrowed, so deliver it before returning to the
                    // embedder. Otherwise the current physical BeginFrame can
                    // overtake the request and input advances every other
                    // display interval.
                    self.FlushLifecycle()?;
                    input_trace.set("compositor_owned", compositor_owned as u8 as f64);
                    input_trace.set("queued_for_begin_frame", 1.0);
                    self.result
                        .effects
                        .push(CompositorInputEffect::WheelDisposition { compositor_owned });
                    return Ok(());
                }
            }
        }
        let compositor_owned = match input {
            CompositorInput::TouchContact { .. }
            | CompositorInput::ScrollGesture(_)
            | CompositorInput::PinchGesture { .. } => {
                unreachable!()
            }
            CompositorInput::Wheel {
                position,
                delta,
                unconstrained_delta,
                granularity,
                is_inertial,
                phase_source,
                event_timestamp,
                phase,
            } => {
                let position = point(position)?;
                if !delta.x().is_finite() || !delta.y().is_finite() {
                    return Err(CompositorError::Backend(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "nonfinite wheel delta",
                    )));
                }
                Some(host.WithInputHandler(&mut context, |input, runtime| {
                    let input = input.expect("source bound InputHandler");
                    // Wheel disposition records which thread owns the
                    // gesture, not whether this particular update changed an
                    // offset. An impl-thread gesture remains compositor-owned
                    // when it reaches a scroll boundary; InputHandler reports
                    // that separately through did_scroll/unused_scroll_delta.
                    // Falling back to Blink for a zero-consumption update
                    // would apply the same wheel delta twice and make the two
                    // scroll ranges fight at the boundary.
                    // Source: content/renderer/input/input_handler_proxy.cc;
                    //         cc/input/input_handler.h:InputHandlerScrollResult.
                    let mut compositor_owned = input.IsCurrentlyScrolling(runtime);
                    if begin_gesture {
                        if let Some(previous) = previous_scroll_gesture {
                            input.RecordScrollEnd(runtime, previous);
                            input.ScrollEnd(runtime, true, None);
                        }
                        gesture_in_progress = true;
                        let mut data = ScrollStateData::default();
                        data.position_x = position.x();
                        data.position_y = position.y();
                        data.delta_x_hint = f64::from(delta.x());
                        data.delta_y_hint = f64::from(delta.y());
                        data.is_beginning = true;
                        data.is_in_inertial_phase = is_inertial;
                        data.delta_granularity = granularity;
                        data.from_user_input = true;
                        if let Some((id, reasons)) = main_thread_hit_test {
                            data.set_current_native_scrolling_element(id);
                            data.main_thread_hit_tested_reasons = reasons;
                        }
                        let mut state = ScrollState::new(data);
                        let status = input.ScrollBeginWithElasticOverscroll(
                            runtime,
                            &mut state,
                            ScrollInputType::kWheel,
                            phase_source == ScrollPhaseSource::Synthetic,
                        );
                        compositor_owned = status.thread == ScrollThread::kScrollOnImplThread
                            && status.main_thread_hit_test_reasons.empty();
                        if !status.main_thread_hit_test_reasons.empty() {
                            assert!(
                                main_thread_hit_test.is_none(),
                                "source reinjected hit test cannot request another hit test"
                            );
                            hit_test_reasons = Some(status.main_thread_hit_test_reasons);
                        }
                    }
                    if compositor_owned
                        && (phase == ScrollPhase::Update || delta.x() != 0. || delta.y() != 0.)
                    {
                        let mut data = ScrollStateData::default();
                        data.position_x = position.x();
                        data.position_y = position.y();
                        data.delta_x = f64::from(delta.x());
                        data.delta_y = f64::from(delta.y());
                        data.delta_x_unconstrained = f64::from(unconstrained_delta.x());
                        data.delta_y_unconstrained = f64::from(unconstrained_delta.y());
                        data.is_in_inertial_phase = is_inertial;
                        data.delta_granularity = granularity;
                        data.from_user_input = true;
                        let _result = input.ScrollUpdateWithElasticOverscroll(
                            runtime,
                            ScrollState::new(data),
                            TimeDelta::default(),
                            event_timestamp,
                        );
                    }
                    if phase == ScrollPhase::End && gesture_in_progress {
                        gesture_in_progress = false;
                        compositor_owned = input.IsCurrentlyScrolling(runtime);
                        input.ScrollEndWithElasticOverscroll(
                            runtime,
                            true,
                            None,
                            event_timestamp,
                            phase_source,
                        );
                    }
                    compositor_owned
                }))
            }
            CompositorInput::SetPageScaleFactorAndLimits { .. }
            | CompositorInput::WheelDOMAcknowledgement { .. }
            | CompositorInput::ContinueWheelScroll { .. }
            | CompositorInput::SetHaveScrollEventHandlers(_)
            | CompositorInput::SetEventListenerProperties { .. } => {
                unreachable!("continuation unwrapped above")
            }
            CompositorInput::ScrollbarGesture {
                scroll_element_id,
                delta,
                granularity,
                event_timestamp,
                phase,
            } => {
                if !delta.x().is_finite() || !delta.y().is_finite() {
                    return Err(CompositorError::Backend(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "nonfinite scrollbar gesture delta",
                    )));
                }
                let mut active = self.proxy.scrollbar_gesture_active;
                host.WithInputHandler(&mut context, |input, runtime| {
                    use crate::cc::input::input_handler::ScrollBeginThreadState as BeginState;
                    let input = input.expect("source bound InputHandler");
                    // InputHandlerProxy.cc:61-122,1176-1254. An injected
                    // scrollbar begin already has the main-thread hit target.
                    if phase == ScrollPhase::Begin {
                        if let Some(previous) = self.proxy.active_scroll_gesture.take() {
                            input.RecordScrollEnd(runtime, previous);
                            input.ScrollEnd(runtime, true, None);
                        }
                        if active || gesture_in_progress {
                            input.RecordScrollEnd(runtime, if active { ScrollInputType::kScrollbar } else { ScrollInputType::kWheel });
                            input.ScrollEnd(runtime, true, None);
                        }
                        let mut data = ScrollStateData::default();
                        data.is_scrollbar_interaction = true;
                        data.is_beginning = true;
                        data.delta_x_hint = -f64::from(delta.x());
                        data.delta_y_hint = -f64::from(delta.y());
                        data.delta_granularity = granularity;
                        data.set_current_native_scrolling_element(scroll_element_id);
                        data.main_thread_hit_tested_reasons.Put(compositor_input::input_types::MainThreadHitTestReason::kScrollbarScrolling);
                        let status = input.ScrollBeginWithElasticOverscroll(runtime, &mut ScrollState::new(data), ScrollInputType::kScrollbar, false);
                        assert!(status.main_thread_hit_test_reasons.empty(), "injected scrollbar has its source hit identity");
                        // Proxy.cc:1042-1082. kScrollbarScrolling means this
                        // source begin was hit-tested on main in all cases.
                        if status.thread != ScrollThread::kScrollIgnored {
                            let state = if status.main_thread_repaint_reasons.empty() {
                                BeginState::kScrollingOnCompositorBlockedOnMain
                            } else if status.raster_inducing {
                                BeginState::kRasterInducingScrollBlockedOnMain
                            } else { BeginState::kScrollingOnMain };
                            input.RecordScrollBegin(runtime, ScrollInputType::kScrollbar, state);
                        }
                        active = status.thread == ScrollThread::kScrollOnImplThread;
                        gesture_in_progress = false;
                    } else if active && phase == ScrollPhase::Update {
                        // Proxy.cc:1257-1346: cc owns granularity, target,
                        // snapping constraints and unused delta/overscroll.
                        let mut data = ScrollStateData::default();
                        data.is_scrollbar_interaction = true;
                        data.delta_x = -f64::from(delta.x());
                        data.delta_y = -f64::from(delta.y());
                        data.delta_x_unconstrained = data.delta_x;
                        data.delta_y_unconstrained = data.delta_y;
                        data.delta_granularity = granularity;
                        let result = input.ScrollUpdateWithElasticOverscroll(runtime, ScrollState::new(data), TimeDelta::default(), event_timestamp);
                        if result.hit_snap_constraint { input.ScrollEnd(runtime, true, None); active = false; }
                    } else if phase == ScrollPhase::End {
                        if active {
                            input.RecordScrollEnd(runtime, ScrollInputType::kScrollbar);
                            input.ScrollEndWithElasticOverscroll(
                                runtime, true, None, event_timestamp, ScrollPhaseSource::Platform,
                            );
                        }
                        active = false;
                    }
                });
                self.proxy.scrollbar_gesture_active = active;
                None
            }
            CompositorInput::PinchBegin { anchor } => {
                let anchor = point(anchor)?;
                host.WithInputHandler(&mut context, |input, runtime| {
                    input.expect("source bound InputHandler").PinchGestureBegin(
                        runtime,
                        anchor,
                        ScrollInputType::kTouchscreen,
                    )
                });
                None
            }
            CompositorInput::PinchUpdate { anchor, scale } => {
                let anchor = point(anchor)?;
                if !scale.is_finite() || scale <= 0. {
                    return Err(CompositorError::Backend(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "invalid pinch scale",
                    )));
                }
                host.WithInputHandler(&mut context, |input, runtime| {
                    input
                        .expect("source bound InputHandler")
                        .PinchGestureUpdate(runtime, scale, anchor)
                });
                None
            }
            CompositorInput::PinchEnd { anchor } => {
                let anchor = point(anchor)?;
                host.WithInputHandler(&mut context, |input, runtime| {
                    input
                        .expect("source bound InputHandler")
                        .PinchGestureEnd(runtime, anchor)
                });
                None
            }
        };
        if matches!(
            input,
            CompositorInput::Wheel {
                phase: ScrollPhase::End,
                ..
            }
        ) {
            self.proxy.wheel_events_async = false;
        }
        self.proxy.wheel_gesture_in_progress = gesture_in_progress;
        if let Some(compositor_owned) = compositor_owned {
            input_trace.set("compositor_owned", compositor_owned as u8 as f64);
            self.result
                .effects
                .push(CompositorInputEffect::WheelDisposition { compositor_owned });
        }
        drop(query);
        if let Some(reasons) = hit_test_reasons {
            let CompositorInput::Wheel { position, .. } = input else {
                unreachable!()
            };
            let request =
                self.RetainWheelInput(input, PendingWheelStage::MainThreadHitTest(reasons));
            self.proxy.waiting_wheel_hit_test = Some(request);
            self.result
                .effects
                .push(CompositorInputEffect::WheelRequiresMainThreadHitTest { request, position });
        }
        // LayerTreeHostImpl delegate calls stay on Chromium's impl sequence.
        // In particular, ProxyImpl::SetNeedsRedrawOnImplThread immediately
        // updates Scheduler before the next BeginFrame.  Our delegate endpoint
        // records those calls while Host is borrowed, so release that borrow
        // and deliver the recorded lifecycle calls now.  Leaving them for
        // Poll() lets a physical BeginFrame overtake SetNeedsRedraw and adds a
        // full display interval to the first scroll frame.
        //
        // Do not Poll here: scheduler actions, raster work, and draw remain
        // owned by the normal impl turn / physical BeginFrame.
        self.FlushLifecycle()
    }
}
