//! Source: core/layout/svg/layout_svg_container.cc:227-277 and
//! SVGContentContainer::HitTest. All child identities remain native owners.
//! The clip-content branch (NodeAtPointForSvgClipContent) runs on the
//! resident clip owners in resident/svg_clip.rs.
use super::transformed_hit_test_location::TransformedHitTestLocation;
use crate::core::layout::hit_test_location::HitTestLocation;
use foundation::{blink_geometry::transforms::affine_transform::AffineTransform, gfx::RectF};

/// The general container branch delegates children to the same native cursor
/// and original request. ForeignObject children retain their source layer port.
// TODO(I2): one resident impl in this crate; the core hit-test algorithm is generic over
// the resident projection. Making it concrete rewrites core/ over the layout::views types
// and needs a build to verify.
pub trait SVGContainer {
    fn LocalToSVGParentTransform(&self) -> AffineTransform;
    fn HasClipPath(&self) -> bool;
    fn ClipPathHitTest(&self, local: &HitTestLocation) -> bool;
    fn ChildPaintBlockedByDisplayLock(&self) -> bool;
    fn PointerEventsBoundingBox(&self) -> bool;
    fn ObjectBoundingBox(&self) -> RectF;
    fn HitTestChildren<'r>(
        &self,
        result: &mut super::super::hit_test_result::HitTestResult<'r, ()>,
        location: &HitTestLocation,
        phase: super::super::hit_test_phase::HitTestPhase,
    ) -> bool;
    fn IsObjectBoundingBoxValid(&self) -> bool;
    fn FilteredDecoratedBoundingBox(&self) -> RectF;
    fn Node(&self) -> Option<super::super::hit_test_result::HitTestNode>;
}
pub fn NodeAtPoint<'r>(
    container: &dyn SVGContainer,
    result: &mut super::super::hit_test_result::HitTestResult<'r, ()>,
    location: &HitTestLocation,
    phase: super::super::hit_test_phase::HitTestPhase,
) -> bool {
    let local = TransformedHitTestLocation::new(location, &container.LocalToSVGParentTransform());
    if !local.IsValid() {
        return false;
    }
    let local = local.Location();
    if container.HasClipPath() && !container.ClipPathHitTest(local) {
        return false;
    }
    if !container.ChildPaintBlockedByDisplayLock()
        && container.HitTestChildren(result, local, phase)
    {
        return true;
    }
    if !container.IsObjectBoundingBoxValid() {
        return false;
    }
    let visual = result.GetHitTestRequest().IsHitTestVisualOverflow();
    let bounds = if visual {
        container.FilteredDecoratedBoundingBox()
    } else {
        container.ObjectBoundingBox()
    };
    if (visual || container.PointerEventsBoundingBox()) && local.Intersects(&bounds) {
        if result.InnerNode().is_none() {
            result.SetNodeAndPosition(
                container.Node(),
                foundation::PhysicalOffset::FromPointFRound(&local.TransformedPoint()),
            );
        }
        return result.AddNodeToListBasedTestResult(
            container.Node(),
            local,
            &foundation::PhysicalRect::default(),
        ) == super::super::hit_test_request::ListBasedHitTestBehavior::kStopHitTesting;
    }
    false
}
