// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: core/editing/commands/undo_step.cc:30-169; undo_step.h:57-127.
use super::simple_edit_commands::SimpleEditCommand;
use crate::core::editing::editing_owners::ImeTypingSelection;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

static CURRENT_SEQUENCE_NUMBER: AtomicU64 = AtomicU64::new(0);

/// Both lanes are raw SelectionForUndoStep values; the legacy lane may have
/// been VP-canonicalized at command birth, while the DOM lane never is.
pub struct UndoStep<S: Clone> {
    starting_selection: RefCell<S>,
    ending_selection: RefCell<S>,
    starting_dom_selection: RefCell<S>,
    ending_dom_selection: RefCell<S>,
    commands: RefCell<Vec<Rc<dyn SimpleEditCommand>>>,
    sequence_number: u64,
    selection_is_directional: Cell<bool>,
}
impl<S: Clone> UndoStep<S> {
    pub fn new(starting: S, ending: S, starting_dom: S, ending_dom: S) -> Self {
        Self {
            starting_selection: RefCell::new(starting),
            ending_selection: RefCell::new(ending),
            starting_dom_selection: RefCell::new(starting_dom),
            ending_dom_selection: RefCell::new(ending_dom),
            commands: RefCell::new(Vec::new()),
            sequence_number: CURRENT_SEQUENCE_NUMBER.fetch_add(1, Ordering::Relaxed) + 1,
            selection_is_directional: Cell::new(false),
        }
    }
    pub fn StartingSelection(&self) -> S {
        self.starting_selection.borrow().clone()
    }
    pub fn EndingSelection(&self) -> S {
        self.ending_selection.borrow().clone()
    }
    pub fn StartingDomSelection(&self) -> S {
        self.starting_dom_selection.borrow().clone()
    }
    pub fn EndingDomSelection(&self) -> S {
        self.ending_dom_selection.borrow().clone()
    }
    pub fn SetStartingSelection(&self, value: S) {
        *self.starting_selection.borrow_mut() = value;
    }
    pub fn SetEndingSelection(&self, value: S) {
        *self.ending_selection.borrow_mut() = value;
    }
    pub fn SetStartingDomSelection(&self, value: S) {
        *self.starting_dom_selection.borrow_mut() = value;
    }
    pub fn SetEndingDomSelection(&self, value: S) {
        *self.ending_dom_selection.borrow_mut() = value;
    }
    pub fn SequenceNumber(&self) -> u64 {
        self.sequence_number
    }
    pub fn SelectionIsDirectional(&self) -> bool {
        self.selection_is_directional.get()
    }
    pub fn SetSelectionIsDirectional(&self, value: bool) {
        self.selection_is_directional.set(value);
    }
    pub fn Append(&self, command: Rc<dyn SimpleEditCommand>) {
        self.commands.borrow_mut().push(command);
    }
    pub fn AppendStep(&self, step: &Self) {
        if std::ptr::eq(self, step) {
            self.commands.borrow_mut().extend_from_within(..);
        } else {
            self.commands
                .borrow_mut()
                .extend(step.commands.borrow().iter().cloned());
        }
    }

    /// undo_step.cc:46-60,92-106,137-144. The command list is append-only.
    /// Freeze its length before replay and retain just the current command.
    /// Each borrow ends before a DOM callback can append to the same step.
    pub fn Commands(
        &self,
    ) -> impl DoubleEndedIterator<Item = Rc<dyn SimpleEditCommand>> + ExactSizeIterator + '_ {
        let count = self.commands.borrow().len();
        (0..count).map(move |index| Rc::clone(&self.commands.borrow()[index]))
    }
}

impl UndoStep<ImeTypingSelection> {
    pub fn IsOwnedBy(&self, document: &dom::Document, element: &u64) -> bool {
        self.EndingSelection()
            .RootEditableElement(document)
            .as_ref()
            == Some(element)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::editing::commands::{
        composite_edit_command::CompositeEditCommand, paragraph_editing_context::EditResult,
    };
    use std::rc::Weak;

    struct AppendOnUndo(Weak<UndoStep<()>>);

    impl SimpleEditCommand for AppendOnUndo {
        fn DoApply(&self) -> EditResult {
            Ok(())
        }

        fn DoUnapply(&self) {
            self.0.upgrade().unwrap().Append(Rc::new(Self(Weak::new())));
        }
    }

    #[test]
    fn replay_borrows_one_command_and_ignores_reentrant_appends() {
        let step = Rc::new(UndoStep::new((), (), (), ()));
        let first = Rc::new(AppendOnUndo(Rc::downgrade(&step)));
        let last = Rc::new(AppendOnUndo(Rc::downgrade(&step)));
        step.Append(first.clone());
        step.Append(last.clone());
        let mut commands = step.Commands().rev();
        assert_eq!(Rc::strong_count(&first), 2);
        let command = commands.next().unwrap();
        assert_eq!(Rc::strong_count(&first), 2);
        assert_eq!(Rc::strong_count(&last), 3);
        command.DoUnapply();
        assert_eq!(commands.count(), 1);
        assert_eq!(step.Commands().len(), 3);
    }

    #[test]
    fn first_composite_and_first_simple_preserve_both_selection_lanes() {
        for simple_first in [false, true] {
            let parent = CompositeEditCommand::new(1, 2);
            let child = CompositeEditCommand::new(3, 4);
            let simple = Rc::new(AppendOnUndo(Weak::new()));
            if simple_first {
                assert!(parent.ApplyCommandToComposite(simple.clone()).is_ok());
            }
            assert!(parent
                .ApplyCompositeToComposite(child.clone(), || Ok(()))
                .is_ok());
            if !simple_first {
                assert!(parent.ApplyCommandToComposite(simple.clone()).is_ok());
            }
            assert_eq!(Rc::strong_count(&simple), 2);
            child.SetStartingSelection(5);
            child.SetStartingDomSelection(6);
            assert_eq!(parent.StartingSelection(), if simple_first { 5 } else { 1 });
            assert_eq!(
                parent.StartingDomSelection(),
                if simple_first { 6 } else { 2 }
            );
            assert_eq!(parent.EnsureUndoStep().Commands().len(), 1);
        }
    }
}
