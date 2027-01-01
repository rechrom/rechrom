use foundation::DynamicTo;
use layout_base::fragment_tree::LayoutResultHandle;
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::layout_commit::fragment_trace;
use layout_base::layout_engine::{
    IScrollPaintPropertyEngine, PaintFragmentCursor, ScrollPaintUpdate,
};
use std::collections::HashSet;

pub struct ScrollPaintPropertyEngine;

impl IScrollPaintPropertyEngine for ScrollPaintPropertyEngine {
    fn RefreshIndexed(&self, update: ScrollPaintUpdate<'_>) -> bool {
        update.RefreshIndexed(|source| self.ScrollChanged(source))
    }

    #[inline(never)]
    fn RefreshAll(&self, mut input: ScrollPaintUpdate<'_>, reuse_sticky_constraints: bool) {
        let fragments = PaintFragmentCursor::FromHandle(input.fragments);
        let _trace = fragment_trace::span(fragment_trace::TracePhase::RefreshScrollPaintProperties);
        input.RefreshStickyOffsets(reuse_sticky_constraints);
        unsafe fn update(fragment: PaintFragmentCursor<'_>) {
            let children = fragment.Children();
            unsafe {
                fragment.WriteFragmentPaintData(fragment.FragmentId(), |data| {
                    data.RefreshScrollInvalidation();
                })
            }.expect("current scroll fragment");
            for child in children {
                unsafe { update(child) };
            }
        }
        unsafe { update(fragments) };
        drop(_trace);
        if reuse_sticky_constraints {
            input.RebuildIndex();
        }
    }

    fn CommitCullOrigins(&self, fragments: &LayoutResultHandle, changed: &HashSet<u64>) -> usize {
        // Source: core/paint/cull_rect_updater.cc:67-89,193-206.
        // Chromium commits the scroll position used by the new contents
        // CullRect on the PaintLayerScrollableArea
        // (SetLastCullRectUpdateScrollPosition). Republishing the complete
        // LayoutResult here would create a second, non-source
        // fragment-projection lifecycle.
        unsafe fn commit_scroll_origins(
            cursor: PaintFragmentCursor<'_>,
            changed: &HashSet<u64>,
        ) -> usize {
            let children = cursor.Children();
            let fragment = &*cursor;
            let mut committed = 0;
            if fragment.ViewScrollContainer().is_some()
                && (changed.is_empty() || changed.contains(&fragment.ViewScrollerNodeId()))
                && fragment
                    .paint
                    .SetLastCullRectUpdateScrollPosition(fragment.paint.ScrollOffset())
            {
                committed += 1;
            }
            for child in children {
                committed += unsafe { commit_scroll_origins(child, changed) };
            }
            committed
        }
        unsafe { commit_scroll_origins(PaintFragmentCursor::FromHandle(fragments), changed) }
    }
}

impl ScrollPaintPropertyEngine {
    /// A sticky box moves with its scroller. For a scroll container require
    /// a live property update or scrollbar invalidation before counting a hit
    /// (paint_layer_scrollable_area.cc:427-432,2417-2440,3328-3330 and
    /// scrollable_area.cc:786-826). The full walk needs no per-source proof.
    fn ScrollChanged(&self, source: &LayoutObject) -> bool {
        if source.StyleRef().GetPosition() == style_values::EPosition::kSticky {
            return true;
        }
        let layout_box = DynamicTo::<LayoutBox>(source);
        !layout_box.is_null()
            && !unsafe { &*layout_box }.GetScrollableArea().is_null()
            && (source.NeedsPaintPropertyUpdate() || source.ShouldCheckForPaintInvalidation())
    }
}
