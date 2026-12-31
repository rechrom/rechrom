// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: core/editing/commands/undo_stack.cc:45-169.
use super::undo_step::UndoStep;
use crate::core::editing::{
    editing_owners::ImeTypingSelection, ime::local_input_method_controller::TypingHistory,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
const MAXIMUM_UNDO_STACK_DEPTH: usize = 1000;
// Kept: two impls, the typing Host's AppliedEditing registration and the
// Editor's replay History (ime/local_input_method_controller/typing.rs).
/// Registration reads only the ending root and sets its original element
/// flag; callers need not implement unrelated history-event replay leaves.
pub trait UndoStackRegistrationContext<S: Clone> {
    type Node;
    fn RootEditableElement(&self, selection: &S) -> Option<Self::Node>;
    fn SetHasUndoStack(&self, element: &Self::Node, value: bool);
}
/// The Editor's sole history owner. Stacks retain command/selection identity;
/// no DOM inverse snapshots or replacement tree are stored here.
pub struct UndoStack<S: Clone> {
    undo: RefCell<Vec<Rc<UndoStep<S>>>>,
    redo: RefCell<Vec<Rc<UndoStep<S>>>>,
    in_redo: Cell<bool>,
}
impl<S: Clone> Default for UndoStack<S> {
    fn default() -> Self {
        Self {
            undo: RefCell::new(Vec::new()),
            redo: RefCell::new(Vec::new()),
            in_redo: Cell::new(false),
        }
    }
}
struct RedoScope<'a>(&'a Cell<bool>);
impl Drop for RedoScope<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}
impl<S: Clone> UndoStack<S> {
    pub fn RegisterUndoStep<C: UndoStackRegistrationContext<S>>(
        &self,
        context: &C,
        step: Rc<UndoStep<S>>,
    ) {
        {
            let mut undo = self.undo.borrow_mut();
            debug_assert!(undo
                .last()
                .is_none_or(|last| step.SequenceNumber() >= last.SequenceNumber()));
            if undo.len() == MAXIMUM_UNDO_STACK_DEPTH {
                undo.remove(0);
            }
            undo.push(step.clone());
        }
        if !self.in_redo.get() {
            self.redo.borrow_mut().clear();
        }
        self.DidSetEndingSelection(context, &step);
    }
    pub fn RegisterRedoStep(&self, step: Rc<UndoStep<S>>) {
        self.redo.borrow_mut().push(step);
    }
    pub fn CanUndo(&self) -> bool {
        !self.undo.borrow().is_empty()
    }
    pub fn CanRedo(&self) -> bool {
        !self.redo.borrow().is_empty()
    }
    // Source UndoStepRange::begin is reverse iteration (undo_stack.h:64-71).
    // Retain only the queried original step, releasing the stack guard before
    // beforeinput can change history or synchronously navigate.
    pub fn LastUndoStep(&self) -> Option<Rc<UndoStep<S>>> {
        self.undo.borrow().last().cloned()
    }
    pub fn LastRedoStep(&self) -> Option<Rc<UndoStep<S>>> {
        self.redo.borrow().last().cloned()
    }
    /// One original owner at a time for UndoStepRange's reverse iteration.
    pub fn UndoStepFromNewest(&self, index: usize) -> Option<Rc<UndoStep<S>>> {
        let undo = self.undo.borrow();
        undo.len()
            .checked_sub(index + 1)
            .and_then(|index| undo.get(index))
            .cloned()
    }
    pub fn Clear(&self) {
        self.undo.borrow_mut().clear();
        self.redo.borrow_mut().clear();
    }
    pub fn DidSetEndingSelection<C: UndoStackRegistrationContext<S>>(
        &self,
        context: &C,
        step: &UndoStep<S>,
    ) {
        if let Some(element) = context.RootEditableElement(&step.EndingSelection()) {
            context.SetHasUndoStack(&element, true);
        }
    }
    /// Command-local inspection retains each existing step; callbacks must not
    /// hold a RefCell guard over history mutation or synchronous DOM reentry.
    pub fn UndoSteps(&self) -> Vec<Rc<UndoStep<S>>> {
        self.undo.borrow().clone()
    }
    pub fn RedoSteps(&self) -> Vec<Rc<UndoStep<S>>> {
        self.redo.borrow().clone()
    }
}
// undo_stack.cc Undo / Redo replay through the Editor's history frame.
impl UndoStack<ImeTypingSelection> {
    pub fn Undo(&self, context: &TypingHistory<'_, '_>) {
        let step = self.undo.borrow_mut().pop();
        if let Some(step) = step {
            step.Unapply(context);
        }
    }
    pub fn Redo(&self, context: &TypingHistory<'_, '_>) {
        let step = self.redo.borrow_mut().pop();
        let Some(step) = step else {
            return;
        };
        assert!(
            !self.in_redo.replace(true),
            "source undo stack forbids recursive redo"
        );
        let _scope = RedoScope(&self.in_redo);
        step.Reapply(context);
    }
}
