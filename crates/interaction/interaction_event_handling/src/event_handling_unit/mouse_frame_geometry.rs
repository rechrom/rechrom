//! A frame's LocalFrameView as EventHandler's managers, DragController's
//! ChromeClient (`page_chrome_client`) and the frame's default actions read
//! it ([`MouseFrame`]): the LocalFrameView / VisualViewport facts are
//! computed here over the frame's borrowed `FrameView` (local_frame_view.cc,
//! visual_viewport.cc); only the embedder's remaining drop, drag, autoscroll
//! and pointer-lock services cross the [`MouseFrameGeometry`] facet.
//! Re-exported as `interaction::event_dispatcher::{MouseFrameGeometry,
//! MouseFrame}`.
use std::rc::Rc;

use interaction_hit_testing::frame::{FrameHost, FrameView, InteractionFrameId, LifecycleTarget};
use interaction_input::public::common::input::web_pointer_properties::PointF;

use crate::core::frame::context_menu_coordinates::NativeContextMenuFrameCoordinates;

/// The embedder's LocalFrame / LocalFrameClient / ChromeClient services a
/// frame's drop, drag and autoscroll still call: Page navigation and
/// directory enumeration for drops, the platform drag session, the drag
/// images painted outside the lifecycle (LocalFrameView::
/// PaintOutsideOfLifecycle), the autoscroll layout (Layout's scroll
/// mutation through the frame's scroll owner) and its animation request
/// (PageAnimator). The frame's layout read and pointer lock are computed in
/// [`MouseFrame`].
// Kept: embedder service (DragController's LocalFrameClient / ChromeClient
// calls and LocalFrameView's autoscroll owners; implemented in browser).
pub trait MouseFrameGeometry {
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
}

/// One frame's LocalFrameView for EventHandler's managers: the
/// LocalFrameView / VisualViewport reads over the frame's `FrameView`, plus
/// the embedder's [`MouseFrameGeometry`] services.
pub struct MouseFrame {
    /// The embedder's drop / drag / autoscroll services of the frame.
    pub embedder: Rc<dyn MouseFrameGeometry>,
    /// The frame tree's host the frame's view is read through.
    pub host: Rc<dyn FrameHost>,
    /// The frame's identity.
    pub frame: InteractionFrameId,
}

pub type MouseFrameGeometryRef = Rc<MouseFrame>;

impl MouseFrame {
    pub fn new(
        embedder: Rc<dyn MouseFrameGeometry>,
        host: Rc<dyn FrameHost>,
        frame: InteractionFrameId,
    ) -> Self {
        Self {
            embedder,
            host,
            frame,
        }
    }

    /// The frame's view for one read; None while the frame is detached or
    /// an owner it borrows is busy.
    fn Read<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Option<T> {
        (*self.host).ReadFrameView(self.frame, read).ok()
    }

    // ---- LocalFrameView / VisualViewport reads over the FrameView. ----

    /// LocalFrame::View() with an active Document and a resident LayoutView.
    pub fn HasFrameView(&self) -> bool {
        self.Read(HasFrameView).unwrap_or(false)
    }
    /// LocalFrameView's content LayoutView: the main frame's logical scroll
    /// LayoutView, a child frame's resident LayoutView.
    pub fn HasContentLayout(&self) -> bool {
        self.Read(|view| {
            if view.IsMainFrame() {
                view.layout.Scroll().LogicalScrollLayoutView().is_some()
            } else {
                HasFrameView(view)
            }
        })
        .unwrap_or(false)
    }
    /// WebViewClient::AcceptsLoadDrops (DragController::PerformDrag).
    pub fn AcceptsLoadDrops(&self) -> bool {
        self.Read(|view| view.page.accepts_load_drops)
            .unwrap_or(false)
    }
    /// LocalFrame::LayoutZoomFactor.
    pub fn LayoutZoomFactor(&self) -> Option<f32> {
        self.Read(|view| view.LayoutZoomFactor())
    }
    /// LocalFrame::DevicePixelRatio.
    pub fn DevicePixelRatio(&self) -> Option<f64> {
        self.Read(|view| view.view.device_pixel_ratio)
    }
    /// The LayoutView's layout-viewport scroll offset, as MouseEvent's
    /// pageX/pageY read it.
    pub fn LayoutViewportScrollOffset(&self) -> Option<(i32, i32)> {
        self.Read(|view| view.layout.Pointer().MouseLayoutViewportScrollOffsetInt())
            .flatten()
    }
    /// Node::GetLayoutObject is not null (EventHandler registry layout).
    pub fn HasLayoutObject(&self, node_id: u64) -> bool {
        self.Read(|view| {
            view.layout
                .EventRegistry()
                .EventRegistryLayout(Some(node_id))
                .is_some()
        })
        .unwrap_or(false)
    }
    /// SimulatedEventUtil's live LayoutBox border center in root-frame space,
    /// together with that same object's effective zoom. None means no box.
    pub fn SimulatedClickRootFrameCenter(
        &self,
        node: u64,
    ) -> Option<(foundation::PhysicalOffset, f32)> {
        self.Read(|view| {
            let (point, zoom) = {
                let pointer = view.layout.Pointer();
                let object = pointer.MouseCoordinateLayout(node)?;
                pointer.SimulatedClickRootFrameCenter(&object)?
            };
            // LocalFrameView::ConvertToRootFrame.
            let point =
                view.ConvertToRootFrame(gfx::PointF::new(point.left.ToFloat(), point.top.ToFloat()));
            Some((
                foundation::PhysicalOffset::new(
                    foundation::LayoutUnit::FromFloatRound(point.x()),
                    foundation::LayoutUnit::FromFloatRound(point.y()),
                ),
                zoom,
            ))
        })
        .flatten()
    }
    /// LocalFrameView::ConvertFromRootFrame through the parent frame views;
    /// the identity for the root view (ParentFrameView() == nullptr).
    pub fn ConvertFromRootFrame(&self, point: PointF) -> Option<PointF> {
        self.Read(|view| {
            if !HasFrameView(view) {
                return None;
            }
            view.ConvertFromRootFrame(point)
        })
        .flatten()
    }
    /// VisualViewport::RootFrameToViewport (visual_viewport.cc:1098-1104).
    pub fn RootFrameToViewport(&self, point: PointF) -> Option<PointF> {
        self.Read(|view| HasFrameView(view).then(|| view.RootFrameToViewport(point)))
            .flatten()
    }
    /// Canonical FrameView / VisualViewport / widget values. Missing native
    /// screen origin is an unavailable capability, never a guessed last-event
    /// delta.
    pub fn NonLocatedContextMenuCoordinates(&self) -> Option<NativeContextMenuFrameCoordinates> {
        self.Read(NonLocatedContextMenuCoordinates).flatten()
    }
    /// LocalFrameView::ConvertToRootFrame(gfx::Point) of the frame's view.
    pub fn NonLocatedPointToRootFrame(&self, point: gfx::Point) -> Option<gfx::Point> {
        self.Read(|view| HasFrameView(view).then(|| view.ConvertToRootFramePoint(point)))
            .flatten()
    }
    /// LocalFrameView::ConvertToRootFrame(gfx::Rect) of the frame's view.
    pub fn NonLocatedRectToRootFrame(&self, rect: gfx::Rect) -> Option<gfx::Rect> {
        self.Read(|view| HasFrameView(view).then(|| view.ConvertToRootFrameIntRect(rect)))
            .flatten()
    }
    /// LocalFrameView::ConvertFromRootFrame(gfx::Rect): each corner through
    /// ConvertFromRootFrame (the identity for the root view), then the
    /// enclosing integer rect of the mapped corners.
    pub fn NonLocatedRectFromRootFrame(&self, rect: gfx::Rect) -> Option<gfx::Rect> {
        self.Read(|view| {
            if !HasFrameView(view) {
                return None;
            }
            view.ConvertFromRootFrameIntRect(rect)
        })
        .flatten()
    }
    /// DragController's frame → viewport mapping of a drag image origin:
    /// LocalFrameView::ConvertToRootFrame, then
    /// VisualViewport::RootFrameToViewport, rounded to the nearest point.
    pub fn DragFrameToViewport(&self, point: gfx::Point) -> Option<gfx::Point> {
        self.Read(|view| {
            if !HasFrameView(view) {
                return None;
            }
            let point = view.ConvertToRootFramePoint(point);
            let point =
                view.RootFrameToViewport(PointF::new(point.x() as f32, point.y() as f32));
            Some(gfx::Point::new(
                point.x().round() as i32,
                point.y().round() as i32,
            ))
        })
        .flatten()
    }

    // ---- The embedder's services. ----

    pub fn LoadDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        self.embedder.LoadDroppedURL(url, foreground, user_activation)
    }
    pub fn DragTargetStateChanged(&self) {
        self.embedder.DragTargetStateChanged()
    }
    pub fn EnumerateDroppedDirectory(
        &self,
        target: u64,
        directory: std::sync::Arc<fileapi::File>,
    ) -> bool {
        self.embedder.EnumerateDroppedDirectory(target, directory)
    }
    pub fn NodeDragImage(
        &self,
        node: u64,
    ) -> std::io::Result<
        Option<
            std::sync::Arc<interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap>,
        >,
    > {
        self.embedder.NodeDragImage(node)
    }
    pub fn SelectionDragOverlay(
        &self,
    ) -> std::io::Result<interaction_default::core::page::drag_controller::DragOverlay> {
        self.embedder.SelectionDragOverlay()
    }
    pub fn ResourceDragImage(
        &self,
        node: u64,
        size: (i32, i32),
    ) -> std::io::Result<
        Option<
            std::sync::Arc<interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap>,
        >,
    > {
        self.embedder.ResourceDragImage(node, size)
    }
    pub fn LinkDragImage(
        &self,
        url: &str,
        label: &[u16],
    ) -> std::io::Result<
        Option<
            std::sync::Arc<interaction_event_dispatch::core::clipboard::data_transfer::DragImageBitmap>,
        >,
    > {
        self.embedder.LinkDragImage(url, label)
    }
    pub fn AutoscrollLayoutForNode(
        &self,
        node: u64,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>>
    {
        self.embedder.AutoscrollLayoutForNode(node)
    }
    pub fn ScheduleAutoscrollAnimation(&self) {
        self.embedder.ScheduleAutoscrollAnimation()
    }
    pub fn StartSystemDrag(
        &self,
        request: interaction_default::core::page::drag_controller::SystemDragRequest,
    ) -> interaction_default::core::page::drag_controller::SystemDragSupport {
        self.embedder.StartSystemDrag(request)
    }
    /// LocalFrameView's resident LayoutView lent for one call after
    /// Document::UpdateStyleAndLayout of the frame (the frame's lifecycle
    /// door, then one view read); false without a resident layout result.
    pub fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::result::LayoutOutput<'_>)) -> bool {
        if self
            .host
            .UpdateLifecycle(self.frame, LifecycleTarget::StyleAndLayout)
            .is_err()
        {
            return false;
        }
        self.Read(|view| match view.LayoutOutput() {
            Some(output) => {
                read(output);
                true
            }
            None => false,
        })
        .unwrap_or(false)
    }
    /// PointerLockController::GetPointerLockPosition (pointer_lock_controller
    /// .cc): the Page has no PointerLockController, so no element holds the
    /// lock.
    pub fn PointerLockPosition(&self) -> Option<(PointF, PointF)> {
        None
    }
}

/// LocalFrame::View() with an active Document and a resident LayoutView.
pub fn HasFrameView(view: &FrameView<'_>) -> bool {
    view.view.has_view && view.LayoutOutput().is_some()
}

/// The non-located context menu's frame coordinates (event_handler.cc
/// ShowNonLocatedContextMenu): the local root's widget and VisualViewport,
/// which has no pinch scale or offset here, as recorded by the compositor
/// metadata producer. Only the main frame is the outermost main frame.
pub fn NonLocatedContextMenuCoordinates(
    view: &FrameView<'_>,
) -> Option<NativeContextMenuFrameCoordinates> {
    if !HasFrameView(view) {
        return None;
    }
    let widget = view.page.widget_screen?;
    let coordinates = NativeContextMenuFrameCoordinates {
        visual_viewport_offset: gfx::PointF::default(),
        visual_viewport_scale: 1.0,
        visual_viewport_size: view.page.widget_viewport_size,
        widget_screen_origin_dip: widget.screen_origin_dip,
        blink_to_dip_scale: widget.blink_to_dip_scale,
        outermost_main_frame: view.IsMainFrame(),
    };
    coordinates.IsValid().then_some(coordinates)
}
