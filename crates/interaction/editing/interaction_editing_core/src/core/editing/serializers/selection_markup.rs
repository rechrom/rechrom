//! Detached text and element fragments, plus the borrowed markup view.
use crate::core::editing::commands::editing_document::{
    EditingDOMMutationEmitter as InteractionDOMMutationEmitter,
    EditingDocumentOwner as InteractionDocument,
};
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use dom::persistent_document::{DOMAttribute, DOMNamespace, PersistentDocument};
use crate::core::editing::serializers::serialization::{
    self, TextFragmentContext,
};

// Building a fragment is an editing operation over borrowed frame services.
// Keep it out of the dispatch vtable used by frames without an editor.
impl dyn EditingEventDispatch + '_ {
    /// CreateFragmentFromText(frame.GetEditor().SelectedRange(), text)
    /// (clipboard_commands.cc:547-553; also transpose and TypingCommand
    /// fragment insertion) over the frame's FrameSelection, Editor and
    /// Document.
    pub fn CreatePasteTextFragment(&self, text: &[u16]) -> Result<RetainedFragment, &'static str> {
        let frame = self.FrameSelection();
        frame.PrepareEditing();
        let selection = frame.Current().ok_or("ClipboardCommands selected range")?;
        let context = self.TextFragmentContext(selection).ok_or("CreateFragmentFromText context")?;
        CreateFragmentFromText(
            self.Document(),
            &self.EditorCommandMutationEmitter(),
            &context,
            text,
        )
        .map_err(|_| "CreateFragmentFromText")
    }
    /// ClipboardCommands supplies the editor selection. DragController
    /// supplies the drop caret instead (drag_controller.cc:175-218).
    pub fn TextFragmentContext(
        &self,
        selection: layout::values::DOMSelection,
    ) -> Option<TextFragmentContext<u64>> {
        let frame = self.FrameSelection();
        frame.SelectionView().WithEditingPositions(frame.DocumentOwner(), |positions| {
            let separator = self.EditingOwners().ime_typing.editor.DefaultParagraphSeparator();
            positions.FragmentFromTextContext(selection, separator)
        })?
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentError {
    InvalidSelection,
    InvalidOffsets,
    ParseFailed,
    DocumentChanged,
    RequiresStyleSanitization,
    UnsupportedResource,
}
#[derive(Clone)]
pub struct RetainedFragment {
    pub root: u64,
    pub document: InteractionDocument,
    pub identity: u128,
}
impl RetainedFragment {
    pub fn IsCurrent(&self) -> bool {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.IsActive()
            && document.RootHandle().Identity() == self.identity
            && document.FindNodeById(self.root).is_some()
    }
}
/// InsertCommands::ExecuteInsertElement allocates an actual detached native
/// element; attribute strings never pass through the HTML parser.
pub fn CreateFragmentFromElement(
    document: &InteractionDocument,
    tag: &str,
    attribute: &str,
    value: &str,
) -> Result<RetainedFragment, FragmentError> {
    let mut owner = document.borrow_mut();
    let native = owner.GetDocumentMut();
    if !native.IsActive() {
        return Err(FragmentError::DocumentChanged);
    }
    let identity = native.RootHandle().Identity();
    let root = native.CreateDocumentFragment();
    let element = native.CreateElement(DOMNamespace::kHTML, tag.into(), Vec::new());
    if !value.is_empty() {
        native.SetAttribute(
            element,
            DOMAttribute {
                local_name: attribute.into(),
                value: value.into(),
                ..Default::default()
            },
        );
    }
    native.AppendChild(root, element);
    Ok(RetainedFragment {
        root: native.Node(root).Id(),
        document: document.clone(),
        identity,
    })
}
pub fn FragmentTextContentWithBreaks(fragment: &RetainedFragment) -> Vec<u16> {
    let owner = fragment.document.borrow();
    let document = owner.GetDocument();
    fn append(document: &PersistentDocument, index: usize, text: &mut Vec<u16>) {
        let node = document.Node(index);
        if node.Type() == dom::DOMNodeType::kText {
            text.extend_from_slice(&document.CharacterDataUTF16(index));
        } else if node.IsHTMLElement("br") {
            text.push(10);
        } else {
            for child in node.Children() {
                append(document, *child, text);
            }
        }
    }
    let mut text = Vec::new();
    if let Some(root) = document.FindNodeById(fragment.root) {
        append(document, root, &mut text);
    }
    text
}
/// The caller borrows the frame positions after
/// lifecycle preparation. Detached fragment construction does not execute script
/// or enter undo history; ReplaceSelection inserts its existing nodes through
/// CompositeEditCommand and the synchronous mutation emitter.
pub fn CreateFragmentFromText(
    document: &InteractionDocument,
    _emit: &InteractionDOMMutationEmitter,
    context: &TextFragmentContext<u64>,
    text: &[u16],
) -> Result<RetainedFragment, FragmentError> {
    let mut owner = document.borrow_mut();
    let native = owner.GetDocumentMut();
    if !native.IsActive() {
        return Err(FragmentError::DocumentChanged);
    }
    let identity = native.RootHandle().Identity();
    let context = TextFragmentContext {
        richly_editable: context.richly_editable,
        preserve_newlines: context.preserve_newlines,
        default_paragraph_separator: context.default_paragraph_separator,
        enclosing_block_to_clone: match context.enclosing_block_to_clone {
            Some(node) => Some(
                native
                    .FindNodeById(node)
                    .ok_or(FragmentError::InvalidSelection)?,
            ),
            None => None,
        },
    };
    let root =
        serialization::CreateFragmentFromText(native, &context, text);
    Ok(RetainedFragment {
        root: native.Node(root).Id(),
        document: document.clone(),
        identity,
    })
}
/// A call-scoped Style engine leaf. The retained result shares the compiled
/// declaration owner; Interaction neither reparses style text nor owns a resolver.
// Kept: FrameSelection::SelectedHtmlForClipboard borrows the document’s editing style through browser::markup_sanitization::MarkupStyles.
pub trait MarkupStyleQueries {
    fn Query(
        &self,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError>;
}

/// A synchronous walk over one live or staging document. The host holds the
/// layout lease and the style query for the duration of the walk. Only the
/// completed UTF-16 markup leaves the borrow.
pub type MarkupWriter<'a, E> = dyn Fn(
    &dom::Document,
    layout::result::LayoutOutput<'_>,
    &dyn MarkupStyleQueries,
) -> Result<Vec<u16>, E> + 'a;
