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
    scrolling_unit::FrameScrolling,
    ownership::{InteractionDOMMutationEmitter, InteractionDocument, ReadNode},
};
use crate::engine::components::{DispatchContext, PopupInput};
use crate::event_handling_unit::FrameEventHandling;
use dom::InteractionStateMutation;
use interaction_input::public::common::frame::history_user_activation_state::HistoryUserActivationState;
use std::{cell::RefCell, rc::Rc};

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

// Kept: FrameInteraction supplies LocalFrame's EventHandler, timer tasks
// and SynchronousMutationObserver. Documents without a widget omit the
// entire owner, including its input-specific destruction and timer code.
pub(crate) trait IFrameInteraction {
    fn Engines(&self) -> &crate::engine::components::InteractionComponents;
    fn Input(&self) -> &Rc<FrameEventHandling>;
    fn Focus(&self) -> &crate::focus_unit::FrameFocus;
    fn Editing(&self) -> &interaction_editing::LocalFrameEditing;
    fn MatchesDispatch(&self, bound: Option<&dyn crate::event_dispatcher::IDocumentInteraction>) -> bool;
    fn BindDispatch(&self) -> Option<Box<dyn crate::event_dispatcher::IDocumentInteraction>>;
    fn TakeTimerTask(
        &self,
        handle: crate::frame_host::FrameTaskHandle,
    ) -> Option<crate::core::input::event_handler::EventHandlerTimerTask>;
    fn DocumentObserver(
        &self,
        units: &Rc<FrameUnits>,
        targets: Rc<crate::event_dispatcher::DomEventTargets>,
    ) -> Rc<dyn dom::node_removal_observer::DocumentNodeRemovalObserver>;
}

/// Persistent frame state shared by all event turns.
pub(crate) struct FrameUnits {
    pub(crate) interaction: Option<Box<dyn IFrameInteraction>>,
    /// FrameScheduler task bodies are shared by all listener scopes.
    pub(crate) tasks: Rc<crate::frame_tasks::FrameTaskQueue>,
    pub(crate) emit: InteractionOutputEmitter,
    pub(crate) state: Rc<RefCell<InteractionState>>,
    pub(crate) event_dispatch: crate::event_dispatch_unit::FrameEventDispatch,
    /// Layout and script share the live selection even without an input frame.
    pub(crate) selections: Rc<layout::values::SelectionState>,
    /// Lazily shared by hit nodes. The handle points weakly back to this frame.
    pub(crate) editing_positions:
        std::cell::OnceCell<Rc<crate::editing_unit::frame_editing_positions::FrameEditingPositions>>,
    /// Navigation and CloseWatcher share LocalFrame's history activation.
    pub(crate) history_activation: RefCell<HistoryUserActivationState>,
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


use interaction_default::default_actions_unit::FrameDefaultActions;

impl FrameUnits {
    pub(crate) fn FocusEngine(&self) -> Option<&dyn crate::engine::components::IFocusEngine> {
        self.interaction.as_ref()?.Engines().focus.as_deref()
    }

    pub(crate) fn SelectionEngine(&self) -> Option<&dyn crate::engine::components::ISelectionEngine> {
        self.interaction.as_ref()?.Engines().selection.as_deref()
    }

    pub(crate) fn EditingEngine(&self) -> Option<&dyn crate::engine::components::IEditingEngine> {
        self.interaction.as_ref()?.Engines().editing.as_deref()
    }

    pub(crate) fn ScrollingEngine(&self) -> Option<&dyn crate::engine::components::IScrollingEngine> {
        self.interaction.as_ref()?.Engines().scrolling.as_deref()
    }

    pub(crate) fn EventHandlingEngine(&self) -> Option<&dyn crate::engine::components::IEventHandlingEngine> {
        self.interaction.as_ref()?.Engines().handling.as_deref()
    }

    pub(crate) fn HitTestingEngine(&self) -> Option<&dyn crate::engine::components::IHitTestingEngine> {
        self.interaction.as_ref()?.Engines().hit_testing.as_deref()
    }

    pub(crate) fn DefaultActionsEngine(&self) -> Option<&dyn crate::engine::components::IDefaultActionEngine> {
        self.event_dispatch.InteractionActions()
    }

    pub(crate) fn Focus(&self) -> Option<&crate::focus_unit::FrameFocus> {
        Some(self.interaction.as_deref()?.Focus())
    }

    pub(crate) fn Navigation(&self) -> Option<Rc<interaction_focus::core::page::focus_navigation_owner::PageFocusNavigation>> {
        self.Focus()?.Navigation()
    }

    pub(crate) fn Editing(&self) -> Option<&interaction_editing::LocalFrameEditing> {
        Some(self.interaction.as_deref()?.Editing())
    }

    /// Only installed editing and selection engines use this accessor.
    pub(crate) fn AttachedEditing(&self) -> &interaction_editing::LocalFrameEditing {
        self.Editing().expect("editing engine requires an attached interaction frame")
    }

    pub(crate) fn Input(&self) -> Option<&FrameEventHandling> {
        Some(self.interaction.as_ref()?.Input().as_ref())
    }

    /// Only the widget registration and its managers have this invariant.
    /// Shared Document and Window code must use the optional input above.
    pub(crate) fn AttachedInput(&self) -> &Rc<FrameEventHandling> {
        self.interaction.as_ref().expect("registered widget frame has input owners").Input()
    }

    pub(crate) fn InputPreferences(&self) -> crate::embedder::InputPreferences {
        self.Input().map(|input| input.Page().preferences).unwrap_or_default()
    }

    pub(crate) fn MouseFrameGeometry(&self) -> Option<crate::event_dispatcher::MouseFrameGeometryRef> {
        self.Input()?.mouse_frame_geometry.borrow().clone()
    }

    pub(crate) fn HasTransientUserActivation(&self) -> bool {
        self.Input().is_some_and(|input| {
            input.source_input.pointer_frame.activation.borrow().IsActive(self.event_dispatch.clock.Now())
        })
    }

    /// The widget is attached before LocalFrame::DidAttachDocument installs
    /// the sanitizer. A standalone frame reads its own Page's preferences.
    pub(crate) fn FormControls(&self) -> &Rc<crate::input_type::DefaultActionState> {
        self.default_actions.Controls().unwrap_or_else(|| {
            self.default_actions.BindControls(self.InputPreferences())
        })
    }
}

pub use interaction_editing::{DOMSelectionSnapshot, TextControlSelectionSnapshot};
/// A constructor continuation carries no DOM/Layout borrow and no navigation
/// parameters. Page resumes it synchronously before the binding returns.
pub enum FormDataCreation {
    Ready(Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>),
    NeedsLifecycle(crate::input_type::FormSubmissionToken),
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
        let components = Rc::new(crate::engine::components::InteractionComponents::default());
        // This standalone frame has no Page or IDocumentEngine.
        use dom::default_actions::{DocumentDefaultActionRegistry, NodeDefaultActionEngine};
        let events = crate::embedder::DocumentEventEngine::default().RegisterDefaultActions(|registry| {
            registry.RegisterDocumentActions(Rc::new(NodeDefaultActionEngine));
            components.RegisterDefaultActions(registry);
        });
        Self::from_components(
            Some(Box::new(crate::engine::document_events::FrameInteraction::new(
                components,
                Rc::new(FrameEventHandling::new(Default::default())),
                &selections,
            ))),
            emit,
            listeners,
            selections,
            events.Bind(clock),
        )
    }

    pub(crate) fn from_components(
        interaction: Option<Box<dyn IFrameInteraction>>,
        emit: InteractionOutputEmitter,
        listeners: Option<EventListenerDispatcher<'a>>,
        selections: Rc<layout::values::SelectionState>,
        event_dispatch: crate::event_dispatch_unit::FrameEventDispatch,
    ) -> Self {
        Self {
            units: Rc::new(FrameUnits {
                tasks: Default::default(),
                emit,
                state: Rc::new(RefCell::new(InteractionState::default())),
                interaction,
                selections,
                editing_positions: Default::default(),
                history_activation: Default::default(),
                default_actions: event_dispatch.InteractionActions()
                    .map_or_else(FrameDefaultActions::default, |actions| actions.CreateFrame()),
                event_dispatch,
                scrolling: FrameScrolling::default(),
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
        let input = self.units.AttachedInput();
        *input.source_input.pointer_frame.anchor_navigation.borrow_mut() = Some(anchor);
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
        performance: Rc<dyn crate::performance::IEventTimingEngine>,
    ) {
        self.units.event_dispatch.BindWindowPerformance(performance);
    }
    /// Installs the original EventTarget listener-map owner. This is distinct
    /// from the call-scoped listener dispatcher: boundary dispatch re-queries
    /// capture interest after synchronous leave/over listener mutation.
    pub(crate) fn SetEventListenerInterest(&self, interest: Option<EventListenerInterestRef>) {
        *self.units.event_dispatch.listener_interest.borrow_mut() = interest;
    }
    pub fn TakeUnbufferedInputRequest(&self) -> bool {
        self.units.Input().is_some_and(|input| {
            input.source_input.pointer_frame.unbuffered_requested.replace(false)
        })
    }
    pub(crate) fn CurrentTouchActionForGesture(
        &self,
    ) -> interaction_input::ui::events::gesture_detection::filtered_gesture_provider::TouchAction
    {
        use interaction_input::ui::events::gesture_detection::filtered_gesture_provider::TouchAction;
        self.units.Input().map_or(TouchAction::kAuto, |input| {
            TouchAction(input.source_input.pointer_frame.touch_action.get().0 as u8)
        })
    }
    pub(crate) fn RunScrollbarTimerTask(
        &self,
        task: crate::mutation::ScrollbarTimerTask,
    ) -> std::io::Result<()> {
        let controls = self
            .units
            .scrolling
            .Scrollbars()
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
            .units
            .scrolling
            .Scrollbars()
            .ok_or_else(|| std::io::Error::other("scrollbar input owner is detached"))?;
        controls.HandleNativeActivities(activities)
    }
    pub(crate) fn HasTransientUserActivation(&self) -> bool {
        self.units.HasTransientUserActivation()
    }
    pub(crate) fn HasStickyUserActivation(&self) -> bool {
        self.units.Input().is_some_and(|input| {
            input.source_input.pointer_frame.activation.borrow().HasBeenActive()
        })
    }
    pub(crate) fn IsHistoryUserActivationActive(&self) -> bool {
        self.units.history_activation.borrow().IsActive()
    }
    pub(crate) fn NotifyHistoryUserActivationForFrame(
        &self,
        document: &InteractionDocument,
        now: interaction_input::base::time::time::TimeTicks,
    ) {
        if let Some(actions) = self.units.DefaultActionsEngine() {
            actions.RecordUserInteraction(self, document, now);
        }
    }
    /// Page calls this on each live local frame after the typed consumption
    /// effect. It deliberately leaves transient activation unchanged.
    pub(crate) fn ConsumeHistoryUserActivationForFrame(&self) {
        self.units.history_activation.borrow_mut().Consume();
    }
    pub(crate) fn ConsumeHistoryUserActivation(&self) {
        (self.units.emit)(InteractionOutput::Effect(
            InteractionEffect::ConsumeHistoryUserActivation,
        ));
    }
    pub(crate) fn CaptureMouseEventsToWidget(&self, capture: bool) {
        let Some(input) = self.units.Input() else { return };
        input.source_input.event_handler.CaptureMouseEventsToWidget(capture, |capture| {
            (self.units.emit)(InteractionOutput::Effect(
                InteractionEffect::CaptureMouseEventsToWidget(capture),
            ));
        });
    }
    pub(crate) fn HasRetainedWheelTarget(&self) -> bool {
        self.units
            .scrolling
            .Source()
            .is_some_and(|source| source.HasRetainedWheelTarget())
    }

    pub(crate) fn ClearRetainedWheelTarget(&self) {
        if let Some(source) = self.units.scrolling.Source() {
            source.ClearRetainedWheelTarget();
        }
    }

    /// EventHandler::BubblingScroll enters the parent's retained manager at
    /// the embedded frame owner, preserving the native ancestor traversal.
    pub fn BubbleLogicalScroll(
        &self,
        direction: interaction_scrolling::core::input::scroll_manager::ScrollDirection,
        granularity: interaction_scrolling::core::input::scroll_manager::ScrollGranularity,
        starting_node_id: Option<u64>,
    ) -> bool {
        let Some(owners) = self.units.scrolling.Input() else {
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
            self.units.FormControls().clone(),
        );
    }

    /// ◆ EventHandlingUnit's part of a document bind: EventHandler::Clear
    /// (event_handler.cc:327-347), which LocalFrame::DidAttachDocument runs
    /// (local_frame.cc:1029). A press, drag, capture or gesture of the
    /// previous Document stops before the new one receives input.
    pub(crate) fn ClearEventHandlerState(&self) {
        let Some(input) = self.units.Input() else { return };
        self.CaptureMouseEventsToWidget(false);
        // LocalFrame navigation clears PointerEventManager/Factory capture and
        // target state before the replacement Document starts receiving input.
        // The Page's DragController observes the previous Document when this
        // frame's drag transaction last ran over it: its destruction runs
        // DragController::ContextDestroyed (drag_controller.cc).
        let drag = input.DragController();
        if drag.ObservesExecutionContext(input.ExecutionContextKey()) {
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
        input.source_input.EventHandlerState().ClearRetainedState();
        input.ClearPointerAndGestureState();
        input.source_input
            .pointer_frame
            .activation
            .borrow_mut()
            .Clear();
        input.source_input
            .pointer_frame
            .unbuffered_requested
            .set(false);
        if let Some(scrollbars) = self.units.scrolling.Scrollbars() {
            scrollbars.Clear();
        }
        input.source_input.event_handler.ClearMouseCapture();
        input.source_input
            .event_handler
            .ClearLastScrollbarUnderMouse();
    }

    /// ◆ FocusUnit's part of a document bind: the previous Document's focus
    /// owner and navigation go; `BindFocusNavigation` installs the new
    /// Document's.
    pub(crate) fn DidBindDocumentFocus(&self) {
        if let Some(focus) = self.units.Focus() {
            focus.DidBindDocument();
        }
    }

    /// ◇ SynchronousMutationObserver registration for the frame's Document
    /// (SynchronousMutationObserver::SetDocument, the last step of a bind):
    /// the Document's pre-unlink NodeWillBeRemoved stage and
    /// Element::RemovedFrom reach the frame's units through one observer
    /// (`page_event_dispatcher::FrameDocumentObserver`), in Chromium's order.
    pub(crate) fn ObserveDocument(&self, document: &InteractionDocument) {
        let dispatch_state = self.units.event_dispatch.DispatchState(document);
        let Some(client) = &self.units.interaction else { return };
        let observer = client.DocumentObserver(&self.units, dispatch_state.Targets());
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
        let navigation = self.units.Navigation();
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
        self.units.FocusEngine()?.ActiveElement(self)
    }
    pub(crate) fn DocumentHasFocus(&self, page_active: bool, page_focused: bool) -> bool {
        self.units.FocusEngine()
            .is_some_and(|focus| focus.DocumentHasFocus(self, page_active, page_focused))
    }
    /// Widget-level cursor control precedes ordinary gesture dispatch.
    pub fn WillHandleCursorControlGesture(&self, event: &WebGestureEvent) -> bool {
        let Some(selection) = self.units.SelectionEngine() else { return false };
        let Some(input) = self.units.Input() else { return false };
        if !input.widget_cursor_control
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
        self.units.Editing()?.FrameSelection()
    }
    /// InteractionEngine::AttachFrame hands the frame its OutputUnit handle.
    pub(crate) fn SetOutput(&self, output: interaction_output::OutputEmitter) {
        *self.units.output.borrow_mut() = Some(output);
    }
    /// The installed engine publishes a script Range through the same
    /// FrameSelection that handles focus and input.
    pub fn SetDOMSelectionFromRange(&self, range: Option<dom::DOMStaticRange>) -> bool {
        self.units.SelectionEngine()
            .is_some_and(|engine| engine.SetRange(self, range))
    }

    /// TextControlElement::setSelectionRangeForBinding (text_control_element.cc:485-496).
    pub fn SetTextControlSelectionRange(
        &self,
        document: &InteractionDocument,
        id: u64,
        start: usize,
        end: usize,
        backward: bool,
    ) -> bool {
        self.units.SetControlRange(
            document,
            id,
            TextControlSelectionSnapshot {
                start,
                end,
                backward,
            },
            interaction_editing::ControlSelectionSource::Binding,
        )
    }
    pub(crate) fn SourceInputOwners(&self) -> &crate::event_handling_unit::source_input_managers::ResidentCursorOwners {
        &self.units.AttachedInput().source_input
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

    fn ActivePointer(
        &self,
        id: crate::pointer::PointerId,
    ) -> Option<&crate::core::input::pointer_event_manager::PointerEventManagerState> {
        self.units.Input()?.PointerState().filter(|state| state.IsActive(id))
    }

    // Source: element.cc:10091-10109; event_handler.cc:1599-1612
    pub fn SetPointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        target: u64,
    ) -> Result<(), PointerCaptureError> {
        let pointer = self.ActivePointer(pointer_id)
            .ok_or(PointerCaptureError::NoActivePointer)?;
        let target = self.ResolvePointerCaptureElement(document, target, true)?;
        // EventHandler::SetPointerCapture is void. The manager may decline a
        // currently active pointer that is not in active-buttons state without
        // converting that into an Element-level exception.
        pointer.SetPointerCapture(pointer_id, target);
        Ok(())
    }

    // Source: element.cc:10113-10125; event_handler.cc:1614-1625
    pub fn ReleasePointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        target: u64,
    ) -> Result<(), PointerCaptureError> {
        let pointer = self.ActivePointer(pointer_id)
            .ok_or(PointerCaptureError::NoActivePointer)?;
        let target = self.ResolvePointerCaptureElement(document, target, false)?;
        pointer.ReleasePointerCapture(pointer_id, &target);
        Ok(())
    }

    // Source: element.cc:10128-10131; event_handler.cc:1632-1639
    pub(crate) fn HasPointerCapture(
        &self,
        document: &InteractionDocument,
        pointer_id: interaction_input::public::common::input::pointer_id::PointerId,
        target: u64,
    ) -> bool {
        let Some(pointer) = self.ActivePointer(pointer_id) else {
            return false;
        };
        self.ResolvePointerCaptureElement(document, target, false)
            .is_ok_and(|target| pointer.HasPointerCapture(pointer_id, &target))
    }
    pub(crate) fn State(&self) -> InteractionState {
        *self.units.state.borrow()
    }
    /// HTMLFormElement::ScheduleFormSubmission returns here in the same
    /// listener scope. Only a pending lifecycle update outlives this call.
    pub(crate) fn ContinueFormSubmission(
        &self,
        document: &InteractionDocument,
        result: Result<Option<crate::input_type::PrepareFormEntryListResult>, crate::input_type::FormDataAdmission>,
    ) {
        use crate::input_type::PrepareFormEntryListResult;
        let prepared = match result {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return,
            Err(error) => {
                self.EmitFormSubmissionError(error);
                return;
            }
        };
        let token = match &prepared {
            PrepareFormEntryListResult::Ready(pending) => pending.Token(),
            PrepareFormEntryListResult::NeedsLifecycle(token) => token,
        };
        let Some(mut parameters) = FormSubmissionParametersFor(
            document,
            token.Form(),
            token.Submitter(),
            self.HasTransientUserActivation(),
        ) else {
            return;
        };
        parameters.scheduling = token.Scheduling();
        match prepared {
            PrepareFormEntryListResult::Ready(pending) => {
                // Append consumed the call-scoped geometry. Finish uses a
                // new dispatcher with no Layout borrow through script.
                self.FinishFormSubmission(document, pending, parameters);
            }
            PrepareFormEntryListResult::NeedsLifecycle(token) => {
                // The entry list needs Document::UpdateStyleAndLayout,
                // which cannot run inside this dispatch: the turn
                // completes it (`CompleteFormSubmissions`).
                self.units.pending_form_submissions.borrow_mut().push_back(
                    crate::interaction_contract::PreparedFormSubmission {
                        token,
                        parameters,
                    },
                );
            }
        }
    }

    pub(crate) fn Dispatcher<'frame>(
        &self,
        document: &InteractionDocument,
        editing_geometry: Option<interaction_editing::core::editing::editing_position_context::PreparedEditingGeometry<'frame>>,
    ) -> EventDispatcher<'a, 'frame> {
        let editing_geometry_revision =
            editing_geometry.map(|_| document.borrow().GetMeasurementGeometryRevision());
        let turn = Rc::new(crate::event_dispatch_unit::dispatcher::DispatchTurn::new(
            self.script_invocation,
            self.listeners.clone(),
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
            self.units.interaction.as_deref(),
        )
    }

    /// Publishes native view activation through the same call-scoped event
    /// dispatcher used by input focus transactions. Chromium's Page focus
    /// controller synchronously dispatches Window/Element focus events here;
    /// the embedding must not invoke that controller without this scope.
    pub(crate) fn SetPageActive(&self, document: &InteractionDocument, active: bool) {
        let Some(navigation) = self.units.Navigation() else {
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
    pub(crate) fn SetGestureSettings(
        &self,
        settings: crate::core::input::gesture_manager::GestureSettings,
    ) {
        if let Some(input) = self.units.Input() {
            input.source_input.frame_view.settings.set(settings);
        }
    }
    /// The frame's identity and FrameHost (LocalFrame / LocalFrameView).
    pub(crate) fn SetFrameHost(&self, host: crate::frame_host::FrameHostBinding) {
        *self.units.frame_host.borrow_mut() = Some(host);
    }
    /// The frame's ChromeClient, LocalFrameClient and FrameScheduler.
    pub(crate) fn SetFrameClients(&self, clients: crate::frame_host::FrameClients) {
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
    /// HTMLInputElement::showPicker (html_input_element.cc:2661-2663).
    /// The binding has validated mutability and activation. Consume the
    /// activation once, even when no input view is installed.
    pub fn ShowPicker(&self, document: &InteractionDocument, input: u64) {
        use interaction_default::default_actions_unit::DefaultActionsHost as _;
        let _emit_state = self.ExitGuard();
        let dispatcher = self.Dispatcher(document, None);
        dispatcher.ConsumeTransientUserActivation();
        if let Some(actions) = self.units.DefaultActionsEngine() {
            actions.ShowPicker(&DispatchContext(&dispatcher), input);
        }
    }
    pub(crate) fn DragCaretSelection(&self) -> Option<layout::values::DOMSelection> {
        // DragController's drag caret, while it is connected (drag_caret.cc).
        let caret = self.units.Input()?.DragController().DragCaret()?;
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
        Rc<interaction_default::popup::NativeCloseWatcher>,
        interaction_default::popup::PointerDomError,
    > {
        let actions = self.units.DefaultActionsEngine()
            .ok_or(interaction_default::popup::PointerDomError::MissingLifecycleService)?;
        actions.CreateScriptCloseWatcher(
            &DispatchContext(&self.Dispatcher(document, None)),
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
    ) -> Result<(), interaction_default::popup::PointerDomError> {
        let actions = self.units.DefaultActionsEngine()
            .ok_or(interaction_default::popup::PointerDomError::MissingLifecycleService)?;
        actions.HandlePopupInput(
            &DispatchContext(&self.Dispatcher(document, None)),
            PopupInput::InvokeScriptCloseWatcher { watcher, request },
        )
    }
    pub fn DestroyScriptCloseWatcher(
        &self,
        document: &InteractionDocument,
        watcher: dom_values::popup_types::CloseWatcherId,
    ) {
        if let Some(actions) = self.units.DefaultActionsEngine() {
            actions.HandlePopupInput(
                &DispatchContext(&self.Dispatcher(document, None)),
                PopupInput::DestroyScriptCloseWatcher(watcher),
            ).unwrap_or_else(|error| std::panic::panic_any(error));
        }
    }

    pub fn ApplyPopupMutation(
        &self,
        document: &InteractionDocument,
        mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, interaction_default::popup::PointerDomError> {
        self.units.DefaultActionsEngine().map_or(Ok(false), |actions| actions.ApplyPopup(self, document, mutation))
    }

    pub fn DrainPopupLifecycle(
        &self,
        document: &InteractionDocument,
    ) -> Result<(), interaction_default::popup::PointerDomError> {
        self.units.DefaultActionsEngine().map_or(Ok(()), |actions| actions.DrainPopups(self, document))
    }

    /// The default-action engine owns form history. A document without that
    /// service has no controller to register with the DOM.
    pub fn InstallFormController(&self, document: &InteractionDocument) -> Option<Rc<dyn crate::embedder::forms::IFormHistoryController>>
    where 'a: 'static {
        self.units.DefaultActionsEngine()?.InstallFormController(self, document)
    }

    pub fn DocumentAutofocusDelegate(&self, document: &InteractionDocument) -> Option<u64> {
        self.Dispatcher(document, None).PopupContext().DocumentAutofocusDelegate()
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
            if let Some(actions) = self.units.DefaultActionsEngine() { actions.CompleteForms(self,document); }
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
        let data = crate::input_type::DispatchEntryList(
            &self.Dispatcher(document, None).Context(),
            pending,
        ).map_err(crate::input_type::FormDataConstructionErrorFor)?;
        Ok(interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject::new(
            data.IntoData(),
        ))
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
        use crate::input_type::{
            DispatchEntryList, FormDataAdmission, PrepareFormEntryListResult, PrepareNavigationEntries,
        };
        // POST navigation exposes the original formdata object. As with
        // FormData::Create, a textarea can require a fresh layout first.
        let prepare = PrepareNavigationEntries(
            &self.Dispatcher(document, None).Context(),
            form,
            encoding,
        );
        let prepared = match prepare {
            Ok(Some(PrepareFormEntryListResult::NeedsLifecycle(token))) => {
                self.ResumeEntryListAfterLifecycle(document, token)
            }
            result => result,
        };
        let result = prepared.and_then(|entries| match entries {
            Some(PrepareFormEntryListResult::Ready(pending)) => {
                DispatchEntryList(&self.Dispatcher(document, None).Context(), pending).map(Some)
            }
            _ => Ok(None),
        });
        match result {
            Err(FormDataAdmission::Unavailable | FormDataAdmission::StaleSubmission { .. }) => Ok(None),
            other => other,
        }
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
        if let Some(actions) = self.units.DefaultActionsEngine() { actions.FinishForm(self,document,pending,parameters); }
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
        self.units.FormControls().clone()
    }
    pub fn CheckValidity(
        &self,
        document: &InteractionDocument,
        node: u64,
        report: bool,
    ) -> Result<bool, crate::default_actions_unit::form_validation::ValidationRequired> {
        use interaction_default::form_validation::ValidationTarget;
        let target = if ReadNode(document, node, |_, n, _| n.IsHTMLElement("form")).unwrap_or(false) {
            ValidationTarget::Form(node)
        } else {
            ValidationTarget::Control(node)
        };
        crate::default_actions_unit::form_validation::CheckValidity(
            &self.Dispatcher(document, None).Context(), target, report,
        )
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
    pub fn ResetForm(&self, document: &InteractionDocument, form: u64) {
        crate::input_type::ResetForm(form, &self.Dispatcher(document, None).Context());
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
        self.units.EventHandlingEngine().map_or(Ok(()), |handler| handler.ValidateInput(self, input))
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
        self.units.FocusEngine().map_or_else(InteractionResult::default, |focus| {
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
        if let Some(focus) = self.units.FocusEngine() {
            focus.FocusFragment(self, document, anchor);
        }
    }

    pub(crate) fn FocusFragment(&self, document: &InteractionDocument, anchor: u64) {
        use interaction_focus::core::dom::focus_params::FocusParams;
        use interaction_focus::core::page::focus_navigation::FocusNavigationNode;
        let Some(navigation) = self.units.Navigation() else {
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
        let Some(navigation) = self.units.Navigation() else {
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
        let _emit_state = self.ExitGuard();
        self.Dispatcher(document, None).DispatchNative(target, event)
    }
}

impl<'listener> EventDispatcher<'listener, '_> {
    /// Reuse the current Document, listeners and script invocation. A DOM
    /// event needs this handle only when it issues work back to the frame.
    pub(crate) fn FrameForTurn(&self) -> Interaction<'listener> {
        Interaction {
            units: self.units.clone(),
            script_invocation: self.turn.script_invocation,
            listeners: self.turn.listeners.clone(),
        }
    }
}

impl crate::engine::components::DispatchContext<'_, '_, '_> {
    /// Reenter the same frame using the current script and listener scope.
    pub fn Apply(
        &self,
        mutation: crate::mutation::InteractionMutation<'_>,
    ) -> Result<InteractionResult, crate::output::InteractionError> {
        self.0.FrameForTurn().Apply(mutation, crate::mutation::TurnScope::Document(self.Document()))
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
        self.units.upgrade().is_some_and(|units| units.HasTransientUserActivation())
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
        units.AttachedInput().source_input.EventHandlerState()
            .SetDelayedNavigationTaskHandle(Rc::new(DelayedNavigationTaskHandle {
                scheduler,
                frame,
                handle,
            }));
    }
    fn Client(&self) -> Rc<dyn interaction_default::IAnchorNavigationClient> {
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
