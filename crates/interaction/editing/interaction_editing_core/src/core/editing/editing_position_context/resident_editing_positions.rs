//! HitTestResult editing-position leaves using short resident query leases.
//! Source hit_test_result.cc:203-280; editing_utilities.cc:1437-1466.
use text_break::word_break_iterator::TextBreakLocale;
use foundation::PhysicalOffset;
use interaction_hit_testing::core::layout::hit_test_result::{
    CaretPositionQuery, HitTestPositionData,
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
    ui_locale: &TextBreakLocale,
) -> Option<HitTestPositionData> {
    // The hit object's real DOM node (LayoutObject::GetNode).
    let native = layout.PositionForNativeNode(object.GetNode()?, point, options)?;
    let adjusted = super::AdjustResidentPointPosition(
        document, layout, native, ui_locale,
    )?;
    Project(document, adjusted)
}
pub fn QueryCaretPosition(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    node: dom::Node,
    query: CaretPositionQuery,
    ui_locale: &TextBreakLocale,
) -> Option<HitTestPositionData> {
    node.Index(document)?;
    Project(
        document,
        super::ResidentHitCaretPosition(
            document, layout, node.Id(), query, ui_locale,
        )?,
    )
}
pub fn QuerySelectionContains(
    document: &dom::Document,
    layout: LayoutOutput<'_>,
    selections: &layout::values::SelectionState,
    locale: &TextBreakLocale,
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
    let index = document.FindNodeById(value.position.node_id?)?;
    Some(HitTestPositionData {
        node: document.NodeHandle(index),
        offset: value.position.offset,
        anchor: value.position.anchor,
        affinity: value.affinity,
    })
}
