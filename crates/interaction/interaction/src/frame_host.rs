//! The upward doors of a frame's Interaction after the R7 split: one
//! [`FrameHost`] (lifecycle, the borrowed [`FrameView`], Layout mutation,
//! scroll routing, editing style, drag-image paint; defined in
//! `interaction_hit_testing::frame` so every unit can name it) and three
//! outward clients, after Blink's ChromeClient (chrome_client.h),
//! LocalFrameClient (local_frame_client.h) and FrameScheduler
//! (frame_scheduler.h). Everything Interaction can compute from a view is
//! computed here, not asked for. The deprecated ChromeClient and
//! FrameScheduler below stay until the units move onto the layer-1 doors.
#![allow(non_snake_case)]

use std::{io, rc::Rc, time::Duration};

pub use interaction_hit_testing::frame::{
    AssertNoFrameViewOpen, DragImageRequest, DragImageResult, EditingStyleAnswer,
    EditingStyleQuery, FrameHost, FrameRef, FrameTaskHandle, FrameTaskType,
    FrameTreeChildFrames, FrameView, FrameViewError, FrameViewLifecycle,
    FrameViewProof, FrameViewScope, FrameViewState, InteractionFrameId, IsFrameViewOpen,
    LifecycleTarget, PageViewState, PaintedDragImage, ScrollOffsetMutation,
    ScrollbarPaintInvalidation, WidgetScreenGeometry,
};

use interaction_editing::core::editing::editing_behavior::InteractionTextSettings;
use interaction_scrolling::core::scroll::scrollbar::ScrollbarGesture;

/// Blink ChromeClient (chrome_client.h) and the WebFrameWidget / WebView
/// client calls it forwards: tooltips, mouse capture, system drag and
/// autoscroll, focus handoff, keyboard modifiers and the clipboard, popups,
/// plugins, accessibility and input-timing notifications. Cursor changes are
/// not here: they leave as `InteractionOutput`.
///
/// Deprecated (R9): superseded by the layer-1
/// `interaction_hit_testing::frame::ChromeClient` (re-exported as
/// `embedder::frame::doors::ChromeClient`); a frame attached through
/// `InteractionEngine::Attach` gets this one bridged over it.
// Kept: Chromium virtual (ChromeClient, chrome_client.h; implemented in
// browser).
pub trait ChromeClient {
    /// Page::GetSettings's editing behavior and the platform UI locale
    /// (Settings::GetEditingBehaviorType, Platform::DefaultLocale).
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings>;
    /// Platform::QueryLocalizedString(IDS_FORM_SELECT_MENU_LIST_TEXT, count)
    /// through the WebView's locale (menu_list_select_type.cc).
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
    /// Document::ExistingAXObjectCache() is not null: an accessibility
    /// client is attached to the Page.
    fn HasExistingAXObjectCache(&self) -> bool;
    /// ChromeClient::HasOpenedPopup (chrome_client_impl.cc:1013-1016).
    fn HasOpenedPopup(&self) -> bool {
        false
    }
    /// ChromeClient::OpenPopupMenu + InternalPopupMenu::Show
    /// (chrome_client_impl.cc:1018-1033, internal_popup_menu.cc:711-714).
    fn OpenPopupMenu(
        &self,
        _frame: InteractionFrameId,
        _request: interaction_hit_testing::frame::PopupMenuRequest,
    ) -> bool {
        false
    }
    /// InternalPopupMenu::Hide → ChromeClient::ClosePagePopup
    /// (internal_popup_menu.cc:699-718).
    fn ClosePopupMenu(&self, _frame: InteractionFrameId, _document: u128, _select: u64) {}
}


/// A task a frame posts; it comes back to the frame through
/// `InteractionMutation` (typed tasks) or runs as posted (closures). Under
/// the R9 handle-only scheduler (`interaction_hit_testing::frame::
/// FrameScheduler`) the frame's `FrameTaskQueue` keeps it under its handle
/// and `InteractionMutation::RunTask` runs it.
pub enum FrameTask {
    /// EventHandler::HoverTimerFired / CursorUpdateTimerFired /
    /// ActiveIntervalTimerFired (back as `InteractionMutation::EventHandlerTimer`).
    EventHandlerTimer(crate::event_handling_unit::event_handler_services::EventHandlerTimerTask),
    /// Scrollbar autoscroll, Mac animation and overlay-fade timers (back as
    /// `InteractionMutation::ScrollbarTimer`).
    ScrollbarTimer(crate::scrolling_unit::pointer_scroll_controls::ScrollbarTimerTask),
    /// Document::ClearFocusedElementTimerFired (document.cc:3216-3221), the
    /// one-shot clear_focused_element_timer_ Document::
    /// ClearFocusedElementIfNeeded started (document.cc:3207-3214).
    ClearFocusedElementTimer,
    /// HTMLInputElement::OnSearch (html_input_element.cc:1662-1669).
    /// A node id only identifies the original input in its own document.
    Search {
        document: std::rc::Weak<std::cell::RefCell<dom::DOM>>,
        target: u64,
    },

    /// A task run as posted (select restore, delayed anchor navigation).
    Closure(Box<dyn FnOnce()>),
}

/// Blink FrameScheduler / the frame's task runners and clocks, and the
/// visual-update request (frame_scheduler.h, local_frame_view.cc
/// ScheduleAnimation, page_animator.cc).
///
/// Deprecated (R9): superseded by the handle-only layer-1
/// `interaction_hit_testing::frame::FrameScheduler` (re-exported as
/// `embedder::frame::doors::FrameScheduler`); a frame attached through
/// `InteractionEngine::Attach` gets this one bridged over it and its
/// `FrameTaskQueue`.
// Kept: embedder service (the Page's event loop, clocks and compositor
// input queue).
pub trait FrameScheduler {
    /// FrameScheduler::GetTaskRunner(task_type)->PostDelayedTask.
    fn PostTask(
        &self,
        frame: InteractionFrameId,
        task_type: FrameTaskType,
        task: FrameTask,
        delay: Duration,
    ) -> io::Result<FrameTaskHandle>;
    /// TaskHandle::Cancel.
    fn CancelTask(&self, frame: InteractionFrameId, handle: FrameTaskHandle);
    /// The monotonic clock in microseconds (ScrollbarTheme animations).
    fn MonotonicTimeMicros(&self) -> i64;
    /// LocalFrameView::ScheduleAnimation → PageAnimator::ScheduleVisualUpdate.
    fn ScheduleVisualUpdate(&self, frame: InteractionFrameId);
    /// InputHandlerProxy scrollbar gesture injection through the compositor
    /// input queue (WidgetInputHandlerManager, InputToImpl).
    fn PostInputToImpl(&self, request: ScrollbarGesture) -> io::Result<()>;
    /// base::TimeTicks::Now() in the frame's compositor clock domain, the
    /// clock user ScrollAnimators tick in (scroll_animator.cc); None once
    /// the frame left its Page.
    fn AnimationTime(
        &self,
    ) -> Option<interaction_scrolling::core::frame::local_frame_scroll::TimeTicks>;
}

/// What `InteractionBinding::FrameClients` hands a frame: the three
/// outward clients.
#[derive(Clone)]
pub struct FrameClients {
    pub chrome: Rc<dyn ChromeClient>,
    pub scheduler: Rc<dyn FrameScheduler>,
}

/// What `InteractionBinding::FrameHost` hands a frame: its identity and the
/// frame tree's host.
#[derive(Clone)]
pub struct FrameHostBinding {
    pub frame: InteractionFrameId,
    pub host: Rc<dyn FrameHost>,
}

impl FrameHostBinding {
    /// The frame's view for one read.
    pub fn ReadView<T>(&self, read: impl FnOnce(&FrameView<'_>) -> T) -> Result<T, FrameViewError> {
        (*self.host).ReadFrameView(self.frame, read)
    }
    /// The frame's lifecycle door.
    pub fn UpdateLifecycle(&self, target: LifecycleTarget) -> Result<(), FrameViewError> {
        AssertNoFrameViewOpen("FrameHost::UpdateLifecycle");
        self.host.UpdateLifecycle(self.frame, target)
    }
}
