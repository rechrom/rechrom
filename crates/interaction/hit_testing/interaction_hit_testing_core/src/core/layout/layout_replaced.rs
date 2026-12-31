//! Chromium LayoutReplaced hit-test execution.
//! Source: third_party/blink/renderer/core/layout/layout_replaced.cc:129-237;
//! third_party/blink/renderer/core/layout/layout_replaced.h:139-146.
use super::{
    hit_test_location::HitTestLocation, hit_test_phase::HitTestPhase,
    hit_test_result::HitTestResult,
    native_hit_test::{NativeHitTestResult, ResidentNativeHitTestSource},
};
use foundation::{PhysicalOffset, PhysicalRect};

use super::hit_test_request::ListBasedHitTestBehavior;

pub fn NodeAtPoint<'r>(
    source: &ResidentNativeHitTestSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> NativeHitTestResult {
    if !source.MayIntersect(result, location, offset) {
        return Ok(false);
    }
    if phase == HitTestPhase::kForeground
        && !source.HasSelfPaintingLayer()
        && source.HitTestOverflowControl(result, location, offset)
    {
        return Ok(true);
    }
    let border_shape_rect = || {
        let mut border = source.BorderBoxRect();
        border.Move(&offset);
        source.ExpandBorderShapeRectForOverflowClipMargin(&mut border);
        border
    };
    // The request never has a stop node (hit_test_request.rs).
    let mut skip = source.ChildPaintBlockedByDisplayLock();
    if !skip && source.ShouldClipOverflowAlongEitherAxis() {
        if !source.HasSelfPaintingLayer() {
            let mut clip = source.OverflowClipRect();
            clip.Move(&offset);
            if !location.Intersects(&clip) {
                skip = true;
            }
        }
        if !skip && source.HasBorderShape() {
            skip =
                !location.IntersectsPath(source.BorderShapeOuterPath(border_shape_rect()).as_ref());
        } else if !skip && source.HasBorderRadius() {
            skip = !location.IntersectsContouredRect(
                source
                    .PixelSnappedBorder(PhysicalRect::new(offset, source.StitchedSize()), true)
                    .as_ref(),
            );
        }
    }
    if !skip && source.HitTestChildren(result, location, offset, phase)? {
        return Ok(true);
    }
    if !result.GetHitTestRequest().IsHitTestVisualOverflow() {
        if source.HasBorderShape() {
            if !location.IntersectsPath(source.BorderShapeOuterPath(border_shape_rect()).as_ref()) {
                return Ok(false);
            }
        } else if source.HasBorderRadius() {
            let mut border = source.BorderBoxRect();
            border.Move(&offset);
            if !location.IntersectsContouredRect(source.PixelSnappedBorder(border, false).as_ref())
            {
                return Ok(false);
            }
        }
    }
    // Source layout_replaced.h:139-146 extends the LayoutBox foreground
    // phase for elements which respect CSS overflow.
    if source.IsInSelfHitTestingPhase(phase)
        && source.VisibleToHitTestRequest(result.GetHitTestRequest())
    {
        let mut bounds = if result.GetHitTestRequest().IsHitTestVisualOverflow() {
            source.VisualOverflowRectIncludingFilters()
        } else {
            source.BorderBoxRect()
        };
        bounds.Move(&offset);
        if location.Intersects(&bounds) {
            let node = source.NodeForHitTest();
            if result.InnerNode().is_none() {
                result.SetNodeAndPosition(node.clone(), *location.Point() - offset);
            }
            if result.AddNodeToListBasedTestResult(node, location, &bounds)
                == ListBasedHitTestBehavior::kStopHitTesting
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
