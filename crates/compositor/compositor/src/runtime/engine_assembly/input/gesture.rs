//! Source: blink/platform/widget/input/input_handler_proxy.cc:61-120,
//! 883-925,1176-1410. The proxy owns sequence disposition; cc owns scrolling.
use super::*;
use crate::cc::input::input_handler::ScrollBeginThreadState;
use crate::cc::input::input_handler::ScrollThread;
use crate::cc::input::input_handler::ScrollVector;
use crate::cc::input::scroll_state::ScrollState;
use crate::cc::input::scroll_state_data::ScrollStateData;
use crate::engine::ScrollPhase;
use crate::runtime::input_client::ScrollUpdateRoute;
use compositor_input::input_handler_types::ScrollInputType;
use compositor_input::input_types::ElementId;
use compositor_input::input_types::MainThreadHitTestReasons;
use compositor_scheduler::TimeDelta;
use layerize_commit::geometry::Point;

impl InputDispatch<'_> {
    pub(super) fn GestureInput(
        &mut self,
        event: CompositorInput,
        hit_test: Option<(ElementId, MainThreadHitTestReasons)>,
    ) -> Result<(), CompositorError> {
        if self.proxy.waiting_wheel_hit_test.is_some() {
            self.proxy.deferred_wheel_inputs.push_back((event, true));
            // InputHandlerProxy retains the original callback until the
            // pending main-thread hit test and this deferred dispatch finish.
            return Ok(());
        }
        let dispatch_id = match event {
            CompositorInput::ScrollGesture(gesture) => Some(gesture.dispatch_id),
            CompositorInput::PinchGesture { dispatch_id, .. } => Some(dispatch_id),
            CompositorInput::TouchContact { .. } => None,
            _ => unreachable!(),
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
        host.WithInputHandler(&mut context, |handler, runtime| {
            let is_fling = matches!(event, CompositorInput::ScrollGesture(gesture) if gesture.is_inertial && gesture.phase != ScrollPhase::Begin);
            handler.expect("source bound InputHandler").NotifyInputEvent(runtime, is_fling);
        });
        let mut hit_reasons = None;
        let mut transferred = false;
        let mut target_changed = false;
        let mut active = self.proxy.active_scroll_gesture;
        let mut pinch = self.proxy.gesture_pinch_in_progress;
        let boundary = matches!(event, CompositorInput::ScrollGesture(gesture) if
            gesture.phase != ScrollPhase::Update
                || (gesture.fling_step.is_some() && self.proxy.input_client.HasQueuedInput()))
            || matches!(
                event,
                CompositorInput::TouchContact {
                    widget_scale: Some(_),
                    ..
                }
            ) && self.proxy.input_client.HasQueuedInput()
            || matches!(event, CompositorInput::PinchGesture { .. });
        // A phase boundary cannot overtake BeginImplFrame-aligned updates.
        if boundary {
            let pending = self.proxy.input_client.TakeQueued();
            host.WithInputHandler(&mut context, |handler, runtime| {
                let handler = handler.expect("source bound InputHandler");
                for update in pending {
                    handler.ScrollUpdateWithElasticOverscroll(
                        runtime,
                        ScrollState::new(update.data),
                        TimeDelta::default(),
                        update.event_timestamp,
                    );
                }
            });
        }
        let handled = match event {
            CompositorInput::TouchContact {
                down,
                time,
                widget_scale,
            } => {
                // Raw touch ACKs stay with the touch router. An edge contact
                // must follow any earlier gesture awaiting a main hit test.
                let (caught, end) = host.WithInputHandler(&mut context, |handler, runtime| {
                    let handler = handler.expect("source bound InputHandler");
                    let end = widget_scale
                        .filter(|s| !down && s.is_finite() && *s > 0.)
                        .and_then(|scale| handler.HostPanEnd(runtime, scale));
                    (handler.TouchContact(runtime, down, time, widget_scale), end)
                });
                if let Some(end) = end {
                    self.result
                        .effects
                        .push(CompositorInputEffect::TouchPanEnded(end));
                }
                if caught {
                    self.result
                        .effects
                        .push(CompositorInputEffect::TouchReturnInterrupted { time });
                }
                true
            }
            CompositorInput::ScrollGesture(mut gesture) => {
                if !gesture.position.x().is_finite()
                    || !gesture.position.y().is_finite()
                    || !gesture.delta.x().is_finite()
                    || !gesture.delta.y().is_finite()
                    || !gesture.unconstrained_delta.x().is_finite()
                    || !gesture.unconstrained_delta.y().is_finite()
                {
                    return Err(Self::WheelContinuationError("nonfinite gesture value"));
                }
                if let Some((id, reasons)) = hit_test {
                    gesture.scroll_element_id = id;
                    gesture.main_thread_hit_tested_reasons = reasons;
                }
                let mut data = ScrollStateData::default();
                data.is_direct_manipulation = gesture.input_type == ScrollInputType::kTouchscreen;
                data.is_scrollbar_interaction = gesture.input_type == ScrollInputType::kScrollbar;
                data.is_in_inertial_phase = gesture.is_inertial;
                data.delta_granularity = gesture.granularity;
                if gesture.phase == ScrollPhase::Begin {
                    data.position_x = gesture.position.x() as i32;
                    data.position_y = gesture.position.y() as i32;
                    data.delta_x_hint = -f64::from(gesture.delta.x());
                    data.delta_y_hint = -f64::from(gesture.delta.y());
                    data.is_beginning = true;
                    data.set_current_native_scrolling_element(gesture.scroll_element_id);
                    data.main_thread_hit_tested_reasons = gesture.main_thread_hit_tested_reasons;
                    self.proxy
                        .input_client
                        .BeginGestureForInput(gesture.input_type);
                    host.WithInputHandler(&mut context, |handler, runtime| {
                        let handler = handler.expect("source bound InputHandler");
                        if let Some(previous) = active.take() {
                            handler.RecordScrollEnd(runtime, previous);
                            handler.ScrollEnd(runtime, true, None);
                        } else if self.proxy.wheel_gesture_in_progress
                            || self.proxy.scrollbar_gesture_active
                        {
                            handler.RecordScrollEnd(
                                runtime,
                                if self.proxy.scrollbar_gesture_active {
                                    ScrollInputType::kScrollbar
                                } else {
                                    ScrollInputType::kWheel
                                },
                            );
                            handler.ScrollEnd(runtime, true, None);
                        }
                        let mut state = ScrollState::new(data);
                        let status = if gesture.target_viewport {
                            handler.RootScrollBegin(runtime, &mut state, gesture.input_type)
                        } else {
                            handler.ScrollBeginWithElasticOverscroll(
                                runtime,
                                &mut state,
                                gesture.input_type,
                                gesture.synthetic,
                            )
                        };
                        if !status.main_thread_hit_test_reasons.empty() {
                            assert!(
                                hit_test.is_none(),
                                "reinjected begin cannot request another hit test"
                            );
                            hit_reasons = Some(status.main_thread_hit_test_reasons);
                            return false;
                        }
                        if gesture.input_type == ScrollInputType::kTouchscreen {
                            target_changed = handler.ConfigureHostPan(
                                runtime,
                                gesture.host_pan.then_some(gesture.widget_scale),
                            );
                        }
                        if status.thread != ScrollThread::kScrollIgnored {
                            let blocked = !gesture.main_thread_hit_tested_reasons.empty();
                            let state = if status.main_thread_repaint_reasons.empty() {
                                if blocked {
                                    ScrollBeginThreadState::kScrollingOnCompositorBlockedOnMain
                                } else {
                                    ScrollBeginThreadState::kScrollingOnCompositor
                                }
                            } else if status.raster_inducing {
                                if blocked {
                                    ScrollBeginThreadState::kRasterInducingScrollBlockedOnMain
                                } else {
                                    ScrollBeginThreadState::kRasterInducingScroll
                                }
                            } else {
                                ScrollBeginThreadState::kScrollingOnMain
                            };
                            handler.RecordScrollBegin(runtime, gesture.input_type, state);
                        }
                        if status.thread == ScrollThread::kScrollOnImplThread {
                            active = Some(gesture.input_type);
                            !status.viewport_cannot_scroll
                        } else {
                            false
                        }
                    })
                } else if gesture.phase == ScrollPhase::Update
                    && (active == Some(gesture.input_type) || pinch)
                {
                    data.delta_x = -f64::from(gesture.delta.x());
                    data.delta_y = -f64::from(gesture.delta.y());
                    data.delta_x_unconstrained = -f64::from(gesture.unconstrained_delta.x());
                    data.delta_y_unconstrained = -f64::from(gesture.unconstrained_delta.y());
                    // The fling controller has already integrated this frame.
                    // Never coalesce its interval with a pending finger sample
                    // or run it through the drag predictor a second time.
                    let route = if gesture.fling_step.is_some() {
                        ScrollUpdateRoute::Dispatch(
                            compositor_input::input_handler::QueuedScrollUpdate {
                                data,
                                event_timestamp: gesture.event_timestamp,
                            },
                        )
                    } else if gesture.host_pan {
                        // Several touch deliveries can precede a single host
                        // pulse. An old impl deadline must not draw a prefix
                        // of that batch. Flush before contact changes above.
                        self.proxy.input_client.QueueHostPan(
                            compositor_input::input_handler::QueuedScrollUpdate {
                                data,
                                event_timestamp: gesture.event_timestamp,
                            },
                        )
                    } else {
                        self.proxy
                            .input_client
                            .RouteUpdate(data, gesture.event_timestamp, || {
                                context.services.MonotonicTimeNow()
                            })
                    };
                    match route {
                        ScrollUpdateRoute::Enqueue => true,
                        ScrollUpdateRoute::EnqueueAndRequestAnimation => {
                            host.WithInputHandler(&mut context, |handler, runtime| {
                                handler
                                    .expect("source bound InputHandler")
                                    .SetNeedsAnimateInput(runtime)
                            });
                            true
                        }
                        ScrollUpdateRoute::Dispatch(update) => {
                            host.WithInputHandler(&mut context, |handler, runtime| {
                                let handler = handler.expect("source bound InputHandler");
                                let (result, transfer) = handler.ScrollUpdateWithFlingStep(
                                    runtime,
                                    ScrollState::new(update.data),
                                    TimeDelta::default(),
                                    update.event_timestamp,
                                    gesture.fling_step,
                                );
                                transferred = transfer;
                                if result.hit_snap_constraint {
                                    handler.ScrollEnd(runtime, true, None);
                                    active = None;
                                }
                                result.did_scroll
                            })
                        }
                    }
                } else if gesture.phase == ScrollPhase::End && active == Some(gesture.input_type) {
                    host.WithInputHandler(&mut context, |handler, runtime| {
                        let handler = handler.expect("source bound InputHandler");
                        handler.RecordScrollEnd(runtime, gesture.input_type);
                        handler.ScrollEndWithElasticOverscroll(
                            runtime,
                            true,
                            Some(ScrollVector {
                                scroll_delta: layerize_commit::geometry::Vector2dF::new(
                                    -gesture.delta.x(),
                                    -gesture.delta.y(),
                                ),
                                granularity: gesture.granularity,
                            }),
                            gesture.event_timestamp,
                            if gesture.synthetic {
                                ScrollPhaseSource::Synthetic
                            } else {
                                ScrollPhaseSource::Platform
                            },
                        );
                    });
                    active = None;
                    true
                } else {
                    false
                }
            }
            CompositorInput::PinchGesture {
                dispatch_id: _,
                anchor,
                scale,
                input_type,
                phase,
            } => {
                if !anchor.x().is_finite()
                    || !anchor.y().is_finite()
                    || !scale.is_finite()
                    || scale <= 0.
                {
                    return Err(Self::WheelContinuationError("invalid pinch value"));
                }
                let point = Point::new(anchor.x().floor() as i32, anchor.y().floor() as i32);
                host.WithInputHandler(&mut context, |handler, runtime| {
                    let handler = handler.expect("source bound InputHandler");
                    match phase {
                        ScrollPhase::Begin if !pinch => {
                            handler.PinchGestureBegin(runtime, point, input_type);
                            pinch = true;
                            true
                        }
                        ScrollPhase::Update if pinch => {
                            handler.PinchGestureUpdate(runtime, scale, point);
                            true
                        }
                        ScrollPhase::End if pinch => {
                            handler.PinchGestureEnd(runtime, point);
                            pinch = false;
                            true
                        }
                        _ => false,
                    }
                })
            }
            _ => unreachable!(),
        };
        self.proxy.active_scroll_gesture = active;
        self.proxy.gesture_pinch_in_progress = pinch;
        if matches!(event, CompositorInput::ScrollGesture(gesture) if gesture.phase == ScrollPhase::Begin)
        {
            self.proxy.wheel_gesture_in_progress = false;
            self.proxy.scrollbar_gesture_active = false;
        }
        drop(query);
        if let Some(reasons) = hit_reasons {
            let CompositorInput::ScrollGesture(gesture) = event else {
                unreachable!()
            };
            let request =
                self.RetainWheelInput(event, PendingWheelStage::MainThreadHitTest(reasons));
            self.proxy.waiting_wheel_hit_test = Some(request);
            self.result
                .effects
                .push(CompositorInputEffect::WheelRequiresMainThreadHitTest {
                    request,
                    position: gesture.position,
                });
        } else if let Some(dispatch_id) = dispatch_id {
            self.result
                .effects
                .push(CompositorInputEffect::GestureDisposition {
                    dispatch_id,
                    handled,
                });
            if target_changed {
                self.result
                    .effects
                    .push(CompositorInputEffect::TouchTargetChanged);
            }
            if transferred {
                self.result
                    .effects
                    .push(CompositorInputEffect::TouchFlingTransferred { dispatch_id });
            }
        }
        self.FlushLifecycle()
    }
}
