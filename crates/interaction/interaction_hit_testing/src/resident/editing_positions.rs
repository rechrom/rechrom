//! The LocalFrame editing owner a hit node reaches through
//! Node::GetDocument().GetFrame(): LayoutObject::PositionForPoint, the caret
//! position helpers of hit_test_result.cc:203-280, FrameSelection::Contains
//! (hit_test_result.cc:387-394) and the frame queries EventHandler's cursor
//! selection makes (event_handler.cc:573-854). Rechrom's editing owners live
//! outside interaction_hit_testing until EditingUnit owns them (C5b); each
//! call borrows the frame's current LayoutOutput and returns only the DOM
//! position value, so nodes retain no Layout loan.
use crate::core::layout::hit_test_result::{CaretPositionQuery, HitTestPositionData};
use ::layout::values::Node;
use foundation::{Persistent, PhysicalOffset};

// Kept: embedder service; the Page (browser) owns the frame view geometry.
pub trait ResidentEditingPositionQueries {
    /// LocalFrameView::VisibleContentRect(kExcludeScrollbars).
    fn VisibleContentRectExcludingScrollbars(&self) -> foundation::gfx::RectF;
    /// FrameSelection::Contains.
    fn SelectionContains(&self, point: &PhysicalOffset) -> bool;
    /// FrameSelection::ComputeVisibleSelectionInDOMTree().IsNone().
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool;
    /// Document::UpdateStyleAndLayout(DocumentUpdateReason::kCursor).
    fn UpdateCursorStyleAndLayout(&self);
    /// Node::CanStartSelection's locked-ancestor style-tree update.
    fn UpdateSelectionStyleTree(&self, node: u64);
    fn ContentLocalToRootAncestorPoint(
        &self,
        point: foundation::gfx::PointF,
    ) -> foundation::gfx::PointF;
    fn MapContentRectToRootAncestorSpace(
        &self,
        rect: foundation::gfx::RectF,
    ) -> foundation::gfx::RectF;
    /// Resolve another live DOM/native association (for example area→image)
    /// through Layout's existing attachment index, without keeping its loan.
    fn NodeOwner(&self, node: u64) -> Option<Persistent<Node>>;
    fn PositionForPoint(
        &self,
        node: &Persistent<Node>,
        point: &PhysicalOffset,
    ) -> Option<HitTestPositionData>;
    fn CaretPosition(&self, node: u64, query: CaretPositionQuery) -> Option<HitTestPositionData>;
}
