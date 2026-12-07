//! The embedding's LocalFrameView / DragController / AutoscrollController
//! frame facts (the Page's `MouseFrameGeometry`), read by EventHandler's
//! managers, DragController's ChromeClient (`page_chrome_client`) and the
//! frame's default actions; re-exported as
//! `interaction::event_dispatcher::MouseFrameGeometry`.
use std::rc::Rc;

use interaction_input::public::common::input::web_pointer_properties::PointF;

/// The Page-owned, platform-neutral LocalFrameView facts consumed while a
/// native MouseEvent is initialized. The provider may read the resident Layout
/// owner, but exposes neither LayoutEngine nor a copied layout tree.
pub trait MouseFrameGeometry {
    fn AcceptsLoadDrops(&self) -> bool {
        false
    }
    fn LoadDroppedURL(&self, url: &str, foreground: bool, user_activation: bool);
    fn DragTargetStateChanged(&self);
    fn EnumerateDroppedDirectory(
        &self,
        _target: u64,
        _directory: std::sync::Arc<fileapi::File>,
    ) -> bool {
        false
    }

    fn NodeDragImage(
        &self,
        _node: u64,
    ) -> std::io::Result<
        Option<
            std::sync::Arc<interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap>,
        >,
    > {
        Ok(None)
    }
    fn SelectionDragOverlay(
        &self,
    ) -> std::io::Result<interaction_default::core::page::drag_controller::DragOverlay> {
        Ok(Default::default())
    }
    fn ResourceDragImage(
        &self,
        _node: u64,
        _size: (i32, i32),
    ) -> std::io::Result<
        Option<
            std::sync::Arc<interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap>,
        >,
    > {
        Ok(None)
    }
    fn LinkDragImage(
        &self,
        _url: &str,
        _label: &[u16],
    ) -> std::io::Result<
        Option<
            std::sync::Arc<interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap>,
        >,
    > {
        Ok(None)
    }
    fn HasContentLayout(&self) -> bool {
        false
    }
    /// DragController's frame → viewport mapping of a drag image origin:
    /// LocalFrameView::ConvertToRootFrame, then
    /// VisualViewport::RootFrameToViewport, rounded to the nearest point.
    fn DragFrameToViewport(
        &self,
        point: gfx::Point,
    ) -> Option<gfx::Point> {
        let point = self.NonLocatedPointToRootFrame(point)?;
        let point = self.RootFrameToViewport(PointF::new(point.x() as f32, point.y() as f32))?;
        Some(gfx::Point::new(
            point.x().round() as i32,
            point.y().round() as i32,
        ))
    }

    fn AutoscrollLayoutForNode(
        &self,
        _node: u64,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>>
    {
        None
    }
    fn ScheduleAutoscrollAnimation(&self);

    fn StartSystemDrag(
        &self,
        _request: interaction_default::core::page::drag_controller::SystemDragRequest,
    ) -> interaction_default::core::page::drag_controller::SystemDragSupport {
        interaction_default::core::page::drag_controller::SystemDragSupport::Unsupported
    }
    /// LocalFrameView's resident LayoutView lent for one call after the
    /// frame's layout is brought up to date (core `LocalFrameView::
    /// WithLayoutOutput`); false without a resident layout result.
    fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::result::LayoutOutput<'_>)) -> bool;
    /// SimulatedEventUtil's live LayoutBox border center in root-frame space,
    /// together with that same object's effective zoom. None means no box.
    fn SimulatedClickRootFrameCenter(
        &self,
        _node: u64,
    ) -> Option<(foundation::PhysicalOffset, f32)> {
        None
    }
    fn HasFrameView(&self) -> bool;
    fn LayoutZoomFactor(&self) -> Option<f32>;
    fn DevicePixelRatio(&self) -> Option<f64>;
    fn LayoutViewportScrollOffset(&self) -> Option<(i32, i32)>;
    fn HasLayoutObject(&self, node_id: u64) -> bool;
    /// Element::IsKeyboardFocusableScroller reads the resident LayoutBox;
    /// expose only that derived source fact, never the Layout owner itself.
    fn IsUserScrollable(&self, node_id: u64) -> bool;
    /// Native LayoutObject::IsCanvas for Element focus fallback content.
    fn IsCanvasLayoutObject(&self, node_id: u64) -> bool;
    fn ConvertFromRootFrame(&self, point: PointF) -> Option<PointF>;
    /// VisualViewport's point conversion over the retained scale/scroll owner.
    fn RootFrameToViewport(&self, _point: PointF) -> Option<PointF> {
        None
    }
    fn PointerLockPosition(&self) -> Option<(PointF, PointF)>;
    /// Canonical FrameView/VisualViewport/widget values. Missing native screen
    /// origin is an unavailable capability, never a guessed last-event delta.
    fn NonLocatedContextMenuCoordinates(
        &self,
    ) -> Option<crate::core::frame::context_menu_coordinates::NativeContextMenuFrameCoordinates>;
    /// LocalFrameView::ConvertFromRootFrame(gfx::Rect): each corner through
    /// ConvertFromRootFrame (the identity for the root view), then the
    /// enclosing integer rect of the mapped corners.
    fn NonLocatedRectFromRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect> {
        let points = [
            (rect.x(), rect.y()),
            (rect.right(), rect.y()),
            (rect.x(), rect.bottom()),
            (rect.right(), rect.bottom()),
        ]
        .map(|(x, y)| self.ConvertFromRootFrame(PointF::new(x as f32, y as f32)))
        .into_iter()
        .collect::<Option<Vec<_>>>()?;
        let left = points.iter().map(|point| point.x()).fold(f32::INFINITY, f32::min).floor();
        let top = points.iter().map(|point| point.y()).fold(f32::INFINITY, f32::min).floor();
        let right = points
            .iter()
            .map(|point| point.x())
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        let bottom = points
            .iter()
            .map(|point| point.y())
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        Some(gfx::Rect::new(
            gfx::Point::new(left as i32, top as i32),
            gfx::Size::new((right - left) as i32, (bottom - top) as i32),
        ))
    }
    fn NonLocatedPointToRootFrame(
        &self,
        point: gfx::Point,
    ) -> Option<gfx::Point>;
    fn NonLocatedRectToRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect>;
}

pub type MouseFrameGeometryRef = Rc<dyn MouseFrameGeometry>;
