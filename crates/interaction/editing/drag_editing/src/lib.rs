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
    drag_caret::DragCaret,
    serializers::{markup_import::MarkupSource, selection_markup::CreateFragmentFromText},
};
use interaction_event_dispatch::core::{
    clipboard::data_transfer::DataTransfer, events::input_event::InputType,
};
use std::rc::Rc;

pub use interaction_editing_core::core::editing::serializers::selection_markup::RetainedFragment as DragFragment;

/// DragController tries one representation at a time. Text and HTML borrow
/// the transfer's UTF-16 storage. The new anchor takes ownership of the URL.
pub enum DropContent<'a> {
    Html { markup: &'a [u16], base_url: &'a str },
    Link { url: String, label: &'a [u16] },
    Text { text: &'a [u16], caret: &'a DragCaret },
}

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
    pub fragment: &'a DragFragment,
    pub smart: bool,
    pub plain: bool,
    pub transfer: Rc<DataTransfer>,
}

// Kept: a replacement editor owns both halves of a move and their shared
// undo group, independently of DOM drag delivery or keyboard commands.
pub trait IDragEditEngine: 'static {
    /// Construct in the drop document before starting the undo group.
    /// Returning None lets DragController try the next representation.
    fn CreateFragment(
        &self,
        ctx: &DragEditContext<'_>,
        content: DropContent<'_>,
    ) -> Result<Option<DragFragment>, &'static str>;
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
    // DragController::DocumentFragmentFromDragData (drag_controller.cc:175-218).
    fn CreateFragment(
        &self,
        ctx: &DragEditContext<'_>,
        content: DropContent<'_>,
    ) -> Result<Option<DragFragment>, &'static str> {
        match content {
            DropContent::Html { markup, base_url } => {
                let target = ctx.frame.KeyboardTargets().DocumentOwner();
                ctx.frame
                    .ImportMarkup(
                        &target,
                        markup,
                        MarkupSource::Sanitized {
                            host: ctx.FrameSelection().MarkupSanitizationHost().as_ref(),
                            offsets: 0..markup.len(),
                            base_url,
                        },
                    )
                    .map_err(|_| "DragData HTML sanitization")
            }
            DropContent::Link { url, label } => {
                let document = ctx.Document();
                let mut owner = document.borrow_mut();
                let d = owner.GetDocumentMut();
                let identity = d.RootHandle().Identity();
                let root = d.CreateDocumentFragment();
                let anchor = d.CreateElement(
                    dom::DOMNamespace::kHTML,
                    "a".into(),
                    vec![dom::persistent_document::DOMAttribute {
                        local_name: "href".into(),
                        value: url,
                        ..Default::default()
                    }],
                );
                let text = d.CreateTextUTF16(label);
                d.AppendChild(anchor, text);
                d.AppendChild(root, anchor);
                Ok(Some(DragFragment {
                    root: d.Node(root).Id(),
                    document: document.clone(),
                    identity,
                }))
            }
            DropContent::Text { text, caret } => {
                let selection = caret.Selection().ok_or("DragCaret disconnected selection")?;
                let context = ctx.frame
                    .TextFragmentContext(selection)
                    .ok_or("DragData text fragment context")?;
                CreateFragmentFromText(
                    ctx.Document(),
                    &ctx.frame.EditorCommandMutationEmitter(),
                    &context,
                    text,
                )
                .map(Some)
                .map_err(|_| "DragData text fragment")
            }
        }
    }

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
