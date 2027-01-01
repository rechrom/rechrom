//! MouseWheelPhaseHandler (content/browser/renderer_host/input) and the
//! rails filter run on the receiving sequence, shared by native and replay input.
use interaction::input_events::*;
use std::time::{Duration, Instant};

use platform::host::wheel::WheelSample;

#[derive(Default)]
pub struct MouseWheelPhaseHandler {
    wheel_gesture_timeout: Option<Duration>,
    pending_wheel_end: Option<(Instant, WheelEvent)>,
    explicit_wheel_phase_active: bool,
    phase_less_wheel_active: bool,
    phase_less_wheel_origin: Offset,
    phase_less_wheel_modifiers: EventModifiers,
    wheel_rails_delta: Offset,
}

impl MouseWheelPhaseHandler {
    pub fn new(scroll: platform::ScrollPreferences) -> Self {
        Self {
            wheel_gesture_timeout: scroll.wheel_gesture_timeout,
            ..Self::default()
        }
    }

    // MouseWheelPhaseHandler::max_time_between_phase_ended_and_momentum_phase_began.
    pub fn pending_wheel_end_deadline(&self) -> Option<Instant> {
        self.pending_wheel_end
            .as_ref()
            .map(|(deadline, _)| *deadline)
    }
    pub fn take_due_wheel_end(&mut self, now: Instant) -> Option<InputEvent> {
        if self
            .pending_wheel_end_deadline()
            .is_some_and(|deadline| now >= deadline)
        {
            self.take_pending_wheel_end_at(now)
        } else {
            None
        }
    }
    fn take_pending_wheel_end(&mut self) -> Option<InputEvent> {
        self.take_pending_wheel_end_at(Instant::now())
    }
    fn take_pending_wheel_end_at(&mut self, timestamp: Instant) -> Option<InputEvent> {
        self.pending_wheel_end.take().map(|(_, mut wheel)| {
            self.phase_less_wheel_active = false;
            // This end is synthesized when the phase-handler deadline fires,
            // so its event time is the firing time rather than the original
            // finger-up sample that armed the timer.
            wheel.timestamp = Some(timestamp);
            wheel.native = None;
            InputEvent::Wheel(wheel)
        })
    }
    pub fn focus_lost(&mut self) -> Option<InputEvent> {
        self.explicit_wheel_phase_active = false;
        self.phase_less_wheel_active = false;
        self.take_pending_wheel_end()
    }

    pub fn accept_wheel_sample(&mut self, sample: WheelSample, now: Instant) -> Vec<InputEvent> {
        let mut result = Vec::new();
        if let Some(end) = self.take_due_wheel_end(now) {
            result.push(end);
        }
        let WheelSample {
            delta,
            precise,
            phase,
            native,
            position,
            modifiers,
            scale,
            observed_at,
        } = sample;
        let has_platform_phase = native
            .as_ref()
            .is_some_and(|event| event.phase != 0 || event.momentum_phase != 0);
        let (delta, delta_units) = if precise {
            (
                Offset {
                    x: -delta.x / scale,
                    y: -delta.y / scale,
                },
                ScrollGranularity::kScrollByPrecisePixel,
            )
        } else {
            (
                Offset {
                    x: -delta.x * 40.0,
                    y: -delta.y * 40.0,
                },
                ScrollGranularity::kScrollByPixel,
            )
        };
        let mut wheel = WheelEvent {
            delta_units,
            phase,
            native,
            timestamp: Some(observed_at),
            position,
            delta,
            modifiers,
            ..Default::default()
        };
        let gesture_timeout = self.wheel_gesture_timeout.filter(|_| phase == WheelPhase::kNone);
        if !has_platform_phase || gesture_timeout.is_some() {
            match phase {
                WheelPhase::kBegan => {
                    if let Some(end) = self.take_pending_wheel_end() {
                        result.push(end);
                    }
                    self.explicit_wheel_phase_active = true;
                    self.phase_less_wheel_active = false;
                }
                WheelPhase::kChanged if self.explicit_wheel_phase_active => {}
                WheelPhase::kChanged | WheelPhase::kNone => {
                    // content/browser/renderer_host/input/mouse_wheel_phase_handler.cc:
                    // 68-108. Both streams use the same latch and end timer.
                    let outside_slop = self.phase_less_wheel_active
                        && ((position.x - self.phase_less_wheel_origin.x).powi(2)
                            + (position.y - self.phase_less_wheel_origin.y).powi(2)
                            >= 100.0);
                    let modifiers_changed = self.phase_less_wheel_active
                        && modifiers != self.phase_less_wheel_modifiers;
                    // A fresh gesture can interrupt the previous inertial tail
                    // before the idle deadline. Release its latch first.
                    let interrupted_momentum = gesture_timeout.is_some()
                        && native.is_none()
                        && self.pending_wheel_end.as_ref().is_some_and(|(_, end)| {
                            end.native.is_some_and(|event| event.momentum_phase != 0)
                        });
                    if outside_slop || modifiers_changed || interrupted_momentum {
                        if let Some(end) = self.take_pending_wheel_end() {
                            result.push(end);
                        }
                    }
                    if self.phase_less_wheel_active {
                        wheel.phase = WheelPhase::kChanged;
                    } else {
                        wheel.phase = WheelPhase::kBegan;
                        self.phase_less_wheel_active = true;
                        self.phase_less_wheel_origin = position;
                        self.phase_less_wheel_modifiers = modifiers;
                    }
                    // Hosts delivering gesture deltas without phases use the
                    // touchpad Began/Changed path with the normalized pixels
                    // above. Ordinary wheel latches remain synthetic and are
                    // ignored by elastic_overscroll_controller.cc:149-183.
                    let timeout = if let Some(timeout) = gesture_timeout {
                        wheel.delta_units = ScrollGranularity::kScrollByPrecisePixel;
                        timeout
                    } else {
                        wheel.has_synthetic_phase = true;
                        Duration::from_millis(500)
                    };
                    let mut end = wheel.clone();
                    end.delta = Offset::default();
                    end.phase = WheelPhase::kEnded;
                    self.pending_wheel_end = Some((now + timeout, end));
                    // An inertial sample in a host gesture is already filtered
                    // and shares this timer. It has no independent native phase.
                    if gesture_timeout.is_some() {
                        result.push(InputEvent::Wheel(wheel));
                        return result;
                    }
                }
                WheelPhase::kEnded | WheelPhase::kCancelled => {
                    self.explicit_wheel_phase_active = false;
                    self.phase_less_wheel_active = false;
                    self.pending_wheel_end = None;
                }
            }
        } else {
            self.explicit_wheel_phase_active = false;
            self.phase_less_wheel_active = false;
        }
        wheel.rails_mode = self.update_wheel_rails_mode(&wheel);
        if let Some(metadata) = native {
            // RenderWidgetHostViewMac's MouseWheelPhaseHandler waits 100 ms
            // before ending a finger gesture so OS momentum can continue the
            // same latch. The original Ended delta is never dispatched.
            if metadata.phase == 8 {
                wheel.delta = Offset::default();
                wheel.phase = WheelPhase::kEnded;
                wheel.native = None;
                self.pending_wheel_end = Some((now + Duration::from_millis(100), wheel));
                return result;
            }
            if metadata.phase == 1 {
                if let Some(end) = self.take_pending_wheel_end() {
                    result.push(end);
                }
            } else if metadata.momentum_phase == 1 && self.pending_wheel_end.take().is_some() {
                wheel.phase = WheelPhase::kChanged;
            }
            if metadata.phase & 16 != 0 || metadata.momentum_phase & 16 != 0 {
                wheel.phase = WheelPhase::kCancelled;
            }
        }
        if wheel.phase == WheelPhase::kCancelled {
            self.pending_wheel_end = None;
        }
        result.push(InputEvent::Wheel(wheel));
        result
    }
    fn update_wheel_rails_mode(&mut self, wheel: &WheelEvent) -> WheelRailsMode {
        let Some(native) = wheel.native else {
            return WheelRailsMode::kFree;
        };
        if native.phase == 0 && native.momentum_phase == 0 {
            return WheelRailsMode::kFree;
        }
        if native.phase == 1 {
            self.wheel_rails_delta = Offset::default();
        }
        if wheel.delta.x == 0.0 && wheel.delta.y == 0.0 {
            return WheelRailsMode::kFree;
        }
        self.wheel_rails_delta.x = self.wheel_rails_delta.x * 0.8 + wheel.delta.x.abs();
        self.wheel_rails_delta.y = self.wheel_rails_delta.y * 0.8 + wheel.delta.y.abs();
        let maximum = self.wheel_rails_delta.x.max(self.wheel_rails_delta.y);
        let minimum = self.wheel_rails_delta.x.min(self.wheel_rails_delta.y);
        if minimum * 2.0 > maximum {
            WheelRailsMode::kFree
        } else if self.wheel_rails_delta.y >= self.wheel_rails_delta.x {
            WheelRailsMode::kVertical
        } else {
            WheelRailsMode::kHorizontal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_loss_ends_the_old_latch_once_and_restarts_the_next_one() {
        let now = Instant::now();
        let sample = WheelSample {
            delta: Offset { x: 0., y: -12. },
            precise: true,
            phase: WheelPhase::kChanged,
            native: None,
            position: Offset::default(),
            modifiers: EventModifiers::default(),
            scale: 2.,
            observed_at: now,
        };
        let mut handler = MouseWheelPhaseHandler::default();
        for _ in 0..2 {
            assert!(
                matches!(handler.accept_wheel_sample(sample.clone(), now).as_slice(),
                [InputEvent::Wheel(event)] if event.phase == WheelPhase::kBegan && event.delta.y == 6.)
            );
            assert!(
                matches!(handler.focus_lost(), Some(InputEvent::Wheel(event))
                if event.phase == WheelPhase::kEnded && event.delta == Offset::default())
            );
            assert!(handler.focus_lost().is_none());
            assert!(handler.pending_wheel_end_deadline().is_none());
        }
    }

    fn sample(
        phase: WheelPhase,
        delta: f64,
        native: WheelMetadata,
        observed_at: Instant,
    ) -> WheelSample {
        WheelSample {
            delta: Offset { x: 0., y: delta },
            precise: true,
            phase,
            native: Some(native),
            position: Offset::default(),
            modifiers: EventModifiers::default(),
            scale: 2.,
            observed_at,
        }
    }

    #[test]
    fn repeated_wheel_motion_coalesces_and_ends_once() {
        let now = Instant::now();
        let mut state = MouseWheelPhaseHandler::default();
        let mut queue = FrameAlignedInputQueue::new(
            std::sync::Arc::new(HostEventClock), Default::default(), None,
        );
        for _ in 0..2 {
            let motion = sample(
                WheelPhase::kChanged,
                -8.,
                WheelMetadata {
                    phase: 0,
                    momentum_phase: 0,
                    timestamp_seconds: 1.,
                },
                now,
            );
            for input in state.accept_wheel_sample(motion, now) {
                queue.Push(input, now, 1);
            }
        }
        let mut dispatched = Vec::new();
        queue.Dispatch(|entry| {
            dispatched.push(entry);
            false
        });
        let mut dispatched = dispatched.into_iter();
        // Blink's WebMouseWheelEvent::Coalesce merges a synthetic Began with
        // the following Changed, keeps Began and sums the deltas
        // (web_mouse_wheel_event.cc), so both 4 DIP samples dispatch as one.
        let begin = dispatched.next().unwrap();
        assert!(
            matches!(&begin.input, InputEvent::Wheel(event)
                if event.phase == WheelPhase::kBegan && event.delta.y == 8.0),
            "{:?}",
            begin.input
        );
        assert_eq!(begin.samples, 2);
        assert!(dispatched.next().is_none());
        assert!(queue.IsEmpty());
        let deadline = state.pending_wheel_end_deadline().unwrap();
        assert!(
            matches!(state.take_due_wheel_end(deadline), Some(InputEvent::Wheel(event))
            if event.phase == WheelPhase::kEnded && event.delta == Offset::default())
        );
    }

    #[test]
    fn finger_end_waits_for_momentum_and_never_reapplies_its_delta() {
        let now = Instant::now();
        let mut state = MouseWheelPhaseHandler::default();
        let event = |phase, momentum_phase, timestamp_seconds| {
            let gesture = if phase == 8 {
                WheelPhase::kEnded
            } else if momentum_phase == 1 || phase == 1 {
                WheelPhase::kBegan
            } else {
                WheelPhase::kChanged
            };
            sample(
                gesture,
                318.,
                WheelMetadata {
                    phase,
                    momentum_phase,
                    timestamp_seconds,
                },
                now,
            )
        };
        // Observed native transition: the same 159 CSS px appears in both
        // finger Ended and momentum Began, sharing the timestamp.
        assert!(state
            .accept_wheel_sample(event(8, 0, 123.0), now)
            .is_empty());
        let deadline = state.pending_wheel_end_deadline().unwrap();
        assert!(state
            .take_due_wheel_end(deadline - Duration::from_millis(1))
            .is_none());
        let commands = state.accept_wheel_sample(event(0, 1, 123.0), now);
        assert!(state.pending_wheel_end_deadline().is_none());
        assert!(matches!(commands.as_slice(), [InputEvent::Wheel(w)]
            if w.phase == WheelPhase::kChanged && w.delta.y == -159.0
                && w.native.is_some_and(|m| m.phase == 0 && m.momentum_phase == 1)));
        let continuation = &commands[0];
        assert!(interaction::input_events::FrameAlignedInputQueue::IsFrameAligned(continuation));

        // Without momentum, the real deadline emits one zero-delta end.
        assert!(state
            .accept_wheel_sample(event(8, 0, 124.0), now)
            .is_empty());
        let deadline = state.pending_wheel_end_deadline().unwrap();
        assert!(
            matches!(state.take_due_wheel_end(deadline), Some(InputEvent::Wheel(w))
            if w.phase == WheelPhase::kEnded && w.delta == Offset::default())
        );
        assert!(state.take_due_wheel_end(deadline).is_none());
        // After the gesture actually ended, a standalone momentum start still
        // establishes a new scroll instead of pretending a sequence exists.
        let commands = state.accept_wheel_sample(event(0, 1, 124.2), now);
        assert!(matches!(commands.as_slice(), [InputEvent::Wheel(w)]
            if w.phase == WheelPhase::kBegan));

        // A new finger gesture first dispatches a pending zero-delta end.
        assert!(state
            .accept_wheel_sample(event(8, 0, 125.0), now)
            .is_empty());
        let commands = state.accept_wheel_sample(event(1, 0, 126.0), now);
        assert!(
            matches!(commands.as_slice(), [InputEvent::Wheel(end), InputEvent::Wheel(begin)]
            if end.phase == WheelPhase::kEnded && end.delta == Offset::default()
                && begin.phase == WheelPhase::kBegan)
        );
        let commands = state.accept_wheel_sample(event(16, 0, 127.0), now);
        assert!(matches!(commands.as_slice(), [InputEvent::Wheel(w)]
            if w.phase == WheelPhase::kCancelled && w.delta.y == -159.0));

        let wheel = |phase, momentum_phase, timestamp_seconds| WheelEvent {
            phase: WheelPhase::kChanged,
            native: Some(WheelMetadata {
                timestamp_seconds,
                phase,
                momentum_phase,
            }),
            ..Default::default()
        };
        assert!(wheel(4, 0, 1.0).CanCoalesce(&wheel(4, 0, 2.0)));
        assert!(!wheel(4, 0, 1.0).CanCoalesce(&wheel(0, 4, 2.0)));
    }
}
