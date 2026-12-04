// Page's scroll-offset snapshot is post-layout publication, not tree-building
// policy. Keep the managed-record scan behind a commit-owned sampling frame.

use super::*;

/// Chromium has one live scroll-offset owner: the element's
/// `PaintLayerScrollableArea`. The retained attachment inputs carry no
/// offset, so nothing is committed back after layout-time clamping or
/// scroll anchoring.
#[inline(never)]
pub(super) fn commit_resident_scroll_offsets(_tree: &mut LayoutObjectTree) {}

/// The scroll offsets of the attached elements' own scrollable areas
/// (PaintLayerScrollableArea::GetScrollOffset), by node id.
#[inline(never)]
pub(super) fn output_scroll_offsets(
    tree: &LayoutObjectTree,
) -> Vec<(u64, crate::internal::layout_input::Offset)> {
    let storage = unsafe { &*tree.storage_ };
    storage
        .managed
        .values()
        .filter_map(|record| {
            if record.input.style_generated || record.input.kind == NodeKind::kText {
                return None;
            }
            let object = unsafe { &*record.object };
            if object.WasDestroyedForTreeUpdate() {
                return None;
            }
            let box_ = DynamicTo::<crate::internal::layout_box::LayoutBox>(record.object);
            let area = unsafe { box_.as_ref() }?.GetScrollableArea();
            let offset = unsafe { area.as_ref() }?.GetScrollOffset();
            Some((
                record.input.id,
                crate::internal::layout_input::Offset {
                    x: offset.x() as f64,
                    y: offset.y() as f64,
                },
            ))
        })
        .collect()
}
