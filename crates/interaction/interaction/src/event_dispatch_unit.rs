//! ◆ EventDispatchUnit (`crates/interaction/README.md`, "Units"), step C3b:
//! each frame's event dispatch owners. Blink dispatches through the Document's
//! EventTargets and its frame's EventQueue; here the unit keeps one
//! [`FrameEventDispatch`] per attached frame, and the frame's turn scope
//! (`FrameUnits::event_dispatch`) shares it.
//!
//! The frame's dispatcher state (`PageDispatchState`: the Document's
//! EventTargets, event paths and scoped event queue) is constructed once per
//! Document and kept here. The facade's `EventDispatcher<'listener, 'frame>`
//! is still assembled per call over it, because it carries the turn's
//! listener scope, script invocation and editing geometry; see the C3b row.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use crate::event::EventListenerInterestRef;
use crate::event_dispatcher::PageDispatchState;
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
