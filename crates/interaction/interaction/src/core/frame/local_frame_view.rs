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
use interaction_input::public::common::input::web_pointer_properties::PointF;

/// LocalFrame::View() (local_frame.h): present only while the frame has a
/// LocalFrameView.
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
    /// LocalFrameView::GetTapFriendlinessChecker() (local_frame_view.h);
    /// None when the view has none.
    fn GetTapFriendlinessChecker(&self) -> Option<Rc<dyn TapFriendlinessChecker>>;
    /// The frame's resident LayoutView (LocalFrameView::GetLayoutView() and
    /// the LayoutObjects its Nodes own), lent for one call as the borrowed
    /// `layout::output::LayoutOutput` after the frame's layout is current, as
    /// interaction_editing's editing_position_context reads it. False (and
    /// `read` not run) when the frame has no resident layout result. No
    /// borrow survives the call.
    fn WithLayoutOutput(&self, read: &mut dyn FnMut(layout::output::LayoutOutput<'_>)) -> bool;
    /// LocalFrameView::ConvertToRootFrame(gfx::Rect) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertToRootFrame(&self, rect: foundation::gfx::Rect) -> Option<foundation::gfx::Rect>;
    /// LocalFrameView::ConvertFromRootFrame(gfx::Rect) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertRectFromRootFrame(
        &self,
        rect: foundation::gfx::Rect,
    ) -> Option<foundation::gfx::Rect>;
    /// LocalFrameView::ConvertToRootFrame(gfx::Point) (local_frame_view.cc);
    /// None when the view's coordinate owner is unavailable.
    fn ConvertPointToRootFrame(
        &self,
        point: foundation::gfx::Point,
    ) -> Option<foundation::gfx::Point>;
    /// LocalFrameView::FrameToViewport(gfx::Point) (local_frame_view.cc),
    /// as DragController::StartDrag places the drag image; None when the
    /// view's coordinate owner is unavailable.
    fn FrameToViewport(&self, point: foundation::gfx::Point) -> Option<foundation::gfx::Point>;
}

/// TapFriendlinessChecker::RegisterTapEvent (tap_friendliness_checker.cc).
pub trait TapFriendlinessChecker {
    fn RegisterTapEvent(&self, node: u64);
}

/// The frame's Page (page.h) as the input managers read it.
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
    /// Page::GetVisualViewport() (page.h).
    fn GetVisualViewport(&self) -> &dyn VisualViewport;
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
    ) -> Option<Rc<dyn interaction_default::core::page::chrome_client::ChromeClient + '_>>;
}

/// VisualViewport's point conversions (visual_viewport.cc); None when the
/// viewport's scale/offset owner is unavailable.
pub trait VisualViewport {
    fn ViewportToRootFrame(&self, point: PointF) -> Option<PointF>;
    fn RootFrameToViewport(&self, point: PointF) -> Option<PointF>;
}

/// The embedding's owners of the LocalFrameView and Settings leaves above
/// (the view's registered scrollable areas, its TapFriendlinessChecker and
/// the Page's gesture Settings), set once per frame by the embedding.
pub struct LocalFrameViewOwners {
    pub scrollable_areas: RefCell<Option<Rc<dyn LocalFrameViewScrollableAreas>>>,
    pub settings: Cell<GestureSettings>,
    pub tap_friendliness_checker: RefCell<Option<Rc<dyn TapFriendlinessChecker>>>,
}
impl Default for LocalFrameViewOwners {
    fn default() -> Self {
        Self {
            scrollable_areas: Default::default(),
            settings: Cell::new(GestureSettings {
                modal_context_menu: true,
                ..Default::default()
            }),
            tap_friendliness_checker: Default::default(),
        }
    }
}

/// The embedding's LocalFrameView::ScrollableAreas owner (the frame view's
/// registered scrollable areas, local_frame_view.h scrollable_areas_).
pub trait LocalFrameViewScrollableAreas {
    fn ScrollableAreas(&self) -> Vec<Rc<dyn GestureScrollableArea>>;
}
