//! Chromium content/browser/renderer_host/render_widget_host_view_android.cc:1558–1720
//! and ui/events/android/motion_event_android.cc:339–376, 501–503.
//! Each MotionEvent becomes one packet in view DIPs. The browser owns gesture
//! recognition, touch-action, scroll, pinch and fling generation.
use super::{Event, Scene};
use platform::host::window::{input_events::*, KeyboardInput};
use std::{sync::atomic::Ordering, time::Instant};

#[repr(C)]
struct Sample {
    id: f32,
    x: f32,
    y: f32,
    pressure: f32,
    radius_x: f32,
    radius_y: f32,
    pen: f32,
}
#[derive(Default)]
pub(super) struct Contacts {
    points: Vec<TouchPoint>,
    sequence: u32,
    first_move: bool,
}
impl Contacts {
    fn packet(&mut self, kind: TouchEventType, time: Instant) -> TouchEvent {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        let first =
            kind == TouchEventType::kStart || (self.first_move && kind == TouchEventType::kMove);
        self.first_move = kind == TouchEventType::kStart;
        let event = TouchEvent {
            points: self.points.clone(),
            timestamp: Some(time),
            r#type: kind,
            unique_touch_event_id: self.sequence,
            touch_start_or_first_touch_move: first,
            ..Default::default()
        };
        self.points.retain(|p| {
            !matches!(
                p.state,
                TouchPointState::kReleased | TouchPointState::kCancelled
            )
        });
        event
    }
}
pub(super) fn cancel(scene: &Scene) {
    let mut contacts = scene.contacts.borrow_mut();
    if contacts.points.is_empty() {
        return;
    }
    for p in &mut contacts.points {
        p.state = TouchPointState::kCancelled;
        p.movement_x = 0;
        p.movement_y = 0;
    }
    let event = contacts.packet(TouchEventType::kCancel, Instant::now());
    drop(contacts);
    scene.send(Event::Input(InputEvent::Touch(event)));
}

#[no_mangle]
unsafe extern "C" fn rc_android_touch(
    scene: &Scene,
    action: i32,
    index: usize,
    device: i32,
    now_ns: u64,
    times: *const i64,
    samples: *const Sample,
    count: usize,
    rows: usize,
) {
    let kind = match action {
        0 | 5 => TouchEventType::kStart,
        1 | 6 => TouchEventType::kEnd,
        2 => TouchEventType::kMove,
        3 => return cancel(scene),
        _ => return,
    };
    if rows == 0 || count == 0 || count > 16 || index >= count {
        return cancel(scene);
    }
    if action == 0 {
        cancel(scene)
    }
    let times = std::slice::from_raw_parts(times, rows);
    let samples = std::slice::from_raw_parts(samples, count * rows);
    let now = now_ns as f64 / 1e9;
    let delivery = TouchDelivery {
        time: scene.clock.at(now, now),
        refresh_rate: f64::from(scene.display.0.get().refresh_rate_millihertz.unwrap_or(0)) / 1000.,
    };
    let event = scene.contacts.borrow_mut().update(
        &scene.clock,
        kind,
        index,
        device,
        now,
        delivery,
        times,
        samples,
    );
    scene.send(Event::Input(InputEvent::Touch(event)));
}

impl Contacts {
    fn update(
        &mut self,
        clock: &platform::host::SceneClock,
        kind: TouchEventType,
        index: usize,
        device: i32,
        now: f64,
        delivery: TouchDelivery,
        times: &[i64],
        samples: &[Sample],
    ) -> TouchEvent {
        let count = samples.len() / times.len();
        let mut history: Vec<TouchEvent> = Vec::with_capacity(times.len() - 1);
        for (row, samples) in samples.chunks_exact(count).enumerate() {
            let sample_time = times[row] as f64 / 1e9;
            let timestamp = clock.at(sample_time, now);
            // Compare each row with its immediate predecessor, including
            // reversals which return to the last dispatched position.
            let previous = history.last().map_or(&self.points, |event| &event.points);
            let points: Vec<TouchPoint> = samples
                .iter()
                .enumerate()
                .map(|(n, sample)| {
                    let position = Offset {
                        x: sample.x.into(),
                        y: sample.y.into(),
                    };
                    let old = previous.iter().find(|p| p.pointer_id == sample.id as u32);
                    let state = match (kind, n == index) {
                        (TouchEventType::kStart, true) => TouchPointState::kPressed,
                        (TouchEventType::kEnd, true) => TouchPointState::kReleased,
                        (TouchEventType::kMove, _)
                            if old.is_some_and(|p| {
                                p.position != position || p.pressure != sample.pressure
                            }) =>
                        {
                            TouchPointState::kMoved
                        }
                        _ => TouchPointState::kStationary,
                    };
                    let previous = old.map_or(position, |p| p.position);
                    TouchPoint {
                        pointer_id: sample.id as u32,
                        device_id: device,
                        position,
                        state,
                        pointer_type: if sample.pen != 0. {
                            PointerType::kPen
                        } else {
                            PointerType::kTouch
                        },
                        movement_x: (position.x - previous.x).round() as i32,
                        movement_y: (position.y - previous.y).round() as i32,
                        pressure: sample.pressure,
                        radius_x: sample.radius_x,
                        radius_y: sample.radius_y,
                        ..Default::default()
                    }
                })
                .collect();
            if row + 1 < times.len() {
                history.push(TouchEvent {
                    sample_time: Some(sample_time),
                    timestamp: Some(timestamp),
                    r#type: TouchEventType::kMove,
                    points,
                    ..Default::default()
                });
            } else {
                self.points = points;
                let mut event = self.packet(kind, timestamp);
                event.sample_time = Some(sample_time);
                if event.points[index].pointer_type == PointerType::kTouch {
                    event.delivery = Some(delivery);
                }
                event.coalesced = history;
                return event;
            }
        }
        unreachable!("a MotionEvent has at least one sample")
    }
}
#[no_mangle]
unsafe extern "C" fn rc_android_key(
    scene: &Scene,
    key: *const u16,
    len: usize,
    flags: u8,
    native_code: i32,
    down: bool,
    repeat: bool,
) {
    let key = String::from_utf16_lossy(std::slice::from_raw_parts(key, len));
    scene.devices.0.store(flags, Ordering::Relaxed);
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
    use std::time::Duration;
    use TouchEventType::*;

    fn sample(id: f32, y: f32) -> Sample {
        Sample {
            id,
            x: 48.,
            y,
            pressure: 1.,
            radius_x: 3.,
            radius_y: 4.,
            pen: 0.,
        }
    }

    #[test]
    fn batched_reversal_and_handoff_keep_the_sample_clock() {
        let clock = platform::host::SceneClock::default();
        let frame = clock.at(23., 23.001);
        let mut contacts = Contacts::default();
        let mut send = |kind, index, now: f64, times: &[i64], samples: &[Sample]| {
            contacts.update(
                &clock,
                kind,
                index,
                1,
                now,
                TouchDelivery {
                    time: clock.at(now, now),
                    refresh_rate: 120.,
                },
                times,
                samples,
            )
        };
        let down = send(kStart, 0, 23.02, &[23_001_000_000], &[sample(5., 50.)]);
        assert_eq!(down.timestamp.unwrap() - frame, Duration::from_millis(1));
        let moved = send(
            kMove,
            0,
            23.04,
            &[23_008_000_123, 23_016_000_789],
            &[sample(5., 25.), sample(5., 50.)],
        );
        assert_eq!(moved.coalesced.len(), 1);
        let previous = &moved.coalesced[0];
        assert_eq!(
            moved.timestamp.unwrap() - previous.timestamp.unwrap(),
            Duration::from_nanos(8_000_666)
        );
        assert_eq!(
            moved.delivery.unwrap().time - frame,
            Duration::from_millis(40)
        );
        assert!(previous.delivery.is_none() && moved.pan.is_none() && previous.pan.is_none());
        assert_eq!(moved.points[0].movement_y, 25);
        assert_eq!(moved.points[0].state, TouchPointState::kMoved);
        assert!(previous.sample_time.unwrap() < moved.sample_time.unwrap());
        let pair = send(
            kStart,
            1,
            23.05,
            &[23_047_000_000],
            &[sample(5., 50.), sample(9., 280.)],
        );
        assert_eq!(pair.points[0].state, TouchPointState::kStationary);
        assert_eq!(pair.points[1].state, TouchPointState::kPressed);
        let up = send(
            kEnd,
            0,
            23.06,
            &[23_058_000_000],
            &[sample(5., 50.), sample(9., 280.)],
        );
        assert_eq!(up.points[0].state, TouchPointState::kReleased);
        let next = send(kMove, 0, 23.07, &[23_066_000_000], &[sample(9., 265.)]);
        assert_eq!(next.points.len(), 1);
        assert_eq!(next.points[0].pointer_id, 9);
        assert_eq!(next.points[0].movement_y, -15);
    }
}
