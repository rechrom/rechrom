//! Touch handles for one renderer widget. Coordinates here are widget DIPs,
//! including during a drag. Window translation and input scaling happen once
//! at their respective boundaries.
use super::{page, TOOLBAR};
use compositor::frame::SelectionBoundType as Kind;
use interaction::input_events::{Offset, TouchEvent, TouchEventType, TouchPointState};
use interaction::mutation::SelectionEdit;
use std::cell::Cell;

use window_compositor::{Document, SurfaceRoute, Viewport};
pub(super) use window_compositor::Handles;

/// Window ownership of the native touch sequence. A widget owns its handles
/// and drag geometry. The window only retains the captured document identity.
#[derive(Clone, Copy, Default)]
pub(super) enum Capture {
    #[default]
    Idle,
    Dragging(Document),
    // Consume the rest of a cancelled sequence even after navigation.
    Draining,
}

impl Capture {
    pub fn release_if_changed(&mut self, target: Option<SurfaceRoute>) -> Option<Document> {
        let Self::Dragging(document) = *self else {
            return None;
        };
        if target.is_some_and(|route| route.document == document) {
            return None;
        }
        *self = Self::Draining;
        Some(document)
    }

    /// RenderWidgetHostViewAndroid::OnTouchEvent / ShouldRouteEvents
    /// (render_widget_host_view_android.cc:1558-1588,1728-1733).
    /// None leaves the packet to the ordinary Page gesture recognizer.
    pub fn route(
        self,
        event: &TouchEvent,
        first: Option<Offset>,
        viewport: Viewport,
        target: Option<(&page::Handle, SurfaceRoute)>,
    ) -> Option<Self> {
        if let Self::Idle = self {
            let (page, route) = target?;
            let first = first?;
            if route.document != TOOLBAR
                && (first.y < viewport.content_top_dip()
                    || first.y >= viewport.content_top_dip() + viewport.content_height())
            {
                return None;
            }
            let start = page.selection.begin(event, route.origin, viewport.scale)?;
            if let DragStart::Range(edit) = start {
                page.apply(move || browser::page::PageHostInput::SelectionHandle(edit));
            }
            return Some(Self::Dragging(route.document));
        }
        if let (Self::Dragging(document), Some((page, route))) = (self, target) {
            if route.document == document {
                if let Some(edit) = page
                    .selection
                    .update_drag(event, route.origin, viewport.scale)
                {
                    page.apply(move || browser::page::PageHostInput::SelectionHandle(edit));
                }
            }
        }
        let ended = event.r#type == TouchEventType::kEnd
            && event.points.iter().all(|p| {
                matches!(
                    p.state,
                    TouchPointState::kReleased | TouchPointState::kCancelled
                )
            });
        Some(if ended || event.r#type == TouchEventType::kCancel {
            Self::Idle
        } else {
            self
        })
    }
}

#[derive(Clone, Copy)]
struct Drag {
    pointer: u32,
    offset: Offset,
    caret: bool,
}

enum DragStart {
    Caret,
    Range(SelectionEdit),
}

#[derive(Default)]
pub(crate) struct TouchSelectionController {
    handles: Cell<Handles>,
    drag: Cell<Option<Drag>>,
}

impl TouchSelectionController {
    pub fn update(&self, handles: Handles) {
        if handles == Handles::default()
            || self
                .drag
                .get()
                .is_some_and(|drag| drag.caret != handles.0[1].is_none())
        {
            self.cancel();
        }
        self.handles.set(handles);
    }

    pub fn cancel(&self) {
        self.drag.set(None);
    }

    // ui/touch_selection/touch_handle.cc:167-252 and
    // touch_selection_controller.cc:394-422,455-505. Capture the nearest
    // visible handle. Anchor the other end before extending the selection.
    fn begin(&self, event: &TouchEvent, origin: Offset, scale: f64) -> Option<DragStart> {
        let point = event.points.first()?;
        let local = Offset {
            x: point.position.x - origin.x,
            y: point.position.y - origin.y,
        };
        let radius = f64::from(point.radius_x.max(point.radius_y)).clamp(0.5, 18.);
        let handles = self.handles.get().0;
        let (index, active) = handles
            .iter()
            .enumerate()
            .filter_map(|(i, h)| h.filter(|h| h.visible).map(|h| (i, h)))
            .filter(|(_, h)| h.hit(local, radius))
            .min_by(|(_, a), (_, b)| a.distance(local).total_cmp(&b.distance(local)))?;
        self.drag.set(Some(Drag {
            pointer: point.pointer_id,
            offset: Offset {
                x: active.line.x - local.x,
                y: active.line.y - local.y,
            },
            caret: active.kind == Kind::CENTER,
        }));
        Some(match handles[1 - index] {
            Some(fixed) => DragStart::Range(SelectionEdit::SelectBetween {
                base: widget_point(fixed.line, scale),
                extent: widget_point(active.line, scale),
            }),
            None => DragStart::Caret,
        })
    }

    fn update_drag(&self, event: &TouchEvent, origin: Offset, scale: f64) -> Option<SelectionEdit> {
        let drag = self.drag.get()?;
        if event.r#type == TouchEventType::kCancel {
            self.cancel();
            return None;
        }
        let point = event.points.iter().find(|p| p.pointer_id == drag.pointer)?;
        if matches!(
            point.state,
            TouchPointState::kReleased | TouchPointState::kCancelled
        ) {
            self.cancel();
        }
        if point.state != TouchPointState::kMoved {
            return None;
        }
        let point = widget_point(
            Offset {
                x: point.position.x - origin.x + drag.offset.x,
                y: point.position.y - origin.y + drag.offset.y,
            },
            scale,
        );
        Some(if drag.caret {
            SelectionEdit::MoveCaret(point)
        } else {
            SelectionEdit::MoveExtent(point)
        })
    }
}

fn widget_point(point: Offset, scale: f64) -> (i32, i32) {
    (
        (point.x * scale).round() as i32,
        (point.y * scale).round() as i32,
    )
}
