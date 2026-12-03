//! Compatibility module path; the source core/page owner is in hit testing.

pub use interaction_hit_testing::core::page::touch_adjustment::*;

/// The Node virtuals touch adjustment's candidate filters read
/// (touch_adjustment.cc NodeRespondsToTapGesture / node_util): listener
/// interest on the frame Document, focusability from its focus owner and the
/// style flag; geometry and adjustment policy stay in touch adjustment.
// TODO(I3): one impl (FramePointerFrame). Folding replaces `&dyn
// PointerAdjustmentDOMFacts` with `&FramePointerFrame<'d, 'scope>` through
// LocalFrameView::BestTouchAdjustment, the embedder's PagePointerGeometry
// (two browser impls: local_frame_input.rs, pointer_geometry.rs) and the
// facade's pointer_hit_test.rs, whose retained `facts: &'a dyn ...` field
// then needs the frame's invariant 'scope lifetime threaded through its
// structs; that needs the compiler and the hit_testing unit's owner.
pub trait PointerAdjustmentDOMFacts {
    fn WillRespondToMouseClickEvents(&self, node: u64) -> bool;
    fn WillRespondToMouseMoveEvents(&self, node: u64) -> bool;
    fn IsMouseFocusable(&self, node: u64) -> bool;
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool;
}
