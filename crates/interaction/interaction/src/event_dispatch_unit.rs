//! ◆ EventDispatchUnit (`crates/interaction/README.md`, "Units"), step C3b:
//! each frame's event dispatch owners. Blink dispatches through the Document's
//! EventTargets and its frame's EventQueue. The frame owns one
//! [`FrameEventDispatch`] directly. Listener scopes share the frame and
//! borrow its dispatcher for a single turn.
//!
//! The frame's dispatcher (`FrameEventDispatcher`: the Document's
//! `PageDispatchState` with its EventTargets, event paths and scoped event
//! queue, the DOM mutation emitter, the Document's focus owner and FrameSelection) is
//! constructed once per Document and kept here. A call borrows it with that
//! input's `DispatchTurn` (listener scope, script invocation, editing
//! geometry, optional native input binding and the input result). Each
//! delivery lends its own FrameDispatch to the installed event engine.
//! Propagation and activation state end with that call.

/// The frame's dispatcher (`FrameEventDispatcher`, `DispatchTurn`,
/// `EventDispatcher`) and its ports; re-exported as
/// `interaction::event_dispatcher`.
pub mod dispatcher;
/// The dispatcher as the frame's editing services (`interaction_editing`'s
/// `EditingEventDispatch`).
pub mod editing_dispatch;
/// Node and Window EventTargets over the live DOM owner.
pub mod dom_event;
/// Event names and the listener-invocation boundary; re-exported as
/// `interaction::event`.
pub mod event;

use std::{cell::RefCell, rc::Rc};

use crate::event::EventListenerInterestRef;
use crate::event_dispatcher::{FrameEventDispatcher, PageDispatchState};
use crate::ownership::InteractionDocument;
use crate::InteractionFrameId;
use crate::engine::components::{
    DispatchContext, DispatchEventResult, EventDispatch, EventDispatchEngine, IDefaultActionEngine,
};
use dom::default_actions::{DocumentDefaultActionRegistry, IDocumentDefaultActionEngine};

// Kept: the embedder can replace Node and Window delivery independently
// of the input managers and the frame's registration lifecycle.
pub trait IEventDispatchEngine: 'static {
    /// DOM event delivery also serves Documents without widget services.
    fn Attach(&self, _id: InteractionFrameId, _document: &InteractionDocument) {}
    fn Detach(&self, _id: InteractionFrameId) {}
    fn Dispatch(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        dispatch: EventDispatch<'_>,
    ) -> DispatchEventResult;
}

impl IEventDispatchEngine for EventDispatchEngine {
    fn Dispatch(
        &self,
        _turn: &DispatchContext<'_, '_, '_>,
        dispatch: EventDispatch<'_>,
    ) -> DispatchEventResult {
        self.DispatchEvent(dispatch)
    }
}

/// The Page's single Node and Window dispatcher. A navigation registers a
/// new Document, and an optional interaction client, against this instance.
pub struct DocumentEventEngine {
    dispatcher: Rc<dyn IEventDispatchEngine>,
}

impl Default for DocumentEventEngine {
    fn default() -> Self {
        Self::new(Box::new(EventDispatchEngine))
    }
}

impl DocumentEventEngine {
    pub fn new(dispatcher: Box<dyn IEventDispatchEngine>) -> Self {
        Self { dispatcher: dispatcher.into() }
    }

    /// Open a registration scope for one Document. Providers share this
    /// scope, never a mutable table on the Page or the previous Document.
    pub fn RegisterDefaultActions(
        &self,
        register: impl FnOnce(&mut DocumentDefaultActions),
    ) -> DocumentEventRegistration {
        let mut defaults = DocumentDefaultActions { document: None, interaction: None };
        register(&mut defaults);
        DocumentEventRegistration { dispatcher: self.dispatcher.clone(), defaults }
    }
}

/// Each provider can register one implementation. The event turn calls
/// element overrides first. They may consume the event or call Node's base.
pub struct DocumentDefaultActions {
    document: Option<Rc<dyn IDocumentDefaultActionEngine>>,
    interaction: Option<Rc<dyn IDefaultActionEngine>>,
}

impl DocumentDefaultActionRegistry for DocumentDefaultActions {
    fn RegisterDocumentActions(&mut self, actions: Rc<dyn IDocumentDefaultActionEngine>) {
        assert!(self.document.is_none(), "duplicate document defaults");
        self.document = Some(actions);
    }
}

impl DocumentDefaultActions {
    pub fn RegisterInteractionActions(&mut self, actions: Rc<dyn IDefaultActionEngine>) {
        assert!(self.interaction.is_none(), "duplicate interaction defaults");
        self.interaction = Some(actions);
    }
}

/// The immutable registration is transferred to a single attached frame.
pub struct DocumentEventRegistration {
    dispatcher: Rc<dyn IEventDispatchEngine>,
    defaults: DocumentDefaultActions,
}

impl DocumentEventRegistration {
    pub(crate) fn Bind(
        self,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> FrameEventDispatch {
        FrameEventDispatch::new(self, clock)
    }
}

/// One LocalFrame's event dispatch owners.
pub(crate) struct FrameEventDispatch {
    pub(crate) registration: DocumentEventRegistration,
    pub(crate) clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    event_timing: RefCell<Option<Rc<dyn crate::performance::IEventTimingEngine>>>,
    pub(crate) listener_interest: Rc<RefCell<Option<EventListenerInterestRef>>>,
    /// The current Document's dispatcher state.
    pub(crate) dispatch_state: Rc<RefCell<Option<Rc<PageDispatchState>>>>,
    /// The frame's one dispatcher for the current Document, over that state.
    pub(crate) dispatcher: RefCell<Option<Rc<FrameEventDispatcher>>>,
    pub(crate) node_removal_observer: Rc<
        RefCell<Option<Rc<dyn dom::node_removal_observer::DocumentNodeRemovalObserver>>>,
    >,
}

impl FrameEventDispatch {
    pub(crate) fn BindWindowPerformance(&self, engine: Rc<dyn crate::performance::IEventTimingEngine>) {
        self.event_timing.replace(Some(engine));
    }

    pub(crate) fn EventTimingEngine(&self) -> Option<Rc<dyn crate::performance::IEventTimingEngine>> {
        self.event_timing.borrow().clone()
    }

    fn new(
        registration: DocumentEventRegistration,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self {
            registration,
            clock,
            event_timing: Default::default(),
            listener_interest: Rc::new(RefCell::new(None)),
            dispatch_state: Rc::new(RefCell::new(None)),
            dispatcher: RefCell::new(None),
            node_removal_observer: Rc::new(RefCell::new(None)),
        }
    }

    pub(crate) fn InteractionActions(&self) -> Option<&dyn IDefaultActionEngine> {
        self.registration.defaults.interaction.as_deref()
    }

    pub(crate) fn Attach(&self, id: InteractionFrameId, document: &InteractionDocument) {
        self.registration.dispatcher.Attach(id, document);
    }

    pub(crate) fn Detach(&self, id: InteractionFrameId) {
        self.registration.dispatcher.Detach(id);
    }

    pub(crate) fn Dispatch(
        &self,
        turn: &DispatchContext<'_, '_, '_>,
        event: EventDispatch<'_>,
    ) -> DispatchEventResult {
        self.registration.dispatcher.Dispatch(turn, event)
    }

    /// The frame's dispatcher state for `document`: the one already
    /// constructed for the same Document, else a new one replacing it.
    pub(crate) fn DispatchState(&self, document: &InteractionDocument) -> Rc<PageDispatchState> {
        PageDispatchState::ForDocument(
            &self.dispatch_state,
            document.clone(),
            self.listener_interest.clone(),
        )
    }

    /// The frame's dispatcher for `document`: constructed once per Document
    /// (with its focus owner and FrameSelection) and kept here; a turn
    /// borrows it with its own per-input values (`DispatchTurn`).
    pub(crate) fn Dispatcher(
        &self,
        document: &InteractionDocument,
        output: &crate::interaction_contract::InteractionOutputEmitter,
        interaction: Option<&dyn crate::frame::IFrameInteraction>,
    ) -> Rc<FrameEventDispatcher> {
        FrameEventDispatcher::ForDocument(
            &self.dispatcher,
            self.DispatchState(document),
            output,
            interaction,
        )
    }
}

impl DocumentEventRegistration {
    /// A scripted Document without a widget uses the same dispatch machinery
    /// with no interaction client, input controllers or node removal observer.
    pub fn Attach(
        self,
        id: InteractionFrameId,
        document: &InteractionDocument,
        emit: crate::interaction_contract::InteractionOutputEmitter,
        selections: Rc<layout::values::SelectionState>,
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> DocumentEvents {
        let frame = crate::Interaction::from_components(
            None, emit, None, selections, self.Bind(clock),
        );
        frame.BindDocumentOutput(document);
        frame.units.event_dispatch.DispatchState(document);
        frame.units.event_dispatch.Attach(id, document);
        DocumentEvents { id, frame }
    }
}

/// A Window can retain its frame past shutdown, but cannot keep its
/// registration or its posted tasks alive.
pub struct DocumentEvents {
    id: InteractionFrameId,
    frame: crate::Interaction<'static>,
}

impl DocumentEvents {
    pub fn Frame(&self) -> &crate::Interaction<'static> {
        &self.frame
    }
}

impl Drop for DocumentEvents {
    fn drop(&mut self) {
        self.frame.Tasks().Clear();
        self.frame.units.event_dispatch.Detach(self.id);
    }
}
