//! The browser owns the split between the two independent page widgets.
//! Capture a press on the divider before dispatching to either document.
use super::{BrowserWindow, Patch, UserEvent};
use interaction::{
    input_events::{InputEvent, MouseButton, MouseEventType, Offset, TouchEventType},
    output::{Cursor, CursorType},
};

#[derive(Default)]
pub(super) struct Divider {
    grab: Option<(Option<u32>, f64)>,
    last_percent: Option<f64>,
    guide: Option<f64>,
    hovered: bool,
}

impl BrowserWindow {
    pub(super) fn reset_divider(&mut self) {
        self.sidebar.grab = None;
        self.show_divider_guide(None);
        self.divider_cursor(false);
    }

    fn show_divider_guide(&mut self, percent: Option<f64>) {
        if self.sidebar.guide == percent {
            return;
        }
        self.sidebar.guide = percent;
        if let Some(root) = &self.toolbar {
            root.page.visual_patch(Patch::Attribute {
                id: "split-guide".into(),
                name: "style".into(),
                value: percent.map(|p| format!("display:block;right:{p:.3}%")),
            });
        }
    }

    fn divider_cursor(&mut self, hovered: bool) {
        if self.sidebar.hovered != hovered {
            self.sidebar.hovered = hovered;
            let cursor = if hovered {
                Cursor::Standard(CursorType::kColumnResize)
            } else {
                Cursor::default()
            };
            (self.output.notify)(UserEvent::CursorChanged(cursor));
        }
    }

    fn divider_offset(&self, point: Offset, tolerance: f64) -> Option<f64> {
        if self.popup.is_some()
            || self.select_popup.is_some()
            || self.panel_open()
            || self.input_regions.overlay_at(point)
        {
            return None;
        }
        let layout = self.mounted.values().find_map(|entry| {
            entry
                .layout
                .filter(|layout| layout.element == "sidebar" && layout.accepts_input)
        })?;
        let origin = layout.geometry.origin;
        let viewport = layout.geometry.viewport;
        let dx = point.x - origin.x;
        (dx.abs() <= tolerance
            && point.y >= origin.y
            && point.y < origin.y + viewport.content_height())
        .then_some(dx)
    }

    pub(super) fn divider_input(&mut self, input: &InputEvent) -> bool {
        if self.mounted.is_empty() && self.sidebar.grab.is_none() && !self.sidebar.hovered {
            return false;
        }
        let (point, touch, down, up) = match input {
            InputEvent::Mouse(e) => {
                use MouseEventType::*;
                if e.r#type == kMove
                    && e.buttons == 0
                    && matches!(self.sidebar.grab, Some((None, _)))
                {
                    self.reset_divider();
                }
                match e.r#type {
                    kMove | kEnter if self.sidebar.grab.is_none() => {
                        let over = e.buttons == 0 && self.divider_offset(e.position, 5.0).is_some();
                        self.divider_cursor(over);
                        return over;
                    }
                    kLeave => {
                        self.reset_divider();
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
                    if matches!(self.sidebar.grab, Some((Some(_), _))) {
                        self.reset_divider();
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
            let Some(dx) = self.divider_offset(point, if touch.is_some() { 9.0 } else { 5.0 })
            else {
                return false;
            };
            self.sidebar.grab = Some((touch, dx));
            self.divider_cursor(touch.is_none());
            return true;
        }
        let Some((owner, dx)) = self.sidebar.grab else {
            return false;
        };
        if owner != touch {
            return false;
        }
        // Preserve the chosen proportion across reopens and window resizes.
        // CSS clamps the split again when the viewport becomes narrow.
        let width = self.viewport.logical_width();
        let percent = ((width - point.x + dx) / width * 100.0).clamp(
            (18000.0 / width).min(32.0),
            if width < 800.0 { 50.0 } else { 200.0 / 3.0 },
        );
        // A touch move can otherwise rebuild both child surfaces for every
        // sample. Preview in the parent and commit the final contact once.
        if touch.is_some() && !up {
            self.show_divider_guide(Some(percent));
            return true;
        }
        // Release usually repeats the last move. A drag against either
        // limit can also supply the same clamped width for many frames.
        if self.sidebar.last_percent.replace(percent) != Some(percent) {
            self.patch_toolbar(vec![Patch::Attribute {
                id: "sidebar".into(),
                name: "style".into(),
                value: Some(format!("flex-basis:{percent:.3}%")),
            }]);
        }
        if up {
            self.reset_divider();
        }
        true
    }
}
