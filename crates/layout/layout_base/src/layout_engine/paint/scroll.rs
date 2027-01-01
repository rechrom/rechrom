//! Scroll property updates over the current publication. The directory and
//! its spare belong to one document, even when the engine is shared.
mod index;

use crate::fragment_tree::{FragmentPaintData, LayoutResultHandle};
use crate::internal::boundary::layout_boundary::{
    EnsureBoundaryStyleIndices, ExportPrePaintInvalidation, UpdateStickyOffsets,
};
use crate::internal::layout_box::LayoutBox;
use crate::internal::layout_object::LayoutObject;
use crate::layout_engine::PaintFragmentCursor;
use crate::layout_boundary_support::LayoutBoundaryCache;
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

/// The geometry decision for this update. Only AfterLayout recomputes
/// sticky constraints. Cull commits the baseline even with no new offsets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScrollPaintMode {
    Offset,
    Cull,
    AfterLayout,
}

/// The changed sources of a single scroll. Empty on a mixed-input full walk.
pub struct ScrollPaintUpdate<'a> {
    pub root: &'a mut LayoutObject,
    pub fragments: &'a LayoutResultHandle,
    pub changed: &'a HashSet<u64>,
    pub(super) registry: &'a crate::layout_registry::LayoutRegistry,
    pub(super) cache: &'a mut ScrollPaintCache,
    pub(super) boundary: &'a mut LayoutBoundaryCache,
}

impl ScrollPaintUpdate<'_> {
    /// Keep the registry installed and defer collection for the property
    /// walk, including any retry. Cull-origin commit runs after this scope.
    pub fn WithProperties<R>(&mut self, visit: impl FnOnce(ScrollPaintUpdate<'_>) -> R) -> R {
        let mut heap = foundation::LayoutHeapScope::new();
        let _pass = crate::internal::layout_pass_scope::LayoutPassScope::new(
            &self.registry.algorithms,
            &self.registry.objects,
        );
        let result = visit(self.Reborrow());
        heap.DeferCollection();
        result
    }

    /// Lend the same sources to a speculative index lookup. The caller
    /// keeps this update for the full walk if any dirty source was missed.
    pub fn Reborrow(&mut self) -> ScrollPaintUpdate<'_> {
        ScrollPaintUpdate {
            registry: self.registry,
            root: self.root,
            fragments: self.fragments,
            changed: self.changed,
            cache: self.cache,
            boundary: self.boundary,
        }
    }

    /// RootFrameViewport::GetLayoutBox (root_frame_viewport.cc:170-172)
    /// reaches the layout viewport directly. UpdateScrollOffset marks that
    /// box and its consumed sticky descendants (paint_layer_scrollable_area.cc:
    /// 427-449,570,2417-2440). An unfragmented LayoutView with no such
    /// descendants has exactly one affected occurrence and no ancestor path.
    fn RefreshViewport(&self, changed: &impl Fn(&LayoutObject) -> bool) -> bool {
        if self.changed.len() != 1
            || !self.root.IsLayoutView()
            || !self.root.ScrollerNodeHandle().is_some_and(|node| self.changed.contains(&node.Id()))
        {
            return false;
        }
        let Some(cursor) = PaintFragmentCursor::TryFromHandle(self.fragments) else {
            return false;
        };
        let Some(fragment) = cursor.Cursor().PhysicalFragment() else {
            return false;
        };
        let root = std::ptr::from_ref(&*self.root);
        let Some(view) = (unsafe { foundation::DynamicTo::<LayoutBox>(root).as_ref() }) else {
            return false;
        };
        if view.PhysicalFragmentCount() != 1
            || !std::ptr::eq(view.GetPhysicalFragment(0).cast(), fragment)
            || !std::ptr::eq(fragment.GetLayoutObject(), root)
            || !fragment.GetBreakToken().is_null()
            || !fragment.StickyDescendants().is_empty()
        {
            return false;
        }
        let _trace = crate::layout_commit::fragment_trace::span(
            crate::layout_commit::fragment_trace::TracePhase::RefreshViewportScrollProperties,
        );
        // The scroll pass owns the current publication exclusively. Validate
        // its live owner just as for a directory entry, including the dirty
        // bit check supplied by the selected scroll engine.
        unsafe {
            cursor.WriteFragmentPaintData(cursor.FragmentId(), |data| {
                data.RefreshScrollInvalidation()
                    .is_some_and(|owner| std::ptr::eq(owner, root) && changed(owner))
            })
        }
        .unwrap_or(false)
    }

    /// Defer the directory until an update actually needs a lookup. Only
    /// count a source when its live object confirms the property change.
    pub fn RefreshIndexed(mut self, changed: impl Fn(&LayoutObject) -> bool) -> bool {
        if self.cache.published && self.cache.active.is_none() {
            if self.RefreshViewport(&changed) {
                return true;
            }
            self.RebuildIndex();
        }
        self.cache
            .active
            .as_ref()
            .is_some_and(|index| index.refresh(self.root, self.changed, changed))
    }

    pub fn RefreshStickyOffsets(&mut self, reuse_sticky_constraints: bool) {
        let root_ptr: *mut LayoutObject = self.root;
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
    }

    pub fn RebuildIndex(&mut self) {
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

impl FragmentPaintData {
    /// Republish the dirty bits of the bound owner. Ancestors carry
    /// DescendantNeedsPaintPropertyUpdate along the same occurrence path.
    pub fn RefreshScrollInvalidation(&mut self) -> Option<&LayoutObject> {
        if !self.paint.HasSource() {
            return None;
        }
        let object = self.paint.SourceObjectPointer();
        let source = unsafe { object.as_ref()? };
        self.pre_paint_invalidation = ExportPrePaintInvalidation(object);
        Some(source)
    }
}
