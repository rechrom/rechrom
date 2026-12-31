//! A frame's LocalFrameView as EventHandler's managers, DragController and
//! the frame's default actions read it ([`MouseFrame`]): the LocalFrameView /
//! VisualViewport facts are computed here over the frame's borrowed
//! `FrameView` (local_frame_view.cc, visual_viewport.cc); what leaves the
//! renderer goes through the frame's upward doors, as Blink's LocalFrame
//! reaches them: Page::GetChromeClient (drag start, directory enumeration,
//! the file chooser),
//! LocalFrame::Client (the dropped URL's navigation), LocalFrame::
//! GetFrameScheduler (visual-update and animation requests) and the frame
//! tree's FrameHost (LocalFrameView::PaintOutsideOfLifecycle for drag
//! images). Re-exported as `interaction::event_dispatcher::MouseFrame`.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/page/drag_controller.cc (PerformDrag,
//! DoSystemDrag), core/html/forms/file_input_type.cc (directory drops),
//! core/page/autoscroll_controller.cc (ScheduleAnimation),
//! core/frame/local_frame_view.cc, core/frame/visual_viewport.cc.
use std::rc::Rc;

use interaction_default::core::frame::local_frame_client::LocalFrameClient;
use interaction_hit_testing::frame::{
    ChromeClient, FrameHost, FrameScheduler, FrameView, InteractionFrameId, LifecycleTarget,
};
use interaction_input::public::common::input::web_pointer_properties::PointF;

use crate::core::frame::context_menu_coordinates::NativeContextMenuFrameCoordinates;

/// One frame's LocalFrameView for EventHandler's managers: the
/// LocalFrameView / VisualViewport reads over the frame's `FrameView`, plus
/// the frame's upward doors.
pub struct MouseFrame {
    /// The frame tree's host the frame's view is read through.
    pub host: Rc<dyn FrameHost>,
    /// The frame's identity.
    pub frame: InteractionFrameId,
    /// Page::GetChromeClient().
    pub chrome: Rc<dyn ChromeClient>,
    /// LocalFrame::Client().
    pub client: Rc<dyn LocalFrameClient>,
    /// LocalFrame::GetFrameScheduler().
    pub scheduler: Rc<dyn FrameScheduler>,
}

pub type MouseFrameGeometryRef = Rc<MouseFrame>;

impl MouseFrame {
    pub fn new(
        host: Rc<dyn FrameHost>,
        frame: InteractionFrameId,
        chrome: Rc<dyn ChromeClient>,
        client: Rc<dyn LocalFrameClient>,
        scheduler: Rc<dyn FrameScheduler>,
    ) -> Self {
        Self {
            host,
            frame,
            chrome,
            client,
            scheduler,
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
    /// MouseEvent::ComputeRelativePosition (mouse_event.cc:457-526).
    /// Resolve the raw target lazily, after any changes made by earlier
    /// listeners. Never retain a LayoutObject on a script-owned event.
    pub fn MouseRelativePosition(
        &self,
        node: u64,
        absolute: PointF,
        page: PointF,
    ) -> Option<(Option<PointF>, PointF)> {
        self.host.UpdateLifecycle(self.frame, LifecycleTarget::StyleAndLayout).ok()?;
        self.Read(|view| {
            let layout = view.LayoutOutput()?;
            let zoom = view.LayoutZoomFactor();
            let mut object = layout.MouseCoordinateLayout(node);
            // FindTargetLayoutObject, mouse_event.cc:63-76.
            if object.as_ref().is_some_and(|o| o.IsSVG()) {
                while let Some(o) = object.as_ref().filter(|o| !o.IsSVGRoot()) {
                    object = o.Parent();
                }
            }
            let offset = object.as_ref().map(|o| {
                let local = layout.MouseLocalPoint(o, absolute);
                let (left, top) = o.BorderOffset().unwrap_or_default();
                PointF::new((local.x() - left) / zoom, (local.y() - top) / zoom)
            });
            // A node without a box still has its nearest ancestor's layer.
            if object.is_none() {
                let document = view.dom.GetDocument();
                let mut index = document.FindNodeById(node)?;
                while object.is_none() {
                    index = document.Node(index).Parent()?;
                    object = layout.MouseCoordinateLayout(document.Node(index).Id());
                }
            }
            let (x, y) = layout.MouseLayerOrigin(object.as_ref()?);
            let (sx, sy) = view.layout.Pointer().MouseLayoutViewportScrollOffset().unwrap_or_default();
            let layer = PointF::new(
                (page.x() * zoom - sx - x) / zoom,
                (page.y() * zoom - sy - y) / zoom,
            );
            Some((offset, layer))
        }).flatten()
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

    // ---- The frame's upward doors. ----

    /// DragController::PerformDrag's navigation of the local root to a
    /// dropped URL (drag_controller.cc: FrameLoadRequest with no origin
    /// window, LocalFrame::Navigate): the first URL in the foreground, later
    /// ones in the background; `user_activation` is the frame's transient
    /// activation.
    pub fn LoadDroppedURL(&self, url: &str, foreground: bool, user_activation: bool) {
        self.client
            .NavigateDroppedURL(url, foreground, user_activation)
    }
    /// HTMLInputElement's upload-button active state changed under a drag
    /// (FileInputType::SetCanReceiveDroppedFiles): the frame's DOM already
    /// marked the style change; its view schedules the visual update
    /// (LocalFrameView::ScheduleAnimation).
    pub fn DragTargetStateChanged(&self) {
        self.scheduler.ScheduleVisualUpdate(self.frame)
    }
    /// FileInputType's webkitdirectory drop: ChromeClient's
    /// EnumerateChosenDirectory for `directory` dropped on `target`.
    pub fn EnumerateDroppedDirectory(
        &self,
        target: u64,
        directory: std::sync::Arc<fileapi::File>,
    ) -> bool {
        self.chrome
            .EnumerateDroppedDirectory(self.frame, target, directory)
    }
    /// FileInputType::OpenPopupView's probe::FileChooserOpened for the file
    /// input `input` of this frame's Document `document`
    /// (file_input_type.cc:198-207).
    pub fn FileChooserOpened(
        &self,
        document: u128,
        input: u64,
        multiple: bool,
    ) -> interaction_hit_testing::frame::FileChooserProbe {
        self.chrome
            .FileChooserOpened(self.frame, document, input, multiple)
    }
    /// FileInputType::OpenPopupView's chrome_client->OpenFileChooser(
    /// document.GetFrame(), NewFileChooser(params)) (file_input_type.cc:
    /// 209-231).
    pub fn OpenFileChooser(
        &self,
        request: interaction_hit_testing::frame::FileChooserRequest,
    ) -> bool {
        self.chrome.OpenFileChooser(self.frame, request)
    }
    /// ColorInputType::OpenPopupView's chrome_client->OpenColorChooser(
    /// document.GetFrame(), this, ValueAsColor()) (color_input_type.cc:
    /// 280-284).
    pub fn OpenColorChooser(
        &self,
        request: interaction_hit_testing::frame::ColorChooserRequest,
    ) -> bool {
        self.chrome.OpenColorChooser(self.frame, request)
    }
    /// LayoutBox's autoscroll box for `node` of this frame (LayoutBox::
    /// FindAutoscrollable and the autoscroll geometry, autoscroll_controller
    /// .cc), over the frame's Layout through its FrameHost.
    pub fn AutoscrollLayoutForNode(
        &self,
        node: u64,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>>
    {
        crate::event_handling_unit::autoscroll_box::AutoscrollBox::ForNode(
            self.host.clone(),
            self.frame,
            node,
        )
    }
    /// ChromeClient::ScheduleAnimation(frame view) for the autoscroll
    /// (AutoscrollController::StartAutoscroll): the next BeginFrame runs
    /// AutoscrollController::Animate.
    pub fn ScheduleAutoscrollAnimation(&self) {
        self.scheduler.RequestAnimationFrame(self.frame)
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
