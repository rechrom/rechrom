//! RenderWidgetHostViewEventHandler::OnTouchEvent and MotionEventAura::OnTouch.
//! Keep a stable, bounded ID per contact and include the departing point in
//! its last packet. The browser input pipeline owns gesture recognition.
use super::{clock, CanvasWindow};
use platform::host::window::{input_events::*, WindowEvent};

pub struct TouchSample {
    pub x: f64,
    pub y: f64,
    pub radius_x: f32,
    pub radius_y: f32,
    pub pressure: f32,
    pub time: f64,
}

impl TouchSample {
    fn apply(&self, point: &mut TouchPoint, previous: Option<Offset>) {
        if let Some(previous) = previous {
            point.movement_x = (self.x - previous.x).round() as i32;
            point.movement_y = (self.y - previous.y).round() as i32;
        }
        point.position = Offset {
            x: self.x,
            y: self.y,
        };
        point.radius_x = self.radius_x;
        point.radius_y = self.radius_y;
        point.pressure = self.pressure;
    }
}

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
        sample: TouchSample,
        history: impl ExactSizeIterator<Item = TouchSample>,
        flags: u8,
        delivered_at: f64,
        refresh_rate: f64,
        text_input_request: u32,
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
        let mut previous = live[index].1.position;
        if !cancel {
            let point = &mut live[index].1;
            point.state = state;
            sample.apply(point, (kind == TouchEventType::kMove).then_some(previous));
        }
        contacts.sequence = contacts.sequence.wrapping_add(1).max(1);
        let mut event = TouchEvent {
            text_input_request: (text_input_request != 0).then_some(text_input_request),
            r#type: kind,
            points: live.iter().map(|(_, p)| p.clone()).collect(),
            modifiers,
            timestamp: Some(self.clock.at_with_clock(sample.time, clock::now_seconds)),
            sample_time: Some(sample.time),
            delivery: Some(TouchDelivery {
                time: self.clock.at_with_clock(delivered_at, clock::now_seconds),
                refresh_rate,
            }),
            touch_start_or_first_touch_move: kind == TouchEventType::kStart
                || (contacts.first_move && kind == TouchEventType::kMove),
            unique_touch_event_id: contacts.sequence,
            ..Default::default()
        };
        // As on iOS, the parent spans the whole move. Each historical point
        // advances only the moving contact, without another delivery or ACK.
        if kind == TouchEventType::kMove {
            event.coalesced.reserve(history.len());
            for earlier in history {
                let mut points = event.points.clone();
                earlier.apply(&mut points[index], Some(previous));
                previous = points[index].position;
                event.coalesced.push(TouchEvent {
                    r#type: kind,
                    points,
                    modifiers,
                    timestamp: Some(self.clock.at_with_clock(earlier.time, clock::now_seconds)),
                    sample_time: Some(earlier.time),
                    unique_touch_event_id: contacts.sequence,
                    ..Default::default()
                });
            }
        }
        contacts.first_move = kind == TouchEventType::kStart;
        if cancel {
            live.clear();
        } else if kind == TouchEventType::kEnd {
            live.remove(index);
        }
        Some(WindowEvent::Input(InputEvent::Touch(event)))
    }
}
