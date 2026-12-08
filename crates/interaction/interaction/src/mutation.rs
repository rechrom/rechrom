//! Page topic: the Interaction input door, [`InteractionMutation`] through
//! `Interaction::Apply` (and `InteractionEngine::Advance`, which runs one
//! mutation inside the frame's script realm), and the construction door,
//! [`InteractionBinding`] through `Interaction::Bind`, with the values the
//! Page builds them from.
//!
//! Every variant names the Blink call it stands for (Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).

use std::{cell::Cell, rc::Rc, sync::Arc};

use crate::page_interaction::Interaction;

pub use crate::event_handling_unit::event_handler_services::EventHandlerTimerTask;
pub use crate::frame::InteractionFragmentSource;
pub use crate::interaction_contract::InteractionDocument;
pub use crate::scrolling_unit::pointer_scroll_controls::ScrollbarTimerTask;
pub use interaction_default::core::page::drag_controller::{DragTargetAction, DragTargetOperation};
pub use interaction_default::default_actions_unit::popup_lifecycle::PopupTask;
pub use interaction_event_dispatch::core::clipboard::data_transfer::DragOperation;

// The construction values `InteractionBinding` carries.
pub use crate::event_dispatch_unit::dispatcher::MouseFrameGeometry;
pub use crate::event_dispatch_unit::event::EventListenerInterestRef;
pub use interaction_default::core::html::html_anchor_element::{
    AnchorNavigationHost, AnchorNavigationTaskHandle,
};
pub use interaction_event_handling::core::input::gesture_manager::GestureSettings;

use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::InputEvent;
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;

/// Identity of one LocalFrame: the Page frame tree's frame token.
pub use interaction_hit_testing::frame::InteractionFrameId;
/// The handle of a task the frame posted on its FrameScheduler
/// (`InteractionMutation::RunTask`).
pub use interaction_hit_testing::frame::FrameTaskHandle;
/// What `InteractionEngine::Attach` hands a frame (Blink's LocalFrame
/// constructor members) and the Page's one output sink.
pub use crate::frame_attachment::{FrameAttachment, PageOutputSink};
/// The script runtime a turn lends (`FrameTurn::script`).
pub use interaction_event_dispatch::bindings::script_invocation::ScriptInvocation;
/// The construction values of `InteractionBinding::FrameHost` and
/// `InteractionBinding::FrameClients`.
pub use crate::frame_host::{FrameClients, FrameHostBinding};

/// The input door: every outside input of one frame's Interaction, applied
/// by `Interaction::Apply` in the order the Page receives it. Outputs leave
/// synchronously through the frame's `InteractionOutputEmitter`; the call
/// returns the input's dispatch result.
pub enum InteractionMutation<'m> {
    /// A host input event: WebFrameWidgetImpl::HandleInputEvent
    /// (web_frame_widget_impl.cc:3459), with the coalesced/predicted packet
    /// when it came through MainThreadEventQueue. Needs the turn's fragments.
    Input {
        input: &'m InputEvent,
        packet: Option<BorrowedInputPacket<'m>>,
    },
    /// EventHandler::RecomputeMouseHoverState (event_handler.cc:1525-1531)
    /// after layout or scroll moved content under a stationary pointer.
    /// Needs the turn's fragments.
    RecomputeMouseHoverState,
    /// An EventHandler timer the engine asked the host to schedule fired:
    /// HoverTimerFired, CursorUpdateTimerFired, ActiveIntervalTimerFired
    /// (event_handler.cc:2418, 497, 2438).
    EventHandlerTimer(&'m EventHandlerTimerTask),
    /// Scrollbar::AutoscrollTimerFired for a pressed scrollbar part
    /// (core/scroll/scrollbar.cc).
    ScrollbarTimer(ScrollbarTimerTask),
    /// A popover / dialog task posted by HTMLElement or HTMLDialogElement
    /// (html_element.cc HidePopoverInternal / ShowPopoverInternal tasks).
    PopupTask(PopupTask),
    /// AutoscrollController::Animate for a selection or drag autoscroll
    /// (autoscroll_controller.cc, run by Page::Animate).
    SelectionAutoscroll(TimeTicks),
    /// FileInputType::FilesChosen for a webkitdirectory enumeration
    /// (file_input_type.cc).
    DirectoryFilesChosen {
        node: u64,
        files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    },
    /// WebFrameWidgetImpl::DragTargetDragEnter / DragOver / DragLeave /
    /// Drop (web_frame_widget_impl.cc:650-750) for a system drag over this
    /// frame; the operation is written to `result`.
    DragTarget {
        event: &'m WebMouseEvent,
        action: &'m DragTargetAction,
        result: &'m Cell<Option<DragTargetOperation>>,
    },
    /// WebFrameWidgetImpl::DragSourceEndedAt (web_frame_widget_impl.cc:752)
    /// → EventHandler::DragSourceEndedAt (event_handler.cc:2477) for a drag
    /// this frame started.
    DragSourceEnded {
        event: &'m WebMouseEvent,
        operation: DragOperation,
    },
    /// WebViewImpl::SetIsActive / SetPageFocus (web_view_impl.cc:3953, 2015)
    /// → FocusController::SetActive and SetFocused, dispatching the Window
    /// and Element focus events through the frame's dispatcher.
    SetPageActive(bool),
    /// LocalFrame::NotifyUserActivation's history-activation half
    /// (local_frame.cc:3064-3071, LocalFrame::SetHadUserInteraction).
    NotifyHistoryUserActivation(TimeTicks),
    /// LocalFrame::ConsumeHistoryUserActivation (local_frame.cc:3083-3092):
    /// emits the Page-wide consumption as an `InteractionEffect`.
    ConsumeHistoryUserActivation,
    /// The loop body of LocalFrame::ConsumeHistoryUserActivation
    /// (local_frame.cc:3087-3091): this frame's
    /// `history_user_activation_state_.Consume()`; transient activation is
    /// left unchanged.
    ConsumeHistoryUserActivationForFrame,
    /// EventHandler::CaptureMouseEventsToWidget (event_handler.cc:2615).
    CaptureMouseEventsToWidget(bool),
    /// Document::RemoveFocusedElementOfSubtree (document.cc:5788), run by
    /// ContainerNode before a removal takes the focused element with it.
    RemoveFocusedElementOfSubtree {
        node: u64,
        among_children_only: bool,
    },
    /// MenuListSelectType::UpdateTextStyleAndContent, which
    /// HTMLSelectElement runs when its options or style change
    /// (html_select_element.cc:203).
    RefreshSelectTextStyleAndContent(u64),
    /// HTMLSelectElement::FinishParsingChildren (html_select_element.cc:1547).
    SelectFinishedParsingChildren(u64),
    /// Scrollbar::MouseDown / MouseUp / MouseMoved activity the Layout
    /// ScrollableArea recorded for a native scrollbar part (core/scroll/
    /// scrollbar.cc), handed to the frame's scrollbar controls.
    NativeScrollbarActivities(Vec<layout::values::NativeScrollbarActivity>),
    /// A task the frame posted on its FrameScheduler became due: the task
    /// runner fires the cancellable task (TaskRunner::
    /// PostCancellableDelayedTask, post_cancellable_task.h) whose body the
    /// frame's `FrameTaskQueue` keeps under `handle` (EventHandler and
    /// scrollbar timers, popover / dialog tasks, select restore). A
    /// cancelled or already-run handle runs nothing.
    RunTask(FrameTaskHandle),
}

/// Borrowed live owners for one `Apply` / `Advance` call. Never stored.
pub struct TurnScope<'t> {
    pub document: &'t InteractionDocument,
    pub fragments: Option<InteractionFragmentSource<'t>>,
}

impl<'t> TurnScope<'t> {
    /// A turn over the frame's Document with no resident fragments (every
    /// mutation except `Input` and `RecomputeMouseHoverState`).
    pub fn Document(document: &'t InteractionDocument) -> Self {
        Self {
            document,
            fragments: None,
        }
    }
    /// This turn lending the script runtime the caller is already inside
    /// (`FrameTurn::script`).
    pub fn WithScript(self, script: &'t dyn ScriptInvocation) -> FrameTurn<'t> {
        FrameTurn {
            scope: self,
            script: Some(script),
        }
    }
}

/// One `InteractionEngine::Apply` turn: the borrowed owners of a
/// [`TurnScope`] and, when the caller is already inside script (a WebAPI
/// call such as `element.click()`, a microtask, a script task), the script
/// runtime it lends for the turn. Listeners run in that runtime through the
/// frame's `EventListenerInvoker` (JSBasedEventListener::Invoke enters the
/// listener's ScriptState, js_based_event_listener.cc); a turn the embedder
/// starts from outside script (host input, a task, a BeginFrame) lends none
/// and opens the frame Window's realm once around the turn.
///
/// (R9 design: `TurnScope.script`. Carried beside the scope until the
/// embedder's `TurnScope` literals move onto this turn; the coordinator
/// folds it into `TurnScope`.)
pub struct FrameTurn<'t> {
    pub scope: TurnScope<'t>,
    pub script: Option<&'t dyn ScriptInvocation>,
}

impl<'t> From<TurnScope<'t>> for FrameTurn<'t> {
    fn from(scope: TurnScope<'t>) -> Self {
        Self {
            scope,
            script: None,
        }
    }
}

/// The construction door: the services the Page's LocalFrame,
/// LocalFrameView and LocalDOMWindow hand the frame's Interaction when they
/// are created (Blink passes them as constructor members of the owners named
/// in each variant). Applied by `Interaction::Bind`.
pub enum InteractionBinding {
    /// HTMLAnchorElement's navigation through LocalFrame::Navigate
    /// (html_anchor_element.cc HandleClick → anchor_element_utils.cc).
    AnchorNavigationHost(Option<Rc<dyn AnchorNavigationHost>>),
    /// The frame's delayed anchor-navigation task handle
    /// (HTMLAnchorElement's navigation task, html_anchor_element.cc).
    DelayedNavigationTaskHandle(Rc<dyn AnchorNavigationTaskHandle>),
    /// LocalDOMWindow::performance_ (local_dom_window.h), the event-timing
    /// owner EventTiming reports to (core/timing/event_timing.cc).
    WindowPerformance(Rc<interaction_default::core::timing::window_performance::WindowPerformance>),
    /// The EventTarget listener-map owner (EventTarget::GetEventListeners,
    /// event_target.cc) boundary dispatch re-queries after listener changes.
    EventListenerInterest(Option<EventListenerInterestRef>),
    /// The embedder's drop, drag-image, system-drag, autoscroll and pointer
    /// lock services of the frame (DragController's LocalFrameClient /
    /// ChromeClient calls). The LocalFrameView geometry MouseEvent
    /// construction reads comes from the frame's `FrameView`.
    MouseFrameGeometry(Option<Rc<dyn MouseFrameGeometry>>),
    /// The ScrollableArea scrollbar controls the pointer managers drive
    /// (scrollbar.cc). Hit testing reads the frame's `FrameView`
    /// (event_handler.cc HitTestResult paths).
    PointerInput {
        controls: Rc<dyn crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControls>,
    },
    /// Page::GetFocusController and the Document's ScopedFocusNavigation
    /// owners (focus_controller.cc:2043-2274). `Bind` answers false when the
    /// frame's Document is not bound yet. `selection` is the platform and
    /// embedder host of the Document's FrameSelection (clipboard, keyboard,
    /// EditorClient, the FrameCaret effects).
    FocusNavigation {
        host: Rc<dyn interaction_focus::core::frame::local_frame_focus::LocalFrameFocusHost>,
        selection: Rc<dyn crate::editing_unit::frame_selection::PageFrameSelectionHost>,
        policy: interaction_focus::core::page::focus_navigation_owner::FocusNavigationPolicy,
        effects: interaction_focus::core::page::focus_controller::FocusEffectEmitter,
    },
    /// EventHandler's ScrollManager and MouseWheelEventManager over the
    /// Page's LocalFrame scroll owners (event_handler.cc:269-302). `Bind`
    /// answers false when the frame's Document is not bound yet.
    NativeWheelEventHandler {
        scroll: Rc<interaction_scrolling::core::frame::local_frame_scroll::LocalFrameScrollOwners>,
        features: interaction_scrolling::core::input::mouse_wheel_event_manager::MouseWheelFeatures,
    },
    /// Editor's KillRing (editor.h kill_ring_), the platform kill ring.
    KillRing(Rc<dyn interaction_editing::core::editing::kill_ring::KillRingPlatform>),
    /// FrameLoader's form-submission preparation (frame_loader.cc
    /// ScheduleFormSubmission preconditions).
    FormNavigationPreparation(Option<Rc<dyn crate::interaction_contract::FormNavigationPreparation>>),
    /// GestureManager's settings (gesture_manager.cc, from Settings).
    GestureSettings(GestureSettings),
    /// The LocalFrame's identity and its frame tree's owner doors: the
    /// lifecycle (Document::UpdateStyleAndLayout*, LocalFrameView::
    /// UpdateLifecycleToPrePaintClean), the borrowed LocalFrameView, Layout
    /// mutation, scroll routing, editing style and drag-image paint, and the
    /// FrameTree (LocalFrame / LocalFrameView members in Blink).
    FrameHost(FrameHostBinding),
    /// The frame's ChromeClient (Page::GetChromeClient), LocalFrameClient
    /// (LocalFrame::Client) and FrameScheduler (LocalFrame::GetFrameScheduler).
    FrameClients(FrameClients),
}

/// The one injected service of `InteractionEngine::Advance`: what Blink runs
/// synchronously outside interaction in the middle of a turn. Today it
/// enters the frame's script realm so DOM listeners are in scope for the
/// whole turn.
// Kept: embedder service (the Page's script realm entry).
pub trait DispatchHost {
    fn RunWithListeners(
        &mut self,
        frame: &Interaction<'static>,
        turn: &mut dyn FnMut(&Interaction<'_>),
    );
}

/// A host whose frames have no script realm: listeners are the frame's own.
pub struct NoScriptDispatchHost;

impl DispatchHost for NoScriptDispatchHost {
    fn RunWithListeners(
        &mut self,
        frame: &Interaction<'static>,
        turn: &mut dyn FnMut(&Interaction<'_>),
    ) {
        turn(frame)
    }
}
