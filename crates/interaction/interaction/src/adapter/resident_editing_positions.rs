//! HitTestResult editing-position leaves using short resident query leases.
//! Source hit_test_result.cc:203-280; editing_utilities.cc:1437-1466.
use foundation::PhysicalOffset;
use interaction_hit_testing::core::layout::hit_test_result::{
    self as hit, CaretPositionQuery, HitTestPositionData,
};
use layout::input::Node;
use layout::output::LayoutOutput;
/// The frame editing owner hit nodes read; declared with the hit nodes.
pub use interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries;
pub fn QueryPositionForPoint(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    node: &Node,
    point: &PhysicalOffset,
    options: layout::editing::EditingPositionOptions,
    ui_locale: &std::ffi::CStr,
) -> Option<HitTestPositionData> {
    let native = layout.PositionForNativeNode(node, point, options)?;
    let adjusted = super::page_editing_visible_position::AdjustResidentPointPosition(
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
        super::page_editing_visible_position::ResidentHitCaretPosition(
            document, layout, node, query, ui_locale,
        )?,
    )
}
pub fn QuerySelectionContains(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    selections: &layout::editing::SelectionState,
    locale: &std::ffi::CStr,
    point: &PhysicalOffset,
    hit: impl FnOnce() -> Option<layout::editing::EditingPositionWithAffinity>,
) -> bool {
    super::page_editing_visible_position::ResidentSelectionContains(
        document, layout, selections, locale, point, hit,
    )
}
fn Project(
    document: &dom::Document,
    value: layout::editing::EditingPositionWithAffinity,
) -> Option<HitTestPositionData> {
    use layout::editing::{EditingPositionAnchorType as Anchor, EditingTextAffinity as Affinity};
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
