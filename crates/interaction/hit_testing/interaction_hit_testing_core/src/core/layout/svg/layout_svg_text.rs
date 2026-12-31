//! Source: core/layout/svg/layout_svg_text.cc:355-369, forwarding into the
//! existing LayoutSVGBlock physical fragment NodeAtPoint production path.
use super::transformed_hit_test_location::TransformedHitTestLocation;
use crate::core::layout::{
    hit_test_location::HitTestLocation,
    hit_test_phase::HitTestPhase,
    hit_test_request::HitTestRequest,
    hit_test_result::{HitTestResult, HitTestResultRequest},
    layout_block::NodeAtPointInBlockFragment,
};
// The resident LayoutSVGText, whose PhysicalFragments are its first resident
// physical fragment (LayoutSVGBlock).
use crate::resident::svg_dispatch::ResidentSvgSource;

pub fn NodeAtPointForSvgClipContent(
    text: &ResidentSvgSource<'_>,
    location: &HitTestLocation,
) -> bool {
    let local = TransformedHitTestLocation::new(location, &text.LocalToSVGParentTransform());
    if !local.IsValid() {
        return false;
    }
    let local = local.Location();
    if text.HasClipPath() && !text.ClipPathHitTest(local) {
        return false;
    }
    let request: HitTestResultRequest<'_, ()> =
        HitTestRequest::new(HitTestResultRequest::<()>::kSVGClipContent, None);
    let mut result = HitTestResult::<()>::new(&request, local);
    text.PhysicalFragments().any(|fragment| {
        NodeAtPointInBlockFragment(
            fragment,
            &mut result,
            local,
            Default::default(),
            HitTestPhase::kForeground,
        )
    })
}

/// Preserve the caller's request and result for the general SVGText branch.
pub fn NodeAtPoint<'r>(
    text: &ResidentSvgSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    phase: HitTestPhase,
) -> bool {
    let local = TransformedHitTestLocation::new(location, &text.LocalToSVGParentTransform());
    if !local.IsValid() {
        return false;
    }
    let local = local.Location();
    if text.HasClipPath() && !text.ClipPathHitTest(local) {
        return false;
    }
    text.PhysicalFragments().any(|fragment| {
        NodeAtPointInBlockFragment(fragment, result, local, Default::default(), phase)
    })
}
