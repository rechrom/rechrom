//! RenderWidgetHostViewEventHandler::OnTouchEvent and MotionEventAura::OnTouch.
//! Keep a stable, bounded ID per contact and include the departing point in
//! its last packet. The browser input pipeline owns gesture recognition.
use super::CanvasWindow;
use platform::host::window::{input_events::*, WindowEvent};

#[derive(Default)]
pub(super) struct Contacts {
    live: Vec<(i32, TouchPoint)>,
    sequence: u32,
    first_move: bool,
}

impl CanvasWindow {
    pub fn touch<T>(
        &mut self,
        kind: u32,
        id: i32,
        x: f64,
        y: f64,
        radius_x: f32,
        radius_y: f32,
        pressure: f32,
        flags: u8,
        time: f64,
        now: f64,
    ) -> Option<WindowEvent<T>> {
        let modifiers = self.modifiers(flags);
        let contacts = &mut self.contacts;
        let live = &mut contacts.live;
        let index = live.iter().position(|(host_id, _)| *host_id == id);
        let (kind, state, index) = match (kind, index) {
            (1, None) => {
                let pointer_id =
                    (0..16).find(|slot| live.iter().all(|(_, p)| p.pointer_id != *slot))?;
                live.push((
                    id,
                    TouchPoint {
                        pointer_id,
                        device_id: 0,
                        ..Default::default()
                    },
                ));
                (
                    TouchEventType::kStart,
                    TouchPointState::kPressed,
                    live.len() - 1,
                )
            }
            (0, Some(i)) => (TouchEventType::kMove, TouchPointState::kMoved, i),
            (2, Some(i)) => (TouchEventType::kEnd, TouchPointState::kReleased, i),
            // A lost capture after pointerup has no live contact. Unexpected
            // loss, like pointercancel, terminates the gesture once.
            (5 | 6, Some(i)) => (TouchEventType::kCancel, TouchPointState::kCancelled, i),
            _ => return None,
        };
        let cancel = kind == TouchEventType::kCancel;
        for (_, p) in live.iter_mut() {
            p.state = if cancel {
                TouchPointState::kCancelled
            } else {
                TouchPointState::kStationary
            };
            p.movement_x = 0;
            p.movement_y = 0;
        }
        if !cancel {
            let point = &mut live[index].1;
            if kind == TouchEventType::kMove {
                point.movement_x = (x - point.position.x).round() as i32;
                point.movement_y = (y - point.position.y).round() as i32;
            }
            point.state = state;
            point.position = Offset { x, y };
            point.radius_x = radius_x;
            point.radius_y = radius_y;
            point.pressure = pressure;
        }
        contacts.sequence = contacts.sequence.wrapping_add(1).max(1);
        let event = TouchEvent {
            r#type: kind,
            points: live.iter().map(|(_, p)| p.clone()).collect(),
            modifiers,
            timestamp: Some(self.clock.at(time, now)),
            sample_time: Some(time),
            touch_start_or_first_touch_move: kind == TouchEventType::kStart
                || (contacts.first_move && kind == TouchEventType::kMove),
            unique_touch_event_id: contacts.sequence,
            ..Default::default()
        };
        contacts.first_move = kind == TouchEventType::kStart;
        if cancel {
            live.clear();
        } else if kind == TouchEventType::kEnd {
            live.remove(index);
        }
        Some(WindowEvent::Input(InputEvent::Touch(event)))
    }
}
