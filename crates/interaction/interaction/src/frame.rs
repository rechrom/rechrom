//! Retained document/editor owners and synchronous host-only source stages.
//! Raw input is bound by page_interaction to the native EventHandler pipeline.

pub use crate::interaction_contract::{
    InteractionEffect, InteractionOutput, InteractionOutputEmitter, InteractionResult,
    InteractionState,
};
use crate::{
    event::{EventListenerDispatcher, EventListenerInterestRef},
    event_dispatcher::EventDispatcher,
    input_event::*,
    ownership::{InteractionDOMMutationEmitter, InteractionDocument, ReadNode},
};
use dom::InteractionStateMutation;
use interaction_scrolling::core::input::event_handler::EventHandlerScrollRouting;
use std::{cell::RefCell, ops::Range, rc::Rc};

pub use interaction_hit_testing::resident::point_queries::ResidentFragmentSource as InteractionFragmentSource;

// cpp: interaction/interaction_engine.cc:88-118
fn ExplicitTarget(input: &InputEvent) -> Option<u64> {
    match input {
        InputEvent::Focus(v) => (v.target_node_id != 0).then_some(v.target_node_id),
        InputEvent::Mouse(v) => v.target_node_id,
        InputEvent::Pointer(v) => v.target_node_id,
        InputEvent::Touch(_) | InputEvent::Gesture(_) => None,
        InputEvent::Wheel(v) => v.target_node_id,
        InputEvent::Key(v) => v.target_node_id,
        InputEvent::Composition(v) => v.target_node_id,
        InputEvent::TextInput(v) => v.target_node_id,
    }
}
// cpp: interaction/interaction_engine.h:36-56
// Clones retain the same input state/editor and listener slot. This permits
// source synchronous listener reentry without an exclusive Interaction borrow.
#[derive(Clone)]
/// One frame's interaction entity, seen through a turn scope.
///
/// `units` is the frame's persistent state, grouped by the unit that owns it
/// (`crates/interaction/README.md`, "Units"); every scoped copy shares it.
/// `listeners` and `script_invocation` are the turn's borrows: the only
/// fields that differ between scoped copies.
pub struct Interaction<'a> {
    pub(crate) units: Rc<FrameUnits>,
    script_invocation: Option<&'a dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation>,
    pub(crate) listeners: Rc<RefCell<Option<EventListenerDispatcher<'a>>>>,
}

/// The frame's persistent interaction state, by unit.
pub(crate) struct FrameUnits {
    /// Installed once with the units, shared by every listener scope.
    pub(crate) components: Rc<crate::engine::components::InteractionComponents>,
    pub(crate) operations: &'static crate::page_interaction::FrameOperations,
    /// FrameScheduler task bodies are shared by all listener scopes.
    pub(crate) tasks: Rc<crate::frame_tasks::FrameTaskQueue>,
    pub(crate) emit: InteractionOutputEmitter,
    pub(crate) state: Rc<RefCell<InteractionState>>,
    pub(crate) event_handling: Rc<crate::event_handling_unit::FrameEventHandling>,
    pub(crate) event_dispatch: Rc<crate::event_dispatch_unit::FrameEventDispatch>,
    pub(crate) focus: crate::focus_unit::FrameFocus,
    pub(crate) editing: Rc<crate::editing_unit::FrameEditing>,
    pub(crate) default_actions: FrameDefaultActions,
    pub(crate) scrolling: FrameScrolling,
    /// The frame's handle on the engine's OutputUnit, given when it attaches.
    pub(crate) output: RefCell<Option<interaction_output::OutputEmitter>>,
    /// The frame's identity and its frame tree's FrameHost
    /// (`InteractionBinding::FrameHost`).
    pub(crate) frame_host: RefCell<Option<crate::frame_host::FrameHostBinding>>,
    /// The frame's ChromeClient, LocalFrameClient and FrameScheduler
    /// (`InteractionBinding::FrameClients`).
    pub(crate) frame_clients: RefCell<Option<crate::frame_host::FrameClients>>,
    /// LocalFrame::Client(): the frame's LocalFrameClient
    /// (`InteractionEngine::Attach`), which takes its navigations.
    pub(crate) local_frame_client: RefCell<
        Option<Rc<dyn interaction_default::core::frame::local_frame_client::LocalFrameClient>>,
    >,
    /// The frame Window's JS-based listeners
    /// (`InteractionBinding::WindowListeners`); every turn lending a script
    /// runtime dispatches to them.
    pub(crate) window_listeners: RefCell<Option<Rc<dyn crate::mutation::WindowEventListeners>>>,
    /// HTMLFormElement submissions whose entry list waits for
    /// Document::UpdateStyleAndLayout; the turn that prepared them completes
    /// them (`Interaction::CompleteFormSubmissions`).
    pub(crate) pending_form_submissions:
        RefCell<std::collections::VecDeque<crate::interaction_contract::PreparedFormSubmission>>,
}


/// The frame's part of the DefaultActionsUnit: control state and form
/// navigation, owned by the unit's crate.
pub(crate) use interaction_default::default_actions_unit::FrameDefaultActions;

/// The frame's part of the ScrollingUnit: wheel routing and scroll managers.
pub(crate) struct FrameScrolling {
    pub(crate) native_wheel: Rc<RefCell<Option<Rc<EventHandlerScrollRouting>>>>,
    pub(crate) native_scroll: Rc<RefCell<Option<Rc<crate::scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners>>>>,
}

// WebTextInputInfo and ui::mojom::TextInputState. Keep the control type
// separate from the author's inputmode, including for password controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputType {
    Text, TextArea, Password, Search, Email, Number, Telephone, Url,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputMode {
    Default, None, Text, Tel, Url, Email, Numeric, Decimal, Search,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextInputAction {
    Default, Enter, Done, Go, Next, Previous, Search, Send,
}

/// Control metadata shared by hit testing and the focused IME client.
/// Reading this never accesses the field's text or selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextInputTraits {
    pub input_type: TextInputType,
    pub mode: TextInputMode,
    pub action: TextInputAction,
    pub virtual_keyboard_manual: bool,
}

impl TextInputTraits {
    pub fn ForControl(document: &dom::Document, index: usize) -> Option<Self> {
        let node = document.Node(index);
        // InputMethodController::TextInputType, InputModeOfFocusedElement
        // and InputActionOfFocusedElement (input_method_controller.cc).
        use dom::DOMInputType;
        if document.IsDisabledFormControl(index) || node.FindAttribute("readonly").is_some() {
            return None;
        }
        let input_type = match document.InputType(index) {
            Some(DOMInputType::kText) => TextInputType::Text,
            Some(DOMInputType::kPassword) => TextInputType::Password,
            Some(DOMInputType::kSearch) => TextInputType::Search,
            Some(DOMInputType::kEmail) => TextInputType::Email,
            Some(DOMInputType::kNumber) => TextInputType::Number,
            Some(DOMInputType::kTelephone) => TextInputType::Telephone,
            Some(DOMInputType::kURL) => TextInputType::Url,
            None if node.IsHTMLElement("textarea") => TextInputType::TextArea,
            _ => return None,
        };
        let keyword = |name| node.FindAttribute(name).map(|a| a.value.to_ascii_lowercase());
        let mode = match keyword("inputmode").as_deref() {
            Some("none") => TextInputMode::None,
            Some("text") => TextInputMode::Text,
            Some("tel") => TextInputMode::Tel,
            Some("url") => TextInputMode::Url,
            Some("email") => TextInputMode::Email,
            Some("numeric") => TextInputMode::Numeric,
            Some("decimal") => TextInputMode::Decimal,
            Some("search") => TextInputMode::Search,
            _ => TextInputMode::Default,
        };
        let action = match keyword("enterkeyhint").as_deref() {
            Some("enter") => TextInputAction::Enter,
            Some("done") => TextInputAction::Done,
            Some("go") => TextInputAction::Go,
            Some("next") => TextInputAction::Next,
            Some("previous") => TextInputAction::Previous,
            Some("search") => TextInputAction::Search,
            Some("send") => TextInputAction::Send,
            _ => TextInputAction::Default,
        };
        Some(Self {
            input_type,
            mode,
            action,
            // InputMethodController::VirtualKeyboardPolicyOfFocusedElement
            // (input_method_controller.cc:1947-1959).
            virtual_keyboard_manual: keyword("virtualkeyboardpolicy").as_deref() == Some("manual"),
        })
    }
}

/// Canonical editable text state exported to the platform IME host.
/// Offsets are UTF-16 code units, matching Blink and AppKit's text ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInputState {
    pub document_token: [u64; 2],
    pub node_id: u64,
    pub ime_sequence: u64,
    pub input_type: TextInputType,
    pub mode: TextInputMode,
    pub virtual_keyboard_manual: bool,
    /// WidgetBase sets this for one outgoing IME update, never on a DOM query.
    pub show_ime_if_needed: bool,
    pub action: TextInputAction,
    pub text: Vec<u16>,
    pub selection: Range<usize>,
    pub composition: Option<Range<usize>>,
}
/// Document exposes only the operation and primitive command result; the
/// descriptor, selection, compiled declarations and Editor remain private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentEditorCommandOperation {
    Execute,
    Supported,
    Enabled,
    State,
    Indeterm,
    Value,
}
#[derive(Clone, Debug)]
pub enum DocumentEditorCommandResult {
    Boolean(bool),
    Text(String),
}
/// Script Selection's directional endpoints projected from the canonical
/// FrameSelection.  Range ordering remains a DOM concern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DOMSelectionSnapshot {
    pub anchor: dom::DOMBoundaryPoint,
    pub focus: dom::DOMBoundaryPoint,
}
/// HTMLInputElement/HTMLTextAreaElement selection API value
/// (selectionStart, selectionEnd, selectionDirection), read from the text
/// control element's own cached selection (TextControlElement).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextControlSelectionSnapshot {
    pub start: usize,
    pub end: usize,
    pub backward: bool,
}
/// The original Document exec scope survives a WebAPI Trusted Types callback.
/// Its fields remain private; the embedding only checks the sink kind and
/// supplies the already checked value to Execute.
pub struct PreparedDocumentEditorCommand<'a> {
    // Drop queued events before clearing the source recursion flag.
    _events: interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'a>,
    _command: interaction_editing::core::editing::editor::EditorExecCommandScope,
    dispatcher: EventDispatcher<'a, 'a>,
    command: interaction_editing::core::editing::commands::editor_command_table::EditingCommandType,
}
impl crate::engine::components::IPreparedEditorCommand for PreparedDocumentEditorCommand<'_> {
    fn IsValueInterpretedAsHtml(&self) -> bool {
        use interaction_editing::core::editing::commands::editor_command_table::{
            EditingCommandType as C, EditorCommandSource as S,
        };
        self.command == C::InsertHTML
            && self
                .dispatcher
                .EditorCommandSupported(self.command, S::kDom)
    }
    fn Execute(
        &self,
        value: &str,
    ) -> Result<bool, crate::event_dispatch_unit::dispatcher::EditorCommandError> {
        self.dispatcher.ExecuteEditorCommandFromSource(self.command, value, interaction_editing::core::editing::commands::editor_command_table::EditorCommandSource::kDom)
    }
}
/// A constructor continuation carries no DOM/Layout borrow and no navigation
/// parameters. Page resumes it synchronously before the binding returns.
pub enum FormDataCreation {
    Ready(Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>),
    NeedsLifecycle(crate::input_type::FormSubmissionToken),
}

/// The frame's scrollbar controls the pointer managers drive. Hit testing
/// reads the frame's `FrameView` (`FrameUnits::PointerGeometry`).
#[derive(Clone)]
pub(crate) struct PointerInputBinding {
    pub(crate) controls: Rc<crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners>,
}

// Source: element.cc:10091-10131
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCaptureError {
    NoActivePointer,
    InvalidState,
}
// cpp: interaction/interaction_engine.cc:149-161
pub(crate) struct EmitStateMutationAtExit {
    before: InteractionState,
    current: Rc<RefCell<InteractionState>>,
    emit: InteractionOutputEmitter,
}
impl Drop for EmitStateMutationAtExit {
    fn drop(&mut self) {
        let state = *self.current.borrow();
        if state != self.before {
            (self.emit)(InteractionOutput::StateMutation(InteractionStateMutation {
                state,
            }))
        }
    }
}
impl<'a> Interaction<'a> {
    // cpp: interaction/interaction_engine.cc:122-144
    // Rust's nonnullable Rc callback enforces the source required mutation output.
    pub fn new(
        emit: InteractionOutputEmitter,
        listeners: Option<EventListenerDispatcher<'a>>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self::WithSelectionState(emit, listeners, Rc::new(Default::default()), clock)
    }
    pub fn WithSelectionState(
        emit: InteractionOutputEmitter,
        listeners: Option<EventListenerDispatcher<'a>>,
        selections: Rc<layout::values::SelectionState>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self::from_components(Rc::new(Default::default()),emit,listeners,selections,clock)
    }

    pub(crate) fn from_components(
        components: Rc<crate::engine::components::InteractionComponents>,
        emit: InteractionOutputEmitter,
        listeners: Option<EventListenerDispatcher<'a>>,
        selections: Rc<layout::values::SelectionState>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self {
            units: Rc::new(FrameUnits {
                operations: &crate::page_interaction::FrameOperations::CORE,
                tasks: Default::default(),
                emit,
                state: Rc::new(RefCell::new(InteractionState::default())),
                event_handling: Rc::new(crate::event_handling_unit::FrameEventHandling::new()),
                event_dispatch: Rc::new(crate::event_dispatch_unit::FrameEventDispatch::new(clock)),
                focus: crate::focus_unit::FrameFocus::default(),
                editing: Rc::new(crate::editing_unit::FrameEditing::new(selections, &components)),
                components,
                default_actions: FrameDefaultActions::new(),
                scrolling: FrameScrolling {
                    native_wheel: Rc::new(RefCell::new(None)),
                    native_scroll: Rc::new(RefCell::new(None)),
                },
                output: RefCell::new(None),
                frame_host: RefCell::new(None),
                frame_clients: RefCell::new(None),
                local_frame_client: RefCell::new(None),
                window_listeners: RefCell::new(None),
                pending_form_submissions: RefCell::new(Default::default()),
            }),
            script_invocation: None,
            listeners: Rc::new(RefCell::new(listeners)),
        }
    }
    pub fn WithDOMMutationEmitter(
        emit: InteractionDOMMutationEmitter,
        listeners: Option<EventListenerDispatcher<'a>>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self::new(
            Rc::new(move |output| {
                if let InteractionOutput::DocumentMutation(mutation) = output {
                    emit(&mutation)
                }
            }),
            listeners,
            clock,
        )
    }
    /// LocalFrame::Client(): the frame's LocalFrameClient, bound when the
    /// frame is attached (`InteractionEngine::Attach`). HTMLAnchorElement
    /// reaches it with the frame's own state (`AnchorFrame`), and form
    /// submission prepares its navigation through it.
    pub(crate) fn SetLocalFrameClient(
        &self,
        client: Rc<dyn interaction_default::core::frame::local_frame_client::LocalFrameClient>,
    ) {
        *self.units.local_frame_client.borrow_mut() = Some(client.clone());
        let anchor: Rc<dyn interaction_default::core::html::html_anchor_element::AnchorFrame> =
            Rc::new(FrameAnchorNavigation {
                units: Rc::downgrade(&self.units),
                client,
            });
        *self
            .units.event_handling.source_input
            .pointer_frame
            .anchor_navigation
            .borrow_mut() = Some(anchor);
    }
    /// CurrentInputEvent::Get()'s TimeStamp (frame_load_request.cc:129-131):
    /// the start time of the input the widget is dispatching, if any.
    pub fn CurrentInputStartTime(&self) -> Option<interaction_input::base::time::time::TimeTicks> {
        WithCurrentInputPayload(|event| Some(event.Event().TimeStamp()))
    }
    /// LocalFrame::Client(), once the frame is attached.
    pub(crate) fn LocalFrameClient(
        &self,
    ) -> Option<Rc<dyn interaction_default::core::frame::local_frame_client::LocalFrameClient>> {
        self.units.local_frame_client.borrow().clone()
    }
    /// The frame Window's JS-based listeners, bound once per Window.
    pub(crate) fn SetWindowListeners(
        &self,
        listeners: Option<Rc<dyn crate::mutation::WindowEventListeners>>,
    ) {
        *self.units.window_listeners.borrow_mut() = listeners;
    }
    /// This frame inside the script runtime the caller lends: its listeners
    /// run in it through the Window's `WindowEventListeners`
    /// (JSBasedEventListener::Invoke enters each listener's own
    /// ScriptState). A frame without a bound Window keeps the listener scope
    /// it was given.
    pub fn WithScriptInvocation<'scope>(
        &'scope self,
        invocation: &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    ) -> Interaction<'scope>
    where
        'a: 'scope,
    {
        let window = self.units.window_listeners.borrow().clone();
        let listeners: Option<EventListenerDispatcher<'scope>> = match window {
            Some(window) => Some(Rc::new(
                move |event: &crate::event::EventListenerInvocation<'_>,
                      document: &InteractionDocument,
                      _: &InteractionDOMMutationEmitter| {
                    window.Invoke(invocation, document, event)
                },
            )),
            None => self.listeners.borrow().clone(),
        };
        let mut scoped = self.WithOptionalScopedListeners(listeners);
        scoped.script_invocation = Some(invocation);
        scoped
    }
    pub(crate) fn ScriptInvocation(
        &self,
    ) -> Option<&'a dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation> {
        self.script_invocation
    }
    /// LocalDOMWindow's canonical performance owner, available before a script
    /// realm exists. Scoped listener adapters retain this same Window identity.
    pub(crate) fn BindWindowPerformance(
        &self,
        performance: Rc<interaction_default::core::timing::window_performance::WindowPerformance>,
    ) {
        *self.units.event_dispatch.event_timing.borrow_mut() = Some(performance);
    }
    /// Installs the original EventTarget listener-map owner. This is distinct
    /// from the call-scoped listener dispatcher: boundary dispatch re-queries
    /// capture interest after synchronous leave/over listener mutation.
    pub(crate) fn SetEventListenerInterest(&self, interest: Option<EventListenerInterestRef>) {
        *self.units.event_dispatch.listener_interest.borrow_mut() = interest;
    }
    /// The frame's ScrollableArea scrollbar and resizer controls the pointer
    /// managers drive (scrollbar.cc, paint_layer_scrollable_area.cc), over
    /// the frame's doors (`InteractionEngine::Attach`).
    pub(crate) fn BindPointerInput(&self) {
        let controls = Rc::new(
            crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControlOwners::new(
                crate::scrolling_unit::pointer_scroll_controls::FrameScrollbarServices::new(
                    Rc::downgrade(&self.units),
                ),
            ),
        );
        *self.units.event_handling.pointer_binding.borrow_mut() = Some(PointerInputBinding { controls });
    }
    pub fn TakeUnbufferedInputRequest(&self) -> bool {
        self.units.event_handling.source_input
            .pointer_frame
            .unbuffered_requested
            .replace(false)
    }
    pub(crate) fn CurrentTouchActionForGesture(
        &self,
    ) -> interaction_input::ui::events::gesture_detection::filtered_gesture_provider::TouchAction
    {
        interaction_input::ui::events::gesture_detection::filtered_gesture_provider::TouchAction(
            self.units.event_handling.source_input.pointer_frame.touch_action.get().0 as u8,
        )
    }
    pub(crate) fn RunScrollbarTimerTask(
        &self,
        task: crate::scrolling_unit::pointer_scroll_controls::ScrollbarTimerTask,
    ) -> std::io::Result<()> {
        let controls = self
            .units.event_handling.pointer_binding
            .borrow()
            .as_ref()
            .map(|binding| binding.controls.clone())
            .ok_or_else(|| std::io::Error::other("scrollbar timer input owner is detached"))?;
        controls.RunTimer(task)
    }
    pub(crate) fn HandleNativeScrollbarActivities(
        &self,
        activities: Vec<
            layout::values::NativeScrollbarActivity,
        >,
    ) -> std::io::Result<()> {
        let controls = self
            .units.event_handling.pointer_binding
            .borrow()
            .as_ref()
            .map(|binding| binding.controls.clone())
            .ok_or_else(|| std::io::Error::other("scrollbar input owner is detached"))?;
        controls.HandleNativeActivities(activities)
    }
    pub(crate) fn HasTransientUserActivation(&self) -> bool {
        self.units.event_handling.source_input
            .pointer_frame
            .activation
            .borrow()
            .IsActive(self.units.event_dispatch.clock.Now())
    }
    pub(crate) fn HasStickyUserActivation(&self) -> bool {
        self.units.event_handling.source_input
            .pointer_frame
            .activation
            .borrow()
            .HasBeenActive()
    }
    pub(crate) fn IsHistoryUserActivationActive(&self) -> bool {
        self.units.default_actions.history_activation
            .borrow()
            .IsActive()
    }
    pub(crate) fn NotifyHistoryUserActivationForFrame(
        &self,
        document: &InteractionDocument,
        now: interaction_input::base::time::time::TimeTicks,
    ) {
        if let Some(actions) = &self.units.components.default_actions {
            actions.RecordUserInteraction(self, document, now);
        }
    }
    /// Page calls this on each live local frame after the typed consumption
    /// effect. It deliberately leaves transient activation unchanged.
    pub(crate) fn ConsumeHistoryUserActivationForFrame(&self) {
        self.units.default_actions.history_activation
            .borrow_mut()
            .Consume();
    }
    pub(crate) fn ConsumeHistoryUserActivation(&self) {
        (self.units.emit)(InteractionOutput::Effect(
            InteractionEffect::ConsumeHistoryUserActivation,
        ));
    }
    pub(crate) fn CaptureMouseEventsToWidget(&self, capture: bool) {
        self.units.event_handling.source_input
            .event_handler
            .CaptureMouseEventsToWidget(capture, |capture| {
                (self.units.emit)(InteractionOutput::Effect(
                    InteractionEffect::CaptureMouseEventsToWidget(capture),
                ));
            });
    }
    /// Installs EventHandler's retained MouseWheelEventManager. The manager
    /// owns target latching across wheel phases and retains the exact same
    /// ScrollManager owner used by the remaining translated input managers.
    pub(crate) fn SetNativeWheelEventHandler(&self, manager: Option<Rc<EventHandlerScrollRouting>>) {
        *self.units.scrolling.native_wheel.borrow_mut() = manager;
    }
    pub(crate) fn HasRetainedWheelTarget(&self) -> bool {
        self.units.scrolling.native_wheel
            .borrow()
            .as_ref()
            .is_some_and(|handler| handler.GetMouseWheelEventManager().HasWheelTarget())
    }
    pub(crate) fn ClearRetainedWheelTarget(&self) {
        if let Some(handler) = self.units.scrolling.native_wheel.borrow().as_ref().cloned() {
            handler.GetMouseWheelEventManager().Clear();
        }
    }

    /// Connects the single Page ScrollManager to EventHandler's retained wheel
    /// manager using this facade's canonical DOM target registry and mouse
    /// state. The Document must be bound first (`InteractionEngine::
    /// DidBindDocument`).
    pub(crate) fn BindNativeWheelEventHandler(
        &self,
        scroll: Rc<crate::scroll::core::frame::local_frame_scroll::LocalFrameScrollOwners>,
        features: interaction_scrolling::core::input::mouse_wheel_event_manager::MouseWheelFeatures,
    ) -> bool {
        if self.units.event_dispatch.dispatch_state.borrow().is_none() {
            return false;
        }
        let mouse = crate::scrolling_unit::FrameMouseScrollState::new(
            scroll.clone(),
            self.units.event_handling.source_input.mouse.clone(),
        );
        let handler = scroll.LocalRootWheelEventHandler(mouse, features);
        *self.units.scrolling.native_scroll.borrow_mut() = Some(scroll);
        self.SetNativeWheelEventHandler(Some(handler));
        true
    }
    /// EventHandler::BubblingScroll enters the parent's retained manager at
    /// the embedded frame owner, preserving the native ancestor traversal.
    pub fn BubbleLogicalScroll(
        &self,
        direction: interaction_scrolling::core::input::scroll_manager::ScrollDirection,
        granularity: interaction_scrolling::core::input::scroll_manager::ScrollGranularity,
        starting_node_id: Option<u64>,
    ) -> bool {
        let Some(owners) = self.units.scrolling.native_scroll.borrow().clone() else {
            return false;
        };
        owners.ScrollManager().BubblingScroll(
            direction,
            granularity,
            starting_node_id.map(|node| owners.KeyboardScrollNode(node)),
            None,
            false,
        )
    }

    pub(crate) fn WithOptionalScopedListeners<'b>(
        &self,
        listeners: Option<EventListenerDispatcher<'b>>,
    ) -> Interaction<'b>
    where
        'a: 'b,
    {
        Interaction {
            units: self.units.clone(),
            script_invocation: self.script_invocation,
            listeners: Rc::new(RefCell::new(listeners)),
        }
    }

    // A document bind (◇ SynchronousMutationObserver DidBindDocument) is
    // fanned out by `InteractionEngine::DidBindDocument`, one step per unit,
    // in LocalFrame::DidAttachDocument's order (local_frame.cc:1021-1030).
    // The steps below are this frame's part of each unit until the C steps
    // move the state into the units.

    /// ◆ OutputUnit's part of a document bind: LocalFrameHost::SetCloseListener
    /// uses the existing Page output seam. The callback retains only a weak
    /// emitter, never the Document/engine.
    pub(crate) fn BindDocumentOutput(&self, document: &InteractionDocument) {
        let emit = Rc::downgrade(&self.units.emit);
        document
            .borrow_mut()
            .GetDocumentMut()
            .PopupLifecycleStateMut()
            .close_watcher_stack
            .close_signal_host = Some(Rc::new(move || {
            if let Some(emit) = emit.upgrade() {
                emit(InteractionOutput::Effect(
                    InteractionEffect::SignalCloseWatchers,
                ));
            }
        }));
    }

    /// ◆ DefaultActionsUnit's part of a document bind: the frame's control
    /// state sanitizes the new Document's input values.
    pub(crate) fn BindDocumentDefaultActions(&self, document: &InteractionDocument) {
        crate::default_actions_unit::form_validation::InstallInputValueSanitizer(
            document,
            self.units.default_actions.default_action_state.clone(),
        );
    }

    /// ◆ EventHandlingUnit's part of a document bind: EventHandler::Clear
    /// (event_handler.cc:327-347), which LocalFrame::DidAttachDocument runs
    /// (local_frame.cc:1029). A press, drag, capture or gesture of the
    /// previous Document stops before the new one receives input.
    pub(crate) fn ClearEventHandlerState(&self) {
        self.CaptureMouseEventsToWidget(false);
        // LocalFrame navigation clears PointerEventManager/Factory capture and
        // target state before the replacement Document starts receiving input.
        // The Page's DragController observes the previous Document when this
        // frame's drag transaction last ran over it: its destruction runs
        // DragController::ContextDestroyed (drag_controller.cc).
        let drag = self.units.event_handling.DragController();
        if drag.ObservesExecutionContext(self.units.event_handling.ExecutionContextKey()) {
            if let Some(transfer) = drag.GetDragState().drag_data_transfer.borrow().clone() {
                transfer.ClearDragImage();
                transfer.SetAccessPolicyNumb();
            }
            drag.ContextDestroyed();
        }
        // EventHandler::Clear leaves the Page's AutoscrollController alone:
        // it stops only when one of its LayoutObjects is destroyed
        // (LayoutObject::WillBeDestroyed, layout_object.cc:4086-4091), which
        // Layout runs for each LayoutObject it destroys through the Page's
        // controller (`PageMouseAutoscroll` as `LayoutAutoscrollController`).
        self.units.event_handling.source_input.EventHandlerState().ClearRetainedState();
        self.units.event_handling.source_input.pointer.Clear();
        self.units.event_handling.source_input.gesture.Clear();
        self.units.event_handling.source_input
            .pointer_frame
            .activation
            .borrow_mut()
            .Clear();
        self.units.event_handling.source_input
            .pointer_frame
            .unbuffered_requested
            .set(false);
        if let Some(binding) = self.units.event_handling.pointer_binding.borrow().as_ref() {
            binding.controls.Clear();
        }
        self.units.event_handling.source_input.event_handler.ClearMouseCapture();
        self.units.event_handling.source_input
            .event_handler
            .ClearLastScrollbarUnderMouse();
    }

    /// ◆ FocusUnit's part of a document bind: the previous Document's focus
    /// owner and navigation go; `BindFocusNavigation` installs the new
    /// Document's.
    pub(crate) fn DidBindDocumentFocus(&self) {
        self.units.focus.DidBindDocument();
    }

    /// ◇ SynchronousMutationObserver registration for the frame's Document
    /// (SynchronousMutationObserver::SetDocument, the last step of a bind):
    /// the Document's pre-unlink NodeWillBeRemoved stage and
    /// Element::RemovedFrom reach the frame's units through one observer
    /// (`page_event_dispatcher::FrameDocumentObserver`), in Chromium's order.
    pub(crate) fn ObserveDocument(&self, document: &InteractionDocument) {
        let dispatch_state = self.units.event_dispatch.DispatchState(document);
        let observer = dispatch_state.DocumentObserver(self.units.clone());
        document
            .borrow_mut()
            .GetDocumentMut()
            .SetNodeRemovalObserver(Some(Rc::downgrade(&observer)));
        *self.units.event_dispatch.node_removal_observer.borrow_mut() = Some(observer);
    }

    /// WillDetachDocument: the frame's observer stops receiving the
    /// Document's removals (the Document keeps only a weak edge to it).
    pub(crate) fn StopObservingDocument(&self) {
        self.units.event_dispatch.node_removal_observer.borrow_mut().take();
    }

    /// The frame's Interaction outside any turn: no listener dispatcher and
    /// no script invocation. The Document observer runs its dispatching
    /// steps through it.
    pub(crate) fn ForFrameUnits(units: Rc<FrameUnits>) -> Interaction<'static> {
        Interaction {
            units,
            script_invocation: None,
            listeners: Rc::new(RefCell::new(None)),
        }
    }

    /// ◆ FocusUnit's part of a removal: Document::RemoveFocusedElementOfSubtree
    /// (document.cc:5788-5822), which ContainerNode::RemoveChild and
    /// RemoveChildren run before the removal (container_node.cc:982,1122).
    /// When the removed subtree takes the focused element with it, focus
    /// moves to none through Document::ClearFocusedElement; blur, focusout
    /// and DOMFocusOut dispatch synchronously on the element
    /// (OmitBlurEventOnElementRemoval is test-only), and the state change
    /// leaves as an output before the removal goes on. The events reach the
    /// listeners of this scope: the caller's script turn when the mutation
    /// lends one (`dom::node_removal_observer::MutationFocusTurn`), none
    /// when the frame's Document observer runs the step outside a turn.
    pub(crate) fn RemoveFocusedElementOfSubtree(
        &self,
        document: &InteractionDocument,
        node: u64,
        among_children_only: bool,
    ) {
        let navigation = self.units.focus.Navigation();
        let Some(navigation) = navigation else {
            return;
        };
        let _emit_state = self.ExitGuard();
        let dispatcher = self.Dispatcher(document, None);
        let scope = interaction_focus::core::page::focus_controller::FocusDispatchScope {
            focus_events: Some(&dispatcher),
            ..Default::default()
        };
        navigation
            .Document()
            .RemoveFocusedElementOfSubtree(node, among_children_only, &scope);
    }

    pub fn FocusDocumentEventTarget(
        &self,
    ) -> Option<Rc<crate::focus_unit::FocusDocumentEventTarget>>
    where
        'a: 'static,
    {
        let state = self.units.event_dispatch.dispatch_state.borrow().as_ref()?.clone();
        Some(Rc::new(crate::focus_unit::FocusDocumentEventTarget {
            engine: self.clone(),
            document: state.Targets().DocumentOwner(),
        }))
    }
    pub(crate) fn DocumentActiveElementNode(&self) -> Option<u64> {
        self.units.components.focus.as_ref()?.ActiveElement(self)
    }
    /// TextInputStateChanged for a focused text control. The platform host
    /// borrows this already-owned value/selection state; it never reaches back
    /// into DOM or editing owners while AppKit synchronously queries the IME.
    pub(crate) fn TextInputState(&self, document: &InteractionDocument) -> Option<TextInputState> {
        self.units.components.editing.as_ref()?.TextInputState(self, document)
    }

    pub(crate) fn ReadTextInputState(&self, document: &InteractionDocument) -> Option<TextInputState> {
        let focused = self.units.state.borrow().focused_element?.Id();
        if self.units.editing.selections.ActiveControl() != Some(focused) {
            return None;
        }
        let selection = self
            .units
            .editing
            .selections
            .Get(document.borrow().GetDocument(), focused)?;
        let composition = self.units.editing.selections.Composition(focused);
        ReadNode(document, focused, |document, _, index| {
            let traits = TextInputTraits::ForControl(document, index)?;
            let text = document.TextControlInnerEditorValueUTF16(index);
            let selection = selection.Start().min(text.len())..selection.End().min(text.len());
            let composition =
                composition.map(|range| range.Start().min(text.len())..range.End().min(text.len()));
            Some(TextInputState {
                document_token: document.Token(),
                node_id: focused,
                ime_sequence: self.units.editing.ime_sequence.get(),
                input_type: traits.input_type,
                mode: traits.mode,
                virtual_keyboard_manual: traits.virtual_keyboard_manual,
                show_ime_if_needed: false,
                action: traits.action,
                text: text.to_vec(),
                selection,
                composition,
            })
        })?
    }
    /// Presence-only form of `TextInputState`: whether the focused element is
    /// a text control owning the active selection. FrameSelection's
    /// UpdateAppearance only asks whether such a selection exists
    /// (frame_selection.cc ComputeVisibleSelectionInDOMTree().IsCaret());
    /// the control's value is not read or copied.
    pub(crate) fn HasTextInputState(&self, document: &InteractionDocument) -> bool {
        let Some(focused) = self.units.state.borrow().focused_element.map(dom::Element::Id) else {
            return false;
        };
        if self.units.editing.selections.ActiveControl() != Some(focused)
            || self
                .units
                .editing
                .selections
                .Get(document.borrow().GetDocument(), focused)
                .is_none()
        {
            return false;
        }
        ReadNode(document, focused, |_, node, _| {
            node.IsHTMLElement("input") || node.IsHTMLElement("textarea")
        })
        .unwrap_or(false)
    }
    pub(crate) fn DocumentHasFocus(&self, page_active: bool, page_focused: bool) -> bool {
        self.units.components.focus.as_ref()
            .is_some_and(|focus| focus.DocumentHasFocus(self, page_active, page_focused))
    }
    /// The same retained FrameSelection that handles focus, editing and
    /// gesture transactions. Query services borrow this identity directly.
    /// Widget-level cursor control precedes ordinary gesture dispatch.
    pub fn WillHandleCursorControlGesture(&self, event: &WebGestureEvent) -> bool {
        let Some(selection) = &self.units.components.selection else { return false };
        if !self
            .units.event_handling.widget_cursor_control
            .borrow_mut()
            .WillHandleGestureEvent(event)
        {
            return false;
        }
        let point = event.PositionInWidget();
        selection.MoveHandle(self, crate::mutation::SelectionEdit::MoveCaret(
            (point.x() as i32, point.y() as i32),
        ));
        true
    }
    pub(crate) fn FrameSelectionOwner(
        &self,
    ) -> Option<Rc<crate::editing_unit::frame_selection::PageFrameSelection>> {
        self.units.editing.FrameSelection()
    }
    /// ◆ EditingUnit: this frame's editing owners, which the unit registers
    /// when the frame attaches.
    pub(crate) fn FrameEditing(&self) -> Rc<crate::editing_unit::FrameEditing> {
        self.units.editing.clone()
    }
    /// InteractionEngine::AttachFrame hands the frame its OutputUnit handle.
    pub(crate) fn SetOutput(&self, output: interaction_output::OutputEmitter) {
        *self.units.output.borrow_mut() = Some(output);
    }
    pub(crate) fn FrameEventHandling(&self) -> Rc<crate::event_handling_unit::FrameEventHandling> {
        self.units.event_handling.clone()
    }
    pub(crate) fn FrameEventDispatch(&self) -> Rc<crate::event_dispatch_unit::FrameEventDispatch> {
        self.units.event_dispatch.clone()
    }
    /// Script-facing Selection reads project the retained FrameSelection's
    /// original DOM positions (FrameSelection::GetSelectionInDomTree, as
    /// DomSelection::type, direction and extend read it).  WebAPI receives
    /// boundary values only; it does not retain another selection or infer
    /// positions from wrappers.
    pub(crate) fn DOMSelectionSnapshot(
        &self,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        let selection = self.FrameSelectionOwner()?.Current()?;
        Self::DOMSelectionBoundaries(document, selection)
    }
    /// DomSelection::PrimaryRangeOrNull's endpoints (dom_selection.cc:
    /// 587-609, 687-706): the Selection API's cached range while its
    /// selection is current, otherwise the visible selection's
    /// ParentAnchoredEquivalent positions. anchorNode / anchorOffset /
    /// focusNode / focusOffset, rangeCount, isCollapsed and getRangeAt read
    /// this range.
    pub(crate) fn DOMSelectionRangeSnapshot(
        &self,
        document: &InteractionDocument,
    ) -> Option<DOMSelectionSnapshot> {
        let selection = self.FrameSelectionOwner()?.SelectionForDocumentRange()?;
        Self::DOMSelectionBoundaries(document, selection)
    }
    fn DOMSelectionBoundaries(
        document: &InteractionDocument,
        selection: layout::values::DOMSelection,
    ) -> Option<DOMSelectionSnapshot> {
        use layout::values::EditingPositionAnchorType as A;
        let owner = document.borrow();
        let document = owner.GetDocument();
        let boundary = |position: layout::values::EditingPosition| {
            let node = document.FindNodeById(position.node_id?)?;
            let point = match position.anchor {
                A::OffsetInAnchor => dom::DOMBoundaryPoint {
                    node_id: document.Node(node).Id(),
                    offset: position.offset,
                },
                A::BeforeAnchor | A::AfterAnchor => {
                    let parent = document.Node(node).Parent()?;
                    let offset = document
                        .Node(parent)
                        .Children()
                        .iter()
                        .position(|child| *child == node)?
                        + usize::from(position.anchor == A::AfterAnchor);
                    dom::DOMBoundaryPoint {
                        node_id: document.Node(parent).Id(),
                        offset,
                    }
                }
                A::AfterChildren => dom::DOMBoundaryPoint {
                    node_id: document.Node(node).Id(),
                    offset: document.Node(node).Children().len(),
                },
            };
            document
                .ValidateRangeBoundaryPoints(point, point)
                .ok()
                .map(|_| point)
        };
        Some(DOMSelectionSnapshot {
            anchor: boundary(selection.anchor)?,
            focus: boundary(selection.focus)?,
        })
    }
    /// DomSelection::UpdateFrameSelection.  The Range remains DOM-owned; this
    /// publishes its live endpoints through the translated FrameSelection
    /// lifecycle, including typing closure, focus and selectionchange effects.
    pub fn SetDOMSelectionFromRange(&self, range: Option<dom::DOMStaticRange>) -> bool {
        self.units.components.selection.as_ref().is_some_and(|engine|engine.SetRange(self,range))
    }

    pub(crate) fn NativeSetDOMSelectionFromRange(&self, range: Option<dom::DOMStaticRange>) -> bool {
        use interaction_editing::core::editing::set_selection_options::{
            SetSelectionBy, SetSelectionOptions,
        };
        use layout::values::{EditingPosition, EditingTextAffinity};
        let Some(frame) = self.FrameSelectionOwner() else {
            return false;
        };
        let selection = range.map(|range| layout::values::DOMSelection {
            anchor: EditingPosition::new(range.start.node_id, range.start.offset),
            focus: EditingPosition::new(range.end.node_id, range.end.offset),
            affinity: EditingTextAffinity::Downstream,
        });
        frame.SetSelection(
            selection,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                set_selection_by: SetSelectionBy::kSystem,
                ..Default::default()
            },
        );
        // DomSelection::UpdateFrameSelection (dom_selection.cc:76-95):
        // CacheRangeIfSelectionOfDocument after SetSelectionDeprecated, so
        // the Selection API reads back the range it set, not its visible
        // canonicalization.
        frame.CacheRangeOfDocument();
        true
    }
    /// DomSelection::toString uses the same resident text iterator as copy and
    /// editing commands, rather than walking a JavaScript-side Range model.
    pub(crate) fn DOMSelectionText(&self) -> Vec<u16> {
        use crate::editing_unit::frame_selection::{CompositionTextQuery as Q, CompositionTextResult as R};
        let Some(frame) = self.FrameSelectionOwner() else {
            return Vec::new();
        };
        let Some(selection) = frame.Current() else {
            return Vec::new();
        };
        match frame.CompositionText(Q::SelectedTextForClipboard {
            selection,
            include_image_alt_text: false,
        }) {
            Some(R::Text(text)) => text,
            _ => Vec::new(),
        }
    }
    /// TextControlElement::selectionStart/selectionEnd/selectionDirection.
    /// This reads the element's cached selection (text_control_element.h
    /// cached_selection_start_/end_/direction_) and never reconstructs a range
    /// from script or focus state.
    pub(crate) fn TextControlSelectionSnapshot(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        if !crate::editing_unit::editing_owners::IsTextControl(document, id) {
            return None;
        }
        let selection = self.units.Editor().SelectionFor(document, id);
        Some(TextControlSelectionSnapshot {
            start: selection.Start(),
            end: selection.End(),
            backward: selection.IsBackward(),
        })
    }
    /// TextControlElement::setSelectionRangeForBinding
    /// (text_control_element.cc:485-496), the script selection members'
    /// door: SetSelectionRange, then ScheduleSelectEvent when the cached
    /// selection changed. UTF-16 clamping and the focused-versus-cached
    /// ownership split are applied inside Interaction.
    pub fn SetTextControlSelectionRange(
        &self,
        document: &InteractionDocument,
        id: u64,
        start: usize,
        end: usize,
        backward: bool,
    ) -> bool {
        self.units.components.selection.as_ref().is_some_and(|engine|engine.SetControlRange(self,document,id, TextControlSelectionSnapshot {start,end,backward}))
    }

    pub(crate) fn NativeSetTextControlSelectionRange(
        &self,
        document: &InteractionDocument,
        id: u64,
        start: usize,
        end: usize,
        backward: bool,
    ) -> bool {
        let focused = self.units.state.borrow().focused_element.map(dom::Element::Id) == Some(id);
        if !self
            .units.Editor()
            .SetSelectionRangeForBinding(document, id, start, end, backward, focused)
        {
            return false;
        }
        if !focused {
            return true;
        }
        let selection = self.units.Editor().SelectionFor(document, id);
        let endpoints = ReadNode(document, id, |document, _, control| {
            document
                .TextControlInnerEditorPosition(control, selection.anchor)
                .zip(document.TextControlInnerEditorPosition(control, selection.focus))
        })
        .flatten();
        let Some((anchor, focus)) = endpoints else {
            return false;
        };
        let Some(frame) = self.FrameSelectionOwner() else {
            return false;
        };
        frame.SetSelection(
            Some(layout::values::DOMSelection {
                anchor: layout::values::EditingPosition::new(anchor.node_id, anchor.offset),
                focus: layout::values::EditingPosition::new(focus.node_id, focus.offset),
                affinity: layout::values::EditingTextAffinity::Downstream,
            }),
            interaction_editing::core::editing::set_selection_options::SetSelectionOptions {
                should_close_typing: true,
                do_not_set_focus: true,
                ..Default::default()
            },
        );
        true
    }
    pub(crate) fn SourceInputOwners(&self) -> &crate::event_handling_unit::source_input_managers::ResidentCursorOwners {
        &self.units.event_handling.source_input
    }

    fn ResolvePointerCaptureElement(
        &self,
        document: &InteractionDocument,
        target: u64,
        require_connected: bool,
    ) -> Result<interaction_event_dispatch::core::dom::events::event::EventTargetRef, PointerCaptureError>
    {
        let dispatch = self
            .units.event_dispatch.dispatch_state
            .borrow()
            .as_ref()
            .filter(|dispatch| dispatch.MatchesDocument(document))
            .cloned()
            .ok_or(PointerCaptureError::InvalidState)?;
        {
            let owner = document.borrow();
            let tree = owner.GetDocument();
            let index = tree
                .FindNodeById(target)
                .ok_or(PointerCaptureError::InvalidState)?;
            if tree.Node(index).Type() != dom::persistent_document::DOMNodeType::kElement
                || (require_connected && !tree.IsConnectedToDocument(index))
            {
                return Err(PointerCaptureError::InvalidState);
            }
        }
        dispatch
            .ResolveTarget(target)
            .ok_or(PointerCaptureError::InvalidState)
    }

    /// Borrow the existing document dispatch identity for a native binding
    /// such as DataTransfer::setDragImage. No second target registry is made.
    pub(crate) fn ResolveDOMEventTarget(
        &self,
        document: &InteractionDocument,
        target: u64,
    ) -> Option<interaction_event_dispatch::core::dom::events::event::EventTargetRef> {
        self.units.event_dispatch.dispatch_state
            .borrow()
            .as_ref()
            .filter(|dispatch| dispatch.MatchesDocument(document))?
            .ResolveTarget(target)
    }

    // Source: element.cc:10091-10109; event_handler.cc:1599-1612
    pub fn SetPointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        target: u64,
    ) -> Result<(), PointerCaptureError> {
        if !self.units.event_handling.source_input.pointer.IsActive(pointer_id) {
            return Err(PointerCaptureError::NoActivePointer);
        }
        let target = self.ResolvePointerCaptureElement(document, target, true)?;
        // EventHandler::SetPointerCapture is void. The manager may decline a
        // currently active pointer that is not in active-buttons state without
        // converting that into an Element-level exception.
        self.units.event_handling.source_input
            .pointer
            .SetPointerCapture(pointer_id, target);
        Ok(())
    }

    // Source: element.cc:10113-10125; event_handler.cc:1614-1625
    pub fn ReleasePointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        target: u64,
    ) -> Result<(), PointerCaptureError> {
        if !self.units.event_handling.source_input.pointer.IsActive(pointer_id) {
            return Err(PointerCaptureError::NoActivePointer);
        }
        let target = self.ResolvePointerCaptureElement(document, target, false)?;
        self.units.event_handling.source_input
            .pointer
            .ReleasePointerCapture(pointer_id, &target);
        Ok(())
    }

    // Source: element.cc:10128-10131; event_handler.cc:1632-1639
    pub(crate) fn HasPointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        target: u64,
    ) -> bool {
        if !self.units.event_handling.source_input.pointer.IsActive(pointer_id) {
            return false;
        }
        self.ResolvePointerCaptureElement(document, target, false)
            .is_ok_and(|target| {
                self.units.event_handling.source_input
                    .pointer
                    .HasPointerCapture(pointer_id, &target)
            })
    }
    pub(crate) fn State(&self) -> InteractionState {
        *self.units.state.borrow()
    }
    /// Document command entry shares the retained Editor and synchronous
    /// listener scope with native key/menu commands.
    pub fn DocumentEditorCommand(
        &self,
        document: &InteractionDocument,
        operation: DocumentEditorCommandOperation,
        name: &str,
        value: &str,
    ) -> Result<DocumentEditorCommandResult, crate::event_dispatch_unit::dispatcher::EditorCommandError> {
        match &self.units.components.editing {
            Some(engine) => engine.Command(self,document,operation,name,value),
            None => Ok(crate::engine::components::unavailable_command(operation)),
        }
    }

    pub(crate) fn NativeDocumentEditorCommand(
        &self,
        document: &InteractionDocument,
        operation: DocumentEditorCommandOperation,
        name: &str,
        value: &str,
    ) -> Result<DocumentEditorCommandResult, crate::event_dispatch_unit::dispatcher::EditorCommandError> {
        use interaction_editing::core::editing::commands::editor_command_table::{
            EditingCommandType, EditingTriState, EditorCommandSource,
        };
        let command = EditingCommandType::FromCommandName(&name.encode_utf16().collect::<Vec<_>>());
        let dispatcher = self.Dispatcher(document, None);
        if !dispatcher.frame_selection.as_ref().is_some_and(|s| s.IsAvailable()) {
            return Ok(if operation == DocumentEditorCommandOperation::Value {
                DocumentEditorCommandResult::Text(String::new())
            } else {
                DocumentEditorCommandResult::Boolean(false)
            });
        }
        let source = EditorCommandSource::kDom;
        use DocumentEditorCommandOperation::*;
        Ok(match operation {
            Execute => {
                let Some(prepared) = self.PrepareDocumentEditorCommand(document, name)? else {
                    return Ok(DocumentEditorCommandResult::Boolean(false));
                };
                DocumentEditorCommandResult::Boolean(prepared.Execute(value)?)
            }
            Supported => DocumentEditorCommandResult::Boolean(
                dispatcher.EditorCommandSupported(command, source),
            ),
            Enabled => DocumentEditorCommandResult::Boolean(
                dispatcher.EditorCommandEnabled(command, source)?,
            ),
            State => DocumentEditorCommandResult::Boolean(
                dispatcher.EditorCommandState(command, source)? == EditingTriState::kTrue,
            ),
            Indeterm => DocumentEditorCommandResult::Boolean(
                dispatcher.EditorCommandState(command, source)? == EditingTriState::kMixed,
            ),
            Value => {
                DocumentEditorCommandResult::Text(dispatcher.EditorCommandValue(command, source)?)
            }
        })
    }
    pub fn PrepareDocumentEditorCommand(
        &self,
        document: &InteractionDocument,
        name: &str,
    ) -> Result<
        Option<Box<dyn crate::engine::components::IPreparedEditorCommand + 'a>>,
        crate::event_dispatch_unit::dispatcher::EditorCommandError,
    > {
        match &self.units.components.editing {
            Some(engine) => engine.PrepareCommand(self,document,name),
            None => Ok(None),
        }
    }

    pub(crate) fn NativePrepareDocumentEditorCommand(
        &self,
        document: &InteractionDocument,
        name: &str,
    ) -> Result<
        Option<PreparedDocumentEditorCommand<'a>>,
        crate::event_dispatch_unit::dispatcher::EditorCommandError,
    > {
        use interaction_editing::core::editing::commands::editor_command_table::EditingCommandType;
        let dispatcher = self.Dispatcher(document, None);
        if !dispatcher.frame_selection.as_ref().is_some_and(|s| s.IsAvailable()) {
            return Ok(None);
        }
        let Some(scope) = dispatcher
            .EditingOwners()
            .ime_typing
            .editor
            .TryExecCommandScope()
        else {
            return Ok(None);
        };
        let events = dispatcher.EditorCommandEventQueueScope();
        dispatcher.TidyUpHtmlStructure()?;
        Ok(Some(PreparedDocumentEditorCommand {
            _events: events,
            _command: scope,
            dispatcher,
            command: EditingCommandType::FromCommandName(&name.encode_utf16().collect::<Vec<_>>()),
        }))
    }
    pub(crate) fn Dispatcher<'frame>(
        &self,
        document: &InteractionDocument,
        editing_geometry: Option<interaction_editing::core::editing::editing_position_context::PreparedEditingGeometry<'frame>>,
    ) -> EventDispatcher<'a, 'frame> {
        let submit_engine = self.clone();
        let submit_document = document.clone();
        let submit_form = Rc::new(move |result| {
            use crate::input_type::PrepareFormEntryListResult;
            let prepared = match result {
                Ok(Some(prepared)) => prepared,
                Ok(None) => return,
                Err(error) => {
                    submit_engine.EmitFormSubmissionError(error);
                    return;
                }
            };
            let token = match &prepared {
                PrepareFormEntryListResult::Ready(pending) => pending.Token(),
                PrepareFormEntryListResult::NeedsLifecycle(token) => token,
            };
            let Some(mut parameters) = FormSubmissionParametersFor(
                &submit_document,
                token.Form(),
                token.Submitter(),
                submit_engine.HasTransientUserActivation(),
            ) else {
                return;
            };
            parameters.scheduling = token.Scheduling();
            match prepared {
                PrepareFormEntryListResult::Ready(pending) => {
                    // Append consumed the call-scoped geometry. Finish uses a
                    // new dispatcher with no Layout borrow through script.
                    submit_engine.FinishFormSubmission(&submit_document, pending, parameters);
                }
                PrepareFormEntryListResult::NeedsLifecycle(token) => {
                    // The entry list needs Document::UpdateStyleAndLayout,
                    // which cannot run inside this dispatch: the turn
                    // completes it (`CompleteFormSubmissions`).
                    submit_engine.units.pending_form_submissions.borrow_mut().push_back(
                        crate::interaction_contract::PreparedFormSubmission {
                            token,
                            parameters,
                        },
                    );
                }
            }
        });
        let editing_geometry_revision =
            editing_geometry.map(|_| document.borrow().GetMeasurementGeometryRevision());
        let turn = Rc::new(crate::event_dispatch_unit::dispatcher::DispatchTurn::new(
            self.script_invocation,
            self.listeners.clone(),
            Some(submit_form),
            editing_geometry,
            editing_geometry_revision,
        ));
        EventDispatcher::ForTurn(self.units.clone(), self.FrameDispatcher(document), turn)
    }

    /// The frame's dispatcher lent to one EventHandler input: the input's
    /// script invocation and its accumulated dispatch result are the turn's.
    pub(crate) fn DispatcherForInput(
        &self,
        document: &InteractionDocument,
        script_invocation: Option<
            &'a dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
        >,
        result: Rc<std::cell::Cell<crate::event_dispatch_unit::dispatcher::DispatchEventResult>>,
    ) -> EventDispatcher<'a, 'a> {
        let scoped = Interaction {
            units: self.units.clone(),
            script_invocation,
            listeners: self.listeners.clone(),
        };
        let dispatcher = scoped.Dispatcher(document, None);
        dispatcher.BindInputDispatchResult(result);
        dispatcher
    }

    /// ◆ EventDispatchUnit: the frame's one dispatcher for `document`,
    /// constructed once per Document and kept by the unit.
    pub(crate) fn FrameDispatcher(
        &self,
        document: &InteractionDocument,
    ) -> Rc<crate::event_dispatch_unit::dispatcher::FrameEventDispatcher> {
        self.units.event_dispatch.Dispatcher(
            document,
            &self.units.emit,
            self.units.focus.DocumentFocus(),
            self.units.editing.FrameSelection(),
        )
    }

    /// Publishes native view activation through the same call-scoped event
    /// dispatcher used by input focus transactions. Chromium's Page focus
    /// controller synchronously dispatches Window/Element focus events here;
    /// the embedding must not invoke that controller without this scope.
    pub(crate) fn SetPageActive(&self, document: &InteractionDocument, active: bool) {
        let Some(navigation) = self.units.focus.Navigation() else {
            return;
        };
        let dispatcher = self.Dispatcher(document, None);
        let scope = interaction_focus::core::page::focus_controller::FocusDispatchScope {
            focus_events: Some(&dispatcher),
            ..Default::default()
        };
        let controller = navigation.Controller();
        if active {
            controller.SetActive(true);
            controller.SetFocusedWithScope(true, &scope);
        } else {
            controller.SetFocusedWithScope(false, &scope);
            controller.SetActive(false);
        }
    }

    pub(crate) fn DOMEventTargets(
        &self,
        document: &InteractionDocument,
    ) -> Rc<crate::event_dispatch_unit::dom_event::DomEventTargets> {
        self.units.event_dispatch.DispatchState(document).Targets()
    }
    /// Constructs the no-submitter source entry list and synchronously emits
    /// formdata with the same native data owner. Missing layout/payload facts
    /// are explicit admission results; submission scheduling remains separate.
    pub(crate) fn RunPopupTask(
        &self,
        document: &InteractionDocument,
        task: interaction_default::default_actions_unit::popup_lifecycle::PopupTask,
    ) -> Result<(), interaction_default::default_actions_unit::popup_lifecycle::PointerDomError> {
        self.Dispatcher(document, None).PopupLifecycle().RunPopupTask(
            task,
        )
    }
    /// LocalFrameView::ScrollableAreas, read from the frame's view
    /// (ScrollingUnit's `FrameViewScrollableAreas`), installed for every
    /// frame's view.
    fn SetFrameViewScrollableAreas(&self) {
        let areas: Rc<dyn crate::core::frame::local_frame_view::LocalFrameViewScrollableAreas> =
            Rc::new(crate::scrolling_unit::FrameViewScrollableAreas {
                units: Rc::downgrade(&self.units),
            });
        *self.units.event_handling.source_input.frame_view.scrollable_areas.borrow_mut() =
            Some(areas);
    }
    pub(crate) fn SetGestureSettings(
        &self,
        settings: crate::core::input::gesture_manager::GestureSettings,
    ) {
        self.units.event_handling.source_input.frame_view.settings.set(settings);
    }
    /// The frame's identity and FrameHost (LocalFrame / LocalFrameView).
    pub(crate) fn SetFrameHost(&self, host: crate::frame_host::FrameHostBinding) {
        // LocalFrame::View() for the frame's editing owners (the positions a
        // hit node hands on).
        self.units.editing.BindFrameHost(host.clone());
        *self.units.frame_host.borrow_mut() = Some(host);
        // Every LocalFrameView owns its scrollable_areas_
        // (local_frame_view.h), and GestureManager::HandleGestureTapDown
        // cancels the animations of the frame whose EventHandler takes the
        // gesture (gesture_manager.cc:216-224), a child frame's included.
        self.SetFrameViewScrollableAreas();
    }
    /// The frame's ChromeClient, LocalFrameClient and FrameScheduler.
    pub(crate) fn SetFrameClients(&self, clients: crate::frame_host::FrameClients) {
        self.units.editing.BindChromeClient(clients.chrome.clone());
        *self.units.frame_clients.borrow_mut() = Some(clients);
    }
    /// The frame's identity and FrameHost, once bound. Units read a view
    /// through it (`FrameHostBinding::ReadView`) and never hold the view.
    #[allow(dead_code)] // read by the units once they move onto FrameHost
    pub(crate) fn FrameHost(&self) -> Option<crate::frame_host::FrameHostBinding> {
        self.units.frame_host.borrow().clone()
    }
    /// The frame's outward clients, once bound.
    #[allow(dead_code)] // read by the units once they move onto the clients
    pub(crate) fn FrameClients(&self) -> Option<crate::frame_host::FrameClients> {
        self.units.frame_clients.borrow().clone()
    }
    pub(crate) fn DirectoryFilesChosen(
        &self,
        document: &InteractionDocument,
        node: u64,
        files: Result<Vec<std::sync::Arc<fileapi::File>>, fileapi::NativeFileError>,
    ) {
        let _emit_state = self.ExitGuard();
        crate::event_handling_unit::file_input_drop::DirectoryFilesChosen(
            &self.Dispatcher(document, None),
            node,
            files,
        );
    }
    /// FileChooser::DidChooseFiles → FileInputType::FilesChosen /
    /// FileChooserCanceled (file_chooser.cc:113-124, file_input_type.cc:
    /// 480-516) for the file input `input`.
    pub(crate) fn FilesChosen(
        &self,
        document: &InteractionDocument,
        input: u64,
        result: Option<crate::embedder::file_chooser::FileChooserResult>,
        reader: Option<&std::sync::Arc<dyn fileapi::NativeFileReader>>,
        connected_chooser: bool,
    ) {
        let _emit_state = self.ExitGuard();
        crate::event_handling_unit::file_input_drop::FilesChosen(
            &self.Dispatcher(document, None),
            input,
            result,
            reader,
            connected_chooser,
        );
    }
    /// The browser's ColorChooser reply for the color input `input`:
    /// ColorChooserUIController::DidChooseColor → ColorInputType::
    /// DidChooseColor, or EndChooser → ColorInputType::DidEndChooser
    /// (color_chooser_ui_controller.cc:74-89, color_input_type.cc:341-358).
    pub(crate) fn ColorChooserReply(
        &self,
        document: &InteractionDocument,
        input: u64,
        reply: crate::embedder::color_chooser::ColorChooserReply,
    ) {
        use crate::embedder::color_chooser::ColorChooserReply;
        use interaction_default::core::html::forms::color_input_type;
        let _emit_state = self.ExitGuard();
        let dispatcher = self.Dispatcher(document, None);
        let context = dispatcher.Context();
        let element =
            interaction_default::core::html::forms::html_input_element::HTMLInputElement::new(
                context, input,
            );
        match reply {
            ColorChooserReply::DidChooseColor(color) => {
                color_input_type::DidChooseColor(&element, color)
            }
            ColorChooserReply::DidEndChooser => color_input_type::DidEndChooser(&element),
        }
    }
    /// HTMLInputElement::showPicker's last steps (html_input_element.cc:
    /// 2661-2663) once the bindings checked mutability and the transient
    /// activation: LocalFrame::ConsumeTransientUserActivation, then
    /// input_type_view_->OpenPopupView() of the input `input`.
    pub fn ShowPicker(&self, document: &InteractionDocument, input: u64) {
        use interaction_default::core::html::forms::input_type_view::InputTypeView as _;
        let _emit_state = self.ExitGuard();
        let dispatcher = self.Dispatcher(document, None);
        let context = dispatcher.Context();
        context.host.ConsumeTransientUserActivation();
        let element =
            interaction_default::core::html::forms::html_input_element::HTMLInputElement::new(
                context, input,
            );
        element.CreateInputTypeView().OpenPopupView();
    }
    pub(crate) fn DragCaretSelection(&self) -> Option<layout::values::DOMSelection> {
        // DragController's drag caret, while it is connected (drag_caret.cc).
        let caret = self.units.event_handling.DragController().DragCaret()?;
        if !caret.IsConnected() {
            return None;
        }
        caret.Selection()
    }
    pub fn CreateScriptCloseWatcher(
        &self,
        document: &InteractionDocument,
        host_id: u64,
        target: Rc<interaction_event_dispatch::core::dom::events::event_target::EventTarget>,
        aborted: bool,
    ) -> Result<
        Rc<interaction_default::core::html::closewatcher::close_watcher::NativeCloseWatcher>,
        interaction_default::default_actions_unit::popup_lifecycle::PointerDomError,
    > {
        self.Dispatcher(document, None).PopupLifecycle().CreateScriptCloseWatcher(
            host_id,
            target,
            aborted,
        )
    }
    pub fn InvokeScriptCloseWatcher(
        &self,
        document: &InteractionDocument,
        watcher: dom_values::popup_types::CloseWatcherId,
        request: bool,
    ) -> Result<(), interaction_default::default_actions_unit::popup_lifecycle::PointerDomError> {
        self.Dispatcher(document, None).PopupLifecycle().InvokeScriptCloseWatcher(
            watcher,
            request,
        )
    }
    pub fn DestroyScriptCloseWatcher(
        &self,
        document: &InteractionDocument,
        watcher: dom_values::popup_types::CloseWatcherId,
    ) {
        self.Dispatcher(document, None).PopupLifecycle().DestroyScriptCloseWatcher(
            watcher,
        );
    }
    pub(crate) fn SignalCloseWatchers(
        &self,
        document: &InteractionDocument,
    ) -> Result<(), interaction_default::default_actions_unit::popup_lifecycle::PointerDomError> {
        self.Dispatcher(document, None).PopupLifecycle().SignalCloseWatchers()
    }

    pub fn ApplyPopupMutation(
        &self,
        document: &InteractionDocument,
        mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, interaction_default::default_actions_unit::popup_lifecycle::PointerDomError> {
        self.units.components.default_actions.as_ref().map_or(Ok(false), |actions| actions.ApplyPopup(self, document, mutation))
    }

    pub fn DrainPopupLifecycle(
        &self,
        document: &InteractionDocument,
    ) -> Result<(), interaction_default::default_actions_unit::popup_lifecycle::PointerDomError> {
        self.units.components.default_actions.as_ref().map_or(Ok(()), |actions| actions.DrainPopups(self, document))
    }

    /// The default-action engine owns form history. A document without that
    /// service has no controller to register with the DOM.
    pub fn InstallFormController(&self, document: &InteractionDocument) -> Option<Rc<crate::embedder::forms::PageFormController>>
    where 'a: 'static {
        self.units.components.default_actions.as_ref()?.InstallFormController(self, document)
    }

    pub(crate) fn SaveFormControlState(
        &self,
        document: &InteractionDocument,
        node: u64,
    ) -> Vec<Rc<[u16]>> {
        let dispatcher = self.Dispatcher(document, None);
        let result = crate::default_actions_unit::input_type::SaveFormControlState(&dispatcher.Context(), node);
        result
    }
    pub(crate) fn RestoreFormControlState(
        &self,
        document: &InteractionDocument,
        node: u64,
        state: &[Rc<[u16]>],
        reader: Option<std::sync::Arc<dyn fileapi::NativeFileReader>>,
    ) -> Result<(), navigation_history::FormStateRestoreError> {
        let dispatcher = self.Dispatcher(document, None);
        let result = crate::default_actions_unit::input_type::RestoreFormControlState(
            &dispatcher.Context(),
            node,
            state,
            reader,
        );
        result
    }
    pub(crate) fn BeginFormStateEventQueueScope(
        &self,
        document: &InteractionDocument,
    ) -> interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'a> {
        self.Dispatcher(document, None).FormStateEventQueueScope()
    }

    pub fn DocumentAutofocusDelegate(&self, document: &InteractionDocument) -> Option<u64> {
        self.Dispatcher(document, None).PopupLifecycle().DocumentAutofocusDelegate()
    }
    /// Starts FormData(form, submitter) with the current call's native
    /// listener scope. Lifecycle continuation is a value returned to Page;
    /// this method never invokes a lifecycle host or schedules navigation.
    pub fn CreateFormData(
        &self,
        document: &InteractionDocument,
        form: u64,
        submitter: Option<u64>,
    ) -> Result<
        FormDataCreation,
        interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError,
    > {
        let prepared = {
            let dispatcher = self.Dispatcher(document, None);
            let result =
                crate::default_actions_unit::input_type::PrepareFormData(&dispatcher.Context(), form, submitter)?;
            result
        };
        match prepared {
            crate::input_type::PrepareFormEntryListResult::Ready(pending) => self
                .FinishFormData(document, pending)
                .map(FormDataCreation::Ready),
            crate::input_type::PrepareFormEntryListResult::NeedsLifecycle(token) => {
                Ok(FormDataCreation::NeedsLifecycle(token))
            }
        }
    }
    /// The FormData(form, submitter) constructor (form_data.cc FormData::
    /// Create → HTMLFormElement::ConstructEntryList): when the entry list
    /// needs the lifecycle, Document::UpdateStyleAndLayout runs through the
    /// frame's FrameHost and the entry list resumes over the fresh layout,
    /// in this call's listener scope.
    pub fn ConstructFormData(
        &self,
        document: &InteractionDocument,
        form: u64,
        submitter: Option<u64>,
    ) -> Result<
        Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>,
        interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError,
    > {
        use interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError as E;
        match self.CreateFormData(document, form, submitter)? {
            FormDataCreation::Ready(data) => Ok(data),
            FormDataCreation::NeedsLifecycle(token) => {
                match self
                    .ResumeEntryListAfterLifecycle(document, token)
                    .map_err(crate::input_type::FormDataConstructionErrorFor)?
                {
                    Some(crate::input_type::PrepareFormEntryListResult::Ready(pending)) => {
                        self.FinishFormData(document, pending)
                    }
                    Some(crate::input_type::PrepareFormEntryListResult::NeedsLifecycle(_)) => Err(
                        E::InvalidState("FormData layout preparation did not complete."),
                    ),
                    None => Err(E::InvalidState("The form is constructing entry list.")),
                }
            }
        }
    }
    /// The form submissions this frame's turn prepared that wait for the
    /// lifecycle (HTMLFormElement::PrepareForSubmission →
    /// ConstructEntryList after Document::UpdateStyleAndLayout): each runs
    /// the frame's lifecycle door, resumes its entry list over the fresh
    /// layout (no layout borrow survives into script) and schedules its
    /// navigation, in this scope's listener turn.
    pub fn CompleteFormSubmissions(&self, document: &InteractionDocument) {
        if self.HasPendingFormSubmissions() {
            if let Some(actions) = &self.units.components.default_actions { actions.CompleteForms(self,document); }
        }
    }

    pub(crate) fn ResumePendingSubmissions(&self, document: &InteractionDocument) {
        loop {
            let Some(submission) = self.units.pending_form_submissions.borrow_mut().pop_front()
            else {
                break;
            };
            match self.ResumeEntryListAfterLifecycle(document, submission.token) {
                Ok(Some(crate::input_type::PrepareFormEntryListResult::Ready(pending))) => {
                    self.SubmitEntryList(document, pending, submission.parameters)
                }
                Ok(Some(crate::input_type::PrepareFormEntryListResult::NeedsLifecycle(_)))
                | Ok(None) => {}
                Err(error) => self.EmitFormSubmissionError(error),
            }
        }
    }
    /// Document::UpdateStyleAndLayout through the frame's FrameHost, then
    /// the entry list resumed over the frame's resident layout, read through
    /// one view (no script runs inside it). None when the frame has no
    /// FrameHost or no laid-out view.
    fn ResumeEntryListAfterLifecycle(
        &self,
        document: &InteractionDocument,
        token: crate::input_type::FormSubmissionToken,
    ) -> Result<Option<crate::input_type::PrepareFormEntryListResult>, crate::input_type::FormDataAdmission>
    {
        let Some(host) = self.FrameHost() else {
            return Ok(None);
        };
        if host
            .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::StyleAndLayout)
            .is_err()
        {
            return Ok(None);
        }
        let resumed = host.ReadView(|view| {
            view.LayoutOutput().map(|output| {
                self.ResumeFormSubmission(
                    document,
                    token,
                    interaction_editing::core::editing::editing_position_context::PreparedEditingGeometry::new(
                        output,
                    ),
                )
            })
        });
        match resumed {
            Ok(Some(result)) => result,
            _ => Ok(None),
        }
    }
    /// The caller releases its resident Layout borrow before entering this
    /// synchronous formdata dispatch. The constructor result has a separate
    /// mutable data owner from the object exposed by the event.
    pub fn FinishFormData(
        &self,
        document: &InteractionDocument,
        pending: crate::input_type::PendingFormEntryList,
    ) -> Result<
        Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>,
        interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError,
    > {
        let entries = self
            .Dispatcher(document, None)
            .FinishEntryList(pending)
            .map_err(crate::input_type::FormDataConstructionErrorFor)?;
        Ok(
            interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject::new(
                Rc::unwrap_or_clone(entries),
            ),
        )
    }
    pub fn ConstructFormEntryList(
        &self,
        document: &InteractionDocument,
        form: u64,
        encoding: &str,
    ) -> Result<
        Option<Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>>,
        crate::input_type::FormDataAdmission,
    > {
        self.Dispatcher(document, None)
            .ConstructFormEntryList(form, encoding)
    }
    /// Resume only entry construction against the embedding's current
    /// resident output. The returned owner contains no fragment lifetime.
    pub fn ResumeFormSubmission(
        &self,
        document: &InteractionDocument,
        token: crate::input_type::FormSubmissionToken,
        geometry: interaction_editing::core::editing::editing_position_context::PreparedEditingGeometry<'_>,
    ) -> Result<
        Option<crate::input_type::PrepareFormEntryListResult>,
        crate::input_type::FormDataAdmission,
    > {
        self.Dispatcher(document, Some(geometry))
            .ResumeFormEntryList(token)
    }
    /// Runs after the caller releases its resident Layout borrow, in the
    /// original listener transaction. The same FormData object is exposed to
    /// listeners, then frozen by the owning form implementation.
    pub fn FinishFormSubmission(
        &self,
        document: &InteractionDocument,
        pending: crate::input_type::PendingFormEntryList,
        parameters: crate::interaction_contract::FormSubmissionParameters,
    ) {
        if let Some(actions) = &self.units.components.default_actions { actions.FinishForm(self,document,pending,parameters); }
    }

    pub(crate) fn SubmitEntryList(
        &self,
        document: &InteractionDocument,
        pending: crate::input_type::PendingFormEntryList,
        parameters: crate::interaction_contract::FormSubmissionParameters,
    ) {
        let _submission_scope = pending.Token().SubmissionScope();
        let dispatcher = self.Dispatcher(document, None);
        match dispatcher.FinishEntryList(pending) {
            Ok(entries) => {
                if parameters
                    .scheduling
                    .as_ref()
                    .is_some_and(|scheduling| !scheduling.task.IsCurrent())
                {
                    return;
                }
                // FrameLoader's ScheduleFormSubmission preconditions
                // (frame_loader.cc) through LocalFrame::Client().
                let client = self.LocalFrameClient();
                if client.as_ref().is_some_and(|client| {
                    !client.PrepareFormNavigation(&parameters.target.clone().into(), &dispatcher)
                }) {
                    return;
                }
                (self.units.emit)(InteractionOutput::Effect(InteractionEffect::SubmitForm {
                    parameters,
                    entries,
                }));
            }
            Err(error) => self.EmitFormSubmissionError(error),
        }
    }

    fn EmitFormSubmissionError(&self, error: crate::input_type::FormDataAdmission) {
        (self.units.emit)(InteractionOutput::Effect(
            InteractionEffect::FormSubmissionError(error),
        ));
    }
    pub(crate) fn RefreshSelectTextStyleAndContent(&self, document: &InteractionDocument, select: u64) {
        crate::default_actions_unit::input_type::RefreshSelectTextStyleAndContent(
            &self.Dispatcher(document, None).Context(),
            select,
        );
    }
    /// The menu-list popup of `select` closed in the embedder
    /// (InternalPopupMenu::SetValueAndClosePopup / CancelPopup and
    /// DidClosePopup).
    pub(crate) fn SelectPopupMenuDidClose(
        &self,
        document: &InteractionDocument,
        select: u64,
        close: interaction_hit_testing::frame::PopupMenuClose,
    ) {
        let _emit_state = self.ExitGuard();
        crate::default_actions_unit::input_type::SelectPopupMenuDidClose(
            &self.Dispatcher(document, None).Context(),
            select,
            close,
        );
    }
    pub(crate) fn SelectFinishedParsingChildren(&self, document: &InteractionDocument, select: u64) {
        crate::default_actions_unit::input_type::SelectFinishedParsingChildren(
            &self.Dispatcher(document, None).Context(),
            select,
        );
    }
    pub(crate) fn FormControlState(&self) -> Rc<crate::input_type::DefaultActionState> {
        self.units.default_actions.default_action_state.clone()
    }
    pub fn CheckValidity(
        &self,
        document: &InteractionDocument,
        node: u64,
        report: bool,
    ) -> Result<bool, crate::default_actions_unit::form_validation::ValidationRequired> {
        let dispatcher = self.Dispatcher(document, None);
        let context = dispatcher.Context();
        if ReadNode(document, node, |_, n, _| n.IsHTMLElement("form")).unwrap_or(false) {
            crate::default_actions_unit::form_validation::CheckFormValidity(&context, node, report)
        } else {
            crate::default_actions_unit::form_validation::CheckControlValidity(&context, node, report)
        }
    }
    /// LocalDOMWindow::stop enters the current frame (local_dom_window.cc:1512-1517).
    pub fn StopLoading(&self, document: &InteractionDocument) {
        if let Some(client) = self.LocalFrameClient() {
            client.StopAllLoaders(&self.Dispatcher(document, None));
        }
    }
    /// Document::CancelParsing can change the ready state in a descendant
    /// without a current script call on that frame (document.cc:4028-4058).
    pub fn DispatchReadyStateChanged(&self, document: &InteractionDocument) {
        use interaction_default::default_actions_unit::DefaultActionsHost;
        self.Dispatcher(document, None).DispatchReadyStateChanged();
    }
    pub fn SubmitForm(
        &self,
        document: &InteractionDocument,
        form: u64,
        submitter: Option<u64>,
        dispatch_event: bool,
    ) -> Result<(), crate::input_type::RequestSubmitError> {
        self.Dispatcher(document, None)
            .SubmitForm(form, submitter, dispatch_event)
    }
    pub(crate) fn ExitGuard(&self) -> EmitStateMutationAtExit {
        EmitStateMutationAtExit {
            before: self.State(),
            current: self.units.state.clone(),
            emit: self.units.emit.clone(),
        }
    }
    // cpp: interaction/interaction_engine.cc:147-234
    /// Raw touch/pointer ingress requires the native geometry owner before any
    /// hit test or listener dispatch; mouse state is never substituted.
    pub fn ValidateInput(
        &self,
        input: &InputEvent,
    ) -> Result<(), crate::native_interaction::InteractionError> {
        if matches!(input, InputEvent::Focus(_)) {
            return Ok(());
        }
        self.units.components.handling.as_ref().map_or(Ok(()), |handler| handler.ValidateInput(self, input))
    }
    /// Script-triggered focus uses the same canonical FocusController entry as
    /// native focus input. It needs no hit-test snapshot and retains no former
    /// facade input transaction.
    pub fn DispatchTargeted(
        &self,
        input: &InputEvent,
        document: &InteractionDocument,
    ) -> InteractionResult {
        let InputEvent::Focus(event) = input else {
            panic!("only explicit focus events use DispatchTargeted")
        };
        assert!(ExplicitTarget(input).is_some());
        self.units.components.focus.as_ref().map_or_else(InteractionResult::default, |focus| {
            focus.Targeted(self, document, event)
        })
    }

    /// HTMLElement::click (Chromium core/html/html_element.cc:3689-3695 at
    /// 6c1d401f): DispatchSimulatedClick(nullptr, kFromScript) on `target`
    /// through the frame's EventDispatcher (event_dispatcher.cc:95-157,
    /// which skips an element already dispatching a simulated click).
    /// HTMLElement::focus() / blur() from script (element.cc Element::focus
    /// → FocusController::SetFocusedElement, Element::blur): the frame's
    /// focus and blur events, in this scope's listener turn.
    pub fn FocusElementFromScript(&self, document: &InteractionDocument, node: u64, focus: bool) {
        use crate::input_event::{FocusEvent, FocusEventType};
        let _ = self.DispatchTargeted(
            &InputEvent::Focus(FocusEvent {
                r#type: if focus {
                    FocusEventType::kFocus
                } else {
                    FocusEventType::kBlur
                },
                target_node_id: node,
                related_target_node_id: None,
            }),
            document,
        );
    }
    /// TextControlElement::select's focus (text_control_element.cc:346-354):
    /// script focus that restores the cached selection without scrolling.
    pub fn SelectFocusFromScript(&self, document: &InteractionDocument, node: u64) {
        use crate::input_event::{FocusEvent, FocusEventType};
        let _ = self.DispatchTargeted(
            &InputEvent::Focus(FocusEvent {
                r#type: FocusEventType::kSelectFocus,
                target_node_id: node,
                related_target_node_id: None,
            }),
            document,
        );
    }
    /// ElementFragmentAnchor::ApplyFocusIfNeeded
    /// (core/page/scrolling/element_fragment_anchor.cc:160-209 at 6c1d401f),
    /// which ElementFragmentAnchor::Installed runs before the anchor scrolls
    /// (local_frame_view.cc:1506-1523): a focusable anchor element takes
    /// focus (Element::Focus with default FocusParams); otherwise the anchor
    /// becomes the Document's sequential focus navigation starting point and
    /// the focused element is cleared, so the next Tab starts from the
    /// fragment target. The caller passes no anchor for the Document node
    /// (needs_focus_ is !anchor_node.IsDocumentNode()).
    pub fn ApplyFragmentAnchorFocus(&self, document: &InteractionDocument, anchor: u64) {
        if let Some(focus) = &self.units.components.focus {
            focus.FocusFragment(self, document, anchor);
        }
    }

    pub(crate) fn FocusFragment(&self, document: &InteractionDocument, anchor: u64) {
        use interaction_focus::core::dom::focus_params::FocusParams;
        use interaction_focus::core::page::focus_navigation::FocusNavigationNode;
        let Some(navigation) = self.units.focus.Navigation() else {
            return;
        };
        let focus_document = navigation.Document();
        // frame_->GetDocument()->UpdateStyleAndLayoutTree() before the
        // focusability read.
        focus_document.UpdateStyleAndLayoutForFocus();
        let _emit_state = self.ExitGuard();
        let dispatcher = self.Dispatcher(document, None);
        let scope = interaction_focus::core::page::focus_controller::FocusDispatchScope {
            focus_events: Some(&dispatcher),
            ..Default::default()
        };
        let focusable = focus_document.ElementForNode(anchor).filter(|element| {
            focus_document
                .FocusNavigation()
                .IsFocusable(FocusNavigationNode(element.Id()))
        });
        match focusable {
            Some(element) => {
                focus_document.FocusElement(element, &FocusParams::default(), &scope);
            }
            None => {
                interaction_focus::core::dom::document_focus::SetSequentialFocusNavigationStartingPoint(
                    focus_document.DOMOwner(),
                    Some(anchor),
                );
                focus_document.ClearFocusedElement(&scope);
            }
        }
    }
    /// Document::FlushAutofocusCandidates (document.cc:9222-9340) of this
    /// frame's top-level Document (`InteractionMutation::
    /// FlushAutofocusCandidates`).
    pub(crate) fn FlushAutofocusCandidates(&self, document: &InteractionDocument) {
        use interaction_focus::core::dom::focus_params::FocusParams;
        use interaction_focus::core::page::focus_navigation::FocusNavigationNode;
        // 1., 3.: a processed Document or no candidates.
        if !document.borrow().GetDocument().HasUnprocessedAutofocusCandidates() {
            return;
        }
        // 4.: a focused element or a URL fragment target (CssTarget)
        // empties the candidates and sets the processed flag.
        let focused = self.units.state.borrow().focused_element.is_some();
        if focused || document.borrow().GetDocument().CssTarget().is_some() {
            document.borrow_mut().GetDocumentMut().FinalizeAutofocus();
            return;
        }
        let Some(navigation) = self.units.focus.Navigation() else {
            return;
        };
        let focus_document = navigation.Document();
        // 5.: while candidates is not empty.
        loop {
            let candidate = {
                let owner = document.borrow();
                let tree = owner.GetDocument();
                let Some(candidate) = tree.FirstAutofocusCandidate() else {
                    return;
                };
                // 5.5: a script-blocking (render-blocking) style sheet keeps
                // the candidates for a later flush.
                if !tree.HaveRenderBlockingStylesheetsLoaded() {
                    return;
                }
                candidate
            };
            // 5.6.
            document.borrow_mut().GetDocumentMut().RemoveFirstAutofocusCandidate();
            // 10.: Document::UpdateStyleAndLayoutTree, then the focusable
            // area (the element itself when it is focusable).
            focus_document.UpdateStyleAndLayoutForFocus();
            let target = focus_document.ElementForNode(candidate).filter(|element| {
                focus_document
                    .FocusNavigation()
                    .IsFocusable(FocusNavigationNode(element.Id()))
            });
            // 11.: empty candidates, set the processed flag, run the
            // focusing steps for the element.
            if let Some(element) = target {
                document.borrow_mut().GetDocumentMut().FinalizeAutofocus();
                let _emit_state = self.ExitGuard();
                let dispatcher = self.Dispatcher(document, None);
                let scope = interaction_focus::core::page::focus_controller::FocusDispatchScope {
                    focus_events: Some(&dispatcher),
                    ..Default::default()
                };
                focus_document.FocusElement(element, &FocusParams::default(), &scope);
                return;
            }
        }
    }
    pub fn DispatchSimulatedClickFromScript(&self, target: u64, document: &InteractionDocument) {
        use interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope;
        let _emit_state = self.ExitGuard();
        let _ = self
            .Dispatcher(document, None)
            .DispatchSimulatedClick(target, SimulatedClickCreationScope::kFromScript);
    }

    // cpp: interaction/interaction_engine.cc:237-244
    /// The frame's EventDispatchUnit clock, for an embedder that creates a
    /// Blink Event (its timestamp) before handing it to DispatchNativeDOMEvent.
    pub(crate) fn EventClock(
        &self,
    ) -> Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock> {
        self.units.event_dispatch.clock.clone()
    }

    /// Node::DispatchEvent of a Blink Event the embedder created for a
    /// user-agent event (resource load/error, selectionchange, scroll):
    /// EventTarget::DispatchEvent marks it trusted, then the frame's
    /// EventDispatcher dispatches that same Event.
    pub fn DispatchNativeDOMEvent(
        &self,
        event: interaction_event_dispatch::core::dom::events::event::EventRef,
        target: u64,
        document: &InteractionDocument,
    ) -> interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult
    {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.DispatchEventForBindings(event, target, document)
    }

    /// EventTarget::dispatchEventForBindings: a script's own Event, already
    /// marked untrusted by the bindings, dispatched at `target`.
    pub fn DispatchEventForBindings(
        &self,
        event: interaction_event_dispatch::core::dom::events::event::EventRef,
        target: u64,
        document: &InteractionDocument,
    ) -> interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult
    {
        self.units.components.events.Dispatch(self, event, target, document)
    }

    pub(crate) fn DispatchBindingEvent(
        &self,
        event: interaction_event_dispatch::core::dom::events::event::EventRef,
        target: u64,
        document: &InteractionDocument,
    ) -> interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult
    {
        let _emit_state = self.ExitGuard();
        self.Dispatcher(document, None).DispatchNative(target, event)
    }
}

// FormSubmission::Create copies form/submitter attributes before ConstructEntryList
// dispatches formdata. Capture only navigation values; controls remain live.
/// The anchor's LocalFrame as HTMLAnchorElement reaches it
/// (html_anchor_element.cc HandleClick / NavigateToHyperlink): the frame's
/// own event clock, CurrentInputEvent, transient activation and task runner,
/// with LocalFrame::Client() behind it for every navigation, download and
/// ping.
struct FrameAnchorNavigation {
    units: std::rc::Weak<FrameUnits>,
    client: Rc<dyn interaction_default::core::frame::local_frame_client::LocalFrameClient>,
}

/// TaskHandle (post_cancellable_task.h) of the delayed anchor navigation
/// EventHandler keeps (event_handler.cc:1555-1561): dropping it, when a
/// later navigation task replaces it or EventHandler::Clear runs, cancels
/// the task.
struct DelayedNavigationTaskHandle {
    scheduler: Rc<dyn crate::frame_host::FrameScheduler>,
    frame: crate::frame_host::InteractionFrameId,
    handle: crate::frame_host::FrameTaskHandle,
}
impl Drop for DelayedNavigationTaskHandle {
    fn drop(&mut self) {
        self.scheduler.CancelTask(self.frame, self.handle);
    }
}

/// CurrentInputEvent::Get() (web_frame_widget_impl.cc) as a payload.
fn WithCurrentInputPayload<T>(
    read: impl FnOnce(&dyn interaction_input::public::common::input::web_input_event::WebInputEventPayload) -> Option<T>,
) -> Option<T> {
    use crate::input_event::ConvertedWebInputEvent as E;
    crate::native_interaction::WithCurrentInputEvent(|event| match event? {
        E::Mouse(event) => read(event),
        E::Pointer(event) => read(event),
        E::Touch(event) => read(event),
        E::Gesture(event) => read(event),
        E::Wheel(event) => read(event),
        E::Keyboard(event) => read(event),
    })
}

impl interaction_default::core::loader::frame_load_request::FrameLoadRequestEnvironment
    for FrameAnchorNavigation
{
    /// base::TimeTicks::Now() on the frame's event clock.
    fn Now(&self) -> interaction_input::base::time::time::TimeTicks {
        self.units
            .upgrade()
            .map(|units| units.event_dispatch.clock.Now())
            .unwrap_or_default()
    }
    /// CurrentInputEvent::Get()'s TimeStamp (frame_load_request.cc:129-131).
    fn CurrentInputStartTime(&self) -> Option<interaction_input::base::time::time::TimeTicks> {
        WithCurrentInputPayload(|event| Some(event.Event().TimeStamp()))
    }
    fn DocumentReferrerPolicy(
        &self,
    ) -> interaction_default::core::loader::resource_request::ReferrerPolicy {
        self.client.DocumentReferrerPolicy()
    }
    /// LocalFrame::HasTransientUserActivation.
    fn HasTransientUserActivation(&self) -> bool {
        self.units.upgrade().is_some_and(|units| {
            units
                .event_handling
                .source_input
                .pointer_frame
                .activation
                .borrow()
                .IsActive(units.event_dispatch.clock.Now())
        })
    }
    fn ReportPartitioningBlobURLIssue(&self, url: &str) {
        self.client.ReportPartitioningBlobURLIssue(url)
    }
}

impl interaction_default::core::html::html_anchor_element::AnchorFrame for FrameAnchorNavigation {
    fn CurrentInputNavigationModifiers(
        &self,
    ) -> Option<interaction_default::core::loader::navigation_policy::NavigationEventModifiers> {
        WithCurrentInputPayload(|event| {
            interaction_default::core::loader::navigation_policy::CurrentInputNavigationModifiers(
                event,
            )
        })
    }
    /// html_anchor_element.cc:192-199: the download navigation task on the
    /// frame's task runner, its TaskHandle kept by EventHandler
    /// (SetDelayedNavigationTaskHandle replaces and cancels the previous).
    fn PostDelayedNavigationTask(&self, task: Box<dyn FnOnce()>) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let Some(frame) = units.frame_host.borrow().as_ref().map(|host| host.frame) else {
            return;
        };
        let Some(scheduler) = units
            .frame_clients
            .borrow()
            .as_ref()
            .map(|clients| clients.scheduler.clone())
        else {
            return;
        };
        let Ok(handle) = scheduler.PostTask(
            frame,
            crate::frame_host::FrameTaskType::Navigation,
            crate::frame_host::FrameTask::Closure(task),
            std::time::Duration::ZERO,
        ) else {
            return;
        };
        units
            .event_handling
            .source_input
            .EventHandlerState()
            .SetDelayedNavigationTaskHandle(Rc::new(DelayedNavigationTaskHandle {
                scheduler,
                frame,
                handle,
            }));
    }
    fn Client(&self) -> Rc<dyn interaction_default::core::frame::local_frame_client::LocalFrameClient> {
        self.client.clone()
    }
}

fn FormSubmissionParametersFor(
    owner: &InteractionDocument,
    form: u64,
    submitter: Option<u64>,
    has_activation: bool,
) -> Option<crate::interaction_contract::FormSubmissionParameters> {
    use interaction_default::core::loader::form_submission::FormSubmissionAttributes;
    let owner = owner.borrow();
    let document = owner.GetDocument();
    let form_index = document.FindNodeById(form)?;
    let submitter_index = submitter.and_then(|id| document.FindNodeById(id));
    let attribute = |index: usize, name: &str| {
        document
            .Node(index)
            .FindAttribute(name)
            .map(|a| a.value.clone())
    };
    let value = |name: &str, override_name: &str| {
        submitter_index
            .and_then(|index| attribute(index, override_name))
            .or_else(|| attribute(form_index, name))
            .unwrap_or_default()
    };
    // Chromium 6c1d401fcca5 core/loader/form_submission.cc:272-275,400-414.
    // Use the Document's effective base (including base-uri policy), and
    // freeze the history decision before a delayed submission crosses load.
    let mut target = value("target", "formtarget");
    if target.is_empty() {
        target = document.HTMLDocumentBaseTarget();
    }
    Some(crate::interaction_contract::FormSubmissionParameters {
        scheduling: None,
        form,
        submitter,
        action: value("action", "formaction")
            .trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c'))
            .into(),
        base_href: Some(document.BaseURL().AsStr().to_owned()),
        replace_history_if_self: !document.LoadEventFinished() && !has_activation,
        target,
        method: FormSubmissionAttributes::ParseMethod(&value("method", "formmethod")),
        enctype: FormSubmissionAttributes::ParseEncodingType(&value("enctype", "formenctype"))
            .into(),
    })
}
