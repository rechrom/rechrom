#![allow(non_snake_case)]

use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use std::sync::Arc;

use foundation::{TrustedIdentityHashMap, TrustedIdentityHashSet};
pub use crate::layout_commit::LayoutUpdateKind;

use crate::internal::layout_object::LayoutObject;

pub(crate) type LayoutBoundaryHashMap<K, V> = TrustedIdentityHashMap<K, V>;
pub(crate) type LayoutBoundaryHashSet<K> = TrustedIdentityHashSet<K>;

/// Immutable boundary inputs which remain valid while LayoutObject style
/// ownership is unchanged. Physical fragments are commonly rebuilt for a new
/// viewport constraint, but their source/source ComputedStyle pair is not.
#[derive(Clone, Copy)]
pub(crate) struct LayoutBoundarySourceEntry {
    pub(crate) logical_tree_order: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct LayoutBoundaryStyleSourceEntry {
    pub(crate) resources: *const crate::internal::layout_input::StyleResourceData,
}

#[derive(Default)]
pub struct LayoutBoundaryCache {
    pub(crate) objects: Vec<*mut LayoutObject>,
    pub(crate) source_objects: Arc<Vec<*mut LayoutObject>>,
    pub(crate) sticky_objects: Arc<Vec<*mut LayoutObject>>,
    pub(crate) sources: LayoutBoundaryHashMap<*const LayoutObject, LayoutBoundarySourceEntry>,
    pub(crate) style_sources:
        LayoutBoundaryHashMap<*const StyleComputedStyle, LayoutBoundaryStyleSourceEntry>,
    // Chromium fragment/item identities remain stable while a LayoutResult is
    // retained. Chromium keeps the corresponding FragmentData identity across
    // cull-rect updates; preserve the same identity in fragment-local Paint
    // data so PrePaint does not mistake a retained source owner for a new one.
    pub(crate) fragment_identity_result: usize,
    /// Paint publication state of the current LayoutResult. The per-fragment
    /// sidecars live on the LayoutObjects' FragmentData, not here.
    pub(crate) fragment_paint_state: Option<Arc<crate::layout_engine::LayoutPaintState>>,
    /// `style_sources` / `sticky_objects` predate a compatible style
    /// replacement and must be rebuilt before their next read.
    pub(crate) style_indices_stale: bool,
    /// The LayoutView topology version `objects` was indexed at
    /// (LayoutView::LayoutTreeTopologyVersion).
    pub(crate) topology_version: u64,
}

/// The topology version of the LayoutView rooting `root`'s tree, or 0 for a
/// tree without a LayoutView root.
pub(crate) fn LayoutTreeTopologyVersion(root: &LayoutObject) -> u64 {
    let view = root.View();
    unsafe { view.as_ref() }.map_or(0, |view| view.LayoutTreeTopologyVersion())
}

impl LayoutBoundaryCache {
    /// Drop the LayoutObject index when the live tree gained or lost an
    /// object since it was built. Removals that did not come through a
    /// LayoutTreeBuilder transaction (anonymous wrapper cleanup on SetStyle,
    /// UpdateFromElement, child normalization) never call ClearTopology;
    /// without this check the index keeps the destroyed objects' addresses
    /// and the next publication reads freed memory. Chromium has no such
    /// index; its per-object lists drop an object in
    /// LayoutObject::WillBeDestroyed (layout_object.cc:4072-4126).
    pub(crate) fn ValidateTopology(&mut self, root: &LayoutObject) {
        if self.objects.is_empty() {
            return;
        }
        if self.topology_version != LayoutTreeTopologyVersion(root) {
            self.ClearTopology();
        }
    }

    /// A LayoutTreeBuilder transaction (insert, remove, reattach) changes the
    /// document-order object graph, so every index keyed by LayoutObject or
    /// ComputedStyle address is dropped. Chromium does not discard the
    /// FragmentData of objects the transaction left in place: their
    /// PaintProperties, cached display items and PrePaint state survive and
    /// are revisited only through their own dirty bits. Keep the matching
    /// resident state here. Its keys are process-unique FragmentData /
    /// DisplayItemClient ids, never addresses, so a removed object's entry is
    /// simply not found again and is dropped at the next publication.
    ///
    /// Source: core/layout/layout_object.cc (AddChild/RemoveChild mark only
    /// the affected object and its container chain);
    ///         core/paint/fragment_data.h (FragmentData lives on its object).
    pub fn ClearTopology(&mut self) {
        self.objects.clear();
        self.source_objects = Arc::default();
        self.sticky_objects = Arc::default();
        self.sources.clear();
        self.style_sources.clear();
        self.style_indices_stale = false;
    }

    /// A tree update that only updated existing objects in place (no object
    /// created, removed or moved) keeps the document-order object graph:
    /// keep the object and source indices, drop what is keyed by or derived
    /// from replaced styles and node facts (as a compatible style
    /// replacement does), and rebuild the style indices on their next read.
    pub fn ClearUpdatedObjects(&mut self) {
        if self.objects.is_empty() {
            return;
        }
        self.style_indices_stale = true;
    }

    pub fn Clear(&mut self) {
        self.objects.clear();
        self.source_objects = Arc::default();
        self.sticky_objects = Arc::default();
        self.sources.clear();
        self.style_sources.clear();
        self.style_indices_stale = false;
        self.fragment_identity_result = 0;
        // Handles of the dropped state stay readable, but the next
        // publication owns the FragmentData sidecar bindings.
        if let Some(state) = self.fragment_paint_state.take() {
            state.Supersede();
        }
    }
}
