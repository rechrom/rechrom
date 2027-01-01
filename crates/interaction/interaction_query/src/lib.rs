//! Synchronous read contracts shared by frame hosts and Interaction children.
//! The provider scopes each selection read to the original document. No view,
//! layout cursor or owner crosses the boundary.
#![allow(non_snake_case, non_camel_case_types)]

pub mod commands;
pub mod deletion;
pub mod flat_tree;
pub mod focus;
pub mod hit;
pub use focus::{FocusNavigationNode, FocusQuery, ReadingFlowItem};
pub use hit::HitPositionSource;
pub mod markers;
pub mod movement;
pub use flat_tree::IFlatTreeQuery;
pub mod position;
pub mod positions;
pub mod structural;
pub use positions::{IContextMenuQuery, IEditingPositionQuery, ITextRangeQuery};
mod selection;
pub use selection::{CaretQuery, ISelectionTextQuery, RevealExtentOption, SelectionQuery};

/// Identity of one LocalFrame: the Page frame tree's frame token.
pub type InteractionFrameId = u64;

/// One synchronous request to the frame's document and layout owners.
/// Initialize replies to false or None. An absent provider, stale document
/// or busy owner leaves the reply untouched and never calls the visitor.
/// Prepare lifecycle before dispatch and release all reads before mutation.
/// Chromium frame_selection.cc:253-465,1390-1442, focus_controller.cc:369-928.
pub enum QueryRequest<'a> {
    ActiveDocument {
        result: &'a mut Option<dom::Node>,
    },
    IsPageFocused {
        document: dom::Node,
        result: &'a mut bool,
    },
    HasLayoutView {
        document: dom::Node,
        result: &'a mut bool,
    },
    HasLayoutObject {
        document: dom::Node,
        node: u64,
        result: &'a mut bool,
    },
    /// Return focus facts by ID without refreshing layout or opening Paint.
    Focus {
        document: dom::Node,
        query: FocusQuery<'a>,
    },
    /// Read selection geometry or perform a scoped walk under one lease.
    Selection {
        document: dom::Node,
        query: SelectionQuery<'a>,
    },
}

// Kept: the binding supplies the frame ID, just as it does for FrameMutation.
pub trait IFrameQueryProvider {
    fn Query(&self, frame: InteractionFrameId, request: QueryRequest<'_>);
}
