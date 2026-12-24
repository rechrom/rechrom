//! RenderWidgetHostViewIOS::OnTouchEvent (render_widget_host_view_ios.mm:
//! 617-649) and render_widget_host_view_ios_uiview.mm:239-287,1090-1159.
//! Forward one changed contact at a time. The frame-aligned input queue owns
//! FilteredGestureProvider, touch ACKs, touch-action and fling generation.
use super::{Event, Scene};
use platform::host::window::{input_events::*, KeyboardInput};
use std::{
    ffi::{c_char, CStr},
    time::{Duration, Instant},
};

pub(super) fn timestamp(age: f64) -> Instant {
    let now = Instant::now();
    Duration::try_from_secs_f64(age)
        .ok()
        .and_then(|d| now.checked_sub(d))
        .unwrap_or(now)
}

#[derive(Default)]
pub(super) struct Contacts {
    live: Vec<(usize, TouchPoint)>,
    sequence: u32,
}
#[repr(C)]
struct Sample {
    identity: usize,
    x: f64,
    y: f64,
    age: f64,
    pressure: f32,
    radius: f32,
    phase: u8,
    pencil: bool,
}
impl Contacts {
    fn packet(&mut self, kind: TouchEventType, time: Instant) -> InputEvent {
        self.sequence = self.sequence.wrapping_add(1).max(1);
        let points = self.live.iter().map(|(_, point)| point.clone()).collect();
        InputEvent::Touch(TouchEvent {
            points,
            timestamp: Some(time),
            r#type: kind,
            touch_start_or_first_touch_move: kind == TouchEventType::kStart,
            unique_touch_event_id: self.sequence,
            ..Default::default()
        })
    }

    fn update(&mut self, sample: &Sample) -> Option<InputEvent> {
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
        point.position = Offset {
            x: sample.x,
            y: sample.y,
        };
        point.state = state;
        point.radius_x = sample.radius;
        point.radius_y = sample.radius;
        point.pressure = sample.pressure;
        let event = self.packet(kind, timestamp(sample.age));
        if kind == TouchEventType::kEnd {
            self.live.remove(index);
        }
        Some(event)
    }
}

#[no_mangle]
extern "C" fn rc_touch(scene: &Scene, sample: &Sample) {
    let event = scene.contacts.borrow_mut().update(sample);
    if let Some(event) = event {
        scene.send(Event::Input(event));
    }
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
    scene.send(Event::Input(event));
}

// Ranges are UTF-16 relative to the marked text, including surrogate pairs.
#[no_mangle]
unsafe extern "C" fn rc_text(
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
