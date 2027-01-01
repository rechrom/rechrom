//! Read-only facts from an attached frame. No lifecycle update, dispatch,
//! mutable owner or layout tree crosses the query boundary.
use super::InteractionFrameId;
use layout::values::{DOMSelection, TextCaret};

/// FrameCaret and DragCaret share the same document and layout lease.
pub enum CaretQuery {
    Insertion { focused: Option<dom::Element> },
    Drag(DOMSelection),
}

// Kept: the injected frame host supplies live answers from its selected
// Document and Layout engines. A headless host may omit this provider.
pub trait IFrameQueryProvider {
    fn IsPageFocused(&self, frame: InteractionFrameId) -> bool;
    fn ActiveDocument(&self, frame: InteractionFrameId) -> Option<dom::Node>;
    fn HasLayoutView(&self, frame: InteractionFrameId) -> bool;
    fn HasLayoutObject(&self, frame: InteractionFrameId, node: u64) -> bool;
    fn TextOverflowOwner(&self, frame: InteractionFrameId, node: u64) -> Option<usize>;
    fn Caret(
        &self,
        frame: InteractionFrameId,
        document: dom::Node,
        query: CaretQuery,
    ) -> Option<TextCaret>;
}
