//! One immutable set of interaction engines per Page. Frames and nested
//! listener scopes retain the same instances. A component must release its
//! per-document resources on Detach and must not keep a strong frame handle.
use crate::frame::Interaction;
use crate::mutation::{FrameAttachment, InteractionDocument, InteractionFrameId};
use crate::output::{InteractionError, InteractionResult};
use std::rc::Rc;

mod actions;
mod dispatch;
mod editing;
mod focus;
mod hit_testing;
mod scrolling;

pub use crate::editing_unit::frame_editing_positions::SelectionHit;
pub use crate::event_handling_unit::keyboard_event_manager::KeyboardEditContext;
pub use actions::{
    DefaultActionEngine, IDefaultActionEngine, NodeActionContext, PendingFormEntryList, PopupInput,
};
pub use dispatch::{
    EventDispatchEngine, EventHandlingEngine, HandlerRegistration, IEventDispatchEngine,
    IEventHandlingEngine, WheelEventHandlingEngine,
};
pub(crate) use editing::unavailable_command;
pub use crate::core::input::event_handler_managers::IPointerSelection;
pub use crate::core::input::input_focus::IInputFocus;
pub use editing::{
    PointerSelectionContext,
    EditingEngine, IEditingEngine, IPreparedEditorCommand, ISelectionEngine, ISelectionFocus,
    LayoutSelectionVisitor, SelectionEngine, SelectionFocusContext, SelectionGeometry,
};
pub use focus::{FocusContext, FocusEngine, IFocusEngine};
pub use hit_testing::{HitTestingEngine, IHitTestingEngine};
pub use interaction_default::public::mojom::input::focus_type::FocusType;
pub use interaction_event_dispatch::core::dom::events::{
    event_dispatch_result::DispatchEventResult, event_dispatcher::EventDispatchHandlingStateRef,
};
pub use interaction_focus::core::dom::focus_params::FocusParams;
pub use scrolling::{IScrollingEngine, ScrollAnimationCompletion, ScrollingEngine};

/// The live document during LocalFrame::DidAttachDocument. Only the frame's
/// identity should survive detach. The attachment lends the embedding services.
#[derive(Clone, Copy)]
pub struct AttachedFrame<'a> {
    pub id: InteractionFrameId,
    pub frame: &'a Interaction<'static>,
    pub document: &'a InteractionDocument,
    pub services: &'a FrameAttachment,
    pub markup_host: Option<&'a Rc<dyn crate::embedder::editing::EditingMarkupHost>>,
}

/// Borrowed for one synchronous notification. The dispatcher retains the
/// listener scope, including any prepared geometry for this turn.
pub struct DispatchContext<'call, 'listener, 'frame>(
    pub(crate) &'call crate::event_dispatcher::EventDispatcher<'listener, 'frame>,
);

impl DispatchContext<'_, '_, '_> {
    pub fn Document(&self) -> &InteractionDocument {
        &self.0.document
    }
}

/// The DOM already holds a mutable borrow during these synchronous callbacks.
/// Read the supplied document directly. Do not run script or reborrow its owner.
pub struct ObservedDocument<'a> {
    pub document: &'a dom::Document,
    pub(crate) units: &'a crate::frame::FrameUnits,
    pub(crate) targets: &'a crate::event_dispatcher::DomEventTargets,
}

/// Commands borrow the original packet and the scoped listener turn.
pub type InputResult = Result<InteractionResult, InteractionError>;

/// Supply live implementations. Omit a capability by leaving its slot empty.
/// Default constructs the complete browser graph. A reduced build should
/// instantiate only its chosen engines.
pub struct InteractionComponents {
    pub events: Box<dyn IEventDispatchEngine>,
    pub handling: Option<Box<dyn IEventHandlingEngine>>,
    pub hit_testing: Option<Box<dyn IHitTestingEngine>>,
    pub scrolling: Option<Box<dyn IScrollingEngine>>,
    pub focus: Option<Box<dyn IFocusEngine>>,
    pub selection: Option<Box<dyn ISelectionEngine>>,
    pub editing: Option<Box<dyn IEditingEngine>>,
    pub default_actions: Option<Box<dyn IDefaultActionEngine>>,
}

impl Default for InteractionComponents {
    fn default() -> Self {
        Self {
            events: Box::new(EventDispatchEngine),
            handling: Some(Box::new(EventHandlingEngine)),
            hit_testing: Some(Box::new(HitTestingEngine)),
            scrolling: Some(Box::new(ScrollingEngine::default())),
            focus: Some(Box::new(FocusEngine::default())),
            selection: Some(Box::new(SelectionEngine)),
            editing: Some(Box::new(EditingEngine)),
            default_actions: Some(Box::new(DefaultActionEngine::default())),
        }
    }
}

impl InteractionComponents {
    pub(crate) fn Detach(&self, id: InteractionFrameId) {
        if let Some(engine) = &self.handling {
            engine.Detach(id);
        }
        self.events.Detach(id);
        if let Some(engine) = &self.editing {
            engine.Detach(id);
        }
        if let Some(engine) = &self.selection {
            engine.Detach(id);
        }
        if let Some(engine) = &self.scrolling {
            engine.Detach(id);
        }
        if let Some(engine) = &self.default_actions {
            engine.Detach(id);
        }
        if let Some(engine) = &self.hit_testing {
            engine.Detach(id);
        }
    }
}
