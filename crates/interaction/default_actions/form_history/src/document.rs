//! Document events enter the same controller as history snapshots and retries.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/form_controller.cc, core/dom/document.cc:4785-4789
use crate::{
    controller::{FormController, FormStateDocument},
    FormStateTaskRunner, IFormHistoryController, IFormHistoryFrame, StateString, StateVector,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(super) struct History {
    controller: Rc<FormController>,
    document: Rc<FormDocument>,
}
pub(super) struct FormDocument {
    pub(super) frame: Rc<dyn IFormHistoryFrame>,
    task_runner: RefCell<Option<FormStateTaskRunner>>,
    pending_tasks: RefCell<Vec<Box<dyn FnOnce()>>>,
    file_reader: RefCell<Option<Arc<dyn fileapi::NativeFileReader>>>,
}

impl History {
    pub(super) fn new(frame: Rc<dyn IFormHistoryFrame>) -> Rc<Self> {
        let document = Rc::new(FormDocument {
            frame,
            task_runner: RefCell::default(),
            pending_tasks: RefCell::default(),
            file_reader: RefCell::default(),
        });
        Rc::new(Self {
            controller: FormController::new(document.clone()),
            document,
        })
    }
}
impl IFormHistoryController for History {
    fn SetTaskRunner(&self, runner: FormStateTaskRunner) {
        *self.document.task_runner.borrow_mut() = Some(runner.clone());
        let pending = std::mem::take(&mut *self.document.pending_tasks.borrow_mut());
        for task in pending {
            runner(task);
        }
    }
}
impl dom::form_controller::DocumentFormController for History {
    fn ControlStates(&self) -> Rc<dyn navigation_history::DocumentState> {
        self.controller.ControlStates()
    }
    fn SetStateForNewControls(&self, state: &[StateString]) {
        self.controller.SetStateForNewControls(state);
    }
    fn RestoreImmediately(&self) -> Result<(), navigation_history::FormStateRestoreError> {
        self.controller.RestoreImmediately();
        self.controller.RestoreError().map_or(Ok(()), Err)
    }
    fn SetNativeFileReader(&self, reader: Arc<dyn fileapi::NativeFileReader>) {
        *self.document.file_reader.borrow_mut() = Some(reader);
    }
    fn RestoreError(&self) -> Option<navigation_history::FormStateRestoreError> {
        self.controller.RestoreError()
    }

    fn StatefulControlConnected(&self, node: u64) {
        self.controller.InvalidateStatefulFormControlList();
        self.controller.RestoreControlStateFor(node);
    }
    fn CustomElementUpgraded(&self, node: u64) {
        self.controller.InvalidateStatefulFormControlList();
        self.controller.RestoreControlStateOnUpgrade(node);
    }
    fn FinishedParsing(
        &self,
        node: u64,
        kind: dom::attribute_lifecycle::FormStateParsingKind,
        was_finished: bool,
    ) {
        if !was_finished {
            return;
        }
        match kind {
            dom::attribute_lifecycle::FormStateParsingKind::Control => {
                self.controller.RestoreControlStateFor(node)
            }
            dom::attribute_lifecycle::FormStateParsingKind::Form => {
                self.controller.RestoreControlStateIn(node)
            }
        }
    }
    /// Document::SetParsingState (document.cc:4785-4789): the restore task
    /// is posted only when history supplied control states to restore.
    fn DocumentFinishedParsing(&self) {
        if self.controller.HasControlStates() {
            self.controller.ScheduleRestore();
        }
    }
    fn WillDeleteForm(&self, node: u64) {
        self.controller.WillDeleteForm(node);
    }
}
impl FormDocument {
    pub(super) fn Read<R>(
        &self,
        control: u64,
        read: impl FnOnce(&dom::Document, &dom::persistent_document::DOMNode, usize) -> R,
    ) -> R {
        let owner = self.frame.Document().borrow();
        let d = owner.GetDocument();
        let i = d
            .FindNodeById(control)
            .expect("retained form-state control identity");
        read(d, d.Node(i), i)
    }
}
impl FormStateDocument for FormDocument {
    fn StatefulControlRevision(&self) -> u64 {
        self.frame
            .Document()
            .borrow()
            .GetDocument()
            .StatefulFormControlRevision()
    }
    fn StatefulControls(&self) -> Vec<u64> {
        let owner = self.frame.Document().borrow();
        let document = owner.GetDocument();
        let mut node = document.NextFormStateElement(document.Root());
        let mut result = Vec::new();
        while let Some(index) = node {
            if document.ClassSupportsFormStateRestore(index) {
                result.push(document.Node(index).Id());
            }
            node = document.NextFormStateElement(index);
        }
        result
    }
    fn ListedControls(&self, form: u64) -> Rc<Vec<u64>> {
        self.Read(form, |d, _, i| d.ListedFormControlNodeIds(i))
    }
    fn OwnerFormForState(&self, control: u64) -> Option<u64> {
        self.Read(control, |document, node, index| {
            if !document.ClassSupportsFormStateRestore(index)
                || node.FindAttribute("form").is_some()
            {
                None
            } else {
                document
                    .FormOwner(index)
                    .map(|form| document.Node(form).Id())
            }
        })
    }
    fn FormSignature(&self, form: u64) -> StateString {
        self.Read(form, |document, _, form| {
            let mut signature = document.FormSignatureActionURL(form).to_vec();
            signature.extend(" [".encode_utf16());
            let mut named = 0;
            for &id in document.ListedFormControlNodeIds(form).iter() {
                let index = document.FindNodeById(id).expect("listed control");
                let node = document.Node(index);
                if !document.ClassSupportsFormStateRestore(index)
                    || node.FindAttribute("form").is_some()
                    || document.FormOwner(index).is_none()
                {
                    continue;
                }
                let name = node.AttributeValueUTF16Slice("name").unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                signature.extend_from_slice(name);
                signature.push(32);
                named += 1;
                if named == 2 {
                    break;
                }
            }
            signature.push(93);
            signature.into()
        })
    }
    fn ControlName(&self, control: u64) -> StateString {
        self.Read(control, |_, node, _| {
            Rc::from(node.AttributeValueUTF16Slice("name").unwrap_or_default())
        })
    }
    fn ControlType(&self, control: u64) -> StateString {
        self.Read(control, |document, _, index| {
            document.FormStateControlType(index)
        })
    }
    fn ShouldSaveAndRestore(&self, control: u64) -> bool {
        self.Read(control, |document, node, index| {
            if document.IsFormAssociatedCustomElement(index) {
                return document.IsConnectedToDocument(index)
                    && !document.FormOwner(index).is_some_and(|form| {
                        document
                            .Node(form)
                            .FindAttribute("autocomplete")
                            .is_some_and(|attribute| attribute.value.eq_ignore_ascii_case("off"))
                    });
            }
            use dom::DOMInputType as T;
            document.IsConnectedToDocument(index)
                && document.ClassSupportsFormStateRestore(index)
                && !document.InputType(index).is_some_and(|kind| {
                    matches!(
                        kind,
                        T::kButton | T::kReset | T::kSubmit | T::kImage | T::kHidden | T::kPassword
                    )
                })
                && !node
                    .FindAttribute("autocomplete")
                    .is_some_and(|attribute| attribute.value.eq_ignore_ascii_case("off"))
                && !document.FormOwner(index).is_some_and(|form| {
                    document
                        .Node(form)
                        .FindAttribute("autocomplete")
                        .is_some_and(|attribute| attribute.value.eq_ignore_ascii_case("off"))
                })
        })
    }
    fn SaveControlState(&self, control: u64) -> StateVector {
        self.Save(control)
    }
    fn RestoreControlState(
        &self,
        control: u64,
        state: &[StateString],
    ) -> Result<(), navigation_history::FormStateRestoreError> {
        let reader = self.file_reader.borrow().clone();
        self.Restore(control, state, reader)
    }
    fn IsDisabledOrReadonly(&self, control: u64) -> bool {
        self.Read(control, |document, node, index| {
            document.IsDisabledFormControl(index) || node.FindAttribute("readonly").is_some()
        })
    }
    fn IsDirtyControl(&self, control: u64) -> bool {
        self.Read(control, |document, _, index| {
            document.ControlUserHasEditedTheField(index)
        })
    }
    fn HasFinishedParsing(&self) -> bool {
        self.frame.Document().borrow().GetDocument().ParsingState()
            == dom::document_parser_lifecycle::DocumentParsingState::Finished
    }
    fn IsActive(&self) -> bool {
        self.frame.Document().borrow().GetDocument().IsActive()
    }
    fn WithEventQueue(&self, restore: &mut dyn FnMut()) {
        self.frame.WithEventQueue(restore);
    }
    fn PostRestoreTask(&self, task: Box<dyn FnOnce()>) {
        let runner = self.task_runner.borrow().clone();
        if let Some(runner) = runner {
            runner(task);
        } else {
            self.pending_tasks.borrow_mut().push(task);
        }
    }
}
