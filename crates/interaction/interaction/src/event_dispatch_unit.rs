//! ◆ EventDispatchUnit (`crates/interaction/README.md`, "Units"), step C3b:
//! each frame's event dispatch owners. Blink dispatches through the Document's
//! EventTargets and its frame's EventQueue; here the unit keeps one
//! [`FrameEventDispatch`] per attached frame, and the frame's turn scope
//! (`FrameUnits::event_dispatch`) shares it.
//!
//! The frame's dispatcher (`FrameEventDispatcher`: the Document's
//! `PageDispatchState` with its EventTargets, event paths and scoped event
//! queue, the DOM mutation emitter, the Document's focus owner and FrameSelection) is
//! constructed once per Document and kept here. A call borrows it with that
//! input's `DispatchTurn` (listener scope, script invocation, editing
//! geometry, form-submission continuation, in-flight dispatch stack).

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

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::event::EventListenerInterestRef;
use crate::event_dispatcher::{FrameEventDispatcher, PageDispatchState};
use crate::ownership::InteractionDocument;
use crate::InteractionFrameId;

/// One LocalFrame's event dispatch owners.
pub(crate) struct FrameEventDispatch {
    pub(crate) clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    pub(crate) event_timing: Rc<
        RefCell<Option<Rc<interaction_default::core::timing::window_performance::WindowPerformance>>>,
    >,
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
    pub(crate) fn new(
        clock: Rc<dyn interaction_event_dispatch::core::dom::events::event::EventClock>,
    ) -> Self {
        Self {
            clock,
            event_timing: Default::default(),
            listener_interest: Rc::new(RefCell::new(None)),
            dispatch_state: Rc::new(RefCell::new(None)),
            dispatcher: RefCell::new(None),
            node_removal_observer: Rc::new(RefCell::new(None)),
        }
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
        document_focus: Rc<interaction_focus::core::dom::document_focus::DocumentFocus>,
        frame_selection: Rc<crate::editing_unit::frame_selection::PageFrameSelection>,
    ) -> Rc<FrameEventDispatcher> {
        FrameEventDispatcher::ForDocument(
            &self.dispatcher,
            self.DispatchState(document),
            output,
            document_focus,
            frame_selection,
        )
    }
}

#[derive(Default)]
pub struct EventDispatchUnit {
    frames: RefCell<HashMap<InteractionFrameId, Rc<FrameEventDispatch>>>,
}

impl EventDispatchUnit {
    /// LocalFrame::Init: the frame's dispatch owners join the unit.
    pub(crate) fn AttachFrame(&self, frame: InteractionFrameId, dispatch: Rc<FrameEventDispatch>) {
        self.frames.borrow_mut().insert(frame, dispatch);
    }

    /// LocalFrame::Detach drops the frame's dispatch owners.
    pub(crate) fn DetachFrame(&self, frame: InteractionFrameId) {
        self.frames.borrow_mut().remove(&frame);
    }

    /// The attached frame's dispatch owners.
    pub(crate) fn Frame(&self, frame: InteractionFrameId) -> Option<Rc<FrameEventDispatch>> {
        self.frames.borrow().get(&frame).cloned()
    }
}
