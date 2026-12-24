//! Chromium content/browser/renderer_host/render_widget_host_view_android.cc:1558–1720
//! and ui/events/android/motion_event_android.cc:339–376, 501–503.
//! Each MotionEvent becomes one packet in view DIPs. The browser owns gesture
//! recognition, touch-action, scroll, pinch and fling generation.
use super::{Event, Scene};
use platform::host::window::{input_events::*, KeyboardInput};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

#[repr(C)]
struct Sample {
    id: u32,
    x: f32,
    y: f32,
    pressure: f32,
    radius_x: f32,
    radius_y: f32,
    pen: bool,
}
#[derive(Default)]
pub(super) struct Contacts {
    points: Vec<TouchPoint>,
    sequence: u32,
    first_move: bool,
}
impl Contacts {
    fn packet(&mut self, kind: TouchEventType, time: Instant) -> InputEvent {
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
        InputEvent::Touch(event)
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
    scene.send(Event::Input(event));
}

#[no_mangle]
unsafe extern "C" fn rc_android_touch(
    scene: &Scene,
    action: i32,
    index: usize,
    device: i32,
    age_ms: u64,
    samples: *const Sample,
    count: usize,
) {
    let kind = match action {
        0 | 5 => TouchEventType::kStart,
        1 | 6 => TouchEventType::kEnd,
        2 => TouchEventType::kMove,
        3 => return cancel(scene),
        _ => return,
    };
    if count == 0 || count > 16 || index >= count {
        return cancel(scene);
    }
    if action == 0 {
        cancel(scene)
    }
    let samples = std::slice::from_raw_parts(samples, count);
    let mut contacts = scene.contacts.borrow_mut();
    contacts.points = samples
        .iter()
        .enumerate()
        .map(|(n, sample)| {
            let position = Offset {
                x: sample.x.into(),
                y: sample.y.into(),
            };
            let old = contacts.points.iter().find(|p| p.pointer_id == sample.id);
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
                pointer_id: sample.id,
                device_id: device,
                position,
                state,
                pointer_type: if sample.pen {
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
    let now = Instant::now();
    let event = contacts.packet(
        kind,
        now.checked_sub(Duration::from_millis(age_ms))
            .unwrap_or(now),
    );
    drop(contacts);
    scene.send(Event::Input(event));
}
// Ranges are UTF-16 relative to the marked text, including surrogate pairs.
#[no_mangle]
unsafe extern "C" fn rc_android_text(
    scene: &Scene,
    kind: u8,
    units: *const u16,
    len: usize,
    start: usize,
    end: usize,
) {
    let text = if len == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(std::slice::from_raw_parts(units, len))
    };
    let event = if kind == 0 {
        InputEvent::TextInput(TextInputEvent {
            text,
            ..Default::default()
        })
    } else {
        let phase = match kind {
            1 => CompositionEventType::kStart,
            2 => CompositionEventType::kUpdate,
            3 => CompositionEventType::kEnd,
            _ => return,
        };
        InputEvent::Composition(CompositionEvent {
            r#type: phase,
            data: text,
            selection: (kind == 2 && start <= end && end <= len).then_some((start, end)),
            ..Default::default()
        })
    };
    scene.send(Event::Input(event));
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
