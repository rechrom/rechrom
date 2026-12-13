// Traversals over the borrowed root fragment (LayoutPaintOutput) are fragment
// work: they read and write the resident FragmentData sidecars in place.

use super::*;

#[inline(never)]
pub(super) fn paint_cull_rect_has_scrolled_enough(
    output: &LayoutPaintOutput<'_>,
    id: u64,
    offset: Offset,
) -> bool {
    #[inline(never)]
    fn changed(cursor: PaintFragmentCursor<'_>, id: u64, offset: Offset) -> bool {
        const CHANGED_ENOUGH_DISTANCE: f64 = 512.0;
        let expansion_ratio = cursor
            .DocumentResources()
            .map_or(1.0, |resources| resources.device_pixel_ratio)
            .max(f64::MIN_POSITIVE);
        let threshold = CHANGED_ENOUGH_DISTANCE * expansion_ratio;
        // The LayoutView's viewport scroller is named by the document
        // element (LayoutObject::ScrollerNodeHandle).
        (cursor.ViewScrollerNodeId() == id
            && cursor.paint.LastCullRectUpdateScrollPosition().is_some_and(|origin| {
                (offset.x - origin.x).abs() >= threshold || (offset.y - origin.y).abs() >= threshold
            }))
            || cursor
                .Children()
                .into_iter()
                .any(|child| changed(child, id, offset))
    }

    changed(output.PaintCursor(), id, offset)
}

#[inline(never)]
pub(super) fn visit_paint_inputs_mut(
    output: &LayoutPaintOutput<'_>,
    mut visitor: impl FnMut(&mut FragmentPaintData),
) {
    #[inline(never)]
    unsafe fn visit(
        cursor: PaintFragmentCursor<'_>,
        visitor: &mut impl FnMut(&mut FragmentPaintData),
    ) {
        let children = cursor.Children();
        visitor(unsafe { cursor.PaintDataMut() });
        for child in children {
            unsafe { visit(child, visitor) };
        }
    }

    unsafe { visit(output.PaintCursor(), &mut visitor) };
}
