//! DOM selection commands borrow one prepared tree and the page's text
//! settings. No cursor or reference to the document survives the callback.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/editing/commands/editor_command.cc:325-342,382-396,911-1037.
use super::{flat_tree::TextGranularity, positions::IDOMPositionQuery};
use dom::DOMStaticRange;
use layout::values::{DOMSelection, EditingPosition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandQueryError {
    MissingTextSettings,
    MissingLayout,
}

// Kept: the command chooses how far to walk. The current visible position,
// affinity and editing-boundary checks stay in the provider.
pub trait IVisibleCaretQuery {
    fn Position(&self) -> Option<EditingPosition>;
    fn IsEndOfParagraph(&self) -> bool;
    fn ParagraphStart(&self) -> Option<EditingPosition>;
    fn Next(&mut self);
    fn Previous(&mut self);
    fn RangeTo(&self, end: EditingPosition) -> Option<DOMStaticRange>;
}

// Kept: these reads use DOM order, including for shadow-boundary adjustment.
pub trait ISelectionCommandQuery: IDOMPositionQuery {
    /// Normalize in DOM order after any requested granularity expansion.
    fn NormalizedRange(
        &self,
        selection: DOMSelection,
        expand: Option<TextGranularity>,
    ) -> Option<DOMSelection>;

    /// Call once for a visible collapsed selection. Skip ranges and empty selections.
    fn WithVisibleCaret(
        &self,
        selection: DOMSelection,
        read: &mut dyn FnMut(&mut dyn IVisibleCaretQuery),
    );

    /// Return the rendered UTF-16 length, or None if it exceeds the buffer.
    fn CopyRenderedText(&self, range: DOMStaticRange, output: &mut [u16]) -> Option<usize>;
}
