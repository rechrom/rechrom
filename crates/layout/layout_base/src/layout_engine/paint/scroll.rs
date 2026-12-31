//! Scroll property updates over the current publication. The directory and
//! its spare belong to one document, even when the engine is shared.
mod index;

use crate::fragment_tree::{FragmentPaintData, LayoutResultHandle};
use crate::internal::boundary::layout_boundary::{
    EnsureBoundaryStyleIndices, ExportPrePaintInvalidation, UpdateStickyOffsets,
};
use crate::internal::layout_box::LayoutBox;
use crate::internal::layout_object::LayoutObject;
use crate::layout_boundary_support::LayoutBoundaryCache;
use crate::layout_engine::PaintFragmentCursor;
use foundation::DynamicTo;
use index::ScrollPaintPropertyIndex;
use std::{collections::HashSet, sync::Arc};

#[derive(Default)]
pub(in crate::layout_engine) struct ScrollPaintCache {
    active: Option<ScrollPaintPropertyIndex>,
    spare: Option<ScrollPaintPropertyIndex>,
    published: bool,
}

impl ScrollPaintCache {
    pub(in crate::layout_engine) fn Invalidate(&mut self) {
        // A stale directory may lend its allocations but never its entries.
        if let Some(index) = self.active.take() {
            self.spare = Some(index);
        }
        self.published = false;
    }

    pub(super) fn Published(&mut self) {
        self.Invalidate();
        self.published = true;
    }
}

/// The changed sources of a single scroll. Empty on a mixed-input full walk.
pub struct ScrollPaintUpdate<'a> {
    pub root: &'a mut LayoutObject,
    pub fragments: &'a LayoutResultHandle,
    pub changed: &'a HashSet<u64>,
    pub(super) cache: &'a mut ScrollPaintCache,
    pub(super) boundary: &'a mut LayoutBoundaryCache,
}

impl ScrollPaintUpdate<'_> {
    fn RebuildIndex(&mut self) {
        let _phase = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::BuildScrollPaintIndex,
        );
        self.boundary.ValidateTopology(self.root);
        EnsureBoundaryStyleIndices(self.boundary);
        let sticky = (!self.boundary.source_objects.is_empty())
            .then(|| Arc::clone(&self.boundary.sticky_objects));
        let reuse = self.cache.active.take().or(self.cache.spare.take());
        self.cache.active = Some(ScrollPaintPropertyIndex::new(
            self.root,
            self.fragments,
            sticky,
            reuse,
        ));
    }
}

// Kept: an embedder may replace the directory lookup and full walk together.
// LayoutPaintEngine owns the miss and coverage fallback ordering.
pub trait IScrollPaintPropertyEngine: Send + Sync {
    fn RefreshIndexed(&self, update: ScrollPaintUpdate<'_>) -> bool;
    fn RefreshAll(&self, update: ScrollPaintUpdate<'_>, reuse_sticky_constraints: bool);
    fn CommitCullOrigins(&self, fragments: &LayoutResultHandle, changed: &HashSet<u64>) -> usize;
}

pub struct ScrollPaintPropertyEngine;

impl IScrollPaintPropertyEngine for ScrollPaintPropertyEngine {
    fn RefreshIndexed(&self, mut update: ScrollPaintUpdate<'_>) -> bool {
        // A publication defers its directory to the first actual scroll.
        if update.cache.published && update.cache.active.is_none() {
            update.RebuildIndex();
        }
        update
            .cache
            .active
            .as_ref()
            .is_some_and(|index| index.refresh(update.root, update.changed))
    }

    #[inline(never)]
    fn RefreshAll(&self, mut input: ScrollPaintUpdate<'_>, reuse_sticky_constraints: bool) {
        let root = &mut *input.root;
        let fragments = PaintFragmentCursor::FromHandle(input.fragments);
        let _trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshScrollPaintProperties,
        );
        let root_ptr: *mut LayoutObject = root;
        let mut object = root_ptr;
        while !object.is_null() {
            // The borrowed resident tree owns these objects; the outer heap scope
            // prevents collection during this walk and sticky-property update.
            let current = unsafe { &*object };
            let next = current.NextInPreOrder(root_ptr);
            // Constraints never change topology. Update in the same logical
            // preorder so nested sticky objects still observe refreshed ancestors,
            // without allocating an all-object vector and walking it again.
            UpdateStickyOffsets(std::iter::once(object), reuse_sticky_constraints);
            object = next;
        }
        unsafe fn update(fragment: crate::layout_engine::PaintFragmentCursor<'_>) {
            let children = fragment.Children();
            refresh_fragment_scroll_paint_properties(unsafe { fragment.PaintDataMut() });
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

fn refresh_fragment_scroll_paint_properties(fragment: &mut FragmentPaintData) -> bool {
    // A sticky box moves with every scroll of its scroller; PrePaint reads
    // its offset and constraint live (LiveStickyPaintProperties), so report
    // it changed rather than keeping copies to compare.
    let mut sticky = false;
    // Scroll containers and scrollbars are read live from the LayoutBox and
    // its PaintLayerScrollableArea (ViewScrollContainer / ViewScrollbars).
    // Their source dirty bits say what a scroll changed:
    // PaintLayerScrollableArea::UpdateScrollOffset sets
    // NeedsPaintPropertyUpdate (paint_layer_scrollable_area.cc:427-432) and
    // scrollbar paint invalidation sets ShouldCheckForPaintInvalidation
    // (scrollable_area.cc:786-826, paint_layer_scrollable_area.cc:3328-3330).
    // Both stay set until the frame's client commit clears the paint flags.
    let mut scroll_changed = false;
    if fragment.paint.HasSource() {
        // Population binds every sourced slot to its LayoutObject; HasSource()
        // reads that binding, so the bound owner is the source object.
        let object = fragment.paint.SourceObjectPointer();
        if !object.is_null() {
            let source = unsafe { &*object };
            sticky = source.StyleRef().GetPosition() == style_values::EPosition::kSticky;
            // PaintLayerScrollableArea::UpdateScrollOffset and
            // InvalidatePaintForStickyDescendants set NeedsPaintPropertyUpdate on
            // the scroller and its sticky descendants
            // (core/paint/paint_layer_scrollable_area.cc:2417-2440); republish
            // this fragment's snapshot of the LayoutObject bits.
            fragment.pre_paint_invalidation = ExportPrePaintInvalidation(object);
            let layout_box = DynamicTo::<LayoutBox>(object);
            if !layout_box.is_null() && !unsafe { &*layout_box }.GetScrollableArea().is_null() {
                scroll_changed =
                    source.NeedsPaintPropertyUpdate() || source.ShouldCheckForPaintInvalidation();
            }
        }
    }
    sticky || scroll_changed
}

/// Republish one retained fragment's snapshot of its source object's
/// PrePaint dirty bits. Scroll and sticky updates set NeedsPaintPropertyUpdate
/// on the changed object and DescendantNeedsPaintPropertyUpdate on its
/// ancestors (LayoutObject::SetNeedsPaintPropertyUpdate, core/layout/
/// layout_object.h); ancestor fragments on a targeted refresh path expose
/// those descendant bits through this.
fn refresh_fragment_pre_paint_invalidation(fragment: &mut FragmentPaintData) {
    if !fragment.paint.HasSource() {
        return;
    }
    let object = fragment.paint.SourceObjectPointer();
    if !object.is_null() {
        fragment.pre_paint_invalidation = ExportPrePaintInvalidation(object);
    }
}
