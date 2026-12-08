//! LocalFrameView and VisualViewport coordinate conversions over a
//! [`FrameView`] (local_frame_view.cc ConvertToRootFrame /
//! ConvertFromRootFrame / ViewportToFrame; visual_viewport.cc
//! ViewportToRootFrame / RootFrameToViewport / VisibleRect).
//!
//! A frame view converts through its parent view (`ParentFrameView()`: the
//! owner element's content box in the parent LayoutView) until the root
//! frame view, which has no parent view and converts nothing. One walk serves
//! every frame; the main frame is the walk's end, not a separate case.
use super::frame_view::FrameView;
use crate::resident::query_services::ResidentQueryViewport;

impl FrameView<'_> {
    /// LocalFrameView::ConvertToRootFrame(gfx::PointF). A frame whose parent
    /// view or owner box is not prepared keeps the point (the caller's
    /// lifecycle barrier normally rules that out).
    pub fn ConvertToRootFrame(&self, point: gfx::PointF) -> gfx::PointF {
        let Some(parent) = self.tree.Parent(self.frame) else {
            return point;
        };
        let Some(owner) = self.tree.OwnerElement(self.frame) else {
            return point;
        };
        self.tree
            .ReadFrame(parent, |parent| {
                let point = parent
                    .LayoutOutput()?
                    .Node(owner.Id())?
                    .EmbeddedContentPointToDocument(point);
                Some(parent.ConvertToRootFrame(point))
            })
            .ok()
            .flatten()
            .unwrap_or(point)
    }

    /// LocalFrameView::ConvertToRootFrame(gfx::RectF).
    pub fn ConvertToRootFrameRect(&self, rect: gfx::RectF) -> gfx::RectF {
        let Some(parent) = self.tree.Parent(self.frame) else {
            return rect;
        };
        let Some(owner) = self.tree.OwnerElement(self.frame) else {
            return rect;
        };
        self.tree
            .ReadFrame(parent, |parent| {
                let rect = parent
                    .LayoutOutput()?
                    .Node(owner.Id())?
                    .EmbeddedContentRectToDocument(rect);
                Some(parent.ConvertToRootFrameRect(rect))
            })
            .ok()
            .flatten()
            .unwrap_or(rect)
    }

    /// LocalFrameView::ConvertFromRootFrame(gfx::PointF): the parent view
    /// converts first, then the owner element's content box. None while an
    /// ancestor has no prepared layout or owner.
    pub fn ConvertFromRootFrame(&self, point: gfx::PointF) -> Option<gfx::PointF> {
        let Some(parent) = self.tree.Parent(self.frame) else {
            return Some(point);
        };
        let owner = self.tree.OwnerElement(self.frame)?;
        self.tree
            .ReadFrame(parent, |parent| {
                let point = parent.ConvertFromRootFrame(point)?;
                parent
                    .LayoutOutput()?
                    .Node(owner.Id())?
                    .DocumentPointToEmbeddedContent(point)
            })
            .ok()
            .flatten()
    }

    /// LocalFrameView::ConvertToRootFrame(gfx::Point), rounded to the
    /// nearest point.
    pub fn ConvertToRootFramePoint(&self, point: gfx::Point) -> gfx::Point {
        let result = self.ConvertToRootFrame(gfx::PointF::new(point.x() as f32, point.y() as f32));
        gfx::Point::new(result.x().round() as i32, result.y().round() as i32)
    }

    /// LocalFrameView::ConvertToRootFrame(gfx::Rect): the enclosing integer
    /// rect of the converted rect.
    pub fn ConvertToRootFrameIntRect(&self, rect: gfx::Rect) -> gfx::Rect {
        let result = self.ConvertToRootFrameRect(gfx::RectF::new(
            gfx::PointF::new(rect.x() as f32, rect.y() as f32),
            gfx::SizeF::new(rect.width() as f32, rect.height() as f32),
        ));
        gfx::Rect::new(
            gfx::Point::new(result.x().floor() as i32, result.y().floor() as i32),
            gfx::Size::new(result.width().ceil() as i32, result.height().ceil() as i32),
        )
    }

    /// LocalFrameView::ConvertFromRootFrame(gfx::Rect): each corner through
    /// ConvertFromRootFrame, then the enclosing integer rect of the mapped
    /// corners.
    pub fn ConvertFromRootFrameIntRect(&self, rect: gfx::Rect) -> Option<gfx::Rect> {
        let points = [
            (rect.x(), rect.y()),
            (rect.right(), rect.y()),
            (rect.x(), rect.bottom()),
            (rect.right(), rect.bottom()),
        ]
        .map(|(x, y)| self.ConvertFromRootFrame(gfx::PointF::new(x as f32, y as f32)))
        .into_iter()
        .collect::<Option<Vec<_>>>()?;
        let left = points.iter().map(|p| p.x()).fold(f32::INFINITY, f32::min).floor();
        let top = points.iter().map(|p| p.y()).fold(f32::INFINITY, f32::min).floor();
        let right = points.iter().map(|p| p.x()).fold(f32::NEG_INFINITY, f32::max).ceil();
        let bottom = points.iter().map(|p| p.y()).fold(f32::NEG_INFINITY, f32::max).ceil();
        Some(gfx::Rect::new(
            gfx::Point::new(left as i32, top as i32),
            gfx::Size::new((right - left) as i32, (bottom - top) as i32),
        ))
    }

    /// VisualViewport::ViewportToRootFrame (visual_viewport.cc).
    pub fn ViewportToRootFrame(&self, point: gfx::PointF) -> gfx::PointF {
        let scale = self.page.page_scale;
        let offset = self.page.visual_viewport_offset;
        gfx::PointF::new(
            point.x() / scale + offset.x(),
            point.y() / scale + offset.y(),
        )
    }

    /// VisualViewport::RootFrameToViewport (visual_viewport.cc:1098-1104).
    pub fn RootFrameToViewport(&self, point: gfx::PointF) -> gfx::PointF {
        let scale = self.page.page_scale;
        let offset = self.page.visual_viewport_offset;
        gfx::PointF::new(
            (point.x() - offset.x()) * scale,
            (point.y() - offset.y()) * scale,
        )
    }

    /// LocalFrameView::ViewportToFrame(gfx::PointF): VisualViewport to the
    /// root frame, then ConvertFromRootFrame.
    pub fn ViewportToFrame(&self, point: gfx::PointF) -> Option<gfx::PointF> {
        self.ConvertFromRootFrame(self.ViewportToRootFrame(point))
    }

    /// LocalFrameView::InputEventsScaleFactor (local_frame_view.cc:2082-2085):
    /// the page scale times the device-emulation scale. The Page runs with an
    /// inactive VisualViewport for input (scale 1) and no device emulation,
    /// as the embedder's widget conversion does today; CSS/layout zoom is
    /// deliberately not this scale.
    pub fn InputEventsScaleFactor(&self) -> f32 {
        1.0
    }

    /// LocalFrameView::VisibleContentRect(kExcludeScrollbars) as the
    /// editing cursor reads it: the VisualViewport's visible rect for a
    /// scalable main frame (visual_viewport.cc:440-453), else the LayoutView
    /// scroller's visible content rect.
    pub fn VisibleContentRectExcludingScrollbars(&self) -> Option<gfx::RectF> {
        if self.view.is_main_frame && self.page.page_scalable {
            let scale = self.page.page_scale;
            let offset = self.page.visual_viewport_offset;
            let size = self.page.visual_viewport_size;
            return Some(gfx::RectF::new(
                gfx::PointF::new(offset.x(), offset.y()),
                gfx::SizeF::new(size.width() as f32 / scale, size.height() as f32 / scale),
            ));
        }
        self.LayoutOutput()?.CursorVisibleContentRectExcludingScrollbars()
    }
}

/// The frame view's conversions as the resident hit-test services read them
/// (touch adjustment's root-frame candidates).
impl ResidentQueryViewport for FrameView<'_> {
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
    fn LocalFramePointToRootFrame(&self, point: gfx::Point) -> gfx::Point {
        self.ConvertToRootFramePoint(point)
    }
    fn LocalFrameRectToRootFrame(&self, rect: gfx::Rect) -> gfx::Rect {
        self.ConvertToRootFrameIntRect(rect)
    }
}
