//! RenderWidgetHostViewIOS::OnTouchEvent (render_widget_host_view_ios.mm:
//! 617-649) and render_widget_host_view_ios_uiview.mm:239-287,1090-1159.
//! Forward one changed contact at a time. The frame-aligned input queue owns
//! FilteredGestureProvider, touch ACKs, touch-action and fling generation.
use super::{Event, Scene, View};
use interaction::queries::{TextInputAction, TextInputMode, TextInputState, TextInputType};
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

// Borrowed by the UIKit responder only during rc_editable. The document token
// distinguishes identical node IDs in different Pages or across navigation.
#[repr(C)]
struct TextState {
    document: [u64; 2],
    node: u64,
    sequence: u64,
    start: usize,
    end: usize,
    marked_start: usize,
    marked_end: usize,
    keyboard: u8,
    action: u8,
    secure: bool,
    hide_keyboard: bool,
}

extern "C" {
    fn rc_editable(view: View, state: *const TextState, text: *const u16, len: usize);
}

pub(super) fn set_text_state(view: View, state: Option<&TextInputState>) {
    let Some(s) = state else {
        unsafe { rc_editable(view, std::ptr::null(), std::ptr::null(), 0) };
        return;
    };
    // ios_extended_text_input_traits.mm: KeyboardTypeForState first consults
    // inputmode, then the control type. Values below are RCBridge.h tags.
    let keyboard = match s.mode {
        TextInputMode::Email => 1,
        TextInputMode::Url => 2,
        TextInputMode::Tel => 3,
        TextInputMode::Numeric => 4,
        TextInputMode::Decimal => 5,
        TextInputMode::Search => 6,
        TextInputMode::Text | TextInputMode::Default | TextInputMode::None => match s.input_type {
            TextInputType::Email => 1,
            TextInputType::Url => 2,
            TextInputType::Telephone => 3,
            TextInputType::Number => 4,
            TextInputType::Search => 6,
            _ => 0,
        },
    };
    let action = match s.action {
        TextInputAction::Done => 1,
        TextInputAction::Go => 2,
        TextInputAction::Next => 3,
        TextInputAction::Search => 4,
        TextInputAction::Send => 5,
        TextInputAction::Default | TextInputAction::Enter | TextInputAction::Previous => 0,
    };
    let marked = s.composition.clone().unwrap_or(0..0);
    let state = TextState {
        document: s.document_token,
        node: s.node_id,
        sequence: s.ime_sequence,
        start: s.selection.start,
        end: s.selection.end,
        marked_start: marked.start,
        marked_end: marked.end,
        keyboard,
        action,
        secure: s.input_type == TextInputType::Password,
        hide_keyboard: s.mode == TextInputMode::None,
    };
    unsafe { rc_editable(view, &state, s.text.as_ptr(), s.text.len()) };
}

// Selection is relative to marked text for ImeSetComposition and absolute
// for SetEditableSelectionOffsets / replacement. All offsets are UTF-16.
#[no_mangle]
unsafe extern "C" fn rc_text(
    scene: &Scene,
    kind: u8,
    ime_sequence: u64,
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
    let event = match kind {
        0 | 3 | 4 if start <= end => InputEvent::TextInput(TextInputEvent {
            ime_sequence,
            range: match kind {
                3 => Some(TextInputRange::Select(start..end)),
                4 => Some(TextInputRange::Replace(start..end)),
                _ => None,
            },
            text,
            ..Default::default()
        }),
        1 | 2 => {
            // render_widget_host_view_ios_uiview.mm: setMarkedText: supplies
            // one solid composition underline over the entire preedit.
            let mut event = CompositionEvent {
                ime_sequence,
                r#type: if kind == 1 {
                    CompositionEventType::kUpdate
                } else {
                    CompositionEventType::kEnd
                },
                data: text,
                selection: (kind == 1 && start <= end && end <= len).then_some((start, end)),
                ..Default::default()
            };
            if kind == 1 && len > 0 {
                event.spans.push(ImeTextSpan {
                    end_offset: u32::try_from(len).unwrap_or(u32::MAX),
                    ..Default::default()
                });
            }
            InputEvent::Composition(event)
        }
        _ => return,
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
