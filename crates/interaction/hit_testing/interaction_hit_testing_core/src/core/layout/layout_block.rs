//! Chromium LayoutBlock hit-test execution.
//! Source: third_party/blink/renderer/core/layout/layout_block.cc:378-403.
use super::{
    hit_test_location::HitTestLocation, hit_test_phase::HitTestPhase,
    hit_test_result::HitTestResult, native_hit_test::ResidentNativeHitTestSource,
};
use foundation::PhysicalOffset;

use crate::resident::traversal::FragmentEntry;
use crate::resident::ResidentFragment;

pub fn NodeAtPoint<'r>(
    source: &ResidentNativeHitTestSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> bool {
    source.Fragment().is_some_and(|fragment| {
        NodeAtPointInBlockFragment(fragment, result, location, offset, phase)
    })
}

/// LayoutSVGText enters the same LayoutBlock path with a transformed
/// location. Check the block bounds in that space before entering the
/// painter. Virtual redispatch here would transform the location twice.
pub(super) fn NodeAtPointInBlockFragment(
    fragment: &ResidentFragment<'_>,
    result: &mut HitTestResult<'_, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> bool {
    fragment.MayIntersect(result, location, offset)
        && fragment.HitTest(FragmentEntry::Block, result, location, offset, phase)
}
