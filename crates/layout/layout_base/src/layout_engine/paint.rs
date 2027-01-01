//! Document transactions for Layout's PrePaint producer. The registry owns
//! the selected engines. The document owns the tree, publication and caches.
mod publication;
mod retained;
mod scroll;

pub use publication::{ILayoutPublicationEngine, LayoutPublication, PublishLayoutResult};
pub use retained::{AnimatedPaintInputs, IRetainedPaintEngine, RetainedPaintInputs};
pub(super) use scroll::ScrollPaintCache;
pub use scroll::{IScrollPaintPropertyEngine, ScrollPaintMode, ScrollPaintUpdate};

use super::*;

use crate::internal::layout_object_builder::{PaintInputUpdate, PaintResourceFacts};
use crate::style_projection::StyleResourceBindings;

/// One exclusive borrow during publication. A package can inspect the
/// resident layout or delegate to the selected producer without acquiring a
/// second document borrow or taking ownership of its fragments.
pub struct LayoutPaintPass<'a>(pub(super) &'a mut LayoutEngine);

impl LayoutPaintPass<'_> {
    pub fn Geometry(&self) -> Option<LayoutOutput<'_>> {
        self.0.Output()
    }

    pub fn Current(&self) -> Option<LayoutPaintOutput<'_>> {
        LayoutPaintOutput::from_engine(self.0)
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
        inputs: AnimatedPaintInputs<'_>,
        objects: &LayoutObjectFactorySet,
    ) -> Option<usize>;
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

impl LayoutResultHandle {
    /// Preserve the resource catalog held by previous leases and replace only
    /// this publication's live bindings.
    pub fn UpdateDocumentResources(
        &self,
        update: &mut dyn FnMut(&mut crate::fragment_tree::PaintResources),
    ) {
        let Some(state) = self.PaintState::<LayoutPaintState>() else {
            return;
        };
        let Some(current) = state.DocumentResources() else {
            return;
        };
        let mut next = (**current).clone();
        update(&mut next);
        state.SetDocumentResources(Arc::new(next));
    }
}

impl PaintFragmentCursor<'_> {
    /// Refresh this selection occurrence from the cursor's LayoutObject.
    ///
    /// # Safety
    /// The caller must hold the exclusive paint-data update for this cursor.
    pub unsafe fn RefreshSelectionInvalidation(self) {
        let source = self.Cursor().GetLayoutObject();
        unsafe {
            self.WriteFragmentPaintData(self.FragmentId(), |data| {
                data.pre_paint_invalidation =
                    crate::internal::boundary::layout_boundary::ExportSelectionPrePaintInvalidation(source);
            }).expect("current selection fragment");
        }
    }
}

impl LayoutPaintPass<'_> {
    #[inline(never)]
    pub fn PublishDocument(self, publication: &dyn ILayoutPublicationEngine) -> bool {
        let layout = self.0;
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
            || unsafe { &*root }.FrameViewNeedsLayout()
            || unsafe { &*root_box }.GetLayoutResults().is_empty()
            || unsafe { &*root_box }.GetLayoutResult(0).is_null()
        {
            trace.set("needs_layout", 1.0);
            return false;
        }
        let fragments = Self::Publish(publication, layout, unsafe { &mut *root });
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
    pub fn RefreshAnimated(self) -> bool {
        let layout = self.0;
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
            || root.FrameViewNeedsLayout()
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
    pub fn RefreshPending(self, retained: &dyn IRetainedPaintEngine) -> bool {
        let layout = self.0;
        let mut trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshTargetedPaintInputs,
        );
        let (Some(tree), Some(fragments)) = (&layout.tree_, &layout.fragments) else {
            return false;
        };
        if tree.Root().FrameViewNeedsLayout() {
            return false;
        }
        // Targeted updates mutate the canonical FragmentData sidecars in
        // place; publishing a copied snapshot would break retained identity.
        let _pass = LayoutPassScope::new(&layout.registry_.algorithms, &layout.registry_.objects);
        if !retained.Refresh(RetainedPaintInputs {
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

    /// Refresh only resident geometry. The frame schedules Layout on refusal.
    pub fn UpdateScroll(
        self,
        scroll_only: bool,
        refresh_cull_rect: bool,
        refresh: impl FnOnce(ScrollPaintUpdate<'_>, ScrollPaintMode) -> bool,
    ) -> ScrollLayoutResult {
        let layout = self.0;
        let mut trace = browser_tracing::span("layout", "LayoutEngine.UpdateScrollLayout");
        trace.set("offset_only", scroll_only as u8 as f64);
        trace.set("refresh_cull_rect", refresh_cull_rect as u8 as f64);
        trace.set("scrolled_scrollers", layout.scrolled_ids_.len() as f64);
        if layout.fragments.is_none() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
        }
        if layout.tree_.is_none() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoLayoutTree);
        }
        if !layout_reuse_engine_output_reuse::has_current_geometry(layout) {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NeedsLayout);
        }
        let root = layout.RootPointer();
        let box_ptr = DynamicTo::<LayoutBox>(root);
        if box_ptr.is_null() || unsafe { &*box_ptr }.GetLayoutResult(0).is_null() {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NoRootResult);
        }
        // A changed inline-axis snapshot dirties the tree. Leave both the
        // publication and the pending offsets intact for LocalFrameView.
        if UpdateTextOverflowPostLayoutSnapshots(unsafe { &mut *root }) {
            return ScrollLayoutResult::Refused(ScrollLayoutFallback::NeedsLayout);
        }
        let mode = if !scroll_only {
            ScrollPaintMode::AfterLayout
        } else if refresh_cull_rect {
            ScrollPaintMode::Cull
        } else {
            ScrollPaintMode::Offset
        };
        layout.pending_scroll_ids_.extend(std::mem::take(&mut layout.scrolled_ids_));
        let fragments = layout.fragments.take().expect("checked resident result");
        let indexed = refresh(layout.ScrollInputs(unsafe { &mut *root }, &fragments), mode);
        layout.fragments = Some(fragments);
        layout.pending_scroll_ids_.clear();
        trace.set("indexed_refresh", indexed as u8 as f64);
        trace.set("retained_geometry", 1.0);
        if !scroll_only {
            ScrollLayoutResult::Refreshed(ScrollLayoutFallback::MixedInput)
        } else if refresh_cull_rect {
            PaintFragmentCursor::AdvancePrePaintInvalidationEpoch();
            ScrollLayoutResult::Refreshed(ScrollLayoutFallback::CullRectRefresh)
        } else {
            ScrollLayoutResult::Retained()
        }
    }

    /// Publish the settled result and invalidate the old directory.
    fn Publish(
        publication: &dyn ILayoutPublicationEngine,
        layout: &mut LayoutEngine,
        root: &mut LayoutObject,
    ) -> LayoutResultHandle {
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
            publication,
            root,
            unsafe { &*result },
            &layout.frame_state_,
            &mut layout.boundary_cache_,
        );
        layout.scroll_paint_cache_.Published();
        handle
    }
}

impl LayoutEngine {
    fn ScrollInputs<'a>(
        &'a mut self,
        root: &'a mut LayoutObject,
        fragments: &'a LayoutResultHandle,
    ) -> ScrollPaintUpdate<'a> {
        ScrollPaintUpdate {
            registry: &self.registry_,
            root,
            fragments,
            changed: &self.pending_scroll_ids_,
            cache: &mut self.scroll_paint_cache_,
            boundary: &mut self.boundary_cache_,
        }
    }
}
