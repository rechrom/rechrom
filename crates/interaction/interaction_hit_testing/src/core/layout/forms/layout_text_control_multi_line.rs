//! Chromium text-control hit testing.
//! Source: third_party/blink/renderer/core/layout/forms/layout_text_control_multi_line.cc:31-53.
use super::super::{
    hit_test_location::HitTestLocation, hit_test_phase::HitTestPhase,
    hit_test_result::HitTestResult,
};
use super::super::native_hit_test::ResidentNativeHitTestSource;
use super::layout_text_control::{HitInnerEditorElement, SameNode};
use foundation::PhysicalOffset;

pub fn NodeAtPoint<'r>(
    source: &ResidentNativeHitTestSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
    phase: HitTestPhase,
) -> bool {
    let stop = source.BlockNodeAtPoint(result, location, offset, phase);
    let inner = result.InnerNode().and_then(|node| result.HitFor(*node));
    // Source cc:40-42's stop-node return is absent: the request never has a
    // stop node (hit_test_request.rs).
    let node = inner.as_ref();
    let editor = source.InnerEditorNode();
    if SameNode(node, source.ControlNode().as_ref()) || SameNode(node, Some(&editor)) {
        HitInnerEditorElement(source, result, location, offset);
    }
    stop
}
