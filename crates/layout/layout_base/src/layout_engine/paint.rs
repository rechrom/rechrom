//! The selected PrePaint producer. Each child borrows just the live inputs
//! for its operation. Admission, retries and publication lifetime stay here.
mod publication;
mod retained;
mod scroll;

pub use publication::{
    ILayoutPublicationEngine, LayoutPublication, LayoutPublicationEngine, PublishLayoutResult,
};
pub use retained::{IRetainedPaintEngine, RetainedPaintEngine, RetainedPaintInputs};
pub(super) use scroll::ScrollPaintCache;
pub use scroll::{IScrollPaintPropertyEngine, ScrollPaintPropertyEngine, ScrollPaintUpdate};

use super::*;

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

pub struct LayoutPaintEngine {
    publication: Box<dyn ILayoutPublicationEngine>,
    retained: Box<dyn IRetainedPaintEngine>,
    scroll: Box<dyn IScrollPaintPropertyEngine>,
}

impl LayoutPaintEngine {
    pub fn new(
        publication: Box<dyn ILayoutPublicationEngine>,
        retained: Box<dyn IRetainedPaintEngine>,
        scroll: Box<dyn IScrollPaintPropertyEngine>,
    ) -> Self {
        Self {
            publication,
            retained,
            scroll,
        }
    }
}

impl Default for LayoutPaintEngine {
    fn default() -> Self {
        Self::new(
            Box::new(LayoutPublicationEngine),
            Box::new(RetainedPaintEngine),
            Box::new(ScrollPaintPropertyEngine),
        )
    }
}

impl ILayoutPaintEngine for LayoutPaintEngine {
    fn Update(&self, pass: LayoutPaintPass<'_>, update: PrePaintInputUpdate) -> bool {
        let layout = pass.0;
        match update {
            PrePaintInputUpdate::Document => self.publish_paint_data(layout),
            PrePaintInputUpdate::PendingNodes => self.refresh_targeted_paint_inputs(layout),
            PrePaintInputUpdate::AnimatedNodes => self.refresh_targeted_paint_data(layout),
        }
    }

    fn UpdateScroll(
        &self,
        pass: LayoutPaintPass<'_>,
        offset_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        self.update_scroll_paint(pass.0, offset_only, refresh_cull_rect)
    }

    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &StyleComputedStyle,
        resources: &StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate> {
        self.retained.UpdateStyle(tree, node_id, style, resources)
    }

    fn UpdateAnimatedStyle(
        &self,
        fragments: &LayoutResultHandle,
        objects: &LayoutObjectFactorySet,
        node_id: u64,
        style: &StyleComputedStyle,
    ) -> Option<f32> {
        // Physical fragments retain their source objects. Keep the document’s
        // factory table in scope for the whole visit.
        let _scope = LayoutObjectFactoryScope::new(objects);
        self.retained.UpdateAnimatedStyle(fragments, node_id, style)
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

impl LayoutPaintEngine {
    #[inline(never)]
    fn publish_paint_data(&self, layout: &mut LayoutEngine) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::PublishPaintData,
        );
        if layout.tree_.is_none() {
            trace.set("rejected", 1.0);
            return false;
        }
        let root = layout.RootPointer();
        let root_box = DynamicTo::<LayoutBox>(root);
        if root_box.is_null()
            || unsafe { &*root }.NeedsLayout()
            || unsafe { &*root_box }.GetLayoutResults().is_empty()
            || unsafe { &*root_box }.GetLayoutResult(0).is_null()
        {
            trace.set("needs_layout", 1.0);
            return false;
        }
        let fragments = self.Publish(layout, unsafe { &mut *root });
        layout.pending_scroll_ids_.clear();
        // The new publication carries every scroller's current offset.
        layout.scrolled_ids_.clear();
        layout.invalidated_fragments_ = None;
        layout.geometry_current_ = true;
        layout.pending_subtree_layout_id_ = None;
        layout.pending_paint_ids_.clear();
        layout.pending_inline_ink_ids_.clear();
        layout.fragments = Some(fragments);
        // The next PrePaint visit reads the LayoutObject dirty bits of this
        // publication (pre_paint_tree_walk.cc:418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        trace.set("published", 1.0);
        true
    }

    #[inline(never)]
    fn refresh_targeted_paint_data(&self, layout: &mut LayoutEngine) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshTargetedPaintData,
        );
        if layout.fragments.is_none() {
            trace.set("rejected", 1.0);
            return false;
        }
        let root = layout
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
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        trace.set("published", 1.0);
        true
    }

    #[inline(never)]
    fn refresh_targeted_paint_inputs(&self, layout: &mut LayoutEngine) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshTargetedPaintInputs,
        );
        let (Some(tree), Some(fragments)) = (&layout.tree_, &layout.fragments) else {
            return false;
        };
        if tree.Root().NeedsLayout() {
            return false;
        }
        // Targeted updates mutate the canonical FragmentData sidecars in
        // place; publishing a copied snapshot would break retained identity.
        let _pass = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        if !self.retained.Refresh(RetainedPaintInputs {
            tree,
            fragments,
            changed: &layout.pending_paint_ids_,
            inline_ink_changes: &layout.pending_inline_ink_ids_,
        }) {
            trace.set("rejected", 1.0);
            return false;
        }
        // No document-wide dirty-bit republish: PrePaint reads each visited
        // object's bits at its visit (pre_paint_tree_walk.cc:418-436).
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        trace.set("updated_sources", layout.pending_paint_ids_.len() as f64);
        layout.pending_paint_ids_.clear();
        layout.pending_inline_ink_ids_.clear();
        trace.set("published", 1.0);
        true
    }

    fn update_scroll_paint(
        &self,
        layout: &mut LayoutEngine,
        scroll_only: bool,
        refresh_cull_rect: bool,
    ) -> ScrollLayoutResult {
        let mut trace = browser_tracing::span("layout", "LayoutEngine.UpdateScrollLayout");
        trace.set("offset_only", scroll_only as u8 as f64);
        trace.set("refresh_cull_rect", refresh_cull_rect as u8 as f64);
        trace.set("scrolled_scrollers", layout.scrolled_ids_.len() as f64);
        // The PaintLayerScrollableArea marks become this update's targeted
        // scroll-property refresh set.
        let scrolled = std::mem::take(&mut layout.scrolled_ids_);
        layout.pending_scroll_ids_.extend(scrolled);
        trace.set("pending_scrolls", layout.pending_scroll_ids_.len() as f64);
        // The resident result is lent to the update for this call only (a
        // relayout below replaces `layout.fragments` while it runs) and always
        // returned; a scroll never discards it.
        let result = match layout.fragments.take() {
            None => ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult),
            Some(mut fragments) => {
                let result = self.UpdateScrollLayoutOn(
                    layout,
                    &mut fragments,
                    scroll_only,
                    refresh_cull_rect,
                    &mut trace,
                );
                // The scroll update keeps (or replaces) the resident Paint result.
                layout.geometry_current_ = true;
                layout.invalidated_fragments_ = None;
                layout.fragments = Some(fragments);
                result
            }
        };
        trace.set("scroll_layout_fallback", result.FallbackTraceValue());
        result
    }

    fn UpdateScrollLayoutOn(
        &self,
        layout: &mut LayoutEngine,
        fragments: &mut LayoutResultHandle,
        scroll_only: bool,
        refresh_cull_rect: bool,
        trace: &mut browser_tracing::Span,
    ) -> ScrollLayoutResult {
        if layout.tree_.is_none() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoLayoutTree);
        }
        let root = layout.RootPointer();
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
            let result = if refresh_cull_rect {
                if !self.RefreshScrollCullData(layout, unsafe { &mut *root }, fragments) {
                    return ScrollLayoutResult::Refused(
                        ScrollLayoutFallback::CullRectRefreshRejected,
                    );
                }
                trace.set("scroll_cull_data_refreshed", 1.0);
                ScrollLayoutResult::Refreshed(ScrollLayoutFallback::CullRectRefresh)
            } else {
                let indexed =
                    self.RefreshProperties(layout, unsafe { &mut *root }, fragments, false);
                trace.set("indexed_refresh", indexed as u8 as f64);
                layout.pending_scroll_ids_.clear();
                ScrollLayoutResult::Retained()
            };
            trace.set("retained_geometry", 1.0);
            return result;
        }
        let reason = if !scroll_only {
            ScrollLayoutFallback::MixedInput
        } else if unsafe { &*root }.NeedsLayout() {
            ScrollLayoutFallback::NeedsLayout
        } else {
            ScrollLayoutFallback::NoRootResult
        };
        layout.RunLayoutWithoutPublication();
        let after = unsafe { &*box_ptr }.GetLayoutResult(0);
        trace.set("layout_result_changed", (before != after) as u8 as f64);
        if before != after {
            *fragments = self.Publish(layout, unsafe { &mut *root });
        } else {
            let mut heap = LayoutHeapScope::new();
            let _pass =
                LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
            self.scroll
                .RefreshAll(layout.ScrollInputs(unsafe { &mut *root }, fragments), false);
            heap.DeferCollection();
        }
        ScrollLayoutResult::Refreshed(reason)
    }

    /// Full and replacement results go through the same commit and invalidate
    /// the old directory. Even a replacement during a mixed scroll can then
    /// use indexed refresh on the very next scroll.
    fn Publish(&self, layout: &mut LayoutEngine, root: &mut LayoutObject) -> LayoutResultHandle {
        let _heap = LayoutHeapScope::new();
        let _pass = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        let root_box = DynamicTo::<LayoutBox>(root as *mut _);
        assert!(!root_box.is_null(), "snapshot root must be a LayoutBox");
        let result = unsafe { &*root_box }.GetLayoutResult(0);
        assert!(
            !result.is_null(),
            "layout must finish before publishing its source result"
        );
        let handle = crate::layout_commit::PublishLayoutResult(
            self.publication.as_ref(),
            root,
            unsafe { &*result },
            &layout.frame_state_,
            &mut layout.boundary_cache_,
        );
        layout.scroll_paint_cache_.Published();
        handle
    }

    /// A coverage fallback can follow an ordinary indexed update in the same
    /// frame. Without new IDs only the cull baseline needs a visit.
    #[inline(never)]
    fn RefreshProperties(
        &self,
        layout: &mut LayoutEngine,
        root: &mut LayoutObject,
        fragments: &LayoutResultHandle,
        cull: bool,
    ) -> bool {
        if layout.pending_scroll_ids_.is_empty() {
            return true;
        }
        let mut heap = LayoutHeapScope::new();
        let _pass = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        let indexed = self
            .scroll
            .RefreshIndexed(layout.ScrollInputs(root, fragments));
        if !cull {
            PrepareLayoutHeapForPointerQueries();
        }
        if !indexed {
            self.scroll
                .RefreshAll(layout.ScrollInputs(root, fragments), true);
        }
        // Keep collection off the latency-sensitive scroll path.
        heap.DeferCollection();
        indexed
    }

    fn RefreshScrollCullData(
        &self,
        layout: &mut LayoutEngine,
        root: &mut LayoutObject,
        fragments: &LayoutResultHandle,
    ) -> bool {
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshScrollCullData,
        );
        if !layout.tree_.as_ref().is_some_and(LayoutObjectTree::HasRoot) {
            return false;
        }
        let indexed = self.RefreshProperties(layout, root, fragments, true);
        trace.set("indexed_refresh", indexed as u8 as f64);
        let committed = self
            .scroll
            .CommitCullOrigins(fragments, &layout.pending_scroll_ids_);
        trace.set("committed_origins", committed as f64);
        PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
        layout.pending_scroll_ids_.clear();
        true
    }
}

impl LayoutEngine {
    fn ScrollInputs<'a>(
        &'a mut self,
        root: &'a mut LayoutObject,
        fragments: &'a LayoutResultHandle,
    ) -> ScrollPaintUpdate<'a> {
        ScrollPaintUpdate {
            root,
            fragments,
            changed: &self.pending_scroll_ids_,
            cache: &mut self.scroll_paint_cache_,
            boundary: &mut self.boundary_cache_,
        }
    }
}
