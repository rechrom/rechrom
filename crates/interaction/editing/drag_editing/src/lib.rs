//! Editor's drag command group and selection mutations.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! editor.cc:321-412,444-450 and drag_controller.cc:668-756.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::{
    commands::{
        composite_edit_command::{CompositeCommandKind, CompositeEditCommand},
        replace_selection_command::ReplaceSelectionOptions,
    },
    editing_event_dispatch::EditingEventDispatch,
    editing_owners::{ImeTypingSelection, InteractionDocument},
    frame_editing::ReplaceSelectionWithFragment,
    local_frame_selection::PageFrameSelection,
    serializers::selection_markup::RetainedFragment,
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer, events::input_event::InputType,
};
use std::rc::Rc;

/// The frame is borrowed for a single call, including a nested drop.
pub struct DragEditContext<'a> {
    frame: &'a dyn EditingEventDispatch,
}

impl<'a> DragEditContext<'a> {
    pub fn new(frame: &'a dyn EditingEventDispatch) -> Self {
        Self { frame }
    }

    pub fn Document(&self) -> &InteractionDocument {
        self.frame.Document()
    }

    pub fn FrameSelection(&self) -> &PageFrameSelection {
        self.frame.FrameSelection()
    }
}

/// The fragment stays with DragController. The input event can retain
/// the same readable transfer that was supplied to beforeinput.
pub struct DropInsertion<'a> {
    pub fragment: &'a RetainedFragment,
    pub smart: bool,
    pub plain: bool,
    pub transfer: Rc<DataTransfer>,
}

// Kept: a replacement editor owns both halves of a move and their shared
// undo group, independently of DOM drag delivery or keyboard commands.
pub trait IDragEditEngine: 'static {
    fn Begin(&self, ctx: &DragEditContext<'_>);
    fn Delete(&self, ctx: &DragEditContext<'_>, smart: bool) -> Result<(), &'static str>;
    fn Replace(
        &self,
        ctx: &DragEditContext<'_>,
        insertion: DropInsertion<'_>,
    ) -> Result<(), &'static str>;
}

pub struct DragEditEngine;

impl IDragEditEngine for DragEditEngine {
    fn Begin(&self, ctx: &DragEditContext<'_>) {
        let Some(selection) = ctx.FrameSelection().Current() else {
            return;
        };
        let selection = ImeTypingSelection(selection);
        let group = CompositeEditCommand::new(selection.clone(), selection);
        group.SetCommandKind(CompositeCommandKind::DragAndDrop);
        ctx.frame
            .EditingOwners()
            .ime_typing
            .editor
            .SetLastEditCommand(Some(group));
    }

    fn Delete(&self, ctx: &DragEditContext<'_>, smart: bool) -> Result<(), &'static str> {
        ctx.frame
            .DeleteSelectionWithInputType(smart, InputType::kDeleteByDrag)
    }

    fn Replace(
        &self,
        ctx: &DragEditContext<'_>,
        insertion: DropInsertion<'_>,
    ) -> Result<(), &'static str> {
        ReplaceSelectionWithFragment(
            ctx.frame,
            insertion.fragment,
            ReplaceSelectionOptions {
                select_replacement: true,
                prevent_nesting: true,
                smart_replace: insertion.smart,
                match_style: insertion.plain,
                ..Default::default()
            },
            InputType::kInsertFromDrop,
            Some(insertion.transfer),
        )
        .map(|_| ())
        .map_err(|_| "ReplaceSelectionCommand aborted")
    }
}
