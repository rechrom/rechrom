//! Requests and read access for detached fragments and the borrowed markup view.
use crate::core::editing::{
    editing_event_dispatch::EditingEventDispatch, editing_owners::InteractionDocument,
    serializers::{markup_import::FragmentSource, serialization::TextFragmentContext},
};
use dom::persistent_document::PersistentDocument;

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
        self.CreateFragment(self.Document(), FragmentSource::Text { context: &context, text })
            .map_err(|_| "CreateFragmentFromText")?
            .ok_or("CreateFragmentFromText")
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
/// The arena-qualified handle survives event delivery without retaining or
/// granting write access to a document. Resolve it against the current owner.
#[derive(Clone, Copy)]
pub struct RetainedFragment {
    pub root: dom::Node,
}
impl RetainedFragment {
    pub fn IsCurrent(&self, target: &InteractionDocument) -> bool {
        let owner = target.borrow();
        let document = owner.GetDocument();
        document.IsActive() && self.root.Index(document).is_some_and(|node| {
            document.Node(node).Type() == dom::DOMNodeType::kDocumentFragment
        })
    }
}
pub fn FragmentTextContentWithBreaks(
    target: &InteractionDocument,
    fragment: &RetainedFragment,
) -> Vec<u16> {
    let owner = target.borrow();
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
    if let Some(root) = fragment.root.Index(document) {
        append(document, root, &mut text);
    }
    text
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
