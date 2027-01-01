//! Bind the Page's selected history policy to the frame and the Document's
//! weak controller slots. The history package owns matching and restoration.
use crate::{frame::Interaction, interaction_contract::InteractionDocument};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction_default::{
    default_actions_unit::form_validation,
    form_history::{
        IFormHistoryController, IFormHistoryEngine, IFormHistoryFrame, StateString, StateVector,
    },
};
use std::rc::Rc;

pub(crate) fn Install(
    history: &dyn IFormHistoryEngine,
    document: &InteractionDocument,
    engine: &Interaction<'static>,
) -> Rc<dyn IFormHistoryController> {
    let controller = history.Attach(Rc::new(Frame {
        document: document.clone(),
        engine: engine.clone(),
    }));
    let lifecycle: Rc<dyn dom::form_controller::DocumentFormController> = controller.clone();
    let owner = document.borrow();
    let d = owner.GetDocument();
    d.AttachFormController(Rc::downgrade(&lifecycle));
    d.AttributeLifecycle()
        .BindFormController(Rc::downgrade(&lifecycle));
    controller
}

struct Frame {
    document: InteractionDocument,
    engine: Interaction<'static>,
}

impl IFormHistoryFrame for Frame {
    fn Document(&self) -> &InteractionDocument {
        &self.document
    }
    fn SaveSelect(&self, node: u64) -> StateVector {
        self.engine.Dispatcher(&self.document, None).Context().SaveSelect(node)
    }
    fn RestoreSelect(&self, node: u64, state: &[StateString]) {
        self.engine.Dispatcher(&self.document, None).Context().RestoreSelect(node, state);
    }
    fn SaveTemporal(&self, node: u64) -> Option<StateVector> {
        form_validation::SaveTemporalFields(
            &self.engine.Dispatcher(&self.document, None).Context(),
            node,
        )
    }
    fn RestoreTemporal(&self, node: u64, state: &[StateString]) -> bool {
        form_validation::RestoreTemporalFields(
            &self.engine.Dispatcher(&self.document, None).Context(),
            node,
            state,
        )
    }
    fn SetChecked(&self, node: u64, checked: bool) {
        let dispatcher = self.engine.Dispatcher(&self.document, None);
        let c = dispatcher.Context();
        (c.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlChecked,
            target_node_id: node,
            bool_value: checked,
            ..Default::default()
        });
    }
    fn SetValue(&self, node: u64, value: StateString) {
        let dispatcher = self.engine.Dispatcher(&self.document, None);
        let c = dispatcher.Context();
        (c.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: node,
            utf16_value: Some(value),
            ..Default::default()
        });
        c.host.DidResetControlValue(node);
    }
    fn WithEventQueue(&self, restore: &mut dyn FnMut()) {
        let _scope = self
            .engine
            .Dispatcher(&self.document, None)
            .FormStateEventQueueScope();
        restore();
    }
}
