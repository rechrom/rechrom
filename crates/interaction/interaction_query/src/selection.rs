//! Selection facts borrowed for one frame query.
//! Chromium core/editing/frame_selection.h:155,166-182,380,
//! layout_selection.cc:287-337 and frame_caret.cc:216-279.
use layout::values::{DOMSelection, TextCaret};

pub enum CaretQuery {
    Insertion { focused: Option<dom::Element> },
    Drag(DOMSelection),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RevealExtentOption {
    #[default]
    kDoNotRevealExtent,
    kRevealExtent,
}

// Kept: damage calculation needs only the text owners and their logical order.
pub trait ISelectionTextQuery {
    /// Visit (node id, logical tree order) in fragment traversal order.
    /// Return false without visiting when paint input is not yet committed.
    /// An empty, committed tree returns true.
    fn VisitText(&self, visit: &mut dyn FnMut(u64, u64)) -> bool;
}

/// Point queries write value replies directly. Borrow larger input values
/// for this call only, keeping the common frame request small. Walks that
/// depend on intermediate results stay scoped to a single prepared layout.
pub enum SelectionQuery<'a> {
    HitPosition {
        node: dom::Node,
        source: super::HitPositionSource,
        locale: &'a text_break::word_break_iterator::TextBreakLocale,
        result: &'a mut Option<super::hit::HitTestPositionData>,
    },
    Caret {
        query: &'a CaretQuery,
        result: &'a mut Option<TextCaret>,
    },
    Visible {
        selection: Option<&'a DOMSelection>,
        result: &'a mut Option<DOMSelection>,
        /// Only selection commands need editability at a collapsed caret.
        editable_caret: Option<&'a mut bool>,
    },
    RootEditableElement {
        selection: Option<&'a DOMSelection>,
        result: &'a mut Option<u64>,
    },
    TextOverflowOwner {
        node: u64,
        result: &'a mut Option<usize>,
    },
    AbsoluteBounds {
        result: &'a mut Option<gfx::Rect>,
    },
    CaretBounds {
        selection: Option<&'a DOMSelection>,
        extent: RevealExtentOption,
        result: &'a mut Option<gfx::Rect>,
    },
    Text {
        read: &'a mut dyn FnMut(&dyn ISelectionTextQuery),
    },
    Positions {
        read: &'a mut dyn FnMut(&dyn super::IEditingPositionQuery),
    },
    CommandPositions {
        read: &'a mut dyn FnMut(&dyn super::commands::ISelectionCommandQuery),
        status: &'a mut Result<(), super::commands::CommandQueryError>,
    },
}
