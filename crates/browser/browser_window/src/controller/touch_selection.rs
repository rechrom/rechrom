//! Touch handles for one renderer widget. Coordinates here are widget DIPs,
//! including during a drag. Window translation and input scaling happen once
//! at their respective boundaries.
use super::{
    page, page_presentation::Document, routing::SurfaceRoute, viewport::Viewport, TOOLBAR,
};
use compositor::frame::{Selection, SelectionBound, SelectionBoundType as Kind};
use interaction::input_events::{Offset, TouchEvent, TouchEventType, TouchPointState};
use interaction::mutation::SelectionEdit;
use std::cell::Cell;

const DIAMETER: f64 = 18.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Handle {
    pub kind: Kind,
    pub visible: bool,
    tip: Offset,
    line: Offset,
}

impl Handle {
    fn from_bound(bound: &SelectionBound, to_dip: f64) -> Self {
        let tip = Offset {
            x: f64::from(bound.edge_end.x()) * to_dip,
            y: f64::from(bound.edge_end.y()) * to_dip,
        };
        let line = Offset {
            x: (tip.x + f64::from(bound.edge_start.x()) * to_dip) * 0.5,
            y: (tip.y + f64::from(bound.edge_start.y()) * to_dip) * 0.5,
        };
        Self {
            kind: bound.kind,
            visible: bound.visible,
            tip,
            line,
        }
    }

    pub fn origin(self) -> Offset {
        let inset = match self.kind {
            Kind::LEFT => DIAMETER,
            Kind::RIGHT => 0.,
            _ => DIAMETER * 0.5,
        };
        Offset {
            x: self.tip.x - inset,
            y: self.tip.y,
        }
    }

    // touch_handle.cc:177-193. Never steal a down in the text line above
    // the drawable. The contact ellipse can extend the hit area elsewhere.
    fn hit(self, point: Offset, radius: f64) -> bool {
        let origin = self.origin();
        let dx = (point.x - origin.x - DIAMETER * 0.5).abs() - DIAMETER * 0.5;
        let dy = point.y - origin.y - DIAMETER;
        point.y >= origin.y && dx.max(0.).hypot(dy.max(0.)) <= radius
    }

    fn distance(self, point: Offset) -> f64 {
        let origin = self.origin();
        (point.x - origin.x - DIAMETER * 0.5).hypot(point.y - origin.y - DIAMETER * 0.5)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Handles(pub [Option<Handle>; 2]);

impl Handles {
    // GetViewportSelection divides screen pixels by the cc raster scale.
    // Page::widget's artifact viewport has already folded layout zoom into
    // Paint, so that scale can differ from the window's physical DPR.
    pub fn from_selection(
        bounds: &Selection<SelectionBound>,
        raster_scale: f64,
        window_scale: f64,
    ) -> Self {
        let to_dip = raster_scale / window_scale;
        match bounds.start.kind {
            Kind::LEFT | Kind::RIGHT if matches!(bounds.end.kind, Kind::LEFT | Kind::RIGHT) => {
                Self([
                    Some(Handle::from_bound(&bounds.start, to_dip)),
                    Some(Handle::from_bound(&bounds.end, to_dip)),
                ])
            }
            Kind::CENTER => Self([Some(Handle::from_bound(&bounds.start, to_dip)), None]),
            _ => Self::default(),
        }
    }
}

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
                page.send(page::Command::SelectionHandle(edit));
            }
            return Some(Self::Dragging(route.document));
        }
        if let (Self::Dragging(document), Some((page, route))) = (self, target) {
            if route.document == document {
                if let Some(edit) = page
                    .selection
                    .update_drag(event, route.origin, viewport.scale)
                {
                    page.send(page::Command::SelectionHandle(edit));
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

// Android uses themed drawables (HandleViewResources.java:76-113). The
// portable embedder supplies a premultiplied teardrop at the device scale.
pub fn bitmap(kind: Kind, scale: f64) -> (gfx::geometry::Size, Vec<u8>) {
    let n = (DIAMETER * scale).round().clamp(1., 512.) as i32;
    let radius = n as f64 * 0.5;
    let mut pixels = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let dx = x as f64 + 0.5 - radius;
            let dy = y as f64 + 0.5 - radius;
            let corner = dy < 0.
                && match kind {
                    Kind::LEFT => dx > 0.,
                    Kind::RIGHT => dx < 0.,
                    _ => false,
                };
            let coverage = if corner {
                1.
            } else {
                (radius + 0.5 - dx.hypot(dy)).clamp(0., 1.)
            };
            pixels.extend([232., 106., 26., 255.].map(|v| (v * coverage).round() as u8));
        }
    }
    (gfx::geometry::Size::new(n, n), pixels)
}
