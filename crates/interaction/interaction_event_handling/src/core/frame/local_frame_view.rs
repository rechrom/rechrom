//! The LocalFrameView, Page and VisualViewport leaves the frame's input
//! managers read (core/frame/local_frame_view.h, core/page/page.h,
//! core/frame/visual_viewport.h, core/frame/settings.h), lent by the frame's
//! dispatcher for one call (`LocalFrameEventDispatch::View`,
//! `LocalFrameEventDispatch::GetPage`). Each answers a genuine embedding
//! fact (the frame view's coordinate mapping and lifecycle, its scrollable
//! areas, the Page's focus/cursor/pointer-lock state, its Settings and its
//! visual viewport); the managers' algorithms stay in core/input.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::core::input::gesture_manager::{GestureScrollableArea, GestureSettings};
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_input::public::common::input::web_pointer_properties::PointF;

/// LocalFrame::View() (local_frame.h): present only while the frame has a
/// LocalFrameView.
// Kept: Blink LocalFrameView, impl in interaction (PageLocalFrameView over the frame's FrameView).
pub trait LocalFrameView {
    /// LocalFrameView::ConvertFromRootFrame(gfx::PointF) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertFromRootFrame(&self, point: PointF) -> Option<PointF>;
    /// LocalFrameView::UpdateAllLifecyclePhasesExceptPaint
    /// (local_frame_view.cc); false when the frame's lifecycle could not be
    /// brought up to date (the failure is recorded for the input).
    fn UpdateAllLifecyclePhasesExceptPaint(&self) -> bool;
    /// LocalFrameView::ScrollableAreas() (local_frame_view.h
    /// scrollable_areas_).
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>>;
    /// The frame's resident LayoutView (LocalFrameView::GetLayoutView() and
    /// the LayoutObjects its Nodes own), lent for one call as the borrowed
    /// `layout::result::LayoutOutput` after the frame's layout is current, as
    /// interaction_editing's editing_position_context reads it. False (and
    /// `read` not run) when the frame has no resident layout result. No
    /// borrow survives the call.
    fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::result::LayoutOutput<'_>)) -> bool;
    /// LocalFrameView::ConvertToRootFrame(gfx::Rect) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertToRootFrame(&self, rect: gfx::Rect) -> Option<gfx::Rect>;
    /// LocalFrameView::ConvertFromRootFrame(gfx::Rect) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertRectFromRootFrame(
        &self,
        rect: gfx::Rect,
    ) -> Option<gfx::Rect>;
    /// LocalFrameView::ConvertToRootFrame(gfx::Point) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertPointToRootFrame(
        &self,
        point: gfx::Point,
    ) -> Option<gfx::Point>;
    /// LocalFrameView::FrameToViewport(gfx::Point) (local_frame_view.cc),
    /// as DragController::StartDrag places the drag image; None when the
    /// view's coordinate owner is unavailable.
    fn FrameToViewport(&self, point: gfx::Point) -> Option<gfx::Point>;

    // The LayoutView geometry PointerEventManager, TouchEventManager and
    // touch adjustment read through frame_->View() (core
    // `pointer_event_manager_frame`). A query the resident geometry cannot
    // answer fails the input at its end and answers as no hit.
    /// LayoutView::HitTest (layout_view.cc) of a point in the frame's
    /// contents over the frame's resident geometry, child frame content
    /// included (event_handling_util::HitTestResultInFrame's request).
    fn HitTest(
        &self,
        location: HitTestLocation,
        request: u32,
    ) -> Option<crate::core::input::event_handler::HitTestResult>;
    /// The rect-based hit test touch adjustment runs around `point` (in the
    /// frame's contents) with `size` (event_handler.cc:1706-1749
    /// HitTestResultAtLocation with a rect location).
    fn HitTestAdjustmentRect(
        &self,
        point: PointF,
        size: foundation::PhysicalSize,
    ) -> Option<(HitTestLocation, crate::core::input::event_handler::HitTestResult)>;
    /// touch_adjustment::FindBestTouchAdjustmentCandidate (touch_adjustment.cc)
    /// over the rect-based `result`, with the candidate filters' DOM facts;
    /// the adjusted node id and point in the frame's contents.
    fn BestTouchAdjustment(
        &self,
        candidate: crate::core::input::touch_adjustment::TouchAdjustmentCandidateType,
        location: &HitTestLocation,
        result: &crate::core::input::event_handler::HitTestResult,
        facts: &crate::core::input::pointer_event_manager_frame::FramePointerFrame<'_, '_>,
    ) -> Option<(u64, gfx::Point)>;
    /// The frame Document's Node with this id, rooted in its live
    /// LayoutObject (the node of a list-based HitTestResult).
    fn HitTestNode(&self, node: u64) -> Option<dom::Node>;
    /// TouchActionUtil::ComputeEffectiveTouchAction (touch_action_util.cc)
    /// of the frame Document's node, the stylus-writable bit included.
    fn EffectiveTouchAction(
        &self,
        node: u64,
        stylus: bool,
    ) -> crate::core::input::pointer_event_manager::PointerTouchAction;
    /// Node::ChildrenOrSiblingsAffectedByActiveOrHover (node.h), read on the
    /// node's ComputedStyle owner.
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool;
    /// EventHandler::GetHitTestRectForAdjustment's size (event_handler.cc:
    /// 1706-1749: the touch area scaled to the frame's contents).
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> (f32, f32);
    /// LocalFrameView::LayoutViewport()->GetScrollOffset()
    /// (touch_event_manager.cc:131-145).
    fn LayoutViewportScrollOffset(&self) -> PointF;
    /// LocalFrame::LayoutZoomFactor() (local_frame.h).
    fn LayoutZoomFactor(&self) -> f32;
    /// The frame view's Scrollbar and PaintLayerScrollableArea owners
    /// PointerEventManager targets and resizes through
    /// (pointer_event_manager.cc:1174-1220, gesture_manager.cc
    /// HandleScrollbarGestureTapOrPress).
    fn ScrollControls(&self) -> Rc<dyn FrameScrollControls>;
    /// The frame Document node's LayoutObject as the Page's
    /// AutoscrollController holds it (autoscroll_controller.h
    /// autoscroll_layout_object_); None without a LayoutBox.
    fn AutoscrollLayoutForNode(
        &self,
        node: u64,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollLayout>>;
}

/// The frame view's Scrollbars and resize areas as PointerEventManager and
/// GestureManager reach them (scrollbar.h HandlePointerEvent /
/// HandleGestureTapOrPress, paint_layer_scrollable_area.h resize).
// Kept: upward facet (LocalFrameView -> the facade's scroll controls). The one facet of its implementing type.
pub trait FrameScrollControls {
    /// The pointer interface of a HitTestResult's Scrollbar.
    fn Scrollbar(
        &self,
        owner: foundation::Persistent<layout::object::Scrollbar>,
    ) -> Rc<dyn crate::core::input::event_handler::Scrollbar>;
    /// Scrollbar::HandleGestureTapOrPress (scrollbar.cc); Err when the
    /// scrollbar's owner failed.
    fn HandleGestureTapOrPress(
        &self,
        owner: foundation::Persistent<layout::object::Scrollbar>,
        event: &interaction_input::public::common::input::web_gesture_event::WebGestureEvent,
    ) -> Result<bool, ()>;
    /// node.GetLayoutObject()->EnclosingLayer()->GetScrollableArea()
    /// (pointer_event_manager.cc:1174-1220).
    fn EnclosingLayerScrollableArea(
        &self,
        node: u64,
    ) -> Option<Rc<dyn crate::core::input::pointer_event_manager::PointerResizeArea>>;
    /// Releases the projections the manager's captures name
    /// (PointerEventManager::Clear).
    fn Clear(&self);
}

/// The frame's Page (page.h) as the input managers read it.
// Kept: upward facet (LocalFrame -> its Page, with the Page's VisualViewport,
// FocusController, ChromeClient and Settings), the one facet of its
// implementing type (the facade's PageLocalFramePage).
pub trait LocalFramePage {
    /// Page::GetSettings() (settings.h), the fields GestureManager and
    /// SelectionController read; None without Settings.
    fn GetSettings(&self) -> Option<GestureSettings>;
    /// Page::GetSettings()'s editing and text fields FrameSelection's
    /// geometry reads (smart insert/delete, EditingBehavior, the UI locale);
    /// None without Settings.
    fn GetTextSettings(
        &self,
    ) -> Option<interaction_editing::core::editing::editing_behavior::InteractionTextSettings>;
    /// The Page's VisualViewport offset/scale/size and the ChromeClient's
    /// widget screen origin and scale (visual_viewport.cc:1062-1087,
    /// chrome_client_impl.cc:609-636) the non-located context menu places
    /// itself with; None when the embedding has not supplied them.
    fn ContextMenuCoordinates(
        &self,
    ) -> Option<super::context_menu_coordinates::NativeContextMenuFrameCoordinates>;
    /// Page::GetFocusController().IsActive() (focus_controller.cc).
    fn IsPageActive(&self) -> bool;
    /// ChromeClient::IsCursorVisible() (chrome_client.h); None without a
    /// client.
    fn IsCursorVisible(&self) -> Option<bool>;
    /// Page::GetPointerLockController().GetElement() is not null
    /// (pointer_lock_controller.h); None without the frame's view owner.
    fn IsPointerLocked(&self) -> Option<bool>;
    /// KeyboardEventManager::GetCurrentModifierState() (platform keyboard
    /// state, keyboard_event_manager.cc): the current input's modifiers.
    fn CurrentModifierState(&self) -> i32;
    /// Page::GetVisualViewport().ViewportToRootFrame(point) and
    /// RootFrameToViewport(point) (visual_viewport.cc); None when the
    /// viewport's scale/offset owner is unavailable.
    fn ViewportToRootFrame(&self, point: PointF) -> Option<PointF>;
    fn RootFrameToViewport(&self, point: PointF) -> Option<PointF>;
    /// Page::GetFocusController().FocusDocumentView(frame,
    /// notify_embedder = true) (focus_controller.cc) for this frame, with the
    /// focus events dispatched through the frame's dispatcher; a missing
    /// FocusController owner fails the input.
    fn FocusDocumentView(&self);
    /// Page::GetDragController() (page.h drag_controller_): the Page's one
    /// DragController, constructed with the Page.
    fn GetDragController(
        &self,
    ) -> Rc<interaction_default::core::page::drag_controller::DragController>;
    /// Page::GetAutoscrollController() (page.h autoscroll_controller_): the
    /// Page's one AutoscrollController, constructed with the Page; its
    /// algorithms borrow the calling frame's services.
    fn GetAutoscrollController(
        &self,
    ) -> Rc<interaction_default::core::page::autoscroll_controller::AutoscrollControllerState>;
    /// Page::GetChromeClient() (page.h) as DragController reaches it (drag
    /// images and StartDragging); None without the frame's client.
    fn GetChromeClient(
        &self,
    ) -> Option<Rc<interaction_default::core::page::chrome_client::DragSourceChromeClient<'_>>>;
    /// frame_->GetPage()->GetChromeClient().WindowToViewportScalar(frame_,
    /// 1.0f) (pointer_event_manager.cc AdjustPointerEvent's device scale).
    fn DeviceScaleFactor(&self) -> f32;
    /// Page::PageScaleFactor() (page.cc), the visual viewport's scale.
    fn PageScaleFactor(&self) -> f32;
    /// Page::GetSettings()'s SelectionController fields (Settings.json5:
    /// 431,979,1260: SelectTrailingWhitespaceEnabled,
    /// SpellCheckEnabledByDefault, MiddleClickPasteAllowed).
    fn GetMouseSelectionSettings(
        &self,
    ) -> interaction_editing::core::editing::frame_mouse_selection::MouseSelectionSettings;
    /// The ChromeClient effects of the Page's AutoscrollController
    /// (autoscroll_controller.cc: AutoscrollStart / AutoscrollEnd,
    /// SetCursorOverridden, the main frame's selection autoscroll
    /// notification); None until the embedding provides them.
    fn GetAutoscrollHost(
        &self,
    ) -> Option<Rc<dyn interaction_default::core::page::autoscroll_controller::AutoscrollStopServices + '_>>;
    /// ChromeClient::ScheduleAnimation(frame view) (chrome_client.h).
    fn ScheduleAnimation(&self);
}

/// The embedding's owners of the LocalFrameView and Settings leaves above
/// (the view's registered scrollable areas and the Page's gesture Settings), set once per frame by the embedding.
pub struct LocalFrameViewOwners {
    pub scrollable_areas: RefCell<Option<Rc<dyn LocalFrameViewScrollableAreas>>>,
    pub settings: Cell<GestureSettings>,
}
impl Default for LocalFrameViewOwners {
    fn default() -> Self {
        Self {
            scrollable_areas: Default::default(),
            settings: Cell::new(GestureSettings {
                modal_context_menu: true,
                // WebViewImpl::ApplyWebPreferences (web_view_impl.cc:1884)
                // sets showContextMenuOnMouseUp from
                // WebPreferences::context_menu_on_mouse_up, which is
                // BUILDFLAG(IS_WIN) (web_preferences.h:64).
                show_context_menu_on_mouse_up: cfg!(target_os = "windows"),
                ..Default::default()
            }),
        }
    }
}

/// LocalFrameView::ScrollableAreas (the frame view's registered scrollable
/// areas, local_frame_view.h scrollable_areas_), read by the facade from the
/// frame's FrameView with the frame's user ScrollAnimators.
// Kept: upward facet (the facade's ScrollingUnit owns the ScrollAnimators
// this package cannot name). The one facet of its implementing type.
pub trait LocalFrameViewScrollableAreas {
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>>;
}
