//! HitTestResult editing-position leaves using short resident query leases.
//! Source hit_test_result.cc:203-280; editing_utilities.cc:1437-1466.
use foundation::PhysicalOffset;
use interaction_hit_testing::core::layout::hit_test_result::{
    self as hit, CaretPositionQuery, HitTestPositionData,
};
use layout::queries::hit_test::LayoutObject;
use layout::result::LayoutOutput;
/// The frame editing owner hit nodes read; declared with the hit nodes.
pub use interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries;
/// LayoutObject::PositionForPoint on the LayoutObject the hit came through
/// (hit_test_result.cc:203-251).
pub fn QueryPositionForPoint(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    object: &LayoutObject,
    point: &PhysicalOffset,
    options: layout::values::EditingPositionOptions,
    ui_locale: &std::ffi::CStr,
) -> Option<HitTestPositionData> {
    // LB-2 leftover: LayoutOutput::PositionForNativeNode still keys the
    // object by its Layout-side node record; it is passed through untouched
    // (no fact is read from it here) until Layout takes the LayoutObject.
    let native = layout.PositionForNativeNode(
        unsafe { object.GetNode().as_ref() }?,
        point,
        options,
    )?;
    let adjusted = super::AdjustResidentPointPosition(
        document, layout, native, ui_locale,
    )?;
    Project(document, adjusted)
}
pub fn QueryCaretPosition(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    node: u64,
    query: CaretPositionQuery,
    ui_locale: &std::ffi::CStr,
) -> Option<HitTestPositionData> {
    Project(
        document,
        super::ResidentHitCaretPosition(
            document, layout, node, query, ui_locale,
        )?,
    )
}
pub fn QuerySelectionContains(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    selections: &layout::values::SelectionState,
    locale: &std::ffi::CStr,
    point: &PhysicalOffset,
    hit: impl FnOnce() -> Option<layout::values::EditingPositionWithAffinity>,
) -> bool {
    super::ResidentSelectionContains(
        document, layout, selections, locale, point, hit,
    )
}
fn Project(
    document: &dom::Document,
    value: layout::values::EditingPositionWithAffinity,
) -> Option<HitTestPositionData> {
    use layout::values::{EditingPositionAnchorType as Anchor, EditingTextAffinity as Affinity};
    let node = value.position.node_id?;
    let index = document.FindNodeById(node)?;
    Some(HitTestPositionData {
        document: document.NodeDocumentHandle(index).Identity(),
        node_id: Some(node),
        offset: value.position.offset,
        anchor: match value.position.anchor {
            Anchor::OffsetInAnchor => hit::HitTestPositionAnchor::OffsetInAnchor,
            Anchor::BeforeAnchor => hit::HitTestPositionAnchor::BeforeAnchor,
            Anchor::AfterAnchor => hit::HitTestPositionAnchor::AfterAnchor,
            Anchor::AfterChildren => hit::HitTestPositionAnchor::AfterChildren,
        },
        affinity: match value.affinity {
            Affinity::Upstream => hit::HitTestTextAffinity::Upstream,
            Affinity::Downstream => hit::HitTestTextAffinity::Downstream,
        },
    })
}
