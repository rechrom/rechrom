//! RenderWidgetHostViewIOS::OnTouchEvent (render_widget_host_view_ios.mm:
//! 617-649) and render_widget_host_view_ios_uiview.mm:239-287.
//! Forward one changed contact at a time. The frame-aligned input queue owns
//! FilteredGestureProvider, touch ACKs, touch-action and fling generation.
use super::{Event, Scene};
use platform::host::window::{input_events::*, KeyboardInput};
use platform::host::SceneClock;
use std::{
    ffi::{c_char, CStr},
    time::Instant,
};

#[repr(C)]
struct Delivery {
    time: f64,
    maximum_fps: f64,
}

#[derive(Default)]
pub(super) struct Contacts {
    live: Vec<(usize, TouchPoint)>,
    sequence: u32,
    start_id: u32,
}
#[repr(C)]
struct Sample {
    identity: usize,
    x: f64,
    y: f64,
    timestamp: f64,
    pressure: f32,
    radius: f32,
    phase: u8,
    pencil: bool,
}
impl Contacts {
    fn active_start_id(&self) -> u32 {
        if self.live.is_empty() { 0 } else { self.start_id }
    }

    fn packet(&mut self, kind: TouchEventType, time: Instant) -> TouchEvent {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        if kind == TouchEventType::kStart && self.live.len() == 1 {
            self.start_id = self.sequence;
        }
        let points = self.live.iter().map(|(_, point)| point.clone()).collect();
        TouchEvent {
            points,
            timestamp: Some(time),
            r#type: kind,
            touch_start_or_first_touch_move: kind == TouchEventType::kStart,
            unique_touch_event_id: self.sequence,
            ..Default::default()
        }
    }

    fn update(
        &mut self,
        clock: &SceneClock,
        batch: &[Sample],
        delivery: Option<&Delivery>,
        now: f64,
    ) -> Option<TouchEvent> {
        let (sample, history) = batch.split_last()?;
        let pos = self
            .live
            .iter()
            .position(|(identity, _)| *identity == sample.identity);
        let (kind, state, index) = match (sample.phase, pos) {
            (0, None) => {
                let id = (0..16).find(|id| self.live.iter().all(|(_, p)| p.pointer_id != *id))?;
                self.live.push((
                    sample.identity,
                    TouchPoint {
                        pointer_id: id,
                        device_id: 0,
                        pointer_type: if sample.pencil {
                            PointerType::kPen
                        } else {
                            PointerType::kTouch
                        },
                        ..Default::default()
                    },
                ));
                (
                    TouchEventType::kStart,
                    TouchPointState::kPressed,
                    self.live.len() - 1,
                )
            }
            (1, Some(i)) => (TouchEventType::kMove, TouchPointState::kMoved, i),
            (2, Some(i)) => (TouchEventType::kEnd, TouchPointState::kReleased, i),
            _ => return None,
        };
        for (_, point) in &mut self.live {
            point.state = TouchPointState::kStationary;
            point.movement_x = 0;
            point.movement_y = 0;
        }
        let point = &mut self.live[index].1;
        if kind == TouchEventType::kMove {
            point.movement_x = (sample.x - point.position.x).round() as i32;
            point.movement_y = (sample.y - point.position.y).round() as i32;
        }
        let mut previous_position = point.position;
        point.position = Offset {
            x: sample.x,
            y: sample.y,
        };
        point.state = state;
        point.radius_x = sample.radius;
        point.radius_y = sample.radius;
        point.pressure = sample.pressure;
        let mut event = self.packet(kind, clock.at(sample.timestamp, now));
        event.sample_time = Some(sample.timestamp);
        event.delivery = delivery.map(|p| TouchDelivery {
            time: clock.at(p.time, now),
            refresh_rate: p.maximum_fps,
        });
        for previous in history {
            let mut points = event.points.clone();
            let point = &mut points[index];
            point.movement_x = (previous.x - previous_position.x).round() as i32;
            point.movement_y = (previous.y - previous_position.y).round() as i32;
            point.position = Offset {
                x: previous.x,
                y: previous.y,
            };
            previous_position = point.position;
            point.pressure = previous.pressure;
            point.radius_x = previous.radius;
            point.radius_y = previous.radius;
            event.coalesced.push(TouchEvent {
                points,
                r#type: TouchEventType::kMove,
                timestamp: Some(clock.at(previous.timestamp, now)),
                sample_time: Some(previous.timestamp),
                unique_touch_event_id: event.unique_touch_event_id,
                ..Default::default()
            });
        }
        if kind == TouchEventType::kEnd {
            self.live.remove(index);
        }
        Some(event)
    }
}

#[no_mangle]
unsafe extern "C" fn rc_touch(
    scene: &Scene,
    samples: *const Sample,
    count: usize,
    delivery: *const Delivery,
    media_now: f64,
) -> u32 {
    let event = scene.contacts.borrow_mut().update(
        &scene.clock,
        std::slice::from_raw_parts(samples, count),
        delivery.as_ref(),
        media_now,
    );
    if let Some(event) = event {
        scene.send(Event::Input(InputEvent::Touch(event)));
    }
    let contacts = scene.contacts.borrow();
    contacts.active_start_id()
}

// Window decisions are synchronous on the same UI sequence as rc_touch.
// Never carry a decision across the gap between contacts.
#[no_mangle]
extern "C" fn rc_touch_arbitration(scene: &Scene, start_id: u32, phase: u8, time: f64) -> bool {
    if start_id == 0 || scene.contacts.borrow().active_start_id() != start_id {
        return false;
    }
    let state = match phase {
        0 => TouchArbitration::Granted,
        1 => TouchArbitration::Pending,
        2 => TouchArbitration::GrantQueued,
        _ => return false,
    };
    scene.send(Event::TouchArbitrationChanged(TouchArbitrationChange {
        start_id,
        state,
        time: scene.clock.at(time, time),
    }));
    true
}

#[no_mangle]
extern "C" fn rc_cancel_touches(scene: &Scene) {
    cancel(scene);
}

pub(super) fn cancel(scene: &Scene) {
    let mut contacts = scene.contacts.borrow_mut();
    if contacts.live.is_empty() {
        return;
    }
    for (_, p) in &mut contacts.live {
        p.state = TouchPointState::kCancelled;
        p.movement_x = 0;
        p.movement_y = 0;
    }
    let event = contacts.packet(TouchEventType::kCancel, Instant::now());
    contacts.live.clear();
    drop(contacts);
    scene.send(Event::Input(InputEvent::Touch(event)));
}

#[no_mangle]
unsafe extern "C" fn rc_key(
    scene: &Scene,
    key: *const c_char,
    flags: u8,
    native_code: i32,
    down: bool,
    repeat: bool,
) {
    let key = CStr::from_ptr(key).to_string_lossy().into_owned();
    let modifiers = EventModifiers {
        shift: flags & 1 != 0,
        control: flags & 2 != 0,
        alt: flags & 4 != 0,
        meta: flags & 8 != 0,
    };
    let text = match key.as_str() {
        "Enter" => "\r".into(),
        "Tab" => "\t".into(),
        _ if key.chars().count() == 1 => key.clone(),
        _ => String::new(),
    };
    let character =
        (down && !modifiers.meta && !modifiers.control && !text.is_empty()).then(|| text.clone());
    let event = KeyEvent {
        r#type: if down {
            KeyEventType::kDown
        } else {
            KeyEventType::kUp
        },
        key_code: LegacyKeyCode(&key),
        code: DomCodeForKey(&key),
        key,
        timestamp: Some(Instant::now()),
        modifiers,
        native_key_code: native_code,
        unmodified_text: text.clone(),
        text,
        repeat,
        ..Default::default()
    };
    scene.send(Event::Keyboard(KeyboardInput {
        key: event,
        character,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(identity: usize, phase: u8, time: f64) -> Sample {
        Sample {
            identity,
            phase,
            timestamp: time,
            x: 23.125,
            y: 400. - time * 10.,
            pressure: 0.75,
            radius: 2.5,
            pencil: false,
        }
    }

    #[test]
    fn handoff_preserves_raw_samples_and_one_delivery_time() {
        let mut contacts = Contacts::default();
        let clock = SceneClock::default();
        let start = contacts
            .update(&clock, &[sample(11, 0, 1.)], None, 1.001)
            .unwrap();
        let second = contacts
            .update(&clock, &[sample(22, 0, 1.02)], None, 1.025)
            .unwrap();
        let survivor = second.points[1].pointer_id;
        // Same UIEvent can be observed by both the end and begin callbacks.
        assert!(contacts
            .update(&clock, &[sample(22, 0, 1.02)], None, 1.03)
            .is_none());
        let up = contacts
            .update(&clock, &[sample(11, 2, 1.02)], None, 1.04)
            .unwrap();
        assert_eq!(up.points.len(), 2);
        let delivery = Delivery {
            time: 1.055,
            maximum_fps: 120.,
        };
        let next = contacts
            .update(
                &clock,
                &[sample(22, 1, 1.03), sample(22, 1, 1.04)],
                Some(&delivery),
                1.058,
            )
            .unwrap();
        assert_eq!(next.points.len(), 1);
        assert_eq!(next.points[0].pointer_id, survivor);
        assert_eq!(next.points[0].position.x, 23.125);
        assert_eq!(next.points[0].radius_y, 2.5);
        assert_eq!(next.coalesced[0].points[0].pressure, 0.75);
        assert!(next.coalesced[0].delivery.is_none());
        let timing = next.delivery.unwrap();
        assert_eq!(timing.refresh_rate, 120.);
        assert_eq!(
            timing.time - next.timestamp.unwrap(),
            std::time::Duration::from_millis(15)
        );
        assert_eq!(
            next.timestamp.unwrap() - start.timestamp.unwrap(),
            std::time::Duration::from_millis(40)
        );
        assert_eq!(
            next.timestamp.unwrap() - next.coalesced[0].timestamp.unwrap(),
            std::time::Duration::from_millis(10)
        );
        contacts
            .update(&clock, &[sample(22, 2, 1.05)], None, 1.06)
            .unwrap();
        assert!(contacts
            .update(&clock, &[sample(22, 1, 1.06)], None, 1.07)
            .is_none());
        assert!(contacts.live.is_empty());
    }
}
