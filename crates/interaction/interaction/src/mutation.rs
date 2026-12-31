//! Page topic: the Interaction input door, [`InteractionMutation`] through
//! `InteractionEngine::Apply` (one turn of a frame, with the script runtime
//! the [`TurnScope`] lends), and the construction door,
//! [`InteractionBinding`] through `Interaction::Bind`, with the values the
//! Page and the frame's Window build them from.
//!
//! Every variant names the Blink call it stands for (Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).

use std::{cell::Cell, rc::Rc, sync::Arc};


pub use crate::event_handling_unit::event_handler_services::EventHandlerTimerTask;
pub use crate::interaction_contract::InteractionDocument;
pub use crate::scrolling_unit::pointer_scroll_controls::ScrollbarTimerTask;
pub use interaction_default::core::page::drag_controller::{DragTargetAction, DragTargetOperation};
pub use interaction_default::popup::PopupTask;
pub use interaction_event_dispatch::core::clipboard::data_transfer::DragOperation;
/// How the embedder's select popup closed (`InteractionMutation::PopupMenuDidClose`).
pub use interaction_hit_testing::frame::PopupMenuClose;

// The construction values `InteractionBinding` carries.
pub use crate::event_dispatch_unit::event::EventListenerInterestRef;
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
/// The script runtime a turn lends (`TurnScope::script`).
pub use interaction_event_dispatch::bindings::script_invocation::ScriptInvocation;
/// The construction values of `InteractionBinding::FrameHost` and
/// `InteractionBinding::FrameClients`.
pub use crate::frame_host::{FrameClients, FrameHostBinding};

/// Widget selection commands carry viewport coordinates, never DOM offsets.
/// Source: ui/touch_selection/touch_selection_controller.cc:477-505.
#[derive(Clone, Copy, Debug)]
pub enum SelectionEdit {
    SelectBetween { base: (i32, i32), extent: (i32, i32) },
    MoveExtent((i32, i32)),
    MoveCaret((i32, i32)),
}

/// The input door: every outside input of one frame's Interaction, applied
/// by `Interaction::Apply` in the order the Page receives it. Outputs leave
/// synchronously through the frame's `InteractionOutputEmitter`; the call
/// returns the input's dispatch result.
pub enum InteractionMutation<'m> {
    /// CloseWatcherManager::HandleCloseRequest in the target Window.
    SignalCloseWatchers,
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
    SelectionHandle(SelectionEdit),
    /// FileInputType::FilesChosen for a webkitdirectory enumeration
    /// (file_input_type.cc).
    DirectoryFilesChosen {
        node: u64,
        files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    },
    /// FileChooser::DidChooseFiles (file_chooser.cc:113-124) for the file
    /// input `input` whose FileInputType::OpenPopupView opened the chooser:
    /// FileInputType::FilesChosen with the result (file_input_type.cc:
    /// 480-505), or FileChooserCanceled when the dialog was dismissed
    /// (`result` None, cc:507-516). Also HTMLInputElement::SetFilesFromPaths
    /// (DevTools DOM.setFileInputFiles, inspector_dom_agent.cc:1789-1811)
    /// with `connected_chooser` false. `reader` is the Page's native File
    /// reader the chosen Files read through (File::CreateForUserProvidedFile's
    /// ExecutionContext); without one no native File can be created and a
    /// result is treated as a cancel.
    FilesChosen {
        input: u64,
        result: Option<crate::embedder::file_chooser::FileChooserResult>,
        reader: Option<Arc<dyn fileapi::NativeFileReader>>,
        connected_chooser: bool,
    },
    /// The browser's ColorChooser for the color input `input`, which
    /// ColorInputType::OpenPopupView opened (ChromeClient::OpenColorChooser),
    /// reports to its ColorChooserClient: ColorInputType::DidChooseColor
    /// (color_input_type.cc:341-348; the value and an `input` event) or
    /// ColorInputType::DidEndChooser (cc:350-358; `change` when the value
    /// changed since the chooser opened, and `:open` ends).
    ColorChooserReply {
        input: u64,
        reply: crate::embedder::color_chooser::ColorChooserReply,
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
    /// Document::FlushAutofocusCandidates (document.cc:9222-9340) of a
    /// top-level Document, run by PageAnimator::ServiceScriptedAnimations
    /// step 7 before the animation frame callbacks (page_animator.cc:
    /// 248-252).
    FlushAutofocusCandidates,
    /// MenuListSelectType::UpdateTextStyleAndContent, which
    /// HTMLSelectElement runs when its options or style change
    /// (html_select_element.cc:203).
    RefreshSelectTextStyleAndContent(u64),
    /// HTMLSelectElement::FinishParsingChildren (html_select_element.cc:1547).
    SelectFinishedParsingChildren(u64),
    /// InternalPopupMenu::UpdateFromElement after the owner has completed layout.
    UpdateSelectPopup {
        previous: &'m interaction_hit_testing::frame::PopupMenuRequest,
        result: &'m Cell<Option<interaction_hit_testing::frame::PopupMenuRequest>>,
    },
    /// The PagePopup of the menu-list `select` that ChromeClient::
    /// OpenPopupMenu opened closed in the embedder: PagePopupController::
    /// setValueAndClosePopup → InternalPopupMenu::SetValueAndClosePopup
    /// (internal_popup_menu.cc:625-670), or closePopup / WebViewImpl::
    /// CancelPagePopup → InternalPopupMenu::CancelPopup (cc:699-704); either
    /// way WebPagePopupImpl::ClosePopup's InternalPopupMenu::DidClosePopup
    /// (cc:680-685) runs HTMLSelectElement::PopupDidHide.
    PopupMenuDidClose {
        select: u64,
        close: PopupMenuClose,
    },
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

/// Borrowed live owners for one `InteractionEngine::Apply` turn. Never
/// stored.
///
/// `script` is the script runtime the turn lends when the caller is already
/// inside script (a WebAPI call such as `element.click()`, a microtask, a
/// Window task): the frame's listeners run in it through the Window's
/// [`WindowEventListeners`] (JSBasedEventListener::Invoke enters each
/// listener's own ScriptState, js_based_event_listener.cc:39-180). A turn
/// the embedder starts from outside script (host input, a task, a
/// BeginFrame) opens the frame Window's realm once around the turn and
/// lends it here; a frame without a Window lends none and reaches no author
/// listener.
pub struct TurnScope<'t> {
    pub document: &'t InteractionDocument,
    /// The presented frame admits input and defers form submission until
    /// the turn returns. Each hit test borrows its own frame's live view.
    pub fragments: Option<layout::result::PaintFragmentCursor<'t>>,
    pub script: Option<&'t dyn ScriptInvocation>,
}

impl<'t> TurnScope<'t> {
    /// A turn over the frame's Document with no resident fragments (every
    /// mutation except `Input` and `RecomputeMouseHoverState`) and no lent
    /// script.
    pub fn Document(document: &'t InteractionDocument) -> Self {
        Self {
            document,
            fragments: None,
            script: None,
        }
    }
    /// This turn lending the script runtime the caller is already inside.
    pub fn WithScript(mut self, script: Option<&'t dyn ScriptInvocation>) -> Self {
        self.script = script;
        self
    }
}

/// JSBasedEventListener::Invoke (js_based_event_listener.cc:39-180) for the
/// author listeners of one frame Window: one listener selection of an event
/// dispatch (`invocation`, at a node of `document`) run inside the turn's
/// lent script runtime. Each listener enters its own ScriptState, so a
/// listener of another Window of the same Agent runs in that Window's realm.
/// Bound once per Window (`InteractionBinding::WindowListeners`).
// Kept: Chromium virtual EventListener (the JS-based listeners of a Window;
// implemented by script_runner's LocalDOMWindow listener routing).
pub trait WindowEventListeners {
    fn Invoke(
        &self,
        script: &dyn ScriptInvocation,
        document: &InteractionDocument,
        invocation: &crate::event_dispatch_unit::event::EventListenerInvocation<'_>,
    ) -> crate::event_dispatch_unit::event::EventListenerResult;
}
/// The construction door: the services the Page's LocalFrame,
/// LocalFrameView and LocalDOMWindow hand the frame's Interaction when they
/// are created (Blink passes them as constructor members of the owners named
/// in each variant). Applied by `Interaction::Bind`.
pub enum InteractionBinding {
    ValidationPatternEngine(Rc<dyn crate::forms::ScriptRegexpFactory>),
    TemporalInputLocale(Rc<crate::embedder::forms::TemporalInputLocaleData>),

    /// LocalDOMWindow::performance_ (local_dom_window.h), the event-timing
    /// owner EventTiming reports to (core/timing/event_timing.cc).
    WindowPerformance(Rc<interaction_default::core::timing::window_performance::WindowPerformance>),
    /// The EventTarget listener-map owner (EventTarget::GetEventListeners,
    /// event_target.cc) boundary dispatch re-queries after listener changes.
    EventListenerInterest(Option<EventListenerInterestRef>),
    /// A Document with native listeners and no script realm. Both ports
    /// refer to the same live EventTarget table for the Document's lifetime.
    NativeEventListeners {
        interest: EventListenerInterestRef,
        dispatch: crate::event_dispatch_unit::event::EventListenerDispatcher<'static>,
    },
    /// The frame Window's JS-based listeners (LocalDOMWindow's
    /// JSBasedEventListener::Invoke), bound once per Window by
    /// WindowAgent::InitializeWindow; None for a frame whose Document has
    /// no Window.
    WindowListeners(Option<Rc<dyn WindowEventListeners>>),
    /// Editor's KillRing (editor.h kill_ring_), the platform kill ring.
    KillRing(Rc<dyn interaction_editing::core::editing::kill_ring::KillRingPlatform>),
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


/// Services shared by all LocalFrames in a Page. Install these before
/// attaching the initial document. A frame's own services use InteractionBinding.
pub enum PageBinding {
    /// Bind before the first widget input or frame attachment.
    Widget {
        clock: std::sync::Arc<dyn crate::host_event_clock::HostInputClock>,
        preferences: crate::embedder::InputPreferences,
    },
    Cursor(crate::hit_testing_unit::CursorSink),
    Chrome(interaction_output::ChromeEffectSink),
    Validation(crate::embedder::validation::ValidationMessageSink),
    MarkupHost(Rc<dyn crate::embedder::editing::EditingMarkupHost>),
}

/// Page-level operations that do not enter a frame's listener scope.
/// Input and script turns still use InteractionMutation with a TurnScope.
pub enum PageInteractionMutation<'a> {
    DetachFocus(InteractionFrameId),
    ShowValidationMessage {
        document: u128,
        anchor: u64,
        message: &'a [u16],
        sub_message: &'a [u16],
    },
    HideValidationMessage { document: u128, anchor: u64 },
    HideValidationMessageImmediately,
    NotifyHistoryUserActivation(InteractionFrameId, TimeTicks),
    ConsumeHistoryUserActivation(InteractionFrameId),
    StopAutoscroll,
    SetProgrammaticScrollOffset {
        frame: InteractionFrameId,
        node: u64,
        offset: gfx::Vector2dF,
        smooth: bool,
        source_type: crate::embedder::scroll::ScrollSourceType,
    },
    UpdateCompositorScrollAnimations,
    NotifyScrollAnimationFinished(
        interaction_scrolling::core::scroll::programmatic_scroll_animator::ScrollAnimationCompletion,
    ),
}
