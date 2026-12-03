//! Chromium text-control hit testing.
//! Source: third_party/blink/renderer/core/layout/forms/layout_text_control_single_line.cc:39-75.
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
    let Some(node) = inner.as_ref() else {
        return stop;
    };
    // Source cc:56-58's stop-node return is absent: the request never has a
    // stop node (hit_test_request.rs).
    if source.IsDescendantOfInnerEditor(node)
        || SameNode(Some(node), source.ControlNode().as_ref())
        || source
            .ContainerNode()
            .as_ref()
            .is_some_and(|container| SameNode(Some(container), Some(node)))
    {
        HitInnerEditorElement(source, result, location, offset);
    }
    stop
}
