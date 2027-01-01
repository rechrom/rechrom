// Copyright (C) 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/editor.cc:203-214,420-428,479-484
// Corresponding declarations: editor.h:83-86,105-109,128-138,166,198-210.

use interaction_event_dispatch::core::events::input_event::InputType;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub use super::commands::edit_command::PasswordEchoBehavior;

// Source editor_paragraph_separator.h; editor.h:233-238,263-264.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorParagraphSeparator {
    kIsDiv,
    kIsP,
}
pub fn DefaultParagraphElementTag(separator: EditorParagraphSeparator) -> &'static str {
    match separator {
        EditorParagraphSeparator::kIsDiv => "div",
        EditorParagraphSeparator::kIsP => "p",
    }
}
/// Persistent Editor ownership. A source operation may borrow its document and
/// resident geometry through a call-scoped command context while retaining this
/// exact history, typing style, mark and last-command owner across operations.
pub struct EditorState<S: Clone, T> {
    prevent_reveal_selection: Cell<u32>,
    running_exec_command: Rc<Cell<bool>>,
    should_start_new_kill_ring_sequence: Cell<bool>,
    kill_ring: RefCell<Option<Rc<dyn super::kill_ring::KillRingPlatform>>>,
    typing_style: style::editing_style::Storage<RefCell<Option<Rc<RefCell<T>>>>>,
    // editor.h:114-115,260; SetShouldStyleWithCss mutates this same slot.
    should_style_with_css: style::editing_style::Storage<Cell<bool>>,
    undo_stack: super::commands::undo_stack::UndoStack<S>,
    last_edit_command:
        RefCell<Option<Rc<super::commands::composite_edit_command::CompositeEditCommand<S>>>>,
    default_paragraph_separator: Cell<EditorParagraphSeparator>,
    // Source editor.h:262,266: the original visible-selection mark snapshot.
    mark: RefCell<Option<S>>,
    mark_is_directional: Cell<bool>,
}
impl<S: Clone, T> Default for EditorState<S, T> {
    fn default() -> Self {
        Self {
            prevent_reveal_selection: Cell::new(0),
            running_exec_command: Rc::new(Cell::new(false)),
            should_start_new_kill_ring_sequence: Cell::new(false),
            kill_ring: RefCell::new(None),
            typing_style: Default::default(),
            should_style_with_css: Default::default(),
            undo_stack: Default::default(),
            last_edit_command: RefCell::new(None),
            default_paragraph_separator: Cell::new(EditorParagraphSeparator::kIsDiv),
            mark: RefCell::new(None),
            mark_is_directional: Cell::new(false),
        }
    }
}
impl<S: Clone, T> EditorState<S, T> {
    pub fn TryExecCommandScope(&self) -> Option<EditorExecCommandScope> {
        if self.running_exec_command.get() {
            return None;
        }
        let previous = self.running_exec_command.replace(true);
        Some(EditorExecCommandScope {
            state: self.running_exec_command.clone(),
            previous,
        })
    }
    pub fn SetMarkSelection(&self, selection: Option<S>, directional: bool) {
        *self.mark.borrow_mut() = selection;
        self.mark_is_directional.set(directional);
    }
    pub fn Mark(&self) -> Option<S> {
        self.mark.borrow().clone()
    }
    pub fn MarkIsDirectional(&self) -> bool {
        self.mark_is_directional.get()
    }
    /// Editor's native notification leaves, source editor.cc:420-428.
    pub fn RespondToChangedContents(
        &self,
        context: &super::local_frame_selection::PageFrameSelection,
        anchor: Option<&layout::values::DOMSelection>,
    ) {
        context.HandleAXEditableTextContentChanged(anchor);
        // No SpellChecker is installed in this embedding.
        context.FrameClientDidChangeContents();
    }
    pub fn PreventRevealSelection(&self) -> bool {
        self.prevent_reveal_selection.get() != 0
    }
    pub fn IncreasePreventRevealSelection(&self) {
        self.prevent_reveal_selection
            .set(self.prevent_reveal_selection.get() + 1);
    }
    pub fn DecreasePreventRevealSelection(&self) {
        self.prevent_reveal_selection.set(
            self.prevent_reveal_selection
                .get()
                .checked_sub(1)
                .expect("balanced reveal selection scope"),
        );
    }

    /// Installed by the embedding, retained across Editor::Clear just like
    /// editor.h's KillRing owner. The host service itself owns global state.
    pub fn SetKillRing(&self, ring: Rc<dyn super::kill_ring::KillRingPlatform>) {
        *self.kill_ring.borrow_mut() = Some(ring);
    }
    pub fn GetKillRing(
        &self,
    ) -> Result<
        Rc<dyn super::kill_ring::KillRingPlatform>,
        super::kill_ring::RequiredKillRingPlatform,
    > {
        self.kill_ring
            .borrow()
            .clone()
            .ok_or(super::kill_ring::RequiredKillRingPlatform::HostNotInstalled)
    }
    /// Editor::AddToKillRing cc:705-713. PlainText is supplied by the canonical
    /// TextIterator over the original ephemeral range, after the source gate.
    pub(crate) fn AddToKillRing(
        &self,
        range: &super::editing_owners::ImeTypingSelection,
        context: &super::frame_editing::TypingHost<'_, '_>,
    ) -> Result<(), super::kill_ring::RequiredKillRingPlatform> {
        let ring = self.GetKillRing()?;
        if self.should_start_new_kill_ring_sequence.get() {
            ring.StartNewSequence()?;
        }
        debug_assert!(!context.NeedsLayoutTreeUpdate());
        let text = context.PlainText(range);
        ring.Append(&text)?;
        self.should_start_new_kill_ring_sequence.set(false);
        Ok(())
    }
    pub fn SetStartNewKillRingSequence(&self, flag: bool) {
        self.should_start_new_kill_ring_sequence.set(flag);
    }
    pub fn DefaultParagraphSeparator(&self) -> EditorParagraphSeparator {
        self.default_paragraph_separator.get()
    }
    pub fn SetDefaultParagraphSeparator(&self, value: EditorParagraphSeparator) {
        self.default_paragraph_separator.set(value)
    }
    pub fn TypingStyle(&self) -> Option<Rc<RefCell<T>>> {
        self.typing_style.first()?.borrow().clone()
    }
    pub fn SetTypingStyle(&self, value: Option<Rc<RefCell<T>>>) {
        if let Some(slot) = self.typing_style.first() {
            *slot.borrow_mut() = value;
        }
    }
    pub fn ClearTypingStyle(&self) {
        self.SetTypingStyle(None);
    }
    pub fn ShouldStyleWithCss(&self) -> bool {
        self.should_style_with_css.first().is_some_and(Cell::get)
    }
    pub fn SetShouldStyleWithCss(&self, value: bool) {
        if let Some(slot) = self.should_style_with_css.first() {
            slot.set(value);
        }
    }
    pub fn LastEditCommand(
        &self,
    ) -> Option<Rc<super::commands::composite_edit_command::CompositeEditCommand<S>>> {
        self.last_edit_command.borrow().clone()
    }
    pub fn SetLastEditCommand(
        &self,
        command: Option<Rc<super::commands::composite_edit_command::CompositeEditCommand<S>>>,
    ) {
        *self.last_edit_command.borrow_mut() = command;
    }
    pub fn GetUndoStack(&self) -> &super::commands::undo_stack::UndoStack<S> {
        &self.undo_stack
    }
    pub fn Clear(&self) {
        self.SetShouldStyleWithCss(false);
        self.default_paragraph_separator
            .set(EditorParagraphSeparator::kIsDiv);
        self.last_edit_command.borrow_mut().take();
        self.undo_stack.Clear();
    }
    /// composite_edit_command.cc:2501-2535, shared by full Editor and the
    /// call-scoped native editing ports over this exact retained state.
    pub fn RegisterAppliedEditCommand(
        &self,
        mark_root: &dyn Fn(&S),
        command: &Rc<super::commands::composite_edit_command::CompositeEditCommand<S>>,
        input_type: InputType,
        update_dom: bool,
    ) {
        let last = self.LastEditCommand();
        if last.as_ref().is_some_and(|last| Rc::ptr_eq(last, command)) {
            debug_assert!(command.IsTypingCommand());
            return;
        }
        if let Some(last) = last.filter(|last| {
            last.IsDragAndDropCommand()
                && matches!(
                    input_type,
                    InputType::kDeleteByDrag | InputType::kInsertFromDrop
                )
        }) {
            if last.GetUndoStep().is_none() {
                self.undo_stack
                    .RegisterUndoStep(mark_root, last.EnsureUndoStep());
            }
            let target = last.EnsureUndoStep();
            let step = command.EnsureUndoStep();
            target.SetEndingSelection(step.EndingSelection());
            if update_dom {
                target.SetEndingDomSelection(step.EndingDomSelection());
            }
            target.SetSelectionIsDirectional(step.SelectionIsDirectional());
            mark_root(&target.EndingSelection());
            last.AppendCommandToUndoStep(command.clone());
        } else {
            self.SetLastEditCommand(Some(command.clone()));
            self.undo_stack
                .RegisterUndoStep(mark_root, command.EnsureUndoStep());
        }
    }
}

/// Source document_exec_command.cc:126-135, AutoReset<bool>. The editing
/// transaction owner retains the flag here; no Browser/DOM mirror is needed.
pub struct EditorExecCommandScope {
    state: Rc<Cell<bool>>,
    previous: bool,
}
impl Drop for EditorExecCommandScope {
    fn drop(&mut self) {
        self.state.set(self.previous);
    }
}

/// TextEvent may supply the saved selection of a control other than the
/// currently focused one. Always check the caller's actual endpoints.
pub fn IsEditableSelection(
    dispatch: &dyn super::editing_event_dispatch::EditingEventDispatch,
    document: &super::editing_owners::InteractionDocument,
    selection: layout::values::DOMSelection,
    rich: bool,
) -> bool {
    let owner = document.borrow();
    let dom = owner.GetDocument();
    if let Some(control) = super::editing_position_context::EnclosingTextControlForSelectionForFocus(
        dom,
        Some(selection),
    ) {
        drop(owner);
        return !rich && dispatch.EditingOwners().CaretFor(document, control).is_some();
    }
    let facts = dom::persistent_document::DOMEditableFacts(dom);
    selection.anchor.node_id.is_some_and(|id| {
        if rich {
            dom_values::editable::IsRichlyEditable(&facts, id, Default::default())
        } else {
            dom_values::editable::IsEditable(&facts, id, Default::default())
        }
    })
}
