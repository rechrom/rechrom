//! Chromium text-control hit testing.
//! Source: third_party/blink/renderer/core/layout/forms/layout_text_control.cc:79-93.
use super::super::{
    hit_test_location::HitTestLocation,
    hit_test_phase::HitTestPhase,
    hit_test_result::{HitTestResult, HitTestNode},
};
use foundation::PhysicalOffset;
// TODO(I3): one impl, resident::native_dispatch (ResidentNativeHitTestSource /
// ResidentInlineItem), the per-LayoutObject-class adapter. Folding needs a
// compiler: that one adapter implements five of these source traits whose
// methods clash by name with different signatures (Replaced, MayIntersect,
// HasSelfPaintingLayer, VisibleToHitTestRequest(bool) vs (request)), so they
// merge per Blink class with renames and the &dyn returns change lifetimes.
pub trait TextControlHitTestSource<'r> {
    fn BlockNodeAtPoint(
        &self,
        result: &mut HitTestResult<'r, ()>,
        location: &HitTestLocation,
        offset: PhysicalOffset,
        phase: HitTestPhase,
    ) -> bool;
    fn ControlNode(&self) -> Option<HitTestNode>;
    fn InnerEditorNode(&self) -> HitTestNode;
    fn ContainerNode(&self) -> Option<HitTestNode>;
    fn IsDescendantOfInnerEditor(&self, node: &HitTestNode) -> bool;
    fn InnerEditorOffset(&self) -> Option<PhysicalOffset>;
}
pub(super) fn SameNode(a: Option<&HitTestNode>, b: Option<&HitTestNode>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => match (a.layout_object.as_ref(), b.layout_object.as_ref()) {
            // Chromium compares Node*. Anonymous control shadow nodes may
            // share a projected DOM host while retaining distinct owners.
            (Some(a), Some(b)) => a.Get() == b.Get(),
            _ => a.node == b.node,
        },
        (None, None) => true,
        _ => false,
    }
}
pub(super) fn HitInnerEditorElement<'r>(
    source: &dyn TextControlHitTestSource<'r>,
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
