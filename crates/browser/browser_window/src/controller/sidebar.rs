//! The browser owns the split between the two independent page widgets.
//! Capture a press on the divider before dispatching to either document.
use super::{
    browser_ui::web_contents::Geometry,
    page::{Handle, Patch},
    Output, UserEvent,
};
use interaction::{
    input_events::{InputEvent, MouseButton, MouseEventType, Offset, TouchEventType},
    output::{Cursor, CursorType},
};

#[derive(Default)]
pub(super) struct Divider {
    grab: Option<(Option<u32>, f64)>,
    last_percent: Option<f64>,
    start_percent: Option<f64>,
    hovered: bool,
}

impl Divider {
    pub fn reset(&mut self, root: &Handle, output: &Output) {
        if matches!(self.grab.take(), Some((Some(_), _))) {
            self.set_percent(self.start_percent, root);
        }
        self.cursor(false, output);
    }

    fn set_percent(&mut self, percent: Option<f64>, root: &Handle) {
        // A release usually repeats the last move, as do moves at a limit.
        if self.last_percent == percent {
            return;
        }
        self.last_percent = percent;
        root.patch(Patch::Attribute {
            id: super::SIDEBAR.into(),
            name: "style".into(),
            value: percent.map(|p| format!("flex-basis:{p:.3}%")),
        });
    }

    fn cursor(&mut self, hovered: bool, output: &Output) {
        if self.hovered != hovered {
            self.hovered = hovered;
            let cursor = if hovered {
                Cursor::Standard(CursorType::kColumnResize)
            } else {
                Cursor::default()
            };
            (output.notify)(UserEvent::CursorChanged(cursor));
        }
    }

    fn offset(geometry: Option<Geometry>, point: Offset, tolerance: f64) -> Option<f64> {
        let Geometry { origin, viewport } = geometry?;
        let dx = point.x - origin.x;
        (dx.abs() <= tolerance
            && point.y >= origin.y
            && point.y < origin.y + viewport.content_height())
        .then_some(dx)
    }

    pub fn input(
        &mut self,
        input: &InputEvent,
        geometry: Option<Geometry>,
        width: f64,
        root: &Handle,
        output: &Output,
    ) -> bool {
        if geometry.is_none() && self.grab.is_none() && !self.hovered {
            return false;
        }
        let (point, touch, down, up) = match input {
            InputEvent::Mouse(e) => {
                use MouseEventType::*;
                if e.r#type == kMove && e.buttons == 0 && matches!(self.grab, Some((None, _))) {
                    self.reset(root, output);
                }
                match e.r#type {
                    kMove | kEnter if self.grab.is_none() => {
                        let over =
                            e.buttons == 0 && Self::offset(geometry, e.position, 5.0).is_some();
                        self.cursor(over, output);
                        return over;
                    }
                    kLeave => {
                        self.reset(root, output);
                        return false;
                    }
                    kDown | kUp if e.button == MouseButton::kPrimary => {}
                    kMove => {}
                    _ => return false,
                }
                (e.position, None, e.r#type == kDown, e.r#type == kUp)
            }
            InputEvent::Touch(e) => {
                use TouchEventType::*;
                if e.r#type == kCancel || e.points.len() != 1 {
                    if matches!(self.grab, Some((Some(_), _))) {
                        self.reset(root, output);
                        return true;
                    }
                    return false;
                }
                let p = &e.points[0];
                (
                    p.position,
                    Some(p.pointer_id),
                    e.r#type == kStart,
                    e.r#type == kEnd,
                )
            }
            _ => return false,
        };
        if down {
            let Some(dx) = Self::offset(geometry, point, if touch.is_some() { 9.0 } else { 5.0 })
            else {
                return false;
            };
            self.start_percent = self.last_percent;
            self.grab = Some((touch, dx));
            self.cursor(touch.is_none(), output);
            return true;
        }
        let Some((owner, dx)) = self.grab else {
            return false;
        };
        if owner != touch {
            return false;
        }
        // Preserve the chosen proportion across reopens and window resizes.
        // CSS clamps the split again when the viewport becomes narrow.
        let percent = ((width - point.x + dx) / width * 100.0).clamp(
            (18000.0 / width).min(32.0),
            if width < 800.0 { 50.0 } else { 200.0 / 3.0 },
        );
        self.set_percent(Some(percent), root);
        if up {
            self.grab = None;
            self.cursor(false, output);
        }
        true
    }
}
