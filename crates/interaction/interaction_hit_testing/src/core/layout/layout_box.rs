//! Native LayoutBox hit-test bounds.
//! Source: core/layout/layout_box.cc:1988-1997.

#![allow(non_snake_case)]
// LayoutBox::HitTestOverflowControl (layout_box.cc:1999-2026) runs on the
// resident box in query_services / native_dispatch.
use super::{hit_test_location::HitTestLocation, hit_test_result::HitTestResult};
use foundation::PhysicalOffset;

// Source: layout_box.cc:1988-1997. LayoutBox rejects non-intersecting content
// before entering LayoutObject\'s normal foreground-to-background phase order.
pub fn HitTestAllPhases<'r>(
    source: &dyn super::native_hit_test::NativeLayoutHitTestSource<'r>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
) -> super::native_hit_test::NativeHitTestResult {
    if !source.MayIntersect(result, location, offset) {
        return Ok(false);
    }
    super::layout_object::HitTestAllPhases(source, result, location, offset)
}
