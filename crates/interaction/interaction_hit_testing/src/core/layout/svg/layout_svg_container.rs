//! Source: core/layout/svg/layout_svg_container.cc:227-277 and
//! SVGContentContainer::HitTest. All child identities remain native owners.
//! The clip-content branch (NodeAtPointForSvgClipContent) runs on the
//! resident clip owners in resident/svg_clip.rs.
use super::transformed_hit_test_location::TransformedHitTestLocation;
use crate::core::layout::hit_test_location::HitTestLocation;
// The general container branch delegates children to the same native cursor
// and original request (ResidentSvgSource, the resident LayoutSVGContainer).
// ForeignObject children retain their source layer port.
use crate::resident::svg_dispatch::ResidentSvgSource;

pub fn NodeAtPoint<'r>(
    container: &ResidentSvgSource<'_>,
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
