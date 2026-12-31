// Paint publication and retained-paint refresh live with fragment
// ownership. LayoutEngine keeps only its stable public entry points.

use super::*;

impl LayoutEngine {
    #[inline(never)]
    pub(super) fn publish_paint_data(&mut self) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::PublishPaintData,
        );
        if self.tree_.is_none() {
            trace.set("rejected", 1.0);
            return false;
        }
        let root = self.RootPointer();
        let root_box = DynamicTo::<LayoutBox>(root);
        if root_box.is_null()
            || unsafe { &*root }.NeedsLayout()
            || unsafe { &*root_box }.GetLayoutResults().is_empty()
            || unsafe { &*root_box }.GetLayoutResult(0).is_null()
        {
            trace.set("needs_layout", 1.0);
            return false;
        }
        let registry = &self.registry_;
        let fragments = registry.PublishLayoutResult(
            unsafe { &mut *root },
            &self.frame_state_,
            &mut self.boundary_cache_,
        );
        // The scroll directory is built on the first scroll that needs it
        // (EnsureScrollPaintIndex), from this publication's fragment cursor.
        if let Some(index) = self.scroll_paint_index_.take() {
            self.scroll_paint_index_spare_ = Some(index);
        }
        self.scroll_paint_index_replay_pending_ = true;
        self.pending_scroll_ids_.clear();
        // The new publication carries every scroller's current offset.
        self.scrolled_ids_.clear();
        self.invalidated_fragments_ = None;
        self.geometry_current_ = true;
        self.pending_subtree_layout_id_ = None;
        self.pending_paint_ids_.clear();
        self.pending_inline_ink_ids_.clear();
        self.fragments = Some(fragments);
        // The next PrePaint visit reads the LayoutObject dirty bits of this
        // publication (pre_paint_tree_walk.cc:418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        trace.set("published", 1.0);
        true
    }

    #[inline(never)]
    pub(super) fn refresh_targeted_paint_data(&mut self) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshTargetedPaintData,
        );
        let Some(fragments) = &mut self.fragments else {
            trace.set("rejected", 1.0);
            return false;
        };
        let root = self
            .tree_
            .as_ref()
            .map(LayoutObjectTree::Root)
            .expect("targeted paint update requires a layout tree");
        let root_box = DynamicTo::<LayoutBox>(root as *const _ as *mut LayoutObject);
        if root_box.is_null()
            || root.NeedsLayout()
            || unsafe { &*root_box }.GetLayoutResults().is_empty()
            || unsafe { &*root_box }.GetLayoutResult(0).is_null()
        {
            trace.set("needs_layout", 1.0);
            return false;
        }
        // Chromium updates FragmentData on the live LayoutResult owner. Keep
        // the same result-local sidecar and its stable per-fragment addresses.
        // PrePaint reads each visited object's dirty bits at its visit
        // (PaintFragmentCursor::ReadPrePaintInvalidationForVisit,
        // pre_paint_tree_walk.cc:418-436); nothing is republished here.
        let _ = fragments;
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        trace.set("published", 1.0);
        true
    }

    #[inline(never)]
    pub(super) fn refresh_targeted_paint_inputs(&mut self) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshTargetedPaintInputs,
        );
        if self.tree_.is_none() {
            return false;
        }
        let root = self.RootPointer();
        if unsafe { &*root }.NeedsLayout() {
            return false;
        }
        let Some(fragments) = &mut self.fragments else {
            return false;
        };
        let Some(tree) = self.tree_.as_ref() else {
            return false;
        };
        // Targeted updates mutate the canonical FragmentData sidecars in
        // place; publishing a copied snapshot would break retained identity.
        let _pass = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
        if !crate::internal::boundary::layout_boundary::RefreshRetainedPaintInputs(
            tree,
            fragments,
            &self.pending_paint_ids_,
            &self.pending_inline_ink_ids_,
        ) {
            trace.set("rejected", 1.0);
            return false;
        }
        // No document-wide dirty-bit republish: PrePaint reads each visited
        // object's bits at its visit (pre_paint_tree_walk.cc:418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        trace.set("updated_sources", self.pending_paint_ids_.len() as f64);
        self.pending_paint_ids_.clear();
        self.pending_inline_ink_ids_.clear();
        trace.set("published", 1.0);
        true
    }

    #[inline(never)]
    pub(super) fn refresh_scroll_cull_data(&mut self, fragments: &mut LayoutResultHandle) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshScrollCullData,
        );
        let Some(tree) = self.tree_.as_ref() else {
            return false;
        };
        if !tree.HasRoot() {
            return false;
        }
        let root = self.RootPointer();
        if !self.pending_scroll_ids_.is_empty() {
            self.EnsureScrollPaintIndex(fragments);
        }
        let indexed = {
            let mut heap = LayoutHeapScope::new();
            let _pass = LayoutPassScope::new(&self.registry_.algorithms, &self.registry_.objects);
            // A coverage fallback can follow the ordinary indexed property
            // update in the same frame. In that case there are deliberately no
            // pending IDs left: the source scroll properties are already
            // current and only cull state needs refreshing.
            let refreshed = self.pending_scroll_ids_.is_empty()
                || self.scroll_paint_index_.as_ref().is_some_and(|index| {
                    index.refresh(unsafe { &mut *root }, &self.pending_scroll_ids_)
                });
            heap.DeferCollection();
            refreshed
        };
        trace.set("indexed_refresh", indexed as u8 as f64);
        if !indexed {
            let registry = &self.registry_;
            registry.RefreshScrollPaintProperties(unsafe { &mut *root }, fragments, true);
            let reuse = self
                .scroll_paint_index_
                .take()
                .or(self.scroll_paint_index_spare_.take());
            self.scroll_paint_index_ = Some({
                let _phase = crate::layout_commit::fragment_trace::span(
                    crate::layout_commit::fragment_trace::TracePhase::BuildScrollPaintIndex,
                );
                ScrollPaintPropertyIndex::new(
                    unsafe { &mut *root },
                    fragments,
                    self.CachedScrollIndexObjects(),
                    reuse,
                )
            });
        }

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
        let committed = unsafe {
            commit_scroll_origins(
                PaintFragmentCursor::FromHandle(fragments),
                &self.pending_scroll_ids_,
            )
        };
        trace.set("committed_origins", committed as f64);
        // No document-wide dirty-bit republish: PrePaint reads each visited
        // object's bits at its visit (pre_paint_tree_walk.cc:418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        self.pending_scroll_ids_.clear();
        true
    }
}

use crate::internal::layout_object_builder::{PaintInputUpdate, PaintResourceFacts};
use crate::style_projection::StyleResourceBindings;

/// One exclusive borrow during publication. A package can inspect the
/// resident layout or delegate to LayoutPaintEngine without acquiring a
/// second document borrow or taking ownership of its fragments.
pub struct LayoutPaintPass<'a>(pub(super) &'a mut LayoutEngine);

impl LayoutPaintPass<'_> {
    pub fn Geometry(&self) -> Option<LayoutOutput<'_>> {
        self.0.Output()
    }

    pub fn Current(&self) -> Option<LayoutPaintOutput<'_>> {
        self.0.GetLayoutResult()
    }
}

/// Layout's optional PrePaint producer. Document state lives on the borrowed
/// engine and its resident objects, not on the shared registry instance.
// Kept: embedders may install geometry alone or supply paint publication.
pub trait ILayoutPaintEngine: Send + Sync {
    fn Update(&self, pass: LayoutPaintPass<'_>, update: PrePaintInputUpdate) -> bool;
    fn UpdateScroll(
        &self,
        pass: LayoutPaintPass<'_>,
        offset_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult;
    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate>;
    fn UpdateAnimatedStyle(
        &self,
        fragments: &LayoutResultHandle,
        objects: &LayoutObjectFactorySet,
        node_id: u64,
        style: &StyleComputedStyle,
    ) -> Option<f32>;
    fn UpdateSelection(
        &self,
        fragments: &LayoutResultHandle,
        objects: &mut dyn Iterator<Item = &LayoutObject>,
    );
    fn UpdateResources(
        &self,
        fragments: &LayoutResultHandle,
        update: &mut dyn FnMut(&mut crate::fragment_tree::PaintResources),
    );
    fn InvalidateDocumentImages(
        &self,
        tree: &mut LayoutObjectTree,
        images: &[crate::internal::layout_input::PaintImage],
    ) -> usize;
    fn InvalidateResources(
        &self,
        tree: &mut LayoutObjectTree,
        before: &PaintResourceFacts<'_>,
        after: &PaintResourceFacts<'_>,
    ) -> usize;
}

pub struct LayoutPaintEngine;

impl ILayoutPaintEngine for LayoutPaintEngine {
    fn Update(&self, pass: LayoutPaintPass<'_>, update: PrePaintInputUpdate) -> bool {
        let layout = pass.0;
        match update {
            PrePaintInputUpdate::Document => layout.publish_paint_data(),
            PrePaintInputUpdate::PendingNodes => {
                layout.refresh_targeted_paint_inputs()
            }
            PrePaintInputUpdate::AnimatedNodes => {
                layout.refresh_targeted_paint_data()
            }
        }
    }

    fn UpdateScroll(
        &self,
        pass: LayoutPaintPass<'_>,
        offset_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        pass.0.update_scroll_paint(offset_only, refresh_cull_rect)
    }

    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate> {
        tree.SetPaintOnlyStyleForNode(node_id, style, resources)
    }

    fn UpdateAnimatedStyle(
        &self,
        fragments: &LayoutResultHandle,
        objects: &LayoutObjectFactorySet,
        node_id: u64,
        style: &StyleComputedStyle,
    ) -> Option<f32> {
        let mut found = false;
        let mut opacity = 0.0;
        VisitMutablePaintInputs(fragments, objects, &mut |fragment| {
            UpdateFragmentPaintStyle(fragment, node_id, style, &mut found);
            if fragment.node_id == node_id {
                opacity = fragment.paint.SourceStyle().map_or(1.0, |style| style.Opacity());
            }
        });
        found.then_some(opacity)
    }

    fn UpdateSelection(
        &self,
        fragments: &LayoutResultHandle,
        objects: &mut dyn Iterator<Item = &LayoutObject>,
    ) {
        let root = PaintFragmentCursor::FromHandle(fragments);
        let mut seen_objects = std::collections::HashSet::new();
        let mut seen_fragments = std::collections::HashSet::new();
        for object in objects {
            let mut current = std::ptr::from_ref(object);
            while let Some(object) = unsafe { current.as_ref() } {
                if !seen_objects.insert(current) {
                    break;
                }
                root.VisitSelectionInputsForObject(object, &mut |cursor| {
                    if cursor.PaintDataOption().is_none()
                        || !seen_fragments.insert(cursor.FragmentInstanceId())
                    {
                        return;
                    }
                    let source = cursor.Cursor().GetLayoutObject();
                    let data = unsafe { cursor.PaintDataMut() };
                    data.pre_paint_invalidation = crate::internal::boundary::layout_boundary::ExportSelectionPrePaintInvalidation(source);
                });
                current = object.Parent();
            }
        }
    }

    fn UpdateResources(
        &self,
        fragments: &LayoutResultHandle,
        update: &mut dyn FnMut(&mut crate::fragment_tree::PaintResources),
    ) {
        let Some(state) = fragments.PaintState::<LayoutPaintState>() else {
            return;
        };
        let Some(current) = state.DocumentResources() else {
            return;
        };
        let mut next = (**current).clone();
        update(&mut next);
        state.SetDocumentResources(Arc::new(next));
    }

    fn InvalidateDocumentImages(
        &self,
        tree: &mut LayoutObjectTree,
        images: &[crate::internal::layout_input::PaintImage],
    ) -> usize {
        tree.InvalidateDocumentImageClients(images)
    }

    fn InvalidateResources(
        &self,
        tree: &mut LayoutObjectTree,
        before: &PaintResourceFacts<'_>,
        after: &PaintResourceFacts<'_>,
    ) -> usize {
        tree.InvalidatePaintResourceClients(before, after)
    }
}

impl LayoutEngine {
    fn update_scroll_paint(
        &mut self,
        scroll_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.UpdateScrollLayout");
        trace.set("offset_only", scroll_only as u8 as f64);
        trace.set("refresh_cull_rect", refresh_cull_rect as u8 as f64);
        trace.set("scrolled_scrollers", self.scrolled_ids_.len() as f64);
        // The PaintLayerScrollableArea marks become this update's targeted
        // scroll-property refresh set.
        let scrolled = std::mem::take(&mut self.scrolled_ids_);
        self.pending_scroll_ids_.extend(scrolled);
        trace.set("pending_scrolls", self.pending_scroll_ids_.len() as f64);
        // The resident result is lent to the update for this call only (a
        // relayout below replaces `self.fragments` while it runs) and always
        // returned; a scroll never discards it.
        let result = match self.fragments.take() {
            None => ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult),
            Some(mut fragments) => {
                let result = self.UpdateScrollLayoutOn(
                    &mut fragments,
                    scroll_only,
                    refresh_cull_rect,
                    &mut trace,
                );
                // The scroll update keeps (or replaces) the resident Paint result.
                self.geometry_current_ = true;
                self.invalidated_fragments_ = None;
                self.fragments = Some(fragments);
                result
            }
        };
        trace.set("scroll_layout_fallback", result.FallbackTraceValue());
        result
    }

    fn UpdateScrollLayoutOn(
        &mut self,
        fragments: &mut LayoutResultHandle,
        scroll_only: bool,
        refresh_cull_rect: bool,
        trace: &mut browser_tracing::Span,
    ) -> ScrollLayoutResult {
        if self.tree_.is_none() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoLayoutTree);
        }
        let root = self.RootPointer();
        let box_ptr = DynamicTo::<LayoutBox>(root);
        if box_ptr.is_null() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoLayoutTree);
        }
        let before = unsafe { &*box_ptr }.GetLayoutResult(0);
        trace.set("needs_layout", unsafe { &*root }.NeedsLayout() as u8 as f64);
        // LocalFrame runs snapshot post-layout state steps after reaching a
        // clean layout.  A retained scroll has no pending layout pass, so
        // service its resident clean tree before admitting the geometry-only
        // path.  A changed inline-axis state marks the box/ancestors dirty and
        // naturally falls through to the repeat-layout path below.
        if scroll_only && !unsafe { &*root }.NeedsLayout() {
            let invalid = UpdateTextOverflowPostLayoutSnapshots(unsafe { &mut *root });
            trace.set("text_overflow_snapshot_invalid", invalid as u8 as f64);
        }
        if scroll_only && !unsafe { &*root }.NeedsLayout() && !before.is_null() {
            let Some(refreshed) =
                layout_fragment_retained_scroll_refresh::refresh_retained_scroll_geometry(
                    self,
                    root,
                    fragments,
                    refresh_cull_rect,
                )
            else {
                return ScrollLayoutResult::Refused(ScrollLayoutFallback::CullRectRefreshRejected);
            };
            if let Some(indexed) = refreshed.indexed_refresh {
                trace.set("indexed_refresh", indexed as u8 as f64);
            } else {
                trace.set("scroll_cull_data_refreshed", 1.0);
            }
            trace.set("retained_geometry", 1.0);
            return match refreshed.update {
                ScrollLayoutUpdate::RetainedGeometry => ScrollLayoutResult::Retained(),
                ScrollLayoutUpdate::RefreshedLayout => {
                    ScrollLayoutResult::Refreshed(ScrollLayoutFallback::CullRectRefresh)
                }
            };
        }
        let reason = if !scroll_only {
            ScrollLayoutFallback::MixedInput
        } else if unsafe { &*root }.NeedsLayout() {
            ScrollLayoutFallback::NeedsLayout
        } else {
            ScrollLayoutFallback::NoRootResult
        };
        self.RunLayoutWithoutPublication();
        let after = unsafe { &*box_ptr }.GetLayoutResult(0);
        trace.set("layout_result_changed", (before != after) as u8 as f64);
        let registry = &self.registry_;
        if before != after {
            *fragments = registry.PublishLayoutResult(
                unsafe { &mut *root },
                &self.frame_state_,
                &mut self.boundary_cache_,
            );
        } else {
            registry.RefreshScrollPaintProperties(unsafe { &mut *root }, fragments, false);
        }
        ScrollLayoutResult::Refreshed(reason)
    }

    /// Commit Blink's main-thread CullRectUpdater scroll baseline without
    /// changing source layout geometry or republishing the fragment graph.
    /// Page uses this both at a phased wheel boundary and as the correctness
    /// fallback when retained Paint coverage is spent.
    pub(crate) fn RefreshScrollCullData(&mut self, fragments: &mut LayoutResultHandle) -> bool {
        self.refresh_scroll_cull_data(fragments)
    }
}
