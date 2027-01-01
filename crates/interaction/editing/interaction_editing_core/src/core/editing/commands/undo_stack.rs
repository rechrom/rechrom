// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: core/editing/commands/undo_stack.cc:45-169.
use super::undo_step::UndoStep;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
const MAXIMUM_UNDO_STACK_DEPTH: usize = 1000;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryDirection {
    Undo,
    Redo,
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
    pub fn RegisterUndoStep(&self, mark_root: &dyn Fn(&S), step: Rc<UndoStep<S>>) {
        let ending = step.EndingSelection();
        {
            let mut undo = self.undo.borrow_mut();
            debug_assert!(undo
                .last()
                .is_none_or(|last| step.SequenceNumber() >= last.SequenceNumber()));
            if undo.len() == MAXIMUM_UNDO_STACK_DEPTH {
                undo.remove(0);
            }
            undo.push(step);
        }
        if !self.in_redo.get() {
            self.redo.borrow_mut().clear();
        }
        mark_root(&ending);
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
    /// Command-local inspection retains each existing step; callbacks must not
    /// hold a RefCell guard over history mutation or synchronous DOM reentry.
    pub fn UndoSteps(&self) -> Vec<Rc<UndoStep<S>>> {
        self.undo.borrow().clone()
    }
    pub fn RedoSteps(&self) -> Vec<Rc<UndoStep<S>>> {
        self.redo.borrow().clone()
    }

    /// undo_stack.cc:73-93. Release the stack borrow before invoking any
    /// command. Re-registering a redone step must keep the remaining redo tail.
    pub(crate) fn WithStep(
        &self,
        direction: HistoryDirection,
        replay: impl FnOnce(Rc<UndoStep<S>>),
    ) {
        let pending = match direction {
            HistoryDirection::Undo => &self.undo,
            HistoryDirection::Redo => &self.redo,
        };
        let step = pending.borrow_mut().pop();
        let Some(step) = step else { return };
        let _scope = (direction == HistoryDirection::Redo).then(|| {
            assert!(
                !self.in_redo.replace(true),
                "source undo stack forbids recursive redo"
            );
            RedoScope(&self.in_redo)
        });
        replay(step);
    }
}
