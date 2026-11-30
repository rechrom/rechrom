//! Compatibility module path; the source core/page owner is in hit testing.
pub use interaction_hit_testing::core::layout::hit_test_result::NodeRef;
pub use interaction_hit_testing::core::page::touch_adjustment::*;

/// The Node virtuals touch adjustment's candidate filters read
/// (touch_adjustment.cc NodeRespondsToTapGesture / node_util): listener
/// interest on the frame Document, focusability from its focus owner and the
/// style flag; geometry and adjustment policy stay in touch adjustment.
pub trait PointerAdjustmentDOMFacts {
    fn WillRespondToMouseClickEvents(&self, node: u64) -> bool;
    fn WillRespondToMouseMoveEvents(&self, node: u64) -> bool;
    fn IsMouseFocusable(&self, node: u64) -> bool;
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool;
}
