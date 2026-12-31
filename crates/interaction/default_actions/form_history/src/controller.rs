//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/form_controller.{h,cc}. The retained document state and
//! restoration queue share the live DOM/control owners through a narrow port.
use crate::{
    state::{deserialize, signature, FormKeyGenerator, SavedFormState},
    StateString, StateVector,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};
/// Individual ListedElement/Form/Document facts. No style, layout, parser or
/// application owner crosses into the controller; control values stay live.
// Kept: Blink Document / ListedElement reads FormController walks (form_controller.cc), implemented by FormDocument and the controller tests.
pub(super) trait FormStateDocument {
    fn StatefulControlRevision(&self) -> u64;
    fn StatefulControls(&self) -> Vec<u64>;
    fn ListedControls(&self, form: u64) -> Rc<Vec<u64>>;
    fn OwnerFormForState(&self, control: u64) -> Option<u64>;
    fn FormSignature(&self, form: u64) -> StateString;
    fn ControlName(&self, control: u64) -> StateString;
    fn ControlType(&self, control: u64) -> StateString;
    fn ShouldSaveAndRestore(&self, control: u64) -> bool;
    fn SaveControlState(&self, control: u64) -> StateVector;
    fn RestoreControlState(
        &self,
        control: u64,
        state: &[StateString],
    ) -> Result<(), navigation_history::FormStateRestoreError>;
    fn IsDisabledOrReadonly(&self, control: u64) -> bool;
    fn IsDirtyControl(&self, control: u64) -> bool;
    fn HasFinishedParsing(&self) -> bool;
    fn IsActive(&self) -> bool;
    fn WithEventQueue(&self, restore: &mut dyn FnMut());
    fn PostRestoreTask(&self, task: Box<dyn FnOnce()>);
}
/// This is HistoryItem's lazy owner, not a serialized snapshot. Its control
/// list is invalidated only by the document's stateful-control membership epoch.
pub struct DocumentState {
    document: Rc<dyn FormStateDocument>,
    controls: RefCell<Option<(u64, Rc<Vec<u64>>)>>,
}
impl DocumentState {
    // Copy only the Rc. A mutation during restoration can invalidate this
    // cache without changing the ordered identities of the active walk.
    fn GetControlList(&self) -> Rc<Vec<u64>> {
        let revision = self.document.StatefulControlRevision();
        if let Some((cached, controls)) = self.controls.borrow().as_ref() {
            if *cached == revision {
                return controls.clone();
            }
        }
        let controls = Rc::new(self.document.StatefulControls());
        *self.controls.borrow_mut() = Some((revision, controls.clone()));
        controls
    }
    pub fn InvalidateControlList(&self) {
        self.controls.borrow_mut().take();
    }
}
impl navigation_history::DocumentState for DocumentState {
    fn ToStateVector(&self) -> StateVector {
        let mut keys = FormKeyGenerator::default();
        let mut forms: HashMap<StateString, SavedFormState> = HashMap::new();
        for &control in self.GetControlList().iter() {
            if !self.document.ShouldSaveAndRestore(control) {
                continue;
            }
            forms
                .entry(keys.FormKey(self.document.as_ref(), control))
                .or_default()
                .Append(
                    self.document.ControlName(control),
                    self.document.ControlType(control),
                    self.document.SaveControlState(control),
                );
        }
        if forms.is_empty() {
            return Vec::new();
        }
        let mut result = vec![signature()];
        for (key, form) in forms {
            result.push(key);
            form.SerializeTo(&mut result);
        }
        result
    }
}
pub(super) struct FormController {
    document: Rc<dyn FormStateDocument>,
    state: Rc<DocumentState>,
    saved: RefCell<HashMap<StateString, SavedFormState>>,
    keys: RefCell<FormKeyGenerator>,
    did_restore_all: Cell<bool>,
    restore_error: RefCell<Option<navigation_history::FormStateRestoreError>>,
}
impl FormController {
    pub fn new(document: Rc<dyn FormStateDocument>) -> Rc<Self> {
        Rc::new(Self {
            state: Rc::new(DocumentState {
                document: document.clone(),
                controls: RefCell::default(),
            }),
            document,
            saved: RefCell::new(HashMap::new()),
            keys: RefCell::new(FormKeyGenerator::default()),
            did_restore_all: Cell::new(false),
            restore_error: RefCell::new(None),
        })
    }
    pub fn ControlStates(&self) -> Rc<dyn navigation_history::DocumentState> {
        self.state.clone()
    }
    pub fn InvalidateStatefulFormControlList(&self) {
        self.state.InvalidateControlList();
    }
    pub fn SetStateForNewControls(&self, input: &[StateString]) {
        *self.saved.borrow_mut() = deserialize(input);
    }
    pub fn HasControlStates(&self) -> bool {
        !self.saved.borrow().is_empty()
    }
    pub fn WillDeleteForm(&self, form: u64) {
        self.keys.borrow_mut().Forget(form);
    }
    fn TakeStateForControl(&self, control: u64) -> StateVector {
        if !self.HasControlStates() {
            return Vec::new();
        }
        let key = self
            .keys
            .borrow_mut()
            .FormKey(self.document.as_ref(), control);
        let mut saved = self.saved.borrow_mut();
        let Some(form) = saved.get_mut(&key) else {
            return Vec::new();
        };
        let state = form.Take(
            self.document.ControlName(control),
            self.document.ControlType(control),
        );
        if form.IsEmpty() {
            saved.remove(&key);
        }
        state
    }
    fn RestoreControlStateInternal(&self, control: u64) {
        if !self.document.ShouldSaveAndRestore(control) {
            return;
        }
        let state = self.TakeStateForControl(control);
        if state.is_empty()
            || self.document.IsDisabledOrReadonly(control)
            || self.document.IsDirtyControl(control)
        {
            return;
        }
        self.RestoreState(control, state);
    }
    fn RestoreState(&self, control: u64, state: StateVector) {
        if let Err(error) = self.document.RestoreControlState(control, &state) {
            let key = self
                .keys
                .borrow_mut()
                .FormKey(self.document.as_ref(), control);
            let mut saved = self.saved.borrow_mut();
            let form = saved.entry(key).or_default();
            form.Retry(
                self.document.ControlName(control),
                self.document.ControlType(control),
                state,
            );
            *self.restore_error.borrow_mut() = Some(error);
        }
    }
    pub fn RestoreError(&self) -> Option<navigation_history::FormStateRestoreError> {
        self.restore_error.borrow().clone()
    }
    pub fn RestoreControlStateFor(&self, control: u64) {
        if self.document.HasFinishedParsing() && self.document.OwnerFormForState(control).is_none()
        {
            self.RestoreControlStateInternal(control);
        }
    }
    pub fn RestoreControlStateIn(&self, form: u64) {
        if !self.document.HasFinishedParsing() {
            return;
        }
        self.document.WithEventQueue(&mut || {
            for &control in self.document.ListedControls(form).iter() {
                if self.document.OwnerFormForState(control) == Some(form) {
                    self.RestoreControlStateInternal(control);
                    if self.RestoreError().is_some() {
                        break;
                    }
                }
            }
        });
    }
    pub fn RestoreControlStateOnUpgrade(&self, control: u64) {
        if !self.document.ShouldSaveAndRestore(control) {
            return;
        }
        let state = self.TakeStateForControl(control);
        if !state.is_empty() {
            self.RestoreState(control, state);
        }
    }
    pub fn ScheduleRestore(self: &Rc<Self>) {
        let controller = Rc::downgrade(self);
        self.document.PostRestoreTask(Box::new(move || {
            if let Some(controller) = controller.upgrade() {
                controller.RestoreAllControlsInDocumentOrder();
            }
        }));
    }
    pub fn RestoreImmediately(&self) {
        self.restore_error.borrow_mut().take();
        if !self.did_restore_all.get() && self.HasControlStates() {
            self.RestoreAllControlsInDocumentOrder();
        }
    }
    fn RestoreAllControlsInDocumentOrder(&self) {
        if !self.document.IsActive() || self.did_restore_all.get() {
            return;
        }
        let mut finished = HashSet::new();
        self.document.WithEventQueue(&mut || {
            for &control in self.state.GetControlList().iter() {
                match self.document.OwnerFormForState(control) {
                    None => self.RestoreControlStateFor(control),
                    Some(form) if finished.insert(form) => self.RestoreControlStateIn(form),
                    _ => {}
                }
                if self.RestoreError().is_some() {
                    return;
                }
            }
            self.did_restore_all.set(true);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::text;
    use navigation_history::DocumentState as _;
    struct Document {
        values: RefCell<Vec<StateVector>>,
        restored: RefCell<Vec<(u64, StateVector)>>,
        unavailable: Cell<bool>,
        tasks: RefCell<Vec<Box<dyn FnOnce()>>>,
    }
    impl Document {
        fn new(values: &[&str]) -> Rc<Self> {
            Rc::new(Self {
                values: RefCell::new(values.iter().map(|value| vec![text(value)]).collect()),
                restored: RefCell::new(Vec::new()),
                unavailable: Cell::new(false),
                tasks: RefCell::default(),
            })
        }
    }
    impl FormStateDocument for Document {
        fn StatefulControlRevision(&self) -> u64 {
            0
        }
        fn StatefulControls(&self) -> Vec<u64> {
            (0..self.values.borrow().len() as u64).collect()
        }
        fn ListedControls(&self, _: u64) -> Rc<Vec<u64>> {
            Rc::new(self.StatefulControls())
        }
        fn OwnerFormForState(&self, _: u64) -> Option<u64> {
            None
        }
        fn FormSignature(&self, _: u64) -> StateString {
            unreachable!()
        }
        fn ControlName(&self, _: u64) -> StateString {
            text("repeated")
        }
        fn ControlType(&self, _: u64) -> StateString {
            text("text")
        }
        fn ShouldSaveAndRestore(&self, _: u64) -> bool {
            true
        }
        fn SaveControlState(&self, control: u64) -> StateVector {
            self.values.borrow()[control as usize].clone()
        }
        fn RestoreControlState(
            &self,
            control: u64,
            state: &[StateString],
        ) -> Result<(), navigation_history::FormStateRestoreError> {
            if self.unavailable.get() {
                return Err(navigation_history::FormStateRestoreError::NativeFileReaderUnavailable);
            }
            self.restored.borrow_mut().push((control, state.to_vec()));
            Ok(())
        }
        fn IsDisabledOrReadonly(&self, _: u64) -> bool {
            false
        }
        fn IsDirtyControl(&self, _: u64) -> bool {
            false
        }
        fn HasFinishedParsing(&self) -> bool {
            true
        }
        fn IsActive(&self) -> bool {
            true
        }
        fn WithEventQueue(&self, restore: &mut dyn FnMut()) {
            restore();
        }
        fn PostRestoreTask(&self, task: Box<dyn FnOnce()>) {
            self.tasks.borrow_mut().push(task);
        }
    }

    #[test]
    fn a_walk_keeps_its_membership_when_the_cache_is_invalidated() {
        let document = Document::new(&["one"]);
        let controller = FormController::new(document.clone());
        let before = controller.state.GetControlList();
        assert!(Rc::ptr_eq(&before, &controller.state.GetControlList()));
        document.values.borrow_mut().push(vec![text("two")]);
        controller.InvalidateStatefulFormControlList();
        assert_eq!(&*controller.state.GetControlList(), &[0, 1]);
        assert_eq!(&*before, &[0]);
    }

    #[test]
    fn deferred_restore_observes_immediate_completion_and_detachment() {
        let saved = FormController::new(Document::new(&["live"]))
            .state
            .ToStateVector();
        let target = Document::new(&["default"]);
        let controller = FormController::new(target.clone());
        controller.SetStateForNewControls(&saved);
        controller.ScheduleRestore();
        controller.RestoreImmediately();
        target.tasks.borrow_mut().pop().unwrap()();
        assert_eq!(*target.restored.borrow(), vec![(0, vec![text("live")])]);
        let detached = FormController::new(target.clone());
        detached.SetStateForNewControls(&saved);
        detached.ScheduleRestore();
        drop(detached);
        target.tasks.borrow_mut().pop().unwrap()();
        assert_eq!(target.restored.borrow().len(), 1);
    }

    #[test]
    fn history_keeps_live_values_and_duplicate_controls_restore_in_order() {
        let document = Document::new(&["first", "second"]);
        let controller = FormController::new(document.clone());
        let item = navigation_history::HistoryItemOwner::Create();
        item.SetDocumentStateOwner(controller.ControlStates());
        document.values.borrow_mut()[0] = vec![text("edited after attachment")];
        let next = Document::new(&["default", "default"]);
        let restore = FormController::new(next.clone());
        restore.SetStateForNewControls(&item.DocumentState());
        restore.RestoreImmediately();
        assert_eq!(
            *next.restored.borrow(),
            vec![
                (0, vec![text("edited after attachment")]),
                (1, vec![text("second")])
            ]
        );
    }
    #[test]
    fn skipped_default_keeps_duplicate_matching_and_invalid_vectors_are_atomic() {
        let document = Document::new(&["first", "second"]);
        document.values.borrow_mut()[0].clear();
        let controller = FormController::new(document);
        let state = controller.state.ToStateVector();
        let next = Document::new(&["default", "default"]);
        let restore = FormController::new(next.clone());
        let mut corrupt = state.clone();
        corrupt.push(text("trailing form key"));
        restore.SetStateForNewControls(&corrupt);
        assert!(!restore.HasControlStates());
        restore.SetStateForNewControls(&state);
        restore.RestoreImmediately();
        assert_eq!(*next.restored.borrow(), vec![(1, vec![text("second")])]);
    }
    #[test]
    fn failed_host_admission_retains_fifo_state_for_retry() {
        let document = Document::new(&["first", "second"]);
        let saved = FormController::new(document).state.ToStateVector();
        let next = Document::new(&["default", "default"]);
        next.unavailable.set(true);
        let restore = FormController::new(next.clone());
        restore.SetStateForNewControls(&saved);
        restore.RestoreImmediately();
        assert!(restore.HasControlStates());
        assert!(restore.RestoreError().is_some());
        assert!(next.restored.borrow().is_empty());
        next.unavailable.set(false);
        restore.RestoreImmediately();
        assert_eq!(
            *next.restored.borrow(),
            vec![(0, vec![text("first")]), (1, vec![text("second")])]
        );
        assert!(!restore.HasControlStates());
    }
}
