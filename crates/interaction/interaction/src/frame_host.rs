//! The upward doors of a frame's Interaction after the R7 split: one
//! [`FrameHost`] (lifecycle, the borrowed [`FrameView`], Layout mutation,
//! scroll routing, editing style, drag-image paint; defined in
//! `interaction_hit_testing::frame` so every unit can name it) and three
//! outward clients, after Blink's ChromeClient (chrome_client.h),
//! LocalFrameClient (local_frame_client.h) and FrameScheduler
//! (frame_scheduler.h). Everything Interaction can compute from a view is
//! computed here, not asked for.
//!
//! The older per-area traits grouped in `frame_client.rs` stay until their
//! callers move onto these doors.
#![allow(non_snake_case)]

use std::{io, rc::Rc, sync::Arc, time::Duration};

pub use interaction_hit_testing::frame::{
    AssertNoFrameViewOpen, DragImageRequest, DragImageResult, EditingStyleAnswer,
    EditingStyleQuery, FrameHost, FrameRef, FrameTreeChildFrames, FrameTreeView, FrameView,
    FrameViewError, FrameViewLifecycle, FrameViewProof, FrameViewScope, FrameViewState,
    InteractionFrameId, IsFrameViewOpen, LifecycleTarget, PageViewState, PaintedDragImage,
    WidgetScreenGeometry,
};

use crate::input_event::InputEvent;
use crate::native_interaction::InteractionError;
use interaction_default::bindings::core::v8::script_promise::ScriptInvocation;
use interaction_default::core::html::anchor_element_utils::AnchorNavigationApi;
use interaction_default::core::html::html_anchor_element::AnchorNavigationLookup;
use interaction_default::core::loader::frame_load_request::{FrameLoadRequest, FrameNavigationTarget};
use interaction_default::core::loader::resource_request::{ReferrerPolicy, ResourceRequest};
use interaction_default::public::mojom::input::focus_type::FocusType;
use interaction_editing::core::editing::commands::clipboard_commands::{
    ClipboardAccessPolicy, ClipboardHostError, PrimaryClipboardSnapshot,
};
use interaction_editing::core::editing::editing_behavior::InteractionTextSettings;
use interaction_editing::core::editing::editor::EditorFrameClient;
use interaction_editing::core::editing::serializers::markup_sanitization::MarkupSanitizationHost;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::fileapi::blob_url_registry::BlobURLToken;
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_event_handling::core::frame::web_frame_widget_impl::FocusedPluginKeyboardState;
use interaction_event_handling::core::input::event_handler::HitTestResult;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::web_input_event::WebInputEventPayload;
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use interaction_input::public::common::input::web_pointer_properties::PointF;
use interaction_input::ui::events::keyboard_modifiers::NativeKeyboardModifiers;
use interaction_scrolling::core::scroll::scrollbar::ScrollbarGesture;

/// Blink ChromeClient (chrome_client.h) and the WebFrameWidget / WebView
/// client calls it forwards: tooltips, mouse capture, system drag and
/// autoscroll, focus handoff, keyboard modifiers and the clipboard, popups,
/// plugins, accessibility and input-timing notifications. Cursor changes are
/// not here: they leave as `InteractionOutput`.
// Kept: Chromium virtual (ChromeClient, chrome_client.h; implemented in
// browser).
pub trait ChromeClient {
    /// ChromeClient::MouseDidMoveOverElement (tooltips, link status).
    fn MouseDidMoveOverElement(
        &self,
        frame: InteractionFrameId,
        location: &HitTestLocation,
        result: &HitTestResult,
    );
    /// ChromeClient::ClearToolTip.
    fn ClearToolTip(&self, frame: InteractionFrameId);
    /// LocalFrameClient / WebFrameWidget::SetMouseCapture.
    fn SetMouseCapture(&self, frame: InteractionFrameId, capture: bool);
    /// ChromeClient::WillDispatchPointerDown (event_handler.cc).
    fn WillDispatchPointerDown(&self, frame: InteractionFrameId, target: &EventTargetRef);
    /// ChromeClient::DidDispatchMouseDown (event_handler.cc).
    fn DidDispatchMouseDown(&self, frame: InteractionFrameId, target: &EventTargetRef);
    /// ChromeClient::StartDragging (drag_controller.cc DoSystemDrag).
    fn StartSystemDrag(
        &self,
        frame: InteractionFrameId,
        request: interaction_default::core::page::drag_controller::SystemDragRequest,
    ) -> interaction_default::core::page::drag_controller::SystemDragSupport;
    /// ChromeClient::AutoscrollStart (middle-click autoscroll).
    fn SystemAutoscrollStart(&self, frame: InteractionFrameId, position: PointF);
    /// ChromeClient::AutoscrollFling.
    fn SystemAutoscrollFling(&self, frame: InteractionFrameId, velocity: (f32, f32));
    /// ChromeClient::AutoscrollEnd.
    fn SystemAutoscrollEnd(&self, frame: InteractionFrameId);
    /// ChromeClient::NotifyAutoscrollForSelectionInMainFrame.
    fn NotifyAutoscrollForSelectionInMainFrame(&self, active: bool);
    /// ChromeClient::FocusedElementChanged and the frame's focus-dependent
    /// owners (validation message, repaint) after
    /// Document::SetFocusedElement.
    fn FocusedElementChanged(
        &self,
        frame: InteractionFrameId,
        old_node_id: Option<u64>,
        new_node_id: Option<u64>,
        focus_type: FocusType,
    );
    /// ChromeClient::CanTakeFocus.
    fn CanTakeFocus(&self, direction: FocusType) -> bool;
    /// ChromeClient::TakeFocus.
    fn TakeFocus(&self, direction: FocusType);
    /// The platform's current keyboard modifiers (Editor commands).
    fn CurrentKeyboardModifiers(&self) -> Result<NativeKeyboardModifiers, &'static str>;
    /// The frame's clipboard access policy (Settings / permissions).
    fn ClipboardAccessPolicy(&self, frame: InteractionFrameId) -> ClipboardAccessPolicy;
    /// SystemClipboard::ReadPlainText(kSelection) (X11 primary selection).
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError>;
    /// SystemClipboard reads.
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError>;
    /// SystemClipboard writes.
    fn WriteClipboard(&self, snapshot: &PrimaryClipboardSnapshot) -> Result<(), ClipboardHostError>;
    /// The markup sanitizer's isolated-document host (paste sanitization).
    fn MarkupSanitizationHost(&self, frame: InteractionFrameId) -> Rc<dyn MarkupSanitizationHost>;
    /// WebLocalFrameClient's editor notifications (EditorClient).
    fn EditorFrameClient(&self, frame: InteractionFrameId) -> Option<Rc<dyn EditorFrameClient>>;
    /// WebPagePopup key handling before the frame (web_frame_widget_impl.cc).
    fn HandlePopupKeyEvent(
        &self,
        event: &WebKeyboardEvent,
    ) -> Result<Option<WebInputEventResult>, InteractionError>;
    /// The focused plugin's keyboard state (WebPluginContainerImpl).
    fn FocusedPluginKeyboardState(&self) -> Result<FocusedPluginKeyboardState, InteractionError>;
    /// WidgetEventHandler's accessibility hover (AXObjectCache).
    fn TouchAccessibilityHover(&self, event: &WebMouseEvent) -> Result<(), InteractionError>;
    /// LayoutShiftTracker / responsiveness input notification.
    fn NotifyInput(&self, event: &dyn WebInputEventPayload) -> Result<(), InteractionError>;
    /// The localized "N selected" label of a multiple select (Locale).
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
    /// Document::ExistingAXObjectCache() is not null.
    fn HasExistingAXObjectCache(&self, frame: InteractionFrameId) -> bool;
    /// Page::GetSettings's editing behavior and the platform UI locale
    /// (Settings::GetEditingBehaviorType, Platform::DefaultLocale).
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings>;
}

/// Blink LocalFrameClient (local_frame_client.h) as Interaction reaches it:
/// navigation, downloads, pings, dropped URLs and directories, form
/// navigation preparation and the referrer / blob-URL policy of the loader.
// Kept: Chromium virtual (LocalFrameClient, local_frame_client.h;
// implemented in browser).
pub trait LocalFrameClient {
    /// WebViewClient::AcceptsLoadDrops followed by the drop navigation
    /// (DragController::PerformDrag).
    fn LoadDroppedURL(&self, frame: InteractionFrameId, url: &str, foreground: bool, user_activation: bool);
    /// FileChooser enumeration of a dropped directory (main frame only).
    fn EnumerateDroppedDirectory(
        &self,
        frame: InteractionFrameId,
        target: u64,
        directory: Arc<fileapi::File>,
    ) -> bool;
    /// FrameLoadRequest construction for a hyperlink
    /// (HTMLAnchorElement::NavigateToHyperlink).
    fn CreateHyperlinkFrameLoadRequest(
        &self,
        frame: InteractionFrameId,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    ) -> Option<Rc<FrameLoadRequest>>;
    /// FrameTree::FindOrCreateFrameForNavigation.
    fn FindOrCreateFrameForNavigation(
        &self,
        frame: InteractionFrameId,
        request: &Rc<FrameLoadRequest>,
        target: &str,
    ) -> AnchorNavigationLookup;
    /// LocalFrameClient::DownloadURL.
    fn DownloadURL(&self, frame: InteractionFrameId, request: Rc<ResourceRequest>);
    /// PingLoader::SendLinkAuditPing's keepalive fetch.
    fn FetchLinkAuditPing(
        &self,
        frame: InteractionFrameId,
        invocation: Option<&dyn ScriptInvocation>,
        request: Rc<ResourceRequest>,
    );
    /// The frame's NavigationApi (LocalDOMWindow::navigation()).
    fn NavigationApi(&self, frame: InteractionFrameId) -> Option<Rc<dyn AnchorNavigationApi>>;
    /// FrameLoader's form-submission preparation
    /// (frame_loader.cc ScheduleFormSubmission preconditions).
    fn PrepareFormNavigation(
        &self,
        frame: InteractionFrameId,
        target: &FrameNavigationTarget,
        events: &dyn interaction_default::default_actions_unit::DefaultActionsHost,
    ) -> bool;
    /// SecurityPolicy::GenerateReferrer over the network referrer policy.
    fn GenerateReferrer(&self, policy: ReferrerPolicy, url: &str, source: &str) -> String;
    /// BlobURLNullOriginMap / partitioning: the blob URL's site differs from
    /// the top-level site.
    fn BlobURLSiteDiffersFromTopLevelSite(&self, frame: InteractionFrameId, url: &str) -> bool;
    /// features::kBlobUrlPartitioning is disabled.
    fn BlobURLPartitioningDisabled(&self) -> bool;
    /// PublicURLManager::Resolve's token for `url`.
    fn ResolveBlobURLToken(&self, frame: InteractionFrameId, url: &str, top_level: bool) -> Arc<BlobURLToken>;
    /// AuditsIssue::ReportPartitioningBlobURLIssue.
    fn ReportPartitioningBlobURLIssue(&self, frame: InteractionFrameId, url: &str);
}

/// What a frame posts to its task runners (TaskType, task_type.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTaskType {
    /// kUserInteraction (EventHandler timers, select restore, popups).
    UserInteraction,
    /// kInternalDefault (scrollbar timers).
    InternalDefault,
    /// kNavigation (delayed anchor navigation).
    Navigation,
}

/// A task a frame posts; it comes back to the frame through
/// `InteractionMutation` (typed tasks) or runs as posted (closures).
pub enum FrameTask {
    /// EventHandler::HoverTimerFired / CursorUpdateTimerFired /
    /// ActiveIntervalTimerFired (back as `InteractionMutation::EventHandlerTimer`).
    EventHandlerTimer(crate::event_handling_unit::event_handler_services::EventHandlerTimerTask),
    /// Scrollbar autoscroll, Mac animation and overlay-fade timers (back as
    /// `InteractionMutation::ScrollbarTimer`).
    ScrollbarTimer(crate::scrolling_unit::pointer_scroll_controls::ScrollbarTimerTask),
    /// Popover / dialog tasks (back as `InteractionMutation::PopupTask`).
    Popup(interaction_default::default_actions_unit::popup_lifecycle::PopupTask),
    /// A task run as posted (select restore, delayed anchor navigation).
    Closure(Box<dyn FnOnce()>),
}

/// A posted task's handle, for cancellation (TaskHandle).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameTaskHandle(pub u64);

/// Blink FrameScheduler / the frame's task runners and clocks, and the
/// visual-update request (frame_scheduler.h, local_frame_view.cc
/// ScheduleAnimation, page_animator.cc).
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
    /// base::TimeTicks::Now on the frame's clock.
    fn Now(&self) -> TimeTicks;
    /// The monotonic clock in microseconds (ScrollbarTheme animations).
    fn MonotonicTimeMicros(&self) -> i64;
    /// The current animation frame time (Document's AnimationClock).
    fn AnimationTime(&self, frame: InteractionFrameId) -> Option<TimeTicks>;
    /// The input's platform timestamp (WebInputEvent::TimeStamp).
    fn InputTimestamp(&self, input: &InputEvent) -> Result<TimeTicks, InteractionError>;
    /// LocalFrameView::ScheduleAnimation → PageAnimator::ScheduleVisualUpdate.
    fn ScheduleVisualUpdate(&self, frame: InteractionFrameId);
    /// InputHandlerProxy scrollbar gesture injection through the compositor
    /// input queue (WidgetInputHandlerManager, InputToImpl).
    fn PostInputToImpl(&self, request: ScrollbarGesture) -> io::Result<()>;
}

/// What `InteractionBinding::FrameClients` hands a frame: the three
/// outward clients.
#[derive(Clone)]
pub struct FrameClients {
    pub chrome: Rc<dyn ChromeClient>,
    pub client: Rc<dyn LocalFrameClient>,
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
