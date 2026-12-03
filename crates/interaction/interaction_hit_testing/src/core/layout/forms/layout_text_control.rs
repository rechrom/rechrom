//! Chromium text-control hit testing.
//! Source: third_party/blink/renderer/core/layout/forms/layout_text_control.cc:79-93.
use super::super::{
    hit_test_location::HitTestLocation,
    hit_test_result::{HitTestResult, HitTestNode},
    native_hit_test::ResidentNativeHitTestSource,
};
use foundation::PhysicalOffset;
pub(super) fn SameNode(a: Option<&HitTestNode>, b: Option<&HitTestNode>) -> bool {
    match (a, b) {
        // Chromium compares Node*: the control's shadow nodes are real DOM
        // nodes with their own handles.
        (Some(a), Some(b)) => a.node == b.node,
        (None, None) => true,
        _ => false,
    }
}
pub(super) fn HitInnerEditorElement<'r>(
    source: &ResidentNativeHitTestSource<'_>,
    result: &mut HitTestResult<'r, ()>,
    location: &HitTestLocation,
    offset: PhysicalOffset,
) {
    let Some(editor_offset) = source.InnerEditorOffset() else {
        return;
    };
    result.OverrideNodeAndPosition(
        Some(source.InnerEditorNode()),
        *location.Point() - offset - editor_offset,
    );
}
