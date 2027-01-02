#![allow(non_snake_case)]

use foundation::StableSort;
use memory_allocator::MemoryAllocator;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use foundation::{PaintInvalidationReason, TrustedIdentityHashMap as HashMap};
use layout::object::LayoutObject;
use layout::result::{FragmentId, FragmentKind, FragmentPaintAccess, FragmentPaintData, PaintFragmentCursor, PaintFragmentLease, PrePaintSlot};
use layout::values::NodeKind;
use layout_style::style::computed_style::ComputedStyle;
use paint_input_types::PaintResources;
use paint_input_types::layout_input::{Offset, Size};
use paint_input_types::paint_input::PaintCornerRadii;

use crate::compositing_reason_finder::CompositingReasonFinder;
use crate::cull_rect_updater::{CullRectUpdater, FragmentCullRects, ICullRectUpdater};
use crate::fragment_data::{PrePaintFragmentData, PrePaintWalkRecord};
use crate::object_paint_properties::ObjectPaintPropertySlot;
use crate::paint_invalidator::{IPaintInvalidator, PaintInvalidationInput, PaintInvalidator, PaintInvalidatorContext};
use paint_artifact::geometry_mapper::ResolveTransformReferenceRect;
use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, EffectAnimationState, EffectPaintPropertyNode, PaintBackfaceVisibility,
    PaintPropertyChangeType, PaintPropertyKey, PaintPropertyNodeStore, PaintPropertyOwner,
    PaintPropertyRole, TransformAnimationState, TransformPaintPropertyNode,
};

use crate::visit::FragmentPaintPropertyTreeBuilder;
use paint_properties::PropertyWriter;
use prepaint_data::slots::PaintPropertySlotNodeRef;
use paint_properties::{
    CanvasContentsContext, ChildContext, InheritedContext,
    Intersect, IsSvgLayoutChild, MaskAdjustedOpacityOf,
    SourceStyle, SyncPropertyIds, TransformAndOrigin, TransformPropertyRoles,
    TransformReferenceBoxForStyle,
};
pub use paint_properties::{
    ChildGeometryOrigin, FragmentGeometry, MaskAdjustedOpacityForStyle, PaintTreeNode,
    PixelSnappedRect, PropertyTreeState, ResolveChildGeometryOrigin,
    ResolveFragmentGeometry, ResolveMaskClipRect, ResolveReferenceClipPath, ResolveSvgClipText,
    SnapToPixel, SvgTransformToPixelSnappedBorderBox, SvgViewBoxTransform,
};
pub use paint_properties::{
    ChildTransformContext, IPaintPropertyTreeBuilder, PaintPropertyTreeBuilder, PaintPropertyUpdate,
};

/// Read-only source for one PrePaint pass. Topology always comes from source
/// PhysicalFragment/FragmentItem links.
///
/// The second field is the fragment's FragmentData paint sidecar once this
/// visit resolved it. Chromium's PrePaintTreeWalk reaches each FragmentData
/// once per visit through FragmentDataIterator (core/paint/
/// pre_paint_tree_walk.cc WalkLayoutObject) and then reads it directly; it
/// does not repeat the PhysicalBoxFragment::GetFragmentData lookup for every
/// field it reads.
#[derive(Clone, Copy)]
pub struct PaintFragmentSource<'a>(
    PaintFragmentCursor<'a>,
    Option<FragmentPaintAccess<'a>>,
);

/// A LocalFrameView's actual resident LayoutView and its lifetime lease.
/// The embedding supplies the owner fragment, never a copied child tree.
#[derive(Clone)]
pub struct EmbeddedLocalFrameView {
    owner_client: u64,
    root: PaintFragmentCursor<'static>,
    lease: PaintFragmentLease,
    cross_origin_to_parent: bool,
    blocking_wheel_targets: Arc<[u64]>,
}

impl EmbeddedLocalFrameView {
    pub fn new(
        owner: PaintFragmentCursor<'_>,
        layout: &layout::result::LayoutPaintOutput<'_>,
        cross_origin_to_parent: bool,
    ) -> Self {
        assert!(owner
            .ViewReplacedContent()
            .is_some_and(|content| content.is_layout_embedded_content));
        assert_ne!(owner.paint.DisplayItemClientId(), 0);
        // Exactly the same source-owner lease used by ResidentFragment. It
        // outlives every cursor installed in the cross-document PrePaint tree.
        Self {
            owner_client: owner.paint.DisplayItemClientId(),
            root: unsafe {
                std::mem::transmute::<PaintFragmentCursor<'_>, PaintFragmentCursor<'static>>(
                    layout.PaintCursor(),
                )
            },
            lease: layout.PaintLease(),
            cross_origin_to_parent,
            blocking_wheel_targets: Arc::from([]),
        }
    }

    pub fn Root(&self) -> PaintFragmentCursor<'_> {
        self.root
    }
    /// Whether this frame is cross-origin to its parent frame
    /// (FramePainter paints it privacy-preserving).
    /// The DisplayItemClient id of the LayoutEmbeddedContent that embeds it.
    pub fn OwnerClient(&self) -> u64 {
        self.owner_client
    }
    pub fn CrossOriginToParent(&self) -> bool {
        self.cross_origin_to_parent
    }
    pub fn WithBlockingWheelEventHandlerTargets(mut self, targets: Arc<[u64]>) -> Self {
        self.blocking_wheel_targets = targets;
        self
    }
}

impl<'a> PaintFragmentSource<'a> {
    pub fn FromCursor(cursor: PaintFragmentCursor<'a>) -> Self {
        Self(cursor, None)
    }

    /// This source with its FragmentData sidecar resolved once for the
    /// visit (FragmentDataIterator). The sidecar address is stable for the
    /// publication the cursor belongs to.
    pub(crate) fn Resolved(self) -> Self {
        if self.1.is_some() {
            return self;
        }
        Self(self.0, Some(self.0.ResolvePaintData()))
    }

    fn Id(self) -> FragmentId<'a> {
        self.1.unwrap_or_else(|| self.0.ResolvePaintData()).Id(self.0)
    }

    /// PrePaint is the sole lifecycle writer. The mutable borrow ends
    /// before descending into children or reading the payload again.
    fn WriteFragmentPaintData<T>(self, id: FragmentId<'_>, edit: impl FnOnce(&mut FragmentPaintData) -> T) -> T {
        unsafe { self.0.WriteFragmentPaintData(id, edit) }.expect("current PrePaint occurrence")
    }

    pub(crate) fn PrePaintSlot(self) -> Option<&'a PrePaintSlot> {
        match self.1 {
            Some(data) => Some(data.PrePaintSlot()),
            None => self.0.PrePaintSlot(),
        }
    }

    fn PrePaintData(self) -> Option<&'a PrePaintFragmentData> {
        self.PrePaintSlot()?.Get::<PrePaintFragmentData>()
    }

    /// Source: pre_paint_tree_walk.cc:418-436. Read the visited object's
    /// dirty bits through the FragmentData this visit already reached
    /// (Resolved), without resolving the sidecar a second time.
    pub(crate) unsafe fn ReadPrePaintInvalidationForVisit(self) -> Self {
        let resolved = self.Resolved();
        let data = resolved.1.expect("resolved above");
        unsafe { resolved.0.ReadPrePaintInvalidationForResolvedVisit(data) };
        resolved
    }

    pub fn PaintData(self) -> &'a FragmentPaintData {
        match self.1 {
            // The sidecar lives on the owner's FragmentData for the whole
            // publication this cursor's lease keeps alive.
            Some(data) => data.PaintData(),
            None => self.0.PaintData(),
        }
    }

    pub fn Children(self) -> impl Iterator<Item = Self> + 'a {
        self.0.Children().into_iter().map(|child| Self(child, None))
    }

    pub fn Cursor(self) -> PaintFragmentCursor<'a> {
        self.0
    }
}

impl<'a> std::ops::Deref for PaintFragmentSource<'a> {
    type Target = FragmentPaintData;

    fn deref(&self) -> &Self::Target {
        match self.1 {
            Some(data) => data.PaintData(),
            None => &self.0,
        }
    }
}
use paint_artifact::PaintRect;

/// PaintLayer::PreviousPaintResult (paint_layer.h:400-405), written by
/// PaintLayerPainter::Paint (paint_layer_painter.cc:589-596). Only a
/// painting layer has a previous result for its own cull decision.
fn PreviousPaintResult(
    cursor: PaintFragmentCursor<'_>,
    is_paint_layer: bool,
) -> paint_artifact::PaintResult {
    if is_paint_layer {
        if let Some(layer) = cursor.OwnPaintLayer() {
            return layer.PreviousPaintResult();
        }
    }
    paint_artifact::PaintResult::kMayBeClippedByCullRect
}

/// Source: `cull_rect_updater.cc:44-48,51-64`.
///
/// A changed cull rect exposes potentially unrecorded pixels only when the
/// previous traversal reported that it may have clipped this layer.
pub(crate) fn CullRectChangeNeedsRepaint(
    previous_result: paint_artifact::PaintResult,
    old_self: Option<Option<PaintRect>>,
    old_contents: Option<Option<PaintRect>>,
    new_self: Option<PaintRect>,
    new_contents: Option<PaintRect>,
) -> bool {
    previous_result == paint_artifact::PaintResult::kMayBeClippedByCullRect
        && (old_self.is_some_and(|old| old != new_self)
            || old_contents.is_some_and(|old| old != new_contents))
}

// Source: cull_rect_updater.cc:44-49, paint_layer.cc:2688-2695.
// Revisit the layer's subsequence to discover items entering or leaving
// the cull rect. PaintLayer::SetNeedsRepaint invalidates the layer client
// itself, leaving unchanged drawing and selection clients cacheable.
pub(crate) fn SetLayerNeedsRepaintOnCullRectChange(fragment: &FragmentPaintData) {
    fragment.paint.SetPaintingLayerNeedsRepaint();
}

/// Source: PaintPropertyTreeBuilderContext::fixed_position (paint_property_
/// tree_builder.cc:3837-3854, UpdateOutOfFlowContext of the LayoutView): the
/// context a fixed-to-view descendant is built in.
struct RootFixedPositionContext {
    /// context_.fixed_position.paint_offset: the LayoutView's LOCAL paint
    /// offset (zero for the top document's).
    paint_offset: Offset,
    /// The cull rect a fixed-to-view descendant inherits: the LayoutView's
    /// contents clip chain mapped into `properties.nodes.transform`.
    cull: Option<PaintRect>,
    properties: PropertyTreeState,
    scroll_translation: Option<Arc<TransformPaintPropertyNode>>,
}
/// The effect state one paint-state occurrence of a LayoutObject gives its
/// logical (out-of-flow) children: its border-box effect node and id.
#[derive(Clone)]
struct LogicalEffectContext {
    fragment_instance_id: u64,
    fragmentainer: u64,
    effect: Arc<EffectPaintPropertyNode>,
    effect_id: u64,
}

fn HasOwnPropertyRole(node: &PaintTreeNode<'_>, role: PaintPropertyRole) -> bool {
    node.HasOwnPropertyRole(role)
}

// Source: paint_property_tree_builder.cc:2632-2633,2713-2730. Chromium
// compares only ObjectPaintProperties::Filter's own operation list. An
// ancestor's inherited tainted-subtree bit must not make this object look as
// though its own Filter changed taint.
pub(crate) fn OwnFilterOriginTainted(node: &PaintTreeNode<'_>) -> bool {
    HasOwnPropertyRole(node, PaintPropertyRole::Filter)
        && paint_artifact::property_cell::with_access(|access| {
            node.properties.nodes.effect.state(access).filters.origin_tainted()
        })
}

pub(crate) fn FilterTaintChanged(was_origin_tainted: bool, current: &PaintTreeNode<'_>) -> bool {
    was_origin_tainted != OwnFilterOriginTainted(current)
}

pub use crate::PrePaintUpdateStats;

/// Canonical ObjectPaintProperties snapshots changed by Blink's pending
/// transform/opacity update path. The lifecycle identity is retained; these
/// values are ready for PaintArtifactCompositor's direct update methods.
#[derive(Clone, Debug, Default)]
pub struct DirectCompositedAnimationPropertyUpdate {
    pub transforms: Vec<Arc<TransformPaintPropertyNode>>,
    pub effects: Vec<Arc<EffectPaintPropertyNode>>,
    pub bindings: Vec<CompositedAnimationPropertyBinding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositedAnimationProperty {
    Transform,
    Opacity,
}

#[derive(Clone, Copy, Debug)]
pub struct CompositedAnimationPropertyBinding {
    pub node_id: u64,
    pub property: CompositedAnimationProperty,
    pub element_id: foundation::CompositorElementId,
    pub reference_box: Option<Size>,
    pub is_for_svg_child: bool,
}

impl CompositedAnimationPropertyBinding {
    // ComputedStyleUtils::ReferenceBoxForTransform, as consumed by
    // CompositorAnimations (compositor_animations.cc:1015-1021). Use the
    // same local CSS box as TransformAndOrigin. SVG descendants without
    // a CSS layout box need their own SVG reference geometry.
    pub fn Transform(
        node_id: u64,
        element_id: foundation::CompositorElementId,
        cursor: PaintFragmentCursor<'_>,
    ) -> Option<Self> {
        let fragment = cursor.PaintData();
        let is_for_svg_child = IsSvgLayoutChild(fragment.paint.SourceKind());
        let reference_box = if is_for_svg_child {
            // A missing SVG binding prevents cc from replacing a matrix
            // containing a viewport or <use> transform, even for px curves.
            let reference = paint_properties::SvgTransformAnimationReferenceBox(
                fragment.GetLayoutObject()?,
            )?;
            Some(Size {
                width: f64::from(reference.width()),
                height: f64::from(reference.height()),
            })
        } else {
            fragment.Style().map(|style| {
                ResolveTransformReferenceRect(
                    TransformReferenceBoxForStyle(style),
                    fragment.ViewSize(),
                    fragment.Borders(),
                    fragment.Padding(),
                ).size
            })
        };
        Some(Self {
            node_id,
            property: CompositedAnimationProperty::Transform,
            element_id,
            reference_box,
            is_for_svg_child,
        })
    }
}

/// Component instances survive navigation. The fragment leases, live
/// property nodes and all incremental proofs belong to just one document.
pub struct PrePaintTreeWalk {
    pub(crate) property_builder: Box<dyn IPaintPropertyTreeBuilder>,
    paint_invalidator: Box<dyn IPaintInvalidator>,
    pub(crate) cull_rect_updater: Box<dyn ICullRectUpdater>,
    pub(crate) document: PrePaintDocument,
}

pub(crate) struct PrePaintDocument {
    page: Option<layout::result::PrintPageContent>,
    page_properties: Option<crate::pagination::PageProperties>,
    pub next_property_id: u64,
    pub property_node_store: PaintPropertyNodeStore,
    visual_viewport_state: Option<paint_artifact::PaintVisualViewportState>,
    visual_viewport_scroll_offset:
        Option<(foundation::CompositorElementId, gfx::Vector2dF)>,
    /// The slot keys `RegisterProperty` handed out in this pass.
    property_keys: BTreeMap<u64, PaintPropertyKey, MemoryAllocator>,
    /// The Layout result the last committed walk visited and the root of its
    /// fragment tree. Every value PrePaint produced lives in that result's
    /// FragmentData; the lease keeps the root cursor (and the occurrences the
    /// between-walk queries reach from it) alive.
    retained_source_lease: Option<PaintFragmentLease>,
    retained_root: Option<PaintFragmentCursor<'static>>,
    /// The same pair for the walk in progress until CommitWalk.
    pending_source_lease: Option<PaintFragmentLease>,
    pending_root: Option<PaintFragmentCursor<'static>>,
    /// The walk's lease names a different Paint publication state than the
    /// last committed walk's: no FragmentData of the preceding state is
    /// reachable, so the walk visits every object.
    source_owner_changed: bool,
    /// The walk's lease names a replacement LayoutResult (or a different
    /// state); every visited object re-reads the wheel-handler registry.
    source_result_changed: bool,
    /// Walk-scoped: no subtree may be skipped (first walk, a replacement
    /// publication state, a viewport or document resource change).
    full_walk: bool,
    /// A walk visited this document at least once.
    walked_once: bool,
    viewport: Option<PaintRect>,
    pub(crate) viewport_properties: PropertyTreeState,
    root_fixed_position: Option<RootFixedPositionContext>,
    local_frame_views: HashMap<u64, EmbeddedLocalFrameView>,
    root_blocking_wheel_targets: Arc<[u64]>,
    active_blocking_wheel_targets: Arc<[u64]>,
    retained_local_frame_leases: Vec<PaintFragmentLease>,
    local_frame_sources_changed: bool,
    local_frame_depth: u32,
    /// The ScopedDisplayItemFragment of the object being visited
    /// (core/paint/box_fragment_painter.cc:394-403,
    /// core/paint/paint_layer_painter.cc:776-778). Set by the parent before
    /// each child visit; `None` outside a walk.
    display_item_fragment_scope: Option<u32>,
    /// The fragmentainer identity of the object being visited
    /// (PrePaintTreeWalk's `fragmentainer_idx`; 0 outside any). Set by the
    /// parent before each child visit; `None` outside a walk.
    fragmentainer_scope: Option<u64>,
    completed_local_frame_prepaint: HashSet<u64>,
    // Source: core/paint/paint_property_tree_builder.cc:4692-4701.
    requires_main_thread_for_background_attachment_fixed: Option<bool>,
    /// The (slot id, key) of every property slot registered by the builds
    /// in progress (BuildNode drains its own range into NodeCache::own_keys),
    /// and the change each in-place slot update reported.
    pub(crate) own_key_log: Vec<(u64, PaintPropertyKey), MemoryAllocator>,
    pub(crate) own_change_log: Vec<PaintPropertyChangeType, MemoryAllocator>,
    /// Decision D2: the logical out-of-flow effect parent is found in the
    /// builder context. Every visited paint-state occurrence of a
    /// LayoutObject (by node id) records the effect state its logical
    /// children inherit; the entries of clean occurrences stay valid.
    logical_effect_contexts: HashMap<u64, Vec<LogicalEffectContext>>,
    /// Walk-scoped: node ids whose logical effect context this walk created
    /// or changed; their out-of-flow logical children are fixed up after it.
    logical_effects_changed: HashSet<u64>,
    /// Node ids of the paint-state-establishing physical ancestors of the
    /// object being visited (0 for one that establishes none).
    physical_ancestor_ids: Vec<u64, MemoryAllocator>,
    /// DisplayItemClient ids of the objects on the walk's stack.
    walk_ancestors: Vec<u64>,
    /// Walk-scoped: objects the walk must reach even when no dirty bit leads
    /// to them, with their ancestors: the deferred transform updates the
    /// direct path could not apply (LocalFrameView::ExecuteAllPendingUpdates),
    /// the embedded local frame
    /// owners and the display-locked objects with a pending child walk.
    must_visit_clients: HashSet<u64>,
    /// The local frame owners and their ancestors the last walk reached.
    local_frame_ancestors: HashSet<u64>,
    next_local_frame_ancestors: HashSet<u64>,
    /// DisplayLockContext::SetNeedsPrePaintSubtreeWalk: display-locked
    /// objects whose blocked children must be walked with a forced context
    /// once the lock opens, with the clients of their ancestors.
    pending_display_lock_walks: HashMap<u64, Vec<u64>>,
    /// Walk-scoped: the pending child walks of the preceding walks; an entry
    /// the walk does not reach (its object left the tree) is dropped.
    previous_display_lock_walks: HashMap<u64, Vec<u64>>,
    /// The document's paint resources at the last walk, and those of each
    /// embedded local frame by owner client.
    last_document_resources: Option<Arc<PaintResources>>,
    last_frame_resources: HashMap<u64, Arc<PaintResources>>,
    /// Whether the last outline pass found an inline outline continuation
    /// group, and whether this walk visited an object of one. Only grouped
    /// inline outlines are prepared (every other outline is collected at
    /// paint time from the live fragment, as BoxFragmentPainter::
    /// PaintOutline reads LayoutObject::OutlineRects in Chromium).
    inline_outline_groups: bool,
    visited_inline_outline: bool,
    pub stats: PrePaintUpdateStats,
    intersection_observation_state:
        dom_values::intersection_observation_state::IntersectionObservationState,
    /// Visited objects whose paint flags this walk consumed. Chromium clears
    /// them once per object after WalkLayoutObject handled every fragment of
    /// it (pre_paint_tree_walk.cc:1584-1585); PrePaint reads the bits at each
    /// fragment's visit, so they are cleared after the walk.
    deferred_paint_flag_clears: Vec<*const FragmentPaintData>,
    /// Walks that visited objects (and so cleared their paint flags), and
    /// that count when Paint last recorded an artifact.
    consuming_walks: u64,
    recorded_consuming_walks: u64,
    /// Slots a visited object no longer owns (ObjectPaintProperties::Clear*,
    /// object_paint_properties.h:86); released at the end of the walk unless
    /// another object registered the same key.
    released_property_keys: Vec<PaintPropertyKey, MemoryAllocator>,
    /// DisplayItemClient id -> the visited occurrence carrying it, kept by
    /// the walk for the committed paint's client validation
    /// (committed_paint_clients; paint_controller.cc:127-143).
    pub(crate) committed_clients: crate::committed_paint_clients::CommittedClientDirectory,
    /// A property value changed in place outside a walk (a retained sticky
    /// update, a direct composited animation update) since the last walk:
    /// the cull rects PrePaint mapped through it are stale, so the next walk
    /// rebuilds every object it visits instead of deriving its children's
    /// context (Rechrom's stand-in for CullRectUpdater::PaintPropertiesChanged
    /// marking the affected layers NeedsCullRectUpdate).
    properties_changed_outside_walk: bool,
    /// Walk-scoped: the walk root's inherited context (the viewport nodes)
    /// changed value since the walk began.
    root_context_changed: bool,
    /// Walk-scoped: objects the walk must build although nothing dirtied
    /// them (deferred transform updates the direct path could not apply).
    must_build_clients: HashSet<u64>,
    /// The local root LocalFrameView's GetLayoutShiftTracker() geometry half
    /// (layout_shift_tracker) and its layout shift root (the LayoutView's
    /// LocalBorderBoxProperties, layout_shift_tracker.cc:294-297).
    layout_shift: crate::layout_shift_tracker::LayoutShiftFrame,
    /// Each embedded child LocalFrameView's tracker, by its owner's
    /// DisplayItemClient.
    layout_shift_subframes: HashMap<u64, crate::layout_shift_tracker::LayoutShiftFrame>,
    /// Walk-scoped: the owner clients of the embedded frames the walk is
    /// inside, innermost last (empty in the local root's document).
    layout_shift_frame_stack: Vec<u64, MemoryAllocator>,
    /// Walk-scoped: the layout shift context of each object on the walk's
    /// stack (PaintInvalidatorContext's parent_context and the tree
    /// builder's layout shift root deltas its children inherit).
    layout_shift_parents: Vec<crate::layout_shift_tracker::LayoutShiftContext, MemoryAllocator>,
    /// Blink's device scale factor over Rechrom's DIPs for this walk.
    layout_shift_device_scale: f64,
    /// NotifyPrePaintFinished's reports of the walks since the paint engine
    /// last took them, one per frame and walk.
    layout_shift_reports: Vec<crate::layout_shift_tracker::LayoutShiftReport>,
}

impl Default for PrePaintTreeWalk {
    fn default() -> Self {
        Self::default_in(MemoryAllocator::default())
    }
}

impl PrePaintTreeWalk {
    /// Keep the standard child selection here for both Page and standalone Paint.
    pub fn default_in(owner: MemoryAllocator) -> Self {
        Self::new(
            owner,
            Box::new(PaintPropertyTreeBuilder),
            Box::new(PaintInvalidator::default()),
            Box::new(CullRectUpdater),
        )
    }

    pub fn new(
        owner: MemoryAllocator,
        property_builder: Box<dyn IPaintPropertyTreeBuilder>,
        paint_invalidator: Box<dyn IPaintInvalidator>,
        cull_rect_updater: Box<dyn ICullRectUpdater>,
    ) -> Self {
        Self {
            property_builder,
            paint_invalidator,
            cull_rect_updater,
            document: PrePaintDocument::new_in(owner),
        }
    }

    pub fn ResetForDocument(&mut self, owner: MemoryAllocator) {
        // Release component references while the old Layout leases are live.
        self.property_builder.ResetForDocument();
        self.paint_invalidator.ResetForDocument();
        self.cull_rect_updater.ResetForDocument();
        self.document = PrePaintDocument::new_in(owner);
    }

    pub fn Stats(&self) -> &PrePaintUpdateStats { &self.document.stats }
    pub fn NextPropertyId(&self) -> u64 { self.document.next_property_id }
}

impl PrePaintDocument {
    fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            page: None,
            page_properties: None,
            next_property_id: 1,
            property_node_store: PaintPropertyNodeStore::new_in(owner.clone()),
            visual_viewport_state: None,
            visual_viewport_scroll_offset: None,
            property_keys: BTreeMap::new_in(owner.clone()),
            retained_source_lease: None,
            retained_root: None,
            pending_source_lease: None,
            pending_root: None,
            source_owner_changed: false,
            source_result_changed: false,
            full_walk: true,
            walked_once: false,
            viewport: None,
            viewport_properties: PropertyTreeState::default(),
            root_fixed_position: None,
            local_frame_views: HashMap::default(),
            root_blocking_wheel_targets: Arc::from([]),
            active_blocking_wheel_targets: Arc::from([]),
            retained_local_frame_leases: Vec::new(),
            local_frame_sources_changed: false,
            local_frame_depth: 0,
            display_item_fragment_scope: None,
            fragmentainer_scope: None,
            completed_local_frame_prepaint: HashSet::new(),
            requires_main_thread_for_background_attachment_fixed: None,
            own_key_log: Vec::new_in(owner.clone()),
            own_change_log: Vec::new_in(owner.clone()),
            logical_effect_contexts: HashMap::default(),
            logical_effects_changed: HashSet::new(),
            physical_ancestor_ids: Vec::new_in(owner.clone()),
            walk_ancestors: Vec::new(),
            must_visit_clients: HashSet::new(),
            local_frame_ancestors: HashSet::new(),
            next_local_frame_ancestors: HashSet::new(),
            pending_display_lock_walks: HashMap::default(),
            previous_display_lock_walks: HashMap::default(),
            last_document_resources: None,
            last_frame_resources: HashMap::default(),
            inline_outline_groups: true,
            visited_inline_outline: false,
            stats: PrePaintUpdateStats::default(),
            intersection_observation_state: Default::default(),
            deferred_paint_flag_clears: Vec::new(),
            consuming_walks: 0,
            recorded_consuming_walks: 0,
            released_property_keys: Vec::new_in(owner.clone()),
            committed_clients: crate::committed_paint_clients::CommittedClientDirectory::new_in(owner.clone()),
            properties_changed_outside_walk: false,
            root_context_changed: true,
            must_build_clients: HashSet::new(),
            layout_shift: Default::default(),
            layout_shift_subframes: Default::default(),
            layout_shift_frame_stack: Vec::new_in(owner.clone()),
            layout_shift_parents: Vec::new_in(owner.clone()),
            layout_shift_device_scale: 1.0,
            layout_shift_reports: Vec::new(),
        }
    }
}

/// The intersection of the rects of `clip` and its ancestor clips (up to,
/// not including, the root sentinel), each mapped from its local transform
/// space into `transform`'s (GeometryMapper::SourceToDestinationRect); None
/// when no clip of the chain has a rect.
fn ClipChainRectIn(
    clip: &Arc<ClipPaintPropertyNode>,
    transform: &TransformPaintPropertyNode,
) -> Option<PaintRect> {
    paint_artifact::property_cell::with_access(|access| {
        let mut result: Option<PaintRect> = None;
        let mut current = clip;
        while let Some(parent) = current.Parent(access) {
            let state = current.state(access);
            if let Some(mapped) = state.rect.and_then(|rect| {
                paint_artifact::geometry_mapper::SourceToDestinationRect(
                    &state.local_transform_space,
                    transform,
                    rect,
                )
            }) {
                result = Some(result.map_or(mapped, |clip| Intersect(clip, &mapped)));
            }
            current = parent;
        }
        result
    })
}

/// GeometryMapper::LocalToAncestorClipRect(local, ancestor)'s rect: the
/// clips of `clip`'s chain below `ancestor` (or below the root sentinel when
/// `ancestor` is not on the chain), each mapped into `transform`'s space;
/// None when none of them has a rect.
fn ClipChainRectInUntil(
    clip: &Arc<ClipPaintPropertyNode>,
    ancestor: Option<&Arc<ClipPaintPropertyNode>>,
    transform: &TransformPaintPropertyNode,
) -> Option<PaintRect> {
    paint_artifact::property_cell::with_access(|access| {
        let mut result: Option<PaintRect> = None;
        let mut current = clip;
        while let Some(parent) = current.Parent(access) {
            if ancestor.is_some_and(|ancestor| Arc::ptr_eq(ancestor, current)) {
                break;
            }
            let state = current.state(access);
            if let Some(mapped) = state.rect.and_then(|rect| {
                paint_artifact::geometry_mapper::SourceToDestinationRect(
                    &state.local_transform_space,
                    transform,
                    rect,
                )
            }) {
                result = Some(result.map_or(mapped, |clip| Intersect(clip, &mapped)));
            }
            current = parent;
        }
        result
    })
}

/// The effect state `node` gives its logical children when it is a
/// paint-state occurrence of a LayoutObject (ResolveLogicalParentOccurrence's
/// candidates), inside `fragmentainer`.
fn LogicalEffectContextOf(node: &PaintTreeNode<'_>, fragmentainer: u64) -> Option<LogicalEffectContext> {
    let fragment = node.fragment.as_deref()?;
    (fragment.ViewNodeId() != 0
        && fragment.paint.HasSource()
        && fragment.ViewEstablishesPaintState())
    .then(|| LogicalEffectContext {
        fragment_instance_id: fragment.ViewFragmentInstanceId(),
        fragmentainer,
        effect: node.properties.nodes.effect.clone(),
        effect_id: node.properties.effect_id,
    })
}

/// Decision D2 applies to the out-of-flow box's own occurrence only.
/// Source: paint_property_tree_builder.cc:3957-3978 (UpdatePaintOffset):
/// only `object_.IsBoxModelObject()` with an absolute or fixed position
/// switches to its containing-block context; its descendants inherit the
/// box's own context. A line box item names its container as LayoutObject
/// (fragment_item.cc:118-121, `layout_object_(line.ContainerLayoutObject())`)
/// and a LayoutText shares its parent's ComputedStyle (text.cc:429-442,
/// `layout_text->SetStyle(new_style)`), so neither may be taken as the
/// out-of-flow object by its style: a line inside an out-of-flow box (its
/// text, a ::before's generated content) would otherwise take the logical
/// parent's effect and escape the box's own opacity or filter.
fn IsOutOfFlowBoxOccurrence(fragment: &FragmentPaintData) -> bool {
    fragment.ViewEstablishesPaintState()
        && fragment
            .GetLayoutObject()
            .is_some_and(|object| object.StyleRef().HasOutOfFlowPosition())
}


// LayoutSVGHiddenContainer::Paint is a subtree boundary. Preserve its
// descendants in immutable Layout snapshots for resource consumers, but do
// not create ordinary paint owners, properties, or reparentable paint layers.
// Source PrePaint also walks hidden resource subtrees, with independent
// property context. Ordinary Paint skips their entry; resource Paint borrows it.
fn OrdinaryPaintSourceChildren<'a>(
    fragment: PaintFragmentSource<'a>,
) -> impl Iterator<Item = PaintFragmentSource<'a>> {
    fragment.Children()
}

/// Source: PrePaintTreeWalk::PrePaintTreeWalkContext and the parts of
/// PaintPropertyTreeBuilderContext that cross from a parent's visit to a
/// child's (pre_paint_tree_walk.h:60-140, paint_property_tree_builder.h).
/// A stack value of one Walk; nothing of it is retained.
struct WalkContext {
    /// The tree builder context the object is built with.
    inherited: InheritedContext,
    /// The parent's PaintInvalidatorContext.
    invalidation: PaintInvalidatorContext,
    /// force_subtree_update_reasons with isolation piercing: an ancestor
    /// added or removed one of its property nodes or changed its filter
    /// taint, so no descendant may be skipped. In-place value changes do
    /// not force (see WalkObject).
    force_subtree: bool,
    /// The context the parent hands its children differs from the one its
    /// previous build handed them (ChildContextDigest), or the inherited
    /// context has no previous value to compare with.
    context_changed: bool,
    /// Only the parent's contents cull rect differs from the one its
    /// previous visit handed the children (CullRectUpdater's
    /// force_update_children, cull_rect_updater.cc:393-435): the child
    /// updates its own cull rects, and needs no property update for it.
    cull_changed: bool,
    /// The parent's contents cull rect before this walk rebuilt it: the
    /// previous cull rect of a child without its own stored rects.
    old_parent_contents_cull: Option<Option<PaintRect>>,
    /// The auto dark mode pause an SVG root ancestor established.
    auto_dark_mode_paused: bool,
}

/// What one occurrence's visit (or skipped subtree) hands its parent.
#[derive(Clone, Copy, Default)]
struct VisitResult {
    /// Upward result of TableCellPaintInvalidator (Chromium mutates the
    /// already visited row/section/table clients through parent contexts).
    table_cell_geometry_changed: bool,
    subtree_inherits_cull: bool,
    subtree_has_out_of_flow: bool,
}

/// Whether the object's own outline paints anything: a non-none outline
/// style, a positive width and a visible color, read from the live style
/// (`style.HasOutline()` with the painter's
/// `VisitedDependentColor(GetCSSPropertyOutlineColor())`).
fn HasPaintedOutline(style: &ComputedStyle) -> bool {
    use layout_style::style::visited_dependent_color::{VisitedDependentColorFast, ColorLonghand};
    style.OutlineStyle() != style_values::EBorderStyle::kNone
        && *style.OutlineWidth() as f64 > 0.0
        && VisitedDependentColorFast(style, ColorLonghand::kOutlineColor).Alpha() > 0.0
}

/// The values of an occurrence's previous visit the builder and the
/// invalidators compare against, read from its FragmentData before this
/// visit's build replaces them (Chromium reads fragment_data_.PaintOffset()
/// and the existing ObjectPaintProperties nodes the same way).
struct PreviousVisit {
    record: PrePaintWalkRecord,
    /// FragmentData::PaintOffset(), LOCAL to the LocalBorderBox transform
    /// (PaintInvalidator's `context_.old_paint_offset`,
    /// paint_invalidator.cc:55-75).
    paint_offset: Offset,
    had_paint_offset_translation: bool,
    self_cull_rect: Option<PaintRect>,
    contents_cull_rect: Option<PaintRect>,
    /// Its own Filter's operations were origin-tainted
    /// (paint_property_tree_builder.cc:2632-2633,2713-2730).
    filter_origin_tainted: bool,
    /// The roles of its ObjectPaintProperties slots.
    roles: Vec<PaintPropertyRole>,
    gap_rules: Option<Arc<layout::result::GapRulePaintData>>,
    /// The values of its property nodes the layout shift root deltas read,
    /// before this visit's build updates the live nodes in place
    /// (PaintPropertyTreeBuilder::InitPaintProperties, `was_layout_shift_root`,
    /// `old_scroll_offset`).
    layout_shift_values: crate::layout_shift_tracker::LayoutShiftPropertyValues,
}

impl PreviousVisit {
    fn Of(
        data: &PrePaintFragmentData,
        parent_contents_cull: Option<Option<PaintRect>>,
        object: Option<&LayoutObject>,
    ) -> Self {
        let record = *data.WalkRecord();
        let (self_cull_rect, contents_cull_rect) = StoredCullRects(data, parent_contents_cull);
        let properties = data.PaintProperties();
        Self {
            record,
            paint_offset: FragmentPaintOffset(data),
            had_paint_offset_translation: properties
                .is_some_and(|properties| properties.PaintOffsetTranslation().is_some()),
            self_cull_rect,
            contents_cull_rect,
            filter_origin_tainted: properties
                .and_then(|properties| properties.Filter())
                .is_some_and(|filter| {
                    paint_artifact::property_cell::with_access(|access| {
                        filter.state(access).filters.origin_tainted()
                    })
                }),
            roles: properties.map_or_else(Vec::new, |properties| {
                properties
                    .Slots()
                    .filter_map(ObjectPaintPropertySlot::Role)
                    .collect()
            }),
            gap_rules: data.PreviousGapRules().cloned(),
            layout_shift_values: crate::layout_shift_tracker::LayoutShiftPropertyValues::Of(
                object, properties,
            ),
        }
    }
}

/// FragmentData::PaintOffset() (fragment_data.h:32-38) as an Offset: the
/// LayoutUnit offset LOCAL to the occurrence's LocalBorderBox transform.
pub(crate) fn FragmentPaintOffset(data: &PrePaintFragmentData) -> Offset {
    let offset = data.PaintOffset();
    Offset {
        x: offset.left.ToDouble(),
        y: offset.top.ToDouble(),
    }
}

/// The (cull rect, contents cull rect) an occurrence's last visit stored, as
/// PreviousVisit reads them: a PaintLayer object's FragmentData rects, or a
/// non-layer object's own rects (RechromPaintData), or else its paint
/// parent's contents cull rect.
fn StoredCullRects(
    data: &PrePaintFragmentData,
    parent_contents_cull: Option<Option<PaintRect>>,
) -> (Option<PaintRect>, Option<PaintRect>) {
    if data.WalkRecord().layer_cull_rects {
        (data.GetCullRect().Rect(), data.GetContentsCullRect().Rect())
    } else {
        match data
            .RechromPaint()
            .Rare()
            .and_then(|rare| rare.non_layer_cull_rects)
        {
            Some(rects) => rects,
            None => {
                let cull = parent_contents_cull.flatten();
                (cull, cull)
            }
        }
    }
}

/// The single occurrence of the object `chain[0]` and its paint ancestors
/// (root first, its paint parent last), found from `root` through the
/// fragments of its LayoutObject ancestors `chain[1..]` and the fragments
/// that have no client (line boxes). Chromium reaches the LayoutObject
/// through its pointer; None when the object has no occurrence there or
/// more than one (IsFragmented).
fn FindPendingTransformOccurrence<'a>(
    root: PaintFragmentCursor<'a>,
    chain: &[u64],
) -> Option<(Vec<PaintFragmentCursor<'a>>, PaintFragmentCursor<'a>)> {
    fn visit<'a>(
        node: PaintFragmentCursor<'a>,
        chain: &[u64],
        path: &mut Vec<PaintFragmentCursor<'a>>,
        found: &mut Option<(Vec<PaintFragmentCursor<'a>>, PaintFragmentCursor<'a>)>,
        count: &mut usize,
    ) {
        path.push(node);
        for child in node.Children() {
            if *count > 1 {
                break;
            }
            let Some(fragment) = child.PaintDataOption() else {
                continue;
            };
            let client = fragment.paint.DisplayItemClientId();
            if client == chain[0] {
                *count += 1;
                if found.is_none() {
                    *found = Some((path.clone(), child));
                }
            } else if client == 0 || chain[1..].contains(&client) {
                visit(child, chain, path, found, count);
            }
        }
        path.pop();
    }
    if chain.is_empty() {
        return None;
    }
    let mut found = None;
    let mut count = 0;
    visit(root, chain, &mut Vec::new(), &mut found, &mut count);
    if count == 1 { found } else { None }
}

// Indices of PrePaintUpdateStats::clean_rejects (crate::PRE_PAINT_CLEAN_REJECT_FIELDS).
const CLEAN_REJECT_FORCED: usize = 0;
const CLEAN_REJECT_OWN_PROPERTY: usize = 1;
const CLEAN_REJECT_OWN_LAYOUT: usize = 2;
const CLEAN_REJECT_WALK_STATE: usize = 3;
const CLEAN_REJECT_RECORD_OWNER: usize = 4;
const CLEAN_REJECT_RECORD_GEOMETRY: usize = 5;
const CLEAN_REJECT_PROPERTY_CHANGE: usize = 6;
const CLEAN_REJECT_SUBPIXEL_DELTA: usize = 7;

// Indices of PrePaintUpdateStats::skip_rejects (crate::PRE_PAINT_SKIP_REJECT_FIELDS).
const SKIP_REJECT_FORCED: usize = 0;
const SKIP_REJECT_OWN: usize = 1;
const SKIP_REJECT_DESCENDANTS: usize = 2;
const SKIP_REJECT_WALK_STATE: usize = 3;
const SKIP_REJECT_RECORD_OWNER: usize = 4;
const SKIP_REJECT_RECORD_GEOMETRY: usize = 5;
const SKIP_REJECT_WHEEL_INSIDE: usize = 6;
const SKIP_REJECT_NO_DATA: usize = 7;

/// The PhysicalFragment (or FragmentItem and container) a cursor names, as
/// addresses: the identity a skipped subtree's root must keep (a clean
/// FragmentData keeps naming the fragment the walk visited). A box fragment
/// a FragmentItem links (an atomic inline) shares that item's FragmentData
/// and names the item the walk reaches it through (PaintOccurrence).
pub(crate) fn WalkedOwner(cursor: PaintFragmentCursor<'_>) -> (usize, usize) {
    use layout::result::FragmentCursor;
    match cursor.PaintOccurrence().Cursor() {
        FragmentCursor::Physical { fragment, .. } => (fragment as *const _ as usize, 0),
        FragmentCursor::Inline {
            item, container, ..
        } => (item as *const _ as usize, container as *const _ as usize),
        #[allow(unreachable_patterns)]
        _ => (0, 0),
    }
}

/// A fingerprint of the context a builder hands its children (ChildContext
/// without the wheel-handler bits, which the skip test reads directly): what
/// PrePaintTreeWalk::NeedsTreeBuilderContextUpdate compares. Property nodes
/// enter by identity, as Chromium's PaintPropertyTreeBuilderFragmentContext
/// names them: a node updated in place keeps it, and the children's
/// FragmentData keeps naming the live node with its new value. The paint
/// offset, which the children store in their FragmentData, enters by value,
/// so a subtree is revisited only as far as these values actually differ.
/// The contents cull rect is not part of the digest: the walk record keeps
/// it by value (`child_cull`), and a change of only that value updates the
/// children's cull rects without a property update (CullRectUpdater's
/// force_update_children, cull_rect_updater.cc:393-435).
fn ChildContextDigest(context: &ChildContext) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let h = &mut hasher;
    // `+ 0.0` folds -0.0 into 0.0: a derived context and a built one name
    // the same offset whatever the sign of a zero.
    fn offset(h: &mut impl Hasher, value: Offset) {
        (value.x + 0.0).to_bits().hash(h);
        (value.y + 0.0).to_bits().hash(h);
    }
    fn state(h: &mut impl Hasher, value: &PropertyTreeState) {
        value.transform_id.hash(h);
        value.clip_id.hash(h);
        value.effect_id.hash(h);
        value.scroll_id.hash(h);
        (Arc::as_ptr(&value.nodes.transform) as usize).hash(h);
        (Arc::as_ptr(&value.nodes.clip) as usize).hash(h);
        (Arc::as_ptr(&value.nodes.effect) as usize).hash(h);
    }
    offset(h, context.paint_offset);
    context.fixed_background_acts_as_scroll.hash(h);
    state(h, &context.properties);
    // The two values the children's builders read from the current effect
    // node itself (PaintPropertyTreeBuilder's is_in_tainted_subtree and
    // drawable-canvas inputs): a change of either in place reaches them
    // like a context change.
    paint_artifact::property_cell::with_access(|a| {
        let effect = &context.properties.nodes.effect;
        (effect.IsInTaintedSubtree(a), effect.IsInDrawableCanvasSubtree(a))
    })
    .hash(h);
    match &context.canvas_contents {
        None => 0u8.hash(h),
        Some(canvas) => {
            1u8.hash(h);
            canvas.layout_object.hash(h);
            state(h, &canvas.properties);
        }
    }
    context.rendering_context_id.hash(h);
    context.should_flatten_inherited_transform.hash(h);
    context.can_inherit_backface_visibility.hash(h);
    offset(h, context.directly_composited_container_paint_offset_subpixel_delta);
    context.subtree_should_use_infinite_cull_rect.hash(h);
    context.flex_or_grid_items.hash(h);
    hasher.finish()
}

type InlineOutlineKey = (u64, u64);

/// An occurrence of an inline continuation outline group (OutlinePainter
/// paints the united outline of the inline's fragments once).
fn InlineOutlineCandidate(fragment: &FragmentPaintData) -> bool {
    fragment.ViewNodeId() != 0
        && fragment.ViewKind() == FragmentKind::kBox
        && fragment.paint.HasSource()
        && fragment.ViewEstablishesPaintState()
        && fragment
            .GetLayoutObject()
            .is_some_and(|object| object.StyleRef().Display() == style_values::EDisplay::kInline)
        && fragment.Style().is_some_and(|style| {
            style.Visibility() == style_values::EVisibility::kVisible && HasPaintedOutline(style)
        })
}

/// One occurrence's AddSelfOutlineRects at its LOCAL paint offset, appended.
fn AppendSelfOutlineRects(fragment: &FragmentPaintData, paint_offset: Offset, rects: &mut Vec<PaintRect>) {
    if let Some(outline) = fragment.ViewSelfOutline() {
        rects.extend(outline.rects.iter().map(|rect| PaintRect {
            x: paint_offset.x + rect.offset.x,
            y: paint_offset.y + rect.offset.y,
            width: rect.size.width,
            height: rect.size.height,
        }));
    }
}

/// Chromium's stable AutoDarkModeSVGSizeThreshold feature scopes the graphics
/// context while an SVG root paints its children. The derived flag lives on
/// each occurrence's FragmentData so reparented PaintLayer descendants and
/// ordinary children observe the same state without depending on the paint
/// walk's call-stack shape. Image auto-dark admission ignores this flag.
///
/// Whether the occurrence's stored state already is `inherited_paused`.
fn AutoDarkModeStateIsCurrent(fragment: &FragmentPaintData, inherited_paused: bool) -> bool {
    fragment.AutoDarkModePaused() == inherited_paused
}

/// Stores `inherited_paused` on the occurrence (GraphicsContext state the
/// painters read with the live style, FragmentPaintData::AutoDarkModePaused)
/// and returns the state its children inherit. `paint_offset` is the
/// occurrence's FragmentData::PaintOffset(), LOCAL to its LocalBorderBox
/// transform (svg_root_painter.cc snaps the box in that space).
fn ApplyAutoDarkModeState(
    fragment: &mut FragmentPaintData,
    paint_offset: Offset,
    resources: Option<&Arc<PaintResources>>,
    inherited_paused: bool,
) -> bool {
    const MAX_IMAGE_LENGTH: f64 = 64.0;
    let child_paused = if fragment.paint.SourceKind() == NodeKind::kSvgRoot
        && fragment.Style().is_some_and(ComputedStyle::ForceDark)
    {
        let scale = resources
            .map_or(1.0, |resources| resources.ArtifactToDeviceScale())
            .max(f64::MIN_POSITIVE);
        let snapped = PixelSnappedRect(
            &PaintRect {
                x: paint_offset.x,
                y: paint_offset.y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            },
            scale,
        );
        let layout_zoom = resources
            .map_or(1.0, |resources| resources.layout_zoom_factor)
            .max(f64::MIN_POSITIVE);
        snapped.width / layout_zoom > MAX_IMAGE_LENGTH
            || snapped.height / layout_zoom > MAX_IMAGE_LENGTH
    } else {
        inherited_paused
    };
    fragment.SetAutoDarkModePaused(inherited_paused);
    child_paused
}

/// The auto dark mode state of a subtree the walk did not enter: an object
/// whose stored state equals the inherited one kept its size, offset and
/// style payload, so its whole subtree holds the state of the last walk.
/// Only a subtree whose inherited state changed is updated.
fn PropagateAutoDarkModeOverCursor(cursor: PaintFragmentCursor<'_>, inherited_paused: bool) {
    if AutoDarkModeStateIsCurrent(cursor.PaintData(), inherited_paused) {
        return;
    }
    let paint_offset = cursor
        .PrePaintData::<PrePaintFragmentData>()
        .map_or(Offset::default(), FragmentPaintOffset);
    // SAFETY: PrePaint is the single lifecycle writer of the walked source;
    // no reference into this payload is live.
    let child_paused = unsafe {
        cursor.WriteFragmentPaintData(cursor.FragmentId(), |fragment| {
            ApplyAutoDarkModeState(fragment, paint_offset, cursor.DocumentResources(), inherited_paused)
        }).expect("current dark-mode occurrence")
    };
    for child in cursor.Children() {
        PropagateAutoDarkModeOverCursor(child, child_paused);
    }
}

/// The outermost effect node the occurrence's ObjectPaintProperties own at
/// the top of its border-box effect chain (Effect, else Filter).
fn OutermostOwnEffect(data: &PrePaintFragmentData) -> Option<Arc<EffectPaintPropertyNode>> {
    let properties = data.PaintProperties()?;
    properties.Effect().or_else(|| properties.Filter()).cloned()
}

/// Reparents `effect` to `parent` in place when it names another parent.
fn ReparentEffect(
    effect: &Arc<EffectPaintPropertyNode>,
    parent: &Arc<EffectPaintPropertyNode>,
    store: &mut PaintPropertyNodeStore,
) -> bool {
    let state = paint_artifact::property_cell::with_access(|access| {
        let state = effect.state(access);
        (!state
            .parent
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, parent)))
        .then(|| {
            let mut state = state.clone();
            state.parent = Some(parent.clone());
            state
        })
    });
    let Some(state) = state else {
        return false;
    };
    paint_artifact::property_cell::with_writer(|writer| store.UpdateEffectNode(writer, effect, state));
    true
}

/// Decision D2 for an out-of-flow occurrence the walk advances without a
/// build: whether its last build already took `effect`, its logical parent
/// occurrence's effect, in the state RebindLogicalEffect would leave (the
/// outermost own effect parented to it, else LocalBorderBoxProperties naming
/// it, from which the children's context is derived).
fn LogicalEffectIsCurrent(
    cursor: PaintFragmentCursor<'_>,
    effect: &Arc<EffectPaintPropertyNode>,
) -> bool {
    let Some(data) = cursor
        .PrePaintData::<PrePaintFragmentData>()
        .filter(|data| data.WasWalked())
    else {
        return false;
    };
    if let Some(outermost) = OutermostOwnEffect(data) {
        return paint_artifact::property_cell::with_access(|access| {
            outermost
                .state(access)
                .parent
                .as_ref()
                .is_some_and(|parent| Arc::ptr_eq(parent, effect))
        });
    }
    data.LocalBorderBoxPropertiesRef()
        .is_some_and(|state| Arc::ptr_eq(&state.effect, effect))
}

/// Decision D2 fix-up of one out-of-flow occurrence whose logical parent
/// occurrence gives it `parent_effect`. The builder parents an out-of-flow
/// object's effects to its logical parent occurrence when the walk visited
/// that occurrence before it (PrePaintTreeWalk::LogicalOutOfFlowEffectContext);
/// otherwise this applies it: the outermost own effect node is updated in
/// place with the logical parent, and an object owning none, with the
/// descendants that inherit its effect, takes the logical parent's node in
/// its LocalBorderBoxProperties (Chromium builds them from
/// `context.current_effect`, paint_property_tree_builder.cc:2955-2981,
/// which already follows the logical parent). Returns whether it changed.
fn RebindLogicalEffect(
    cursor: PaintFragmentCursor<'_>,
    parent_effect: &Arc<EffectPaintPropertyNode>,
    store: &mut PaintPropertyNodeStore,
) -> bool {
    let Some(data) = cursor.PrePaintData::<PrePaintFragmentData>() else {
        return false;
    };
    if let Some(outermost) = OutermostOwnEffect(data) {
        return ReparentEffect(&outermost, parent_effect, store);
    }
    let Some(old) = data
        .LocalBorderBoxPropertiesRef()
        .map(|state| state.effect.clone())
    else {
        return false;
    };
    if Arc::ptr_eq(&old, parent_effect) {
        return false;
    }
    RebindInheritedEffect(cursor, &old, parent_effect, store);
    true
}

/// RebindLogicalEffect for an occurrence inheriting `old`: it and every
/// descendant that inherits the same effect take `new`; an own outermost
/// effect parented to `old` is reparented in place.
fn RebindInheritedEffect(
    cursor: PaintFragmentCursor<'_>,
    old: &Arc<EffectPaintPropertyNode>,
    new: &Arc<EffectPaintPropertyNode>,
    store: &mut PaintPropertyNodeStore,
) {
    let Some(data) = cursor
        .PrePaintData::<PrePaintFragmentData>()
        .filter(|data| data.WasWalked())
    else {
        return;
    };
    if let Some(outermost) = OutermostOwnEffect(data) {
        let parented_to_old = paint_artifact::property_cell::with_access(|access| {
            outermost
                .state(access)
                .parent
                .as_ref()
                .is_some_and(|parent| Arc::ptr_eq(parent, old))
        });
        if parented_to_old {
            ReparentEffect(&outermost, new, store);
        }
        return;
    }
    let Some(mut state) = data.LocalBorderBoxPropertiesRef().cloned() else {
        return;
    };
    if !Arc::ptr_eq(&state.effect, old) {
        return;
    }
    // Scrollbar effects are parented to the border-box effect.
    let scrollbars: Vec<Arc<EffectPaintPropertyNode>> = data
        .PaintProperties()
        .map(|properties| {
            [
                properties.HorizontalScrollbarEffect(),
                properties.VerticalScrollbarEffect(),
            ]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
        })
        .unwrap_or_default();
    state.effect = new.clone();
    // SAFETY: single PrePaint writer after the walk; no live reference.
    unsafe { cursor.PrePaintDataMut::<PrePaintFragmentData>() }.SetLocalBorderBoxProperties(state);
    for scrollbar in &scrollbars {
        let parented_to_old = paint_artifact::property_cell::with_access(|access| {
            scrollbar
                .state(access)
                .parent
                .as_ref()
                .is_some_and(|parent| Arc::ptr_eq(parent, old))
        });
        if parented_to_old {
            ReparentEffect(scrollbar, new, store);
        }
    }
    for child in cursor.Children() {
        RebindInheritedEffect(child, old, new, store);
    }
}

/// PaintController commit of client `id` on a payload whose client state is
/// detached from a live source client (paint_controller.cc:127-143 validates
/// a live client through its own pointer, done by the Layout commit).
fn CommitDetachedClient(f: &mut FragmentPaintData, id: u64) {
    if f.paint.DisplayItemClientId() == id
        && f.paint.display_item_client_is_cacheable
        && !f.paint.HasLiveDisplayItemClient()
    {
        f.paint
            .display_item_client_invalidation_reason
            .replace(PaintInvalidationReason::kNone);
        f.paint.display_item_client_is_just_created.set(false);
    }
    if f.paint.SelectionClientId() == id
        && f.paint.selection_client_is_cacheable
        && !f.paint.HasLiveSelectionClient()
    {
        f.paint
            .selection_client_invalidation_reason
            .replace(PaintInvalidationReason::kNone);
    }
    let live_scroll_client = f.paint.HasLiveScrollClient(id);
    let scroll_matches = !live_scroll_client
        && f.ViewScrollContainer().is_some_and(|scroll| {
            scroll.scrolling_background_client_id == id
                && scroll.scrolling_background_client_is_cacheable
        });
    if let Some(scroll) = scroll_matches
        .then(|| f.paint.scroll_container.as_mut())
        .flatten()
    {
        if scroll.scrolling_background_client_id == id
            && scroll.scrolling_background_client_is_cacheable
        {
            scroll
                .scrolling_background_client_invalidation_reason
                .replace(PaintInvalidationReason::kNone);
            scroll
                .scrolling_background_client_is_just_created
                .set(false);
        }
    }
    let bars_match = !live_scroll_client && f.paint.scrollbars.as_ref().is_some_and(|bars| {
        (bars.corner_client_id == id && bars.corner_client_is_cacheable)
            || [&bars.horizontal, &bars.vertical]
                .into_iter()
                .flatten()
                .any(|axis| {
                    axis.display_item_client_id == id && axis.display_item_client_is_cacheable
                })
    });
    if let Some(bars) = bars_match.then(|| f.paint.scrollbars.as_mut()).flatten() {
        let bars = Arc::make_mut(bars);
        for axis in [&mut bars.horizontal, &mut bars.vertical]
            .into_iter()
            .flatten()
        {
            if axis.display_item_client_id == id && axis.display_item_client_is_cacheable {
                axis.display_item_client_invalidation_reason
                    .replace(PaintInvalidationReason::kNone);
                axis.display_item_client_is_just_created.set(false);
            }
        }
        if bars.corner_client_id == id && bars.corner_client_is_cacheable {
            bars.corner_client_invalidation_reason
                .replace(PaintInvalidationReason::kNone);
            bars.corner_client_is_just_created.set(false);
        }
    }
}

/// An `Arc` slice holding `values`, reusing `old` when it already does.
fn SharedSlice<T: Clone + PartialEq>(old: Option<&Arc<[T]>>, values: &[T]) -> Option<Arc<[T]>> {
    if values.is_empty() {
        return None;
    }
    match old {
        Some(old) if **old == *values => Some(old.clone()),
        _ => Some(Arc::from(values)),
    }
}

/// Copies the Rechrom-only paint values the build resolved for the node
/// (RechromPaintData) onto the occurrence's FragmentData.
fn WriteRechromPaintDataTo(node: &PaintTreeNode<'_>, data: &mut PrePaintFragmentData) {
    // CullRectUpdater stores cull rects only for PaintLayer objects
    // (SetFragmentCullRects); another object keeps PrePaint's rects here
    // only when they are not its paint parent's contents cull rect.
    let has_layer = node
        .SourceCursor()
        .is_some_and(|cursor| cursor.OwnPaintLayer().is_some());
    let inherited_cull = node.cache.as_ref().map(|cache| cache.inherited_cull);
    let non_layer_cull_rects = (!has_layer
        && inherited_cull
            .is_none_or(|cull| cull != node.self_cull_rect || cull != node.cull_rect))
    .then_some((node.self_cull_rect, node.cull_rect));
    let has_mask_clip_inputs = !node.mask_layers.is_empty()
        || data.HasPropertySlot(ObjectPaintPropertySlot::MaskClip)
        || data.HasPropertySlot(ObjectPaintPropertySlot::Mask);
    let values = data.RechromPaintMut();
    values.fixed_background_acts_as_scroll = node.fixed_background_acts_as_scroll;
    values.paints_outline = node.paints_outline;
    let old = values.Rare();
    let rare = crate::fragment_data::RechromPaintRareData {
        fixed_background_transform: node
            .fixed_background_properties
            .as_ref()
            .map(|state| state.transform.clone()),
        non_layer_cull_rects,
        outline_rects: SharedSlice(
            old.and_then(|rare| rare.outline_rects.as_ref()),
            &node.outline_rects,
        ),
        mask_layers: SharedSlice(
            old.and_then(|rare| rare.mask_layers.as_ref()),
            &node.mask_layers,
        ),
        // Read by SVGMaskPainter only.
        mask_clip_rect: if has_mask_clip_inputs {
            node.ResolvedMaskClipRect()
        } else {
            None
        },
    };
    values.SetRare(rare);
}

/// Nanoseconds between two profiling checkpoints; zero when not profiling.
fn ProfileNs(from: Option<std::time::Instant>, to: Option<std::time::Instant>) -> u64 {
    match (from, to) {
        (Some(from), Some(to)) => to.duration_since(from).as_nanos().min(u64::MAX as u128) as u64,
        _ => 0,
    }
}

// ViewportGeometry is a host/CSS-pixel input, while the fragment tree and
// paint property nodes live in LocalFrame::LayoutZoomFactor coordinates.
// Keeping the conversion at the PrePaint boundary also lets CSSOM and media
// queries continue to consume the unscaled host viewport.
fn ArtifactViewport(resources: Option<&PaintResources>) -> Option<PaintRect> {
    resources.and_then(|resources| {
        let viewport = resources.viewport?;
        let zoom = resources.layout_zoom_factor.max(f64::MIN_POSITIVE);
        Some(PaintRect {
            x: 0.0,
            y: 0.0,
            width: viewport.size.width as f64 * zoom,
            height: viewport.size.height as f64 * zoom,
        })
    })
}

impl PrePaintTreeWalk {
    pub fn IntersectionObservationState(
        &self,
    ) -> dom_values::intersection_observation_state::IntersectionObservationState {
        self.document.intersection_observation_state
    }
    /// The standalone LayoutView supplies the outer layout viewport. Paint's
    /// retained Page viewport nodes supply Chromium's scale-1 visual viewport;
    /// PAC receives references to both owners and only translates them to cc.
    /// Returns whether the scalar state changed (VisualViewport's setters
    /// mark needs_paint_property_update_ only on a change,
    /// core/frame/visual_viewport.cc:409,436,614,633,654).
    pub fn SetVisualViewportState(&mut self, state: paint_artifact::PaintVisualViewportState) -> bool {
        assert!(state.scale.is_finite() && state.scale > 0.);
        let changed = self.document.visual_viewport_state != Some(state);
        // A scale or translation changes the mapping even for descendants
        // whose inherited cull rect stays numerically equal during resize.
        if self.document.visual_viewport_state.is_none_or(|old| {
            old.scale != state.scale || old.offset != state.offset || old.origin_y != state.origin_y
        }) {
            self.PropertyValuesChangedOutsideWalk();
        }
        if changed {
            self.document.property_node_store.UpdateVisualViewportScrollOffset(state);
        }
        self.document.visual_viewport_state = Some(state);
        changed
    }
    pub fn SetVisualViewportScrollOffset(
        &mut self,
        element: foundation::CompositorElementId,
        offset: gfx::Vector2dF,
    ) {
        if self.document.visual_viewport_state.is_none()
            && self.document.visual_viewport_scroll_offset != Some((element, offset))
        {
            self.PropertyValuesChangedOutsideWalk();
        }
        self.document.visual_viewport_scroll_offset = Some((element, offset));
    }
    pub fn ExportCompositorViewport(
        &self,
        root: &FragmentPaintData,
    ) -> Option<paint_artifact::PaintCompositorViewport> {
        if !root.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView) {
            return None;
        }
        Some(paint_artifact::PaintCompositorViewport {
            mode: paint_artifact::PaintCompositorViewportMode::SingleLayoutViewport,
            viewport_clip: self.document.property_node_store.viewport_clip()?.clone(),
            overscroll_elasticity_transform: self.document
                .property_node_store
                .overscroll_elasticity_transform()?
                .clone(),
            page_scale: self.document.property_node_store.page_scale()?.clone(),
            visual_scroll_translation: self.document
                .property_node_store
                .visual_viewport_scroll_translation()?
                .clone(),
            layout_scroll_translation: self.document
                .property_node_store
                .root_scroller_scroll_translation()
                .cloned(),
            scroll_translation_nodes: self.document
                .property_node_store
                .compositor_scroll_translations()
                .cloned()
                .collect(),
        })
    }
    /// Source: pre_paint_tree_walk.cc:270-282,725-730. Whether the object is
    /// inside a blocking wheel event handler region: a changed registry
    /// (or a replacement LayoutResult) re-reads the handler targets,
    /// otherwise the parent's bit or the stored one stands.
    fn InsideBlockingWheelEventHandler(
        &self,
        fragment: &FragmentPaintData,
        inside_parent: bool,
        handler_changed: bool,
    ) -> bool {
        let should_update = handler_changed
            || (self.document.source_result_changed
                && (fragment.paint.LayoutObjectIdentity().is_some()
                    || !self.document.active_blocking_wheel_targets.is_empty()));
        inside_parent
            || if should_update {
                self.document.active_blocking_wheel_targets
                    .binary_search(&fragment.ViewNodeId())
                    .is_ok()
                    || (fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView)
                        && self.document.active_blocking_wheel_targets.binary_search(&0).is_ok())
            } else {
                fragment.paint.InsideBlockingWheelEventHandler()
            }
    }

    /// Returns the PRE_PAINT_SKIP_REJECT_FIELDS index of the first failing
    /// condition group when the subtree must be visited.
    ///
    /// Source: PrePaintTreeWalk::Walk (pre_paint_tree_walk.cc:1477-1482)
    /// with NeedsTreeBuilderContextUpdate, ObjectRequiresPrePaint and
    /// ContextRequiresChildPrePaint (pre_paint_tree_walk.cc:398-450): the walk
    /// returns before it builds a context for the object when the parent's
    /// context forces nothing and neither the object nor a descendant carries
    /// a dirty bit. The object's FragmentData then keeps every value of its
    /// last visit. `force_subtree` / `context_changed` are the parent's
    /// force_subtree_update_reasons; the walked owner, link offset, size and
    /// scopes are the values Chromium keeps on the persistent LayoutObject and
    /// FragmentData (a cache-hit child the parent's relayout moved, or a
    /// fragment the replacement LayoutResult did not reuse, is visited).
    #[allow(clippy::too_many_arguments)]
    fn CanSkipSubtree(
        &self,
        fragment: &PaintFragmentSource<'_>,
        data: &PrePaintFragmentData,
        force_subtree: bool,
        context_changed: bool,
        cull_changed: bool,
        base: &ChildContext,
        parent_invalidation: &PaintInvalidatorContext,
        display_item_fragment: u32,
        fragmentainer: u64,
    ) -> Result<(), usize> {
        let record = data.WalkRecord();
        let invalidation = fragment.pre_paint_invalidation;
        let client = fragment.paint.DisplayItemClientId();
        if context_changed || !data.WasWalked() {
            return Err(SKIP_REJECT_FORCED);
        }
        if base.effective_allowed_touch_action_changed
            || base.blocking_wheel_event_handler_changed
            || base.canvas_contents.is_some()
            || parent_invalidation.NeedsSubtreeWalk()
            || fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer)
            || (crate::compositing_reason_finder::IsFixedToView(fragment) && fragment.ViewEstablishesPaintState())
            || self.document.local_frame_views.contains_key(&client)
            || self.document.must_visit_clients.contains(&client)
        {
            return Err(SKIP_REJECT_WALK_STATE);
        }
        // PrePaintTreeWalk::Walk (pre_paint_tree_walk.cc:1340-1344,
        // 1499-1512,1588-1589) clears an object's flags after the last
        // fragment. Two columns can link that same completed fragment.
        // Our clears run after the walk, so the second link must ignore
        // those already-consumed flags. A paint-only walk retains the
        // previous link until another layout supplies new geometry.
        // A change to the inherited context above can move both links.
        // Full walks and cull updates below apply once to this box.
        if fragmentainer != 0
            && record.fragmentainer != fragmentainer
            && (record.last_walk == self.document.consuming_walks
                || !self.document.source_result_changed)
            && record.walked_owner == WalkedOwner(fragment.Cursor())
            && fragment
                .Cursor()
                .Cursor()
                .PhysicalFragment()
                .is_some_and(|f| f.IsCSSBox() && f.GetBreakToken().is_null())
        {
            return Ok(());
        }
        if self.document.full_walk || force_subtree || cull_changed {
            return Err(SKIP_REJECT_FORCED);
        }
        if invalidation.own() {
            return Err(SKIP_REJECT_OWN);
        }
        if invalidation.descendants() {
            return Err(SKIP_REJECT_DESCENDANTS);
        }
        let owner = WalkedOwner(fragment.Cursor());
        if owner == (0, 0) || record.walked_owner != owner {
            return Err(SKIP_REJECT_RECORD_OWNER);
        }
        if record.link_offset != fragment.Cursor().ViewOffsetInContainer()
            || record.size != fragment.ViewSize()
            || record.display_item_fragment != display_item_fragment
            || record.fragmentainer != fragmentainer
        {
            return Err(SKIP_REJECT_RECORD_GEOMETRY);
        }
        if self.InsideBlockingWheelEventHandler(
            fragment,
            base.inside_blocking_wheel_event_handler,
            false,
        ) != fragment.paint.InsideBlockingWheelEventHandler()
        {
            return Err(SKIP_REJECT_WHEEL_INSIDE);
        }
        Ok(())
    }

    /// Source: PrePaintTreeWalk::WalkInternal and WalkChildren
    /// (pre_paint_tree_walk.cc:650-760,1517-1582) for one visited fragment
    /// occurrence: PaintPropertyTreeBuilder updates the occurrence's
    /// FragmentData (PaintOffset, ObjectPaintProperties in place,
    /// LocalBorderBoxProperties, cull rects), PaintInvalidator compares the
    /// previous values Layout and the FragmentData kept, and the children
    /// are walked with a context derived on the stack. The PaintTreeNode the
    /// builder returns is that context and is dropped with the visit.
    fn WalkObject(&mut self, fragment: PaintFragmentSource<'_>, mut ctx: WalkContext) -> VisitResult {
        let profile = browser_tracing::enabled();
        let checkpoint = || profile.then(std::time::Instant::now);
        let t_start = checkpoint();
        // FragmentDataIterator: reach this object's FragmentData once.
        // Source: pre_paint_tree_walk.cc:418-436. Read this object's dirty
        // bits as of this visit, through that same FragmentData.
        let fragment = unsafe { fragment.ReadPrePaintInvalidationForVisit() };
        let cursor = fragment.Cursor();
        let client = fragment.paint.DisplayItemClientId();
        let display_item_fragment = self.document.display_item_fragment_scope.unwrap_or(0);
        let fragmentainer = self.document.fragmentainer_scope.unwrap_or(0);
        // Decision D2: an out-of-flow object takes its effect state from its
        // logical parent (RebindLogicalEffect fixes up the occurrences the
        // walk reaches before their logical parent).
        let logical_effect = self.LogicalOutOfFlowEffectContext(&fragment);
        let has_logical_effect = logical_effect.is_some();
        if let Some(logical) = logical_effect {
            ctx.inherited.properties.nodes.effect = logical.effect;
            ctx.inherited.properties.effect_id = logical.effect_id;
        }
        // Source pre_paint_tree_walk.cc:256-300,725-730. The source registry
        // invalidates the affected native subtree; this walk updates its
        // resident LayoutObject/FragmentData before paint invalidation.
        ctx.inherited.effective_allowed_touch_action_changed |= fragment
            .pre_paint_invalidation
            .effective_allowed_touch_action_changed;
        ctx.inherited.blocking_wheel_event_handler_changed |= fragment
            .pre_paint_invalidation
            .blocking_wheel_event_handler_changed;
        let inside = self.InsideBlockingWheelEventHandler(
            &fragment,
            ctx.inherited.inside_blocking_wheel_event_handler,
            ctx.inherited.blocking_wheel_event_handler_changed,
        );
        // Source: paint_property_tree_builder.cc UpdateForSelf /
        // UpdateForChildren without NeedsPaintPropertyUpdate or a forced
        // subtree update: the builder only advances the context past the
        // object's existing nodes. Such an object is visited for a
        // descendant's dirty bit or its own paint invalidation check.
        // Decision D2 on the context-only path: the logical parent's effect
        // must be the one the last build took, which the occurrence's nodes
        // (and so the children's derived context) name.
        let clean = if has_logical_effect
            && !LogicalEffectIsCurrent(cursor, &ctx.inherited.properties.nodes.effect)
        {
            Err(CLEAN_REJECT_WALK_STATE)
        } else {
            self.CleanVisitChildContext(&fragment, &ctx, inside, display_item_fragment, fragmentainer)
        };
        let forced = profile && matches!(clean, Err(CLEAN_REJECT_FORCED));
        match clean {
            Ok(invalidate) => {
                return self.WalkCleanObject(
                    fragment,
                    ctx,
                    invalidate,
                    inside,
                    display_item_fragment,
                    fragmentainer,
                    t_start,
                );
            }
            Err(reason) => self.document.stats.clean_rejects[reason] += 1,
        }
        let blocking_wheel_changed = fragment.WriteFragmentPaintData(fragment.Id(), |resident| {
            let changed = resident.paint.InsideBlockingWheelEventHandler() != inside
                && resident.paint.UpdateInsideBlockingWheelEventHandler(inside);
            // InvalidatePaintForHitTesting repaints the painting layer
            // without invalidating the display item client.
            if ctx.inherited.effective_allowed_touch_action_changed
                || ctx.inherited.blocking_wheel_event_handler_changed
                || changed
            {
                resident.paint.InvalidatePaintForHitTest();
            }
            if changed {
                resident.pre_paint_invalidation.should_check_for_paint_invalidation = true;
            }
            changed
        });
        // The previous visit's values, before the builder replaces them.
        let previous = fragment
            .PrePaintData()
            .filter(|data| data.WasWalked())
            .map(|data| {
                PreviousVisit::Of(data, ctx.old_parent_contents_cull, fragment.GetLayoutObject())
            });
        if forced {
            // A new fragment has no properties to retain, even if its parent
            // also changed. Count the reason that would still require a visit.
            if self.document.full_walk {
                self.document.stats.forced_full_walk += 1;
            } else if previous.is_none() {
                self.document.stats.forced_first_visit += 1;
            } else if ctx.force_subtree {
                self.document.stats.forced_ancestor += 1;
            } else if ctx.inherited.root {
                self.document.stats.forced_root += 1;
            } else {
                self.document.stats.forced_context += 1;
            }
        }
        let old_paint_offset = previous.as_ref().map(|previous| previous.paint_offset);
        let old_self_cull_rect = previous.as_ref().map(|previous| previous.self_cull_rect);
        let old_contents_cull_rect = previous.as_ref().map(|previous| previous.contents_cull_rect);
        let old_previous_paint_result = PreviousPaintResult(
            cursor,
            previous.as_ref().is_some_and(|previous| previous.record.is_paint_layer),
        );
        let mut invalidation_context = ctx.invalidation;
        let should_run_invalidation =
            self.paint_invalidator.UpdateContext(&fragment, &mut invalidation_context);
        // SAFETY: this walk retains the source lease for the painting layer.
        unsafe { PaintInvalidatorContext::UpdatePaintingLayer(&fragment, cursor, &mut invalidation_context) };
        self.document.stats.invalidation_nodes += should_run_invalidation as usize;
        let t_admitted = checkpoint();
        self.document.stats.profile_admission_ns += ProfileNs(t_start, t_admitted);
        let inherited = ctx.inherited;
        let mut node = FragmentPaintPropertyTreeBuilder::new(self)
            .with_previous_paint_result(old_previous_paint_result)
            .with_link_offset(cursor.ViewOffsetInContainer())
            .with_parent_paint_offset(inherited.paint_offset)
            .with_source(fragment, ctx.force_subtree)
            .BuildNode(
                &fragment,
                inherited.cull,
                inherited.fixed_background_acts_as_scroll,
                inherited.properties.clone(),
                inherited.canvas_contents.clone(),
                inherited.rendering_context_id,
                inherited.should_flatten_inherited_transform,
                inherited.can_inherit_backface_visibility,
                inherited.directly_composited_container_paint_offset_subpixel_delta,
                inherited.subtree_should_use_infinite_cull_rect,
                old_paint_offset,
                previous
                    .as_ref()
                    .is_some_and(|previous| previous.had_paint_offset_translation),
                old_self_cull_rect,
                old_contents_cull_rect,
                inherited.root,
                inherited.flex_or_grid_item,
            );
        // paint_property_tree_builder.cc:4143-4168. Finish the builder's
        // shared read before marking a change in the local paint offset.
        if old_paint_offset.is_some_and(|old| old != node.LocalPaintOffset()) {
            fragment.WriteFragmentPaintData(fragment.Id(), |data| {
                data.pre_paint_invalidation.should_check_for_paint_invalidation = true;
            });
        }
        // SAFETY: the walk retains the cursor's source lease for this node.
        node.BindSource(Some(unsafe {
            std::mem::transmute::<PaintFragmentCursor<'_>, PaintFragmentCursor<'static>>(cursor)
        }), Some(display_item_fragment));
        // Chromium keeps cull rects only on PaintLayers (cull_rect_updater.cc:
        // 393-435) and gates the repaint on that layer's own
        // PreviousPaintResult (cc:44-49). An object without a PaintLayer has
        // no Chromium cull rect; Rechrom keeps rects for it (RechromPaintData), whose
        // recording can be incomplete only when its painting layer's was
        // (PaintLayerPainter::Paint folds every painted descendant into that
        // result, paint_layer_painter.cc:589-596). Defaulting such an object
        // to kMayBeClippedByCullRect repainted its layer on every cull move.
        // CullRectUpdater::UpdateForSelf (cull_rect_updater.cc:393-435)
        // visits layers. When a non-layer simply inherits both the old and
        // new rects, its parent has already handled this very same change.
        let has_layer = cursor.OwnPaintLayer().is_some();
        let inherits_cull = !has_layer
            && node.self_cull_rect == inherited.cull
            && node.cull_rect == inherited.cull;
        let parent_handled_cull = inherits_cull
            && old_self_cull_rect == ctx.old_parent_contents_cull
            && old_contents_cull_rect == ctx.old_parent_contents_cull;
        let cull_repaint_result = if has_layer || parent_handled_cull {
            old_previous_paint_result
        } else {
            cursor
                .PaintingLayer()
                .map_or(paint_artifact::PaintResult::kMayBeClippedByCullRect, |layer| {
                    layer.PreviousPaintResult()
                })
        };
        let cull_change_needs_repaint = !parent_handled_cull
            && CullRectChangeNeedsRepaint(
                cull_repaint_result,
                old_self_cull_rect,
                old_contents_cull_rect,
                node.self_cull_rect,
                node.cull_rect,
            );
        if cull_change_needs_repaint {
            self.document.stats.cull_change_repaints += 1;
            if browser_tracing::enabled() {
                crate::cull_rect_updater::TraceCullChangeRepaint(
                    cursor,
                    &fragment,
                    &node.properties.nodes,
                    old_previous_paint_result,
                    cull_repaint_result,
                    old_self_cull_rect,
                    old_contents_cull_rect,
                    node.self_cull_rect,
                    node.cull_rect,
                    node.cull_rect_expanded,
                );
            }
            SetLayerNeedsRepaintOnCullRectChange(&fragment);
        }
        node.previous_paint_result.set(old_previous_paint_result);
        // ObjectPaintProperties::Clear* of a slot this object no longer owns
        // reports kNodeAddedOrRemoved, as Update* does for a new slot
        // (paint_property_tree_builder.cc:426-462, OnClearTransform etc.).
        let cleared_role = previous.as_ref().filter(|_| client != 0).is_some_and(|previous| {
            let kept = &node.cache.as_ref().unwrap().own_keys;
            previous
                .roles
                .iter()
                .any(|role| !kept.iter().any(|(_, key)| key.role == *role))
        });
        let own_change = node
            .cache
            .as_ref()
            .map(|cache| cache.own_change)
            .unwrap_or_default()
            .max(if cleared_role {
                PaintPropertyChangeType::NodeAddedOrRemoved
            } else {
                PaintPropertyChangeType::default()
            });
        // Source: PaintPropertyTreeBuilder::IssueInvalidationsAfterUpdate
        // (paint_property_tree_builder.cc:4916-4920; the document element's
        // view-background repaint at 4921-4935 is not connected here): a
        // node added or removed changes
        // the property tree state of the object's paint chunks, so the
        // painting layer repaints them.
        if own_change >= PaintPropertyChangeType::NodeAddedOrRemoved {
            fragment.paint.SetPaintingLayerNeedsRepaint();
        }
        self.cull_rect_updater.PaintPropertiesChanged(
            cursor,
            &fragment,
            own_change,
            node.cull_decision_inputs,
            old_previous_paint_result,
        );
        // ObjectPaintProperties::Clear*: a slot this object no longer owns is
        // released with its role.
        if let Some(previous) = previous.as_ref().filter(|_| client != 0) {
            let kept = &node.cache.as_ref().unwrap().own_keys;
            for role in &previous.roles {
                if !kept.iter().any(|(_, key)| key.role == *role) {
                    self.document.released_property_keys.push(PaintPropertyKey {
                        owner: PaintPropertyOwner::Fragment {
                            client,
                            fragment: fragment.ViewPaintPropertyFragment(),
                        },
                        role: *role,
                    });
                }
            }
        }
        // Source: cull_rect_updater.cc:67-89 (SetFragmentContentsCullRect,
        // reached from UpdateForSelf at :393-431) and
        // paint_layer_scrollable_area.cc:1919-1920 (DidUpdateCullRect).
        if old_contents_cull_rect.is_none_or(|old| old != node.cull_rect) {
            fragment
                .paint
                .SetLastCullRectUpdateScrollPosition(
                    fragment
                        .GetLayoutObject()
                        .map_or(Offset::default(), LayoutObject::PaintScrollOffset),
                );
        }
        let t_built = checkpoint();
        self.document.stats.profile_build_ns += ProfileNs(t_admitted, t_built);
        if let Some(context) = LogicalEffectContextOf(&node, fragmentainer) {
            let entries = self.document
                .logical_effect_contexts
                .entry(fragment.ViewNodeId())
                .or_default();
            match entries
                .iter_mut()
                .find(|entry| entry.fragment_instance_id == context.fragment_instance_id)
            {
                Some(entry) => {
                    if !Arc::ptr_eq(&entry.effect, &context.effect)
                        || entry.effect_id != context.effect_id
                        || entry.fragmentainer != context.fragmentainer
                    {
                        self.document.logical_effects_changed.insert(fragment.ViewNodeId());
                    }
                    *entry = context;
                }
                None => {
                    self.document.logical_effects_changed.insert(fragment.ViewNodeId());
                    entries.push(context);
                }
            }
        }
        // Chromium runs invalidation after property construction:
        // UpdateForObjectLocation may have dirtied the object.
        let needs_invalidation_after_properties =
            self.paint_invalidator.UpdateContext(&fragment, &mut invalidation_context);
        self.document.stats.invalidation_nodes +=
            (needs_invalidation_after_properties && !should_run_invalidation) as usize;
        let should_run_invalidation = needs_invalidation_after_properties;
        // The invalidators compare FragmentData::PaintOffset() values: the
        // previous and this build's LOCAL offsets (paint_invalidator.cc:
        // 55-75; the drawings they keep or invalidate are recorded at it).
        let new_paint_offset = node.LocalPaintOffset();
        let old_paint_offset = PaintInvalidatorContext::UpdateFromTreeBuilderContext(
            node.directly_composited_container_paint_offset_subpixel_delta,
            old_paint_offset,
            new_paint_offset,
        );
        // PaintInvalidator::UpdateLayoutShiftTracking (paint_invalidator.cc),
        // before the invalidators save the box's previous geometry.
        let layout_shift_context = {
            let new_values = crate::layout_shift_tracker::LayoutShiftPropertyValues::Of(
                fragment.GetLayoutObject(),
                fragment
                    .PrePaintData()
                    .and_then(|data| data.PaintProperties()),
            );
            let children_paint_offset = node.cache.as_ref().unwrap().children.paint_offset;
            self.UpdateLayoutShiftTracking(
                &fragment,
                &node.properties.nodes,
                old_paint_offset,
                new_paint_offset,
                children_paint_offset,
                previous
                    .as_ref()
                    .map(|previous| previous.layout_shift_values)
                    .unwrap_or_default(),
                new_values,
                should_run_invalidation,
                inherited.root,
            )
        };
        // The invalidators read the previous box geometry from the source
        // LayoutBox (PreviousBoxGeometry); no previous fragment is retained.
        let mut table_cell_geometry_changed = should_run_invalidation
            && self.InvalidatePaintForVisit(
                fragment,
                previous.as_ref().and_then(|previous| previous.gap_rules.as_deref()),
                old_paint_offset,
                new_paint_offset,
                invalidation_context,
            );
        let t_invalidated = checkpoint();
        self.document.stats.profile_invalidation_ns += ProfileNs(t_built, t_invalidated);
        // This visit's final cull rects, also on the occurrence's FragmentData.
        // SAFETY: the walk holds the source lease and has finished all
        // earlier reads of this occurrence's PrePaint data.
        if let Some(target) = unsafe { FragmentCullRects::ForLayer(cursor) } {
            self.cull_rect_updater.SetFragmentCullRects(target, node.self_cull_rect, node.cull_rect);
        }
        // The context the children inherit (WalkChildren).
        {
            let children = &mut node.cache.as_mut().unwrap().children;
            children.inside_blocking_wheel_event_handler = inside;
            children.effective_allowed_touch_action_changed =
                inherited.effective_allowed_touch_action_changed;
            children.blocking_wheel_event_handler_changed =
                inherited.blocking_wheel_event_handler_changed;
        }
        if inherited.root {
            let base = &node.cache.as_ref().unwrap().children;
            self.CaptureRootFixedPositionContext(base, Some(&node));
        }
        // Source: force_subtree_update_reasons. PaintPropertyTreeBuilder forces
        // the subtree when one of this object's nodes was added or removed
        // (UpdateForChildren, paint_property_tree_builder.cc:4736-4751) or
        // its filter taint changed (:2728-2730); both are taken as
        // isolation-piercing here. A node whose value changed in place keeps
        // its identity: the descendants' FragmentData still names the same
        // live nodes, so Chromium does not revisit them (only GeometryMapper
        // caches are cleared). Every other dependency of the children on
        // this object (paint offset, which Chromium forces at :4155-4166,
        // the current transform/clip/effect/scroll nodes, the contents cull
        // rect) is in the child context: a context unlike the one the
        // children were built with updates the children, which decide for
        // their own (NeedsTreeBuilderContextUpdate).
        let mut force_children = ctx.force_subtree
            || own_change >= PaintPropertyChangeType::NodeAddedOrRemoved
            || FilterTaintChanged(
                previous
                    .as_ref()
                    .is_some_and(|previous| previous.filter_origin_tainted),
                &node,
            );
        let digest = ChildContextDigest(&node.cache.as_ref().unwrap().children);
        let child_cull = node.cache.as_ref().unwrap().children.cull;
        let children_context_changed = previous
            .as_ref()
            .is_none_or(|previous| previous.record.child_context_digest != digest);
        // Only the contents cull rect moved: the children update their cull
        // rects (CullRectUpdater force_update_children) on a clean visit.
        let children_cull_changed = !children_context_changed
            && previous
                .as_ref()
                .is_some_and(|previous| previous.record.child_cull != child_cull);
        // Tracing (PrePaint.ChildContextChange): a rebuilt object whose
        // children's context differs from the one its last build handed them
        // revisits their subtree; record how many and the first such object.
        if previous.is_some() && (children_context_changed || children_cull_changed) {
            self.document.stats.child_context_changes += 1;
            if self.document.stats.child_context_changes == 1 {
                self.document.stats.first_child_context_change_node = fragment.ViewNodeId();
            }
        }
        let child_auto_dark_mode_paused = fragment.WriteFragmentPaintData(fragment.Id(), |data| {
            ApplyAutoDarkModeState(
                data,
                node.LocalPaintOffset(),
                cursor.DocumentResources(),
                ctx.auto_dark_mode_paused,
            )
        });
        let mut record = PrePaintWalkRecord {
            last_walk: self.document.consuming_walks,
            walked_owner: WalkedOwner(cursor),
            link_offset: cursor.ViewOffsetInContainer(),
            size: fragment.ViewSize(),
            display_item_fragment,
            fragmentainer,
            is_paint_layer: node.is_paint_layer,
            layer_cull_rects: has_layer,
            // Equal bounds alone are insufficient: a clip or transform
            // could produce different bounds on the next resize. Require
            // the same property space and a finite inherited rect.
            subtree_has_out_of_flow: IsOutOfFlowBoxOccurrence(&fragment)
                || fragment.pre_paint_invalidation.child_pre_paint_blocked_by_display_lock,
            subtree_inherits_cull: inherits_cull
                && inherited.cull.is_some()
                && node.properties.nodes == inherited.properties.nodes
                && node.contents_properties.nodes == inherited.properties.nodes
                && !node.cull_decision_inputs.has_non_composited_transform
                && !fragment.pre_paint_invalidation.child_pre_paint_blocked_by_display_lock
                && !crate::compositing_reason_finder::IsFixedToView(&fragment),
            applies_opacity: node.applies_opacity,
            cull_decision_inputs: [
                node.cull_decision_inputs.has_filter_that_moves_pixels,
                node.cull_decision_inputs.has_perspective,
                node.cull_decision_inputs.has_active_transform_animation,
                node.cull_decision_inputs.has_non_composited_transform,
            ],
            child_context_digest: digest,
            child_cull,
        };
        if InlineOutlineCandidate(&fragment) {
            self.document.visited_inline_outline = true;
        }
        // Source: core/paint/pre_paint_tree_walk.cc:1517-1535. Display
        // locking blocks only the child walk: the children keep their
        // FragmentData. A context change they could not take is a pending
        // child walk (DisplayLockContext::SetNeedsPrePaintSubtreeWalk),
        // forced once the lock opens.
        let blocked = fragment
            .pre_paint_invalidation
            .child_pre_paint_blocked_by_display_lock;
        let was_pending = self.document.previous_display_lock_walks.remove(&client).is_some();
        if blocked {
            if force_children || children_context_changed || children_cull_changed || was_pending {
                self.document.pending_display_lock_walks
                    .insert(client, self.document.walk_ancestors.clone());
            }
            self.document.stats.profile_children_setup_ns += ProfileNs(t_invalidated, checkpoint());
            // The blocked children were not built with this context.
            return self.FinishVisit(&mut node, fragment, record, table_cell_geometry_changed);
        }
        if was_pending {
            force_children = true;
        }
        let old_children_contents_cull = previous
            .as_ref()
            .map(|previous| previous.contents_cull_rect);
        // The context this build hands its children.
        let base = &node.cache.as_ref().unwrap().children;
        let owner_local_paint_offset = node.ExactLocalPaintOffset();
        self.document.layout_shift_parents.push(layout_shift_context);
        record.subtree_inherits_cull &= self.WalkChildren(
            fragment,
            owner_local_paint_offset,
            base,
            invalidation_context,
            force_children,
            children_context_changed,
            children_cull_changed,
            old_children_contents_cull,
            child_auto_dark_mode_paused,
            display_item_fragment,
            fragmentainer,
            &mut table_cell_geometry_changed,
            &mut record.subtree_has_out_of_flow,
            t_invalidated,
        );
        self.document.layout_shift_parents.pop();
        let t_looped = checkpoint();
        let result = self.FinishVisit(&mut node, fragment, record, table_cell_geometry_changed);
        self.document.stats.profile_tail_ns += ProfileNs(t_looped, checkpoint());
        result
    }

    /// PaintInvalidator::UpdateLayoutShiftTracking (paint_invalidator.cc:
    /// 77-205) for a visited object, with the layout shift root deltas
    /// PaintPropertyTreeBuilder threads through its context
    /// (additional_offset_to_layout_shift_root_delta,
    /// translation_2d_to_layout_shift_root_delta,
    /// scroll_offset_to_layout_shift_root_delta, layout_shift_root_changed;
    /// paint_property_tree_builder.cc:873-876,1594-1597,3557-3568,4024-4027,
    /// 4316-4327,4375-4405,4467-4492), and LayoutShiftTracker::NeedsToTrack /
    /// NotifyBoxPrePaint / NotifyTextPrePaint (layout_shift_tracker.cc:
    /// 164-241,438-495). `old_paint_offset` and `new_paint_offset` are the
    /// object's FragmentData::PaintOffset() before and after this visit,
    /// LOCAL to its LocalBorderBox transform; `children_paint_offset` the
    /// paint offset it hands its children; `old_values` / `new_values` its
    /// property node values before and after the build. Returns the context
    /// its children inherit (UpdateForChildren's deltas, the
    /// PaintInvalidatorContext the local movement check compares against).
    #[allow(clippy::too_many_arguments)]
    fn UpdateLayoutShiftTracking(
        &mut self,
        fragment: &FragmentPaintData,
        state: &paint_artifact::paint_property_tree::PropertyTreeState,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
        children_paint_offset: Offset,
        old_values: crate::layout_shift_tracker::LayoutShiftPropertyValues,
        new_values: crate::layout_shift_tracker::LayoutShiftPropertyValues,
        should_check_layout: bool,
        root: bool,
    ) -> crate::layout_shift_tracker::LayoutShiftContext {
        use crate::layout_shift_tracker::{
            ContainingBlockScope, LayoutShiftContext, RectBelowStartingPoint, StartingPoint,
        };
        let sub = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0, a.1 - b.1);
        let add = |a: (f64, f64), b: (f64, f64)| (a.0 + b.0, a.1 + b.1);
        let pair = |offset: Offset| (offset.x, offset.y);
        let transform_key = Arc::as_ptr(&state.transform) as usize;
        let paint_offset_delta = old_paint_offset.map_or((0.0, 0.0), |old| {
            (new_paint_offset.x - old.x, new_paint_offset.y - old.y)
        });
        if root {
            // A LayoutView is the layout shift root of its frame: its deltas
            // apply to neither itself nor its descendants (:4316-4327), and
            // it is never tracked (NeedsToTrack).
            self.LayoutShiftRootVisited(fragment, state);
            return LayoutShiftContext {
                transform_key,
                paint_offset_delta,
                opacity_is_zero: new_values.opacity_is_zero,
                ..LayoutShiftContext::default()
            };
        }
        let parent = self.document.layout_shift_parents.last().cloned();
        let inherited = parent.clone().unwrap_or_default();
        // A fragment without a LayoutObject (a line box, a fragmentainer)
        // has no PaintInvalidatorContext of its own in Blink: its children
        // see its parent's.
        if fragment.GetLayoutObject().is_none() {
            return inherited;
        }
        // The object's own context after UpdateForSelf:
        // UpdatePaintOffset / UpdatePaintOffsetTranslation net the change of
        // its PaintOffsetTranslation (:4467-4479, 4024-4027, 873-876),
        // InitPaintProperties / UpdateIndividualTransform the change of its
        // CSS transforms' 2d translations (:4481-4491, 1594-1597).
        let pot_delta = sub(
            new_values.paint_offset_translation.unwrap_or_default(),
            old_values.paint_offset_translation.unwrap_or_default(),
        );
        let self_additional = add(inherited.additional_offset, pot_delta);
        let self_translation = add(
            sub(inherited.translation_2d, old_values.init_translation_2d),
            new_values.update_translation_2d,
        );
        let self_scroll = inherited.scroll_offset;
        // UpdateLayoutShiftRootChanged (:4399-4405).
        let was_root = old_values.is_layout_shift_root;
        let is_root = new_values.is_layout_shift_root;
        let layout_shift_root_changed = if is_root != was_root {
            true
        } else if is_root {
            false
        } else {
            inherited.layout_shift_root_changed
        };
        let opacity_is_zero = inherited.opacity_is_zero || new_values.opacity_is_zero;
        // The context the children inherit (UpdateForChildren,
        // :4375-4398): a layout shift root excludes its own paint offset
        // delta and restarts the translation delta; a scroller's scroll
        // offset delta reaches its descendants (:3557-3568).
        let mut children = if was_root || is_root {
            LayoutShiftContext {
                additional_offset: old_paint_offset
                    .map_or((0.0, 0.0), |old| sub(pair(old), pair(new_paint_offset))),
                translation_2d: (0.0, 0.0),
                scroll_offset: new_values.scroll_translation.map_or((0.0, 0.0), |scroll| {
                    sub(scroll, old_values.scroll_translation.unwrap_or_default())
                }),
                ..LayoutShiftContext::default()
            }
        } else {
            LayoutShiftContext {
                additional_offset: self_additional,
                translation_2d: self_translation,
                scroll_offset: self_scroll,
                ..LayoutShiftContext::default()
            }
        };
        children.transform_key = transform_key;
        children.paint_offset_delta = paint_offset_delta;
        children.layout_shift_root_changed = layout_shift_root_changed;
        children.opacity_is_zero = opacity_is_zero;
        children.inside_opaque_layout_shift_root = inherited.inside_opaque_layout_shift_root;
        children.containing_block = inherited.containing_block.clone();

        if !should_check_layout {
            return children;
        }
        let Some(object) = fragment.GetLayoutObject() else {
            return children;
        };
        let skip_next = |skip: bool| {
            object.GetMutableForPainting().SetShouldSkipNextLayoutShiftTracking(skip);
        };
        if opacity_is_zero || inherited.inside_opaque_layout_shift_root {
            skip_next(true);
            return children;
        }
        // LayoutShiftTracker::NeedsToTrack (layout_shift_tracker.cc:164-241).
        // Font::ShouldSkipDrawing is always false in Rechrom (no pending
        // web font hides text).
        let style = object.StyleRef();
        let needs_to_track = !object.IsSVGChild()
            && style.Visibility() == style_values::EVisibility::kVisible
            && if object.IsText() {
                inherited.containing_block.is_some() && !object.IsBR()
            } else {
                unsafe { foundation::DynamicTo::<layout::object::LayoutBox>(object).as_ref() }
                    .is_some_and(|layout_box| {
                        let overflow = layout_box.VisualOverflowRectAllowingUnset();
                        !(overflow.size.width.ToDouble() < 0.5
                            || overflow.size.height.ToDouble() < 0.5)
                            && !layout_box.IsAnonymous()
                            && !layout_box.IsStickyPositioned()
                            && !layout_box.IsLayoutView()
                            && (!layout_box.IsLayoutBlock()
                                || !layout_box.SlowFirstChild().is_null()
                                || layout_box.HasBoxDecorationBackground()
                                || !layout_box.GetScrollableArea().is_null()
                                || style.HasVisualOverflowingEffect())
                    })
            };
        if !needs_to_track {
            skip_next(true);
            return children;
        }
        // Adjust old_paint_offset so that LayoutShiftTracker sees the change
        // of offset caused by paint offset translations and scroll offsets
        // below the layout shift root (paint_invalidator.cc:100-112).
        let rounded = |value: (f64, f64)| {
            (
                foundation::LayoutUnit::FromDoubleRound(value.0).ToDouble(),
                foundation::LayoutUnit::FromDoubleRound(value.1).ToDouble(),
            )
        };
        let adjust = |old: (f64, f64)| {
            sub(sub(old, self_additional), rounded(add(self_translation, self_scroll)))
        };
        let threshold =
            crate::layout_shift_tracker::kMovementThreshold * f64::from(style.EffectiveZoom());
        let writing_direction = style.GetWritingDirection();
        let horizontal = object.IsHorizontalWritingMode();

        if let Some(text) = unsafe { foundation::DynamicTo::<layout::object::LayoutText>(object).as_ref() } {
            // paint_invalidator.cc:114-137.
            let (new_starting_point, logical_height) =
                text.LogicalStartingPointAndHeight().unwrap_or_default();
            let old_starting_point = text.PreviousLogicalStartingPoint();
            if new_starting_point == old_starting_point {
                return children;
            }
            text.SetPreviousLogicalStartingPoint(&new_starting_point);
            if old_starting_point == layout::object::LayoutText::UninitializedLogicalStartingPoint() {
                return children;
            }
            if layout_shift_root_changed {
                return children;
            }
            let Some(block) = inherited.containing_block.as_deref() else {
                return children;
            };
            // NotifyTextPrePaint (layout_shift_tracker.cc:455-495). A
            // LayoutText's paint offset is its containing block's children
            // paint offset.
            let size = |size: (f64, f64)| {
                foundation::PhysicalSize::new(
                    foundation::LayoutUnit::FromDoubleRound(size.0),
                    foundation::LayoutUnit::FromDoubleRound(size.1),
                )
            };
            let old_physical = old_starting_point.ConvertToPhysical(
                writing_direction,
                size(block.old_size),
                foundation::PhysicalSize::default(),
            );
            let new_physical = new_starting_point.ConvertToPhysical(
                writing_direction,
                size(block.new_size),
                foundation::PhysicalSize::default(),
            );
            let old_physical_starting_point = add(
                adjust(block.old_children_paint_offset),
                (old_physical.left.ToDouble(), old_physical.top.ToDouble()),
            );
            let new_physical_starting_point = add(
                block.new_children_paint_offset,
                (new_physical.left.ToDouble(), new_physical.top.ToDouble()),
            );
            let logical_height = logical_height.ToDouble();
            let old_rect = RectBelowStartingPoint(
                &block.old_rect,
                old_physical_starting_point,
                logical_height,
                writing_direction,
            );
            if old_rect.width <= 0.0 || old_rect.height <= 0.0 {
                return children;
            }
            let new_rect = RectBelowStartingPoint(
                &block.new_rect,
                new_physical_starting_point,
                logical_height,
                writing_direction,
            );
            if new_rect.width <= 0.0 || new_rect.height <= 0.0 {
                return children;
            }
            self.LayoutShiftObjectShifted(
                state,
                Some(fragment.ViewNodeId()),
                old_rect,
                new_rect,
                old_physical_starting_point,
                new_physical_starting_point,
                self_translation,
                self_scroll,
                threshold,
                horizontal,
            );
            return children;
        }

        // paint_invalidator.cc:140-204.
        let Some(layout_box) =
            (unsafe { foundation::DynamicTo::<layout::object::LayoutBox>(object).as_ref() })
        else {
            return children;
        };
        let Some(old_paint_offset) = old_paint_offset.map(pair) else {
            // The occurrence's first walk: its LayoutObject is new and its
            // previous geometry empty. Only the skip bit is consumed.
            skip_next(false);
            return children;
        };
        let adjusted_old_paint_offset = adjust(old_paint_offset);
        let new_offset = pair(new_paint_offset);
        let new_overflow = layout_box.VisualOverflowRectAllowingUnset();
        let old_overflow = layout_box.PreviousVisualOverflowRect();
        let new_rect = PaintRect {
            x: new_overflow.offset.left.ToDouble() + new_offset.0,
            y: new_overflow.offset.top.ToDouble() + new_offset.1,
            width: new_overflow.size.width.ToDouble(),
            height: new_overflow.size.height.ToDouble(),
        };
        let old_rect = PaintRect {
            x: old_overflow.offset.left.ToDouble() + adjusted_old_paint_offset.0,
            y: old_overflow.offset.top.ToDouble() + adjusted_old_paint_offset.1,
            width: old_overflow.size.width.ToDouble(),
            height: old_overflow.size.height.ToDouble(),
        };
        let block_flow =
            unsafe { foundation::DynamicTo::<layout::object::LayoutBlockFlow>(object).as_ref() };
        // TODO(crbug.com/1178618) in Blink: nothing inside multicol
        // containers is reported.
        if block_flow.is_some_and(|block_flow| block_flow.IsFragmentationContextRoot()) {
            children.inside_opaque_layout_shift_root = true;
        }
        let previous_size = layout_box.PreviousSize();
        let previous_size = (previous_size.width.ToDouble(), previous_size.height.ToDouble());
        let new_size = layout_box.StitchedSize();
        let new_size = (new_size.width.ToDouble(), new_size.height.ToDouble());
        // ContainingBlockScope for the contained LayoutTexts, on the box's
        // first fragment only (crbug.com/1178618).
        if layout_box.PhysicalFragmentCount() <= 1
            && block_flow.is_some_and(|block_flow| {
                block_flow.ChildrenInline() && !block_flow.SlowFirstChild().is_null()
            })
        {
            let children_offset = pair(children_paint_offset);
            children.containing_block = Some(std::rc::Rc::new(ContainingBlockScope {
                old_size: previous_size,
                new_size,
                old_rect,
                new_rect,
                old_children_paint_offset: add(old_paint_offset, sub(children_offset, new_offset)),
                new_children_paint_offset: children_offset,
            }));
        }
        let rect_is_empty = |rect: &PaintRect| rect.width <= 0.0 || rect.height <= 0.0;
        let should_report_layout_shift = if object.ShouldSkipNextLayoutShiftTracking() {
            skip_next(false);
            false
        } else if layout_shift_root_changed || rect_is_empty(&new_rect) || rect_is_empty(&old_rect) {
            false
        } else if object.HasLayer() && layout_box.HasSelfPaintingLayer() {
            // Self-painting layers are tracked separately because their
            // ancestors' visual overflow may not cover them.
            true
        } else if unsafe { object.Parent().as_ref() }
            .is_some_and(|parent| parent.ShouldSkipNextLayoutShiftTracking())
        {
            true
        } else {
            match parent.as_ref() {
                // Report if the parent is in a different transform space, or
                // this object has local movement.
                Some(parent) if parent.transform_key == transform_key => {
                    parent.paint_offset_delta != paint_offset_delta
                }
                _ => true,
            }
        };
        if should_report_layout_shift {
            // NotifyBoxPrePaint (layout_shift_tracker.cc:438-453).
            self.LayoutShiftObjectShifted(
                state,
                Some(fragment.ViewNodeId()),
                old_rect,
                new_rect,
                StartingPoint(adjusted_old_paint_offset, writing_direction, previous_size),
                StartingPoint(new_offset, writing_direction, new_size),
                self_translation,
                self_scroll,
                threshold,
                horizontal,
            );
        }
        children
    }

    /// LayoutShiftTracker::ObjectShifted (layout_shift_tracker.cc:243-393)
    /// in the frame whose walk is current: the checks in the object's own
    /// space, then its rects and starting points mapped into the frame's
    /// layout shift root (GeometryMapper::SourceToDestinationProjection,
    /// the old ones shifted by the scroll delta), clipped by its clip chain
    /// up to the root's (LocalToAncestorClipRect) and, in the local root,
    /// the visual viewport.
    #[allow(clippy::too_many_arguments)]
    fn LayoutShiftObjectShifted(
        &mut self,
        state: &paint_artifact::paint_property_tree::PropertyTreeState,
        node_id: Option<u64>,
        old_rect: PaintRect,
        new_rect: PaintRect,
        old_starting_point: (f64, f64),
        new_starting_point: (f64, f64),
        translation_delta: (f64, f64),
        scroll_delta: (f64, f64),
        threshold: f64,
        horizontal_writing_mode: bool,
    ) {
        use crate::layout_shift_tracker::{ExcludedInLocalSpace, IntersectRects, ObservedShift};
        if ExcludedInLocalSpace(
            old_starting_point,
            new_starting_point,
            translation_delta,
            scroll_delta,
            threshold,
        ) {
            return;
        }
        let main_viewport = self.document.viewport;
        let in_local_root = self.document.layout_shift_frame_stack.is_empty();
        let frame = match self.document.layout_shift_frame_stack.last() {
            None => &mut self.document.layout_shift,
            Some(owner) => match self.document.layout_shift_subframes.get_mut(owner) {
                Some(frame) => frame,
                None => return,
            },
        };
        let Some(root_transform) = frame.root_transform.clone() else {
            return;
        };
        let mut clip_rect = ClipChainRectInUntil(&state.clip, frame.root_clip.as_ref(), &root_transform);
        if in_local_root {
            // The visual viewport clip of the main frame.
            clip_rect = match (clip_rect, main_viewport) {
                (Some(clip), Some(viewport)) => Some(IntersectRects(&clip, &viewport)),
                (None, viewport) => viewport,
                (clip, None) => clip,
            };
        }
        let Some(clip_rect) = clip_rect else {
            return;
        };
        let map = |rect: PaintRect| {
            paint_artifact::geometry_mapper::SourceToDestinationRect(
                &state.transform,
                &root_transform,
                rect,
            )
        };
        let point = |(x, y): (f64, f64)| {
            map(PaintRect {
                x,
                y,
                width: 0.0,
                height: 0.0,
            })
            .map(|mapped| (mapped.x, mapped.y))
        };
        let offset = |rect: PaintRect, by: (f64, f64)| PaintRect {
            x: rect.x + by.0,
            y: rect.y + by.1,
            ..rect
        };
        // crbug.com/1187979: the old starting point and rect are shifted by
        // the scroll delta.
        let (Some(old_rect_in_root), Some(new_rect_in_root), Some(old_point), Some(new_point)) = (
            map(offset(old_rect, scroll_delta)),
            map(new_rect),
            point((
                old_starting_point.0 + scroll_delta.0,
                old_starting_point.1 + scroll_delta.1,
            )),
            point(new_starting_point),
        ) else {
            return;
        };
        frame.tracker.ObjectShifted(ObservedShift {
            node_id,
            old_rect_in_root,
            new_rect_in_root,
            old_starting_point: old_point,
            new_starting_point: new_point,
            clip_rect,
            threshold,
            horizontal_writing_mode,
        });
    }

    /// A frame's LayoutView was visited: its LocalBorderBoxProperties are
    /// the frame's layout shift root (layout_shift_tracker.cc:294-297), and a
    /// child frame's VisibleContentRect(kExcludeScrollbars) and size are its
    /// viewport and its view rect (NotifyPrePaintFinished,
    /// SubframeWeightingFactor).
    fn LayoutShiftRootVisited(
        &mut self,
        fragment: &FragmentPaintData,
        state: &paint_artifact::paint_property_tree::PropertyTreeState,
    ) {
        let device_scale = self.document.layout_shift_device_scale;
        let frame = match self.document.layout_shift_frame_stack.last().copied() {
            None => &mut self.document.layout_shift,
            Some(owner) => {
                let frame = self.document.layout_shift_subframes.entry(owner).or_default();
                let size = fragment.ViewSize();
                frame.frame_size = (size.width, size.height);
                frame.viewport = fragment
                    .GetLayoutObject()
                    .and_then(|object| unsafe {
                        foundation::DynamicTo::<layout::object::LayoutBox>(object).as_ref()
                    })
                    .and_then(|layout_box| unsafe { layout_box.GetScrollableArea().as_ref() })
                    .map(|area| {
                        let rect = area.LayoutContentRectDefault();
                        PaintRect {
                            x: 0.0,
                            y: 0.0,
                            width: rect.size.width.ToDouble(),
                            height: rect.size.height.ToDouble(),
                        }
                    })
                    .or(Some(PaintRect {
                        x: 0.0,
                        y: 0.0,
                        width: size.width,
                        height: size.height,
                    }));
                frame
            }
        };
        frame.tracker.SetDeviceScaleFactor(device_scale);
        frame.root_transform = Some(state.transform.clone());
        frame.root_clip = Some(state.clip.clone());
    }

    /// LayoutShiftTracker::SubframeWeightingFactor (layout_shift_tracker.cc:
    /// 497-535) of the child frame `owner`: the area of its view rect mapped
    /// into the local root's LayoutView (clipped on the way and by the
    /// visual viewport) over the visual viewport's area.
    fn LayoutShiftSubframeWeightingFactor(&self, owner: u64) -> f64 {
        let (Some(frame), Some(root_transform), Some(viewport)) = (
            self.document.layout_shift_subframes.get(&owner),
            self.document.layout_shift.root_transform.as_ref(),
            self.document.viewport,
        ) else {
            return 0.0;
        };
        let viewport_area = viewport.width.round() * viewport.height.round();
        if viewport_area <= 0.0 {
            return 0.0;
        }
        let (Some(subframe_transform), Some(subframe_clip)) =
            (frame.root_transform.as_ref(), frame.root_clip.as_ref())
        else {
            return 0.0;
        };
        let Some(mut rect) = paint_artifact::geometry_mapper::SourceToDestinationRect(
            subframe_transform,
            root_transform,
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: frame.frame_size.0,
                height: frame.frame_size.1,
            },
        ) else {
            return 0.0;
        };
        if let Some(clip) =
            ClipChainRectInUntil(subframe_clip, self.document.layout_shift.root_clip.as_ref(), root_transform)
        {
            rect = Intersect(rect, &clip);
        }
        rect = Intersect(rect, &viewport);
        // PixelSnappedSize.
        let visible_area = rect.width.round() * rect.height.round();
        visible_area / viewport_area
    }

    /// The layout shift of each frame and walk since the last call
    /// (LayoutShiftTracker::NotifyPrePaintFinished's reports).
    pub fn TakeLayoutShift(&mut self) -> Vec<crate::layout_shift_tracker::LayoutShiftReport> {
        std::mem::take(&mut self.document.layout_shift_reports)
    }

    /// Source: PaintInvalidator::InvalidatePaint (paint_invalidator.cc:
    /// 217-290) for a visited object UpdateContext admitted, after the
    /// builder updated its PaintOffset or advanced the context past it:
    /// the box and object invalidators compare the previous values the
    /// LayoutBox and FragmentData kept (`old_paint_offset`, the LayoutBox
    /// gap baseline `old_gap_rules`) with the current ones, invalidate the
    /// object's clients and save the current geometry for the next walk.
    #[allow(clippy::too_many_arguments)]
    fn InvalidatePaintForVisit(
        &mut self,
        fragment: PaintFragmentSource<'_>,
        old_gap_rules: Option<&layout::result::GapRulePaintData>,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
        invalidation_context: PaintInvalidatorContext,
    ) -> bool {
        let cursor = fragment.Cursor();
        let table_cell_geometry_changed = fragment.WriteFragmentPaintData(fragment.Id(), |resident_fragment| {
            self.paint_invalidator.InvalidatePaint(
                resident_fragment,
                PaintInvalidationInput {
                    cursor,
                    old_gap_rules,
                    old_paint_offset,
                    new_paint_offset,
                    invalidation_context,
                },
            )
        });
        let resident_fragment = fragment.PaintData();
        // PaintInvalidator.cc:278-285. Visibility:hidden clients still
        // invalidate observations even when they do not invalidate paint.
        let invalidation = resident_fragment.pre_paint_invalidation;
        let client_reason = resident_fragment
            .paint
            .DisplayItemClientState()
            .invalidation_reason
            .unwrap_or(foundation::PaintInvalidationReason::kNone);
        // PrePaintTreeWalk.cc:123-132: any actual paint invalidation
        // requires the next scroll/visibility observation.
        if client_reason != foundation::PaintInvalidationReason::kNone {
            self.document.intersection_observation_state = self.document.intersection_observation_state.max(
                dom_values::intersection_observation_state::IntersectionObservationState::ScrollAndVisibilityOnly,
            );
        }
        if invalidation.should_check_layout_for_paint_invalidation
            && (foundation::IsLayoutPaintInvalidationReason(client_reason)
                || client_reason == foundation::PaintInvalidationReason::kJustCreated
                || !resident_fragment.Style().is_some_and(|style| {
                    style.Visibility() == style_values::EVisibility::kVisible
                }))
        {
            self.document.intersection_observation_state =
                dom_values::intersection_observation_state::IntersectionObservationState::Desired;
        }
        table_cell_geometry_changed
    }

    /// Whether the visited object `fragment` takes the builder's
    /// context-only path (DeriveChildContext then gives its children their
    /// context).
    ///
    /// Source: PaintPropertyTreeBuilder (paint_property_tree_builder.cc
    /// UpdateForSelf / UpdateForChildren) with neither NeedsPaintPropertyUpdate
    /// nor force_subtree_update_reasons, and PrePaintTreeWalk::WalkInternal
    /// (pre_paint_tree_walk.cc:650-760): the object is visited for a
    /// descendant's dirty bit (NeedsTreeBuilderContextUpdate for the
    /// descendant) or for its own paint invalidation only, so its own
    /// FragmentData stays as its last build left it and the builder only
    /// advances the context past its existing nodes. The conditions are those
    /// under which the walk would skip the object's whole subtree
    /// (CanSkipSubtree), except the descendant and paint-check bits, plus the
    /// inputs a build reads beside the context: the composited
    /// container's subpixel movement, which a rebuild of an unmoved object
    /// resets, and a property value changed in place outside the walk, which
    /// the stored cull rects were mapped through.
    ///
    /// Paint invalidation is not a reason to build. Chromium marks the whole
    /// container chain of a paint-dirtied object ShouldCheckForPaintInvalidation
    /// (LayoutObject::SetShouldCheckForPaintInvalidation*,
    /// layout_object.cc), and a relaid-out object
    /// ShouldCheckLayoutForPaintInvalidation (ClearNeedsLayout); neither is
    /// NeedsPaintPropertyUpdate, so the builder only advances its context past
    /// the object (ObjectRequiresTreeBuilderContext without a property update)
    /// and PaintInvalidator::InvalidatePaint runs on the unchanged
    /// PaintOffset. The value says whether that invalidation runs.
    /// Neither is the PhysicalFragment the last visit walked: Chromium keys
    /// FragmentData on the LayoutObject, so a box the replacement LayoutResult
    /// re-created with the same link offset, size and saved box geometry keeps
    /// its FragmentData, as one without layout change does; the dirty bits
    /// Layout set (NeedsPaintPropertyUpdate) decide whether it is rebuilt.
    ///
    /// The error is the PRE_PAINT_CLEAN_REJECT_FIELDS index of the first
    /// failing condition group.
    fn CleanVisitChildContext(
        &self,
        fragment: &PaintFragmentSource<'_>,
        ctx: &WalkContext,
        inside: bool,
        display_item_fragment: u32,
        fragmentainer: u64,
    ) -> Result<bool, usize> {
        let invalidation = fragment.pre_paint_invalidation;
        let client = fragment.paint.DisplayItemClientId();
        if self.document.full_walk
            || ctx.force_subtree
            || ctx.context_changed
            || (ctx.inherited.root && (self.document.local_frame_depth != 0 || self.document.root_context_changed))
        {
            return Err(CLEAN_REJECT_FORCED);
        }
        if invalidation.needs_paint_property_update
            || invalidation.effective_allowed_touch_action_changed
            || invalidation.blocking_wheel_event_handler_changed
        {
            return Err(CLEAN_REJECT_OWN_PROPERTY);
        }
        let is_box = fragment.ViewKind() == FragmentKind::kBox && fragment.paint.HasSource();
        // A subtree invalidation check still visits the children through
        // WalkCleanObject. For example, UpdateScrollOrigin changes their
        // paint offset while UpdateScrollAndScrollTranslation advances past
        // the existing nodes (paint_property_tree_builder.cc:3516-3561).
        if invalidation.subtree_should_do_full_paint_invalidation
            || (invalidation.should_check_layout_for_paint_invalidation && !is_box)
        {
            return Err(CLEAN_REJECT_OWN_LAYOUT);
        }
        if invalidation.child_pre_paint_blocked_by_display_lock
            || ctx.inherited.effective_allowed_touch_action_changed
            || ctx.inherited.blocking_wheel_event_handler_changed
            || ctx.inherited.canvas_contents.is_some()
            || ctx.invalidation.NeedsSubtreeWalk()
            || fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer)
            || (crate::compositing_reason_finder::IsFixedToView(fragment) && fragment.ViewEstablishesPaintState())
            || self.document.local_frame_views.contains_key(&client)
            || self.document.must_build_clients.contains(&client)
            || self.document.previous_display_lock_walks.contains_key(&client)
            || inside != fragment.paint.InsideBlockingWheelEventHandler()
        {
            return Err(CLEAN_REJECT_WALK_STATE);
        }
        let data = fragment
            .PrePaintData()
            .filter(|data| data.WasWalked() && data.HasLocalBorderBoxProperties())
            .ok_or(CLEAN_REJECT_RECORD_GEOMETRY)?;
        let record = data.WalkRecord();
        if record.link_offset != fragment.Cursor().ViewOffsetInContainer()
            || record.size != fragment.ViewSize()
            || record.display_item_fragment != display_item_fragment
            || record.fragmentainer != fragmentainer
        {
            return Err(CLEAN_REJECT_RECORD_GEOMETRY);
        }
        let owner = WalkedOwner(fragment.Cursor());
        let owner_replaced = record.walked_owner != owner;
        // Only a box fragment's FragmentData is the LayoutObject's across
        // relayout (a FragmentItem's is keyed on its inline container).
        if owner == (0, 0)
            || (owner_replaced && !(is_box && owner.1 == 0 && record.walked_owner.1 == 0))
        {
            return Err(CLEAN_REJECT_RECORD_OWNER);
        }
        if self.document.properties_changed_outside_walk {
            return Err(CLEAN_REJECT_PROPERTY_CHANGE);
        }
        // An ancestor moved by a subpixel amount under a composited container
        // (paint_property_tree_builder.cc UpdateForPaintOffsetTranslation);
        // the rebuild of this object propagates or resets it.
        let delta = ctx
            .inherited
            .directly_composited_container_paint_offset_subpixel_delta;
        if delta.x != 0.0 || delta.y != 0.0 {
            return Err(CLEAN_REJECT_SUBPIXEL_DELTA);
        }
        // A replaced or relaid-out box keeps the values its last build
        // derived from its geometry only while that geometry is the one its
        // last paint invalidation saved (SavePreviousBoxGeometriesIfNeeded).
        if (owner_replaced || invalidation.should_check_layout_for_paint_invalidation)
            && !self.paint_invalidator.GeometryMatchesPrevious(fragment)
        {
            return Err(CLEAN_REJECT_RECORD_GEOMETRY);
        }
        // PaintInvalidator::UpdateContext: whether InvalidatePaint runs for
        // the object. A table cell's invalidation also propagates its
        // geometry change to the row and table (CellGeometryChanged), which
        // the build path runs.
        let mut probe = ctx.invalidation;
        let invalidate = self.paint_invalidator.UpdateContext(fragment, &mut probe);
        if invalidate && fragment.GetLayoutObject().is_some_and(LayoutObject::IsTableCell) {
            return Err(CLEAN_REJECT_WALK_STATE);
        }
        Ok(invalidate)
    }

    /// Source: paint_property_tree_builder.cc FragmentPaintPropertyTreeBuilder::
    /// UpdateForSelf / UpdateForChildren for an object that needs no property
    /// update and no forced subtree update: every Update* step leaves the
    /// existing ObjectPaintProperties node alone and only advances the
    /// context past it. The advanced context is read from the occurrence's
    /// FragmentData: the paint offset from PaintOffset() (moved by
    /// ScrollOrigin below a ScrollTranslation, reset below an SVG root,
    /// ChildGeometryOrigin), the current transform / clip / effect from
    /// ContentsProperties() (UpdateForChildren's ScrollTranslation,
    /// ReplacedContentTransform, Perspective and OverflowClip), the 3D
    /// rendering context and flattening from the transform slots and the
    /// style (UpdateTransform / UpdatePerspective /
    /// UpdateReplacedContentTransform), and the contents cull rect and
    /// infinite-cull subtree bit CullRectUpdater stored for it. The
    /// composited-container subpixel delta is zero: the object did not move
    /// (CleanVisitChildContext admits no inherited delta).
    fn DeriveChildContext(
        &self,
        fragment: &FragmentPaintData,
        data: &PrePaintFragmentData,
        inherited: &InheritedContext,
        inside: bool,
        subtree_should_use_infinite_cull_rect: bool,
    ) -> ChildContext {
        let slots = data.PaintProperties();
        let has_scroll_translation =
            slots.is_some_and(|properties| properties.ScrollTranslation().is_some());
        let scroll_origin = has_scroll_translation.then(|| fragment.ViewScrollOrigin().unwrap_or_default());
        let mut properties = PropertyTreeState {
            nodes: data.ContentsProperties(),
            ..Default::default()
        };
        SyncPropertyIds(&mut properties);
        let style = SourceStyle(fragment);
        let preserves_3d = style.is_some_and(ComputedStyle::Preserves3D)
            && self.property_builder.ObjectTypeMightNeedPaintProperties(fragment);
        let has_perspective = slots.is_some_and(|properties| properties.Perspective().is_some());
        let has_replaced_content_transform =
            slots.is_some_and(|properties| properties.ReplacedContentTransform().is_some());
        let mut rendering_context_id = if preserves_3d {
            data.LocalBorderBoxPropertiesRef().map_or(0, |state| {
                paint_artifact::property_cell::with_access(|a| {
                    state.transform.RenderingContextId(a)
                })
            })
        } else {
            0
        };
        let mut should_flatten = !preserves_3d;
        if has_perspective {
            should_flatten = false;
        }
        if has_replaced_content_transform {
            should_flatten = true;
            rendering_context_id = 0;
        }
        ChildContext {
            inside_blocking_wheel_event_handler: inside,
            effective_allowed_touch_action_changed: inherited.effective_allowed_touch_action_changed,
            blocking_wheel_event_handler_changed: inherited.blocking_wheel_event_handler_changed,
            paint_offset: ChildGeometryOrigin(fragment, FragmentPaintOffset(data), scroll_origin),
            cull: StoredCullRects(data, Some(inherited.cull)).1,
            fixed_background_acts_as_scroll: inherited.fixed_background_acts_as_scroll
                || self.property_builder.EstablishesFixedBackgroundContainingBlock(
                    fragment,
                    inherited.root,
                ),
            canvas_contents: fragment
                .paint
                .CanvasLayoutObjectIdentity()
                .map(|layout_object| CanvasContentsContext {
                    layout_object,
                    properties: properties.clone(),
                })
                .or_else(|| inherited.canvas_contents.clone()),
            properties,
            rendering_context_id,
            should_flatten_inherited_transform: should_flatten,
            can_inherit_backface_visibility: !preserves_3d,
            directly_composited_container_paint_offset_subpixel_delta: Offset::default(),
            subtree_should_use_infinite_cull_rect,
            flex_or_grid_items: self.property_builder.ChildrenAreFlexOrGridItems(fragment),
        }
    }

    /// Source: cull_rect_updater.cc:393-541 (CullRectUpdater::UpdateForSelf
    /// with ComputeFragmentCullRect / ComputeFragmentContentsCullRect and
    /// SetFragmentCullRect / SetFragmentContentsCullRect, cc:44-90) for an
    /// object whose parent cull rect or previous paint result can affect
    /// its culling. The object's cull rects are
    /// mapped again from the new parent cull rect through its unchanged
    /// LocalBorderBoxProperties and ContentsProperties, as the builder maps
    /// them, without a paint property update. A changed rect of a layer the
    /// last paint may have clipped repaints it
    /// (SetLayerNeedsRepaintOnCullRectChange, cc:44-49).
    fn UpdateCullRectsForCleanVisit(
        &mut self,
        fragment: &PaintFragmentSource<'_>,
        ctx: &WalkContext,
        use_infinite: bool,
        own_previous_paint_result: paint_artifact::PaintResult,
    ) {
        let cursor = fragment.Cursor();
        let Some(slot) = fragment.PrePaintSlot() else {
            return;
        };
        let (record, old_self, old_contents, local_state, contents_state) = {
            let Some(data) = fragment.PrePaintData() else {
                return;
            };
            if data.WalkRecord().subtree_inherits_cull {
                return;
            }
            let (old_self, old_contents) = StoredCullRects(data, ctx.old_parent_contents_cull);
            (
                *data.WalkRecord(),
                old_self,
                old_contents,
                data.LocalBorderBoxProperties(),
                data.ContentsProperties(),
            )
        };
        let (new_self, new_contents, expanded) = if use_infinite || self.document.IsUnclippedLayoutView(fragment) {
            (None, None, (false, false))
        } else {
            let expansion_ratio = self.document.CullExpansionRatio(
                self.cull_rect_updater.as_ref(),
                cursor.DocumentResources().map(|resources| &**resources),
            );
            let (new_self, self_expanded) = self.cull_rect_updater.MapCullRect(
                ctx.inherited.cull,
                Some(old_self),
                &self.document.viewport_properties.nodes,
                &ctx.inherited.properties.nodes,
                &local_state,
                expansion_ratio,
            );
            let (new_contents, contents_expanded) = self.cull_rect_updater.MapCullRect(
                new_self,
                Some(old_contents),
                &self.document.viewport_properties.nodes,
                &local_state,
                &contents_state,
                expansion_ratio,
            );
            (new_self, new_contents, (self_expanded, contents_expanded))
        };
        // No independent rect to store or repaint. The painting layer
        // saw this change when its own contents rect was updated.
        if !record.layer_cull_rects
            && Some(old_self) == ctx.old_parent_contents_cull
            && Some(old_contents) == ctx.old_parent_contents_cull
            && new_self == ctx.inherited.cull
            && new_contents == ctx.inherited.cull
        {
            return;
        }
        // As WalkObject: the own layer's previous paint result, else the
        // painting layer's.
        let cull_repaint_result = if cursor.OwnPaintLayer().is_some() {
            own_previous_paint_result
        } else {
            cursor
                .PaintingLayer()
                .map_or(paint_artifact::PaintResult::kMayBeClippedByCullRect, |layer| {
                    layer.PreviousPaintResult()
                })
        };
        if CullRectChangeNeedsRepaint(
            cull_repaint_result,
            Some(old_self),
            Some(old_contents),
            new_self,
            new_contents,
        ) {
            self.document.stats.cull_change_repaints += 1;
            if browser_tracing::enabled() {
                crate::cull_rect_updater::TraceCullChangeRepaint(
                    cursor,
                    fragment,
                    &local_state,
                    own_previous_paint_result,
                    cull_repaint_result,
                    Some(old_self),
                    Some(old_contents),
                    new_self,
                    new_contents,
                    expanded,
                );
            }
            SetLayerNeedsRepaintOnCullRectChange(fragment);
        }
        // A non-layer may have stopped inheriting even when its mapped
        // bounds stayed fixed (e.g. an overflow clip during expansion).
        if record.layer_cull_rects {
            if new_self == old_self && new_contents == old_contents {
                return;
            }
            // SAFETY: the walk is the occurrence's single PrePaint writer
            // here; no reference into the slot is live.
            if let Some(target) = unsafe { FragmentCullRects::ForLayer(cursor) } {
                self.cull_rect_updater.SetFragmentCullRects(target, new_self, new_contents);
            }
        } else {
            // WriteRechromPaintDataTo's rule: an object without a PaintLayer
            // keeps its own rects only when they differ from its paint
            // parent's contents cull rect.
            let rects = (ctx.inherited.cull != new_self || ctx.inherited.cull != new_contents)
                .then_some((new_self, new_contents));
            // SAFETY: as above.
            let data = unsafe { slot.Ensure::<PrePaintFragmentData>() };
            data.RechromPaintMut().SetNonLayerCullRects(rects);
        }
        // cull_rect_updater.cc:67-89 and paint_layer_scrollable_area.cc:
        // 1919-1920 (DidUpdateCullRect).
        if new_contents != old_contents {
            fragment.paint.SetLastCullRectUpdateScrollPosition(
                fragment
                    .GetLayoutObject()
                    .map_or(Offset::default(), LayoutObject::PaintScrollOffset),
            );
        }
    }

    /// Source: PrePaintTreeWalk::WalkInternal and WalkChildren
    /// (pre_paint_tree_walk.cc:650-760,1517-1582) for an object admitted by
    /// CleanVisitChildContext: the builder's context-only path. No property
    /// node, PaintOffset or LocalBorderBoxProperties change. The layer's
    /// cull rects can still change without building a PaintTreeNode.
    /// PaintInvalidator::InvalidatePaint runs on the unchanged PaintOffset
    /// when `invalidate` (UpdateContext admitted it), and the children are
    /// walked with the context DeriveChildContext reads from the
    /// occurrence's FragmentData.
    #[allow(clippy::too_many_arguments)]
    fn WalkCleanObject(
        &mut self,
        fragment: PaintFragmentSource<'_>,
        ctx: WalkContext,
        invalidate: bool,
        inside: bool,
        display_item_fragment: u32,
        fragmentainer: u64,
        t_start: Option<std::time::Instant>,
    ) -> VisitResult {
        let profile = t_start.is_some();
        let checkpoint = || profile.then(std::time::Instant::now);
        self.document.stats.clean_visits += 1;
        let cursor = fragment.Cursor();
        let mut invalidation_context = ctx.invalidation;
        // The subtree flags and the painting layer advance for the children;
        // CleanVisitChildContext already probed whether InvalidatePaint runs.
        let _ = self.paint_invalidator.UpdateContext(&fragment, &mut invalidation_context);
        // SAFETY: this walk retains the source lease for the painting layer.
        unsafe { PaintInvalidatorContext::UpdatePaintingLayer(&fragment, cursor, &mut invalidation_context) };
        self.document.stats.invalidation_nodes += invalidate as usize;
        // The first step of every build (BuildNode).
        fragment
            .paint
            .UpdateSourcePaintLayerDescendantDependentFlags();
        let data = fragment.PrePaintData().expect("a clean visit has FragmentData");
        let old_children_contents_cull = Some(StoredCullRects(data, ctx.old_parent_contents_cull).1);
        let record = data.WalkRecord();
        let inputs = prepaint_data::cull::CullRectDecisionInputs::from(record.cull_decision_inputs);
        let has_children = OrdinaryPaintSourceChildren(fragment).next().is_some();
        // CullRectUpdater::ShouldUseInfiniteCullRect (cull_rect_updater.cc:
        // 164-178) depends on the layer's previous paint result for a
        // non-composited transform. Re-evaluate culling independently of
        // whether any property node needs updating.
        let update_cull = ctx.cull_changed || inputs.has_non_composited_transform;
        let mut subtree_infinite = false;
        if has_children || update_cull {
            let previous = PreviousPaintResult(cursor, record.is_paint_layer);
            let decision = self.cull_rect_updater.ShouldUseInfiniteCullRect(
                &fragment,
                ctx.inherited.subtree_should_use_infinite_cull_rect,
                inputs,
                previous,
            );
            subtree_infinite = decision.subtree_should_use_infinite;
            if update_cull {
                self.UpdateCullRectsForCleanVisit(&fragment, &ctx, decision.use_infinite, previous);
            }
        }
        let (record, local_paint_offset, old_gap_rules, base) = {
            let data = fragment
                .PrePaintData()
                .expect("a clean visit has FragmentData");
            (
                *data.WalkRecord(),
                FragmentPaintOffset(data),
                if invalidate {
                    data.PreviousGapRules().cloned()
                } else {
                    None
                },
                // A leaf hands no child a context.
                has_children.then(|| {
                    self.DeriveChildContext(&fragment, data, &ctx.inherited, inside, subtree_infinite)
                }),
            )
        };
        // NeedsTreeBuilderContextUpdate: the derived context is the one the
        // children were built with unless it differs from the last build's.
        let digest = base.as_ref().map(ChildContextDigest);
        let child_cull = base.as_ref().map(|base| base.cull);
        let children_context_changed =
            digest.is_some_and(|digest| digest != record.child_context_digest);
        let children_cull_changed = !children_context_changed
            && child_cull.is_some_and(|cull| cull != record.child_cull);
        if let Some(base) = base.as_ref().filter(|_| ctx.inherited.root) {
            self.CaptureRootFixedPositionContext(base, None);
        }
        // PaintInvalidator::UpdateLayoutShiftTracking on the unchanged
        // PaintOffset and property nodes (the builder only advances the
        // context past them), before the invalidators run.
        let layout_shift_context = {
            let data = fragment
                .PrePaintData()
                .expect("a clean visit has FragmentData");
            let values = crate::layout_shift_tracker::LayoutShiftPropertyValues::Of(
                fragment.GetLayoutObject(),
                data.PaintProperties(),
            );
            let state = data
                .LocalBorderBoxPropertiesRef()
                .unwrap_or(&ctx.inherited.properties.nodes);
            self.UpdateLayoutShiftTracking(
                &fragment,
                state,
                Some(local_paint_offset),
                local_paint_offset,
                base.as_ref().map_or(local_paint_offset, |base| base.paint_offset),
                values,
                values,
                invalidate,
                ctx.inherited.root,
            )
        };
        let t_admitted = checkpoint();
        self.document.stats.profile_admission_ns += ProfileNs(t_start, t_admitted);
        if invalidate {
            // The PaintOffset the builder would recompute is the stored one:
            // the context, link offset and size are those of the last build.
            self.InvalidatePaintForVisit(
                fragment,
                old_gap_rules.as_deref(),
                Some(local_paint_offset),
                local_paint_offset,
                invalidation_context,
            );
        }
        if InlineOutlineCandidate(&fragment) {
            self.document.visited_inline_outline = true;
        }
        let t_invalidated = checkpoint();
        self.document.stats.profile_invalidation_ns += ProfileNs(t_admitted, t_invalidated);
        let child_auto_dark_mode_paused = fragment.WriteFragmentPaintData(fragment.Id(), |data| {
            ApplyAutoDarkModeState(
                data,
                local_paint_offset,
                cursor.DocumentResources(),
                ctx.auto_dark_mode_paused,
            )
        });
        let mut table_cell_geometry_changed = false;
        let mut subtree_inherits_cull = record.subtree_inherits_cull;
        let mut subtree_has_out_of_flow = IsOutOfFlowBoxOccurrence(&fragment);
        if let Some(base) = base.as_ref() {
            // A clean object did not move: its children's local movement is
            // their own (UpdateLayoutShiftTracking's parent context).
            self.document.layout_shift_parents.push(layout_shift_context);
            subtree_inherits_cull &= self.WalkChildren(
                fragment,
                local_paint_offset,
                base,
                invalidation_context,
                false,
                children_context_changed,
                children_cull_changed,
                old_children_contents_cull,
                child_auto_dark_mode_paused,
                display_item_fragment,
                fragmentainer,
                &mut table_cell_geometry_changed,
                &mut subtree_has_out_of_flow,
                t_invalidated,
            );
            self.document.layout_shift_parents.pop();
        }
        let t_looped = checkpoint();
        if let Some(slot) = fragment.PrePaintSlot() {
            // SAFETY: the walk is the occurrence's single PrePaint writer
            // here; no reference into the slot is live.
            let data = unsafe { slot.Ensure::<PrePaintFragmentData>() };
            // The FragmentData now describes the fragment this visit walked
            // (a replacement LayoutResult's box with unchanged geometry), and
            // the children were walked with the derived context.
            let walked_owner = WalkedOwner(cursor);
            let child_context_digest = digest.unwrap_or(record.child_context_digest);
            let child_cull = child_cull.unwrap_or(record.child_cull);
            if record.fragmentainer != 0
                || record.walked_owner != walked_owner
                || record.child_context_digest != child_context_digest
                || record.child_cull != child_cull
                || record.subtree_inherits_cull != subtree_inherits_cull
                || record.subtree_has_out_of_flow != subtree_has_out_of_flow
            {
                data.SetWalkRecord(PrePaintWalkRecord {
                    last_walk: self.document.consuming_walks,
                    walked_owner,
                    subtree_inherits_cull,
                    subtree_has_out_of_flow,
                    child_context_digest,
                    child_cull,
                    ..record
                });
            }
            data.SetPreviousGapRules(fragment.ViewGapRules());
            self.RegisterCommittedClients(cursor, &*fragment, data);
        }
        self.document.deferred_paint_flag_clears
            .push(&*fragment as *const FragmentPaintData);
        self.document.stats.profile_tail_ns += ProfileNs(t_looped, checkpoint());
        VisitResult {
            table_cell_geometry_changed,
            subtree_inherits_cull,
            subtree_has_out_of_flow,
        }
    }

    /// Source: PrePaintTreeWalk::WalkChildren (pre_paint_tree_walk.cc:
    /// 1517-1582): the children of the visited object `fragment` (and the
    /// LayoutView of an embedded local frame it owns) are walked with the
    /// context `base` it hands them, or returned from before their own
    /// context is built (CanSkipSubtree). Table cell invalidation writes
    /// the parent occurrence only after its child visit has completed.
    #[allow(clippy::too_many_arguments)]
    fn WalkChildren(
        &mut self,
        fragment: PaintFragmentSource<'_>,
        owner_local_paint_offset: Offset,
        base: &ChildContext,
        invalidation_context: PaintInvalidatorContext,
        force_children: bool,
        children_context_changed: bool,
        children_cull_changed: bool,
        old_children_contents_cull: Option<Option<PaintRect>>,
        child_auto_dark_mode_paused: bool,
        display_item_fragment: u32,
        fragmentainer: u64,
        table_cell_geometry_changed: &mut bool,
        subtree_has_out_of_flow: &mut bool,
        t_setup: Option<std::time::Instant>,
    ) -> bool {
        let mut children_inherit_cull = true;
        let profile = t_setup.is_some();
        let checkpoint = || profile.then(std::time::Instant::now);
        let client = fragment.paint.DisplayItemClientId();
        let embedded_view = self.document
            .local_frame_views
            .get(&client)
            .filter(|_| fragment.ViewCanPaintFragmentOccurrence())
            .cloned();
        let embedded_source = embedded_view
            .as_ref()
            .map(|view| PaintFragmentSource::FromCursor(view.root));
        self.document.physical_ancestor_ids.push(if fragment.ViewEstablishesPaintState() {
            fragment.ViewNodeId()
        } else {
            0
        });
        self.document.walk_ancestors.push(client);
        if embedded_view.is_some() {
            self.document.next_local_frame_ancestors
                .extend(self.document.walk_ancestors.iter().copied());
        }
        let t_loop = checkpoint();
        self.document.stats.profile_children_setup_ns += ProfileNs(t_setup, t_loop);
        if let Some(page) = self.document.page {
            if fragment.IsPaginatedRoot() {
                crate::pagination::PageProperties::Ensure(
                    &mut self.document.page_properties,
                    &mut self.document.property_node_store,
                    &base.properties,
                    page,
                );
            }
        }
        let mut recursion_ns = 0;
        for (child, is_local_frame) in OrdinaryPaintSourceChildren(fragment)
            .map(|child| (child, false))
            .chain(embedded_source.map(|child| (child, true)))
        {
            let child = child.Resolved();
            // A child paints in this object's scope unless it opens its own;
            // an embedded frame's root starts its document's walk at 0.
            let child_display_item_fragment = child
                .ViewOwnDisplayItemFragment()
                .unwrap_or(if is_local_frame { 0 } else { display_item_fragment });
            let child_fragmentainer = child
                .ViewOwnFragmentainerInstanceId()
                .unwrap_or(if is_local_frame { 0 } else { fragmentainer });
            // A fragmentainer (a column or page area) opens its own
            // fragmentainer scope. It has no LayoutObject, so no dirty bit
            // of its own, and Chromium never early-outs it:
            // WalkFragmentationContextRootChildren hands every fragmentainer
            // child to WalkFragmentainer, which always walks its children
            // (pre_paint_tree_walk.cc:987-1017,1114-1161); each of those takes
            // Walk's early-out with its own LayoutObject bits (:1504-1510).
            // Its descendants' dirty bits propagate through the flow thread
            // to the multicol container, never to the fragmentainer.
            let is_fragmentainer = !is_local_frame && child_fragmentainer != fragmentainer;
            if !is_local_frame && !is_fragmentainer {
                // pre_paint_tree_walk.cc:1477-1482: the child's walk returns
                // before it builds the child's context.
                let child = unsafe { child.ReadPrePaintInvalidationForVisit() };
                let stored = child.PrePaintData();
                let verdict = match stored {
                    Some(data) => self.CanSkipSubtree(
                        &child,
                        data,
                        force_children,
                        children_context_changed,
                        // A cull-only change needs a walk only down to
                        // independent cull rects (CullRectUpdater::UpdateForSelf).
                        children_cull_changed && !data.WalkRecord().subtree_inherits_cull,
                        base,
                        &invalidation_context,
                        child_display_item_fragment,
                        child_fragmentainer,
                    ),
                    None => Err(SKIP_REJECT_NO_DATA),
                };
                let skipped = match verdict {
                    Ok(()) => stored,
                    Err(reason) => {
                        self.document.stats.skip_rejects[reason] += 1;
                        None
                    }
                };
                if let Some(data) = skipped {
                    children_inherit_cull &= data.WalkRecord().subtree_inherits_cull;
                    *subtree_has_out_of_flow |= data.WalkRecord().subtree_has_out_of_flow;
                    self.document.stats.skipped_subtrees += 1;
                    PropagateAutoDarkModeOverCursor(child.Cursor(), child_auto_dark_mode_paused);
                    continue;
                }
            }
            let mut child_inherited = if is_local_frame {
                self.ContextForFrame(
                    &fragment,
                    owner_local_paint_offset,
                    base,
                    embedded_view.as_ref().unwrap(),
                )
            } else {
                self.ContextForChild(&child, base)
            };
            // Blink pre_paint_tree_walk.cc:1060-1107. Every page area
            // contributes to the same stitched flow. A neighbouring area's
            // overflow can be visible through the selected sheet's clip.
            if let Some(page) = self.document.page {
                if fragment.IsPaginatedRoot() {
                    // out_of_flow_layout_part.cc:2877-2893 advances links
                    // for appended pages. Decorations always paint at the
                    // sheet origin, including on these continuations.
                    let link = child.Cursor().ViewOffsetInContainer();
                    child_inherited.paint_offset.x -= link.x;
                    child_inherited.paint_offset.y -= link.y;
                } else if fragment.IsPageBorderBox() {
                    let area = child.ResidentBoxFragment().expect("page border child is a page area");
                    let offset = area.OffsetFromRootFragmentationContext();
                    child_inherited.paint_offset = Offset {
                        x: offset.left.ToDouble(),
                        y: offset.top.ToDouble(),
                    };
                    let window = self.document.page_properties.as_ref()
                        .expect("paginated root precedes page areas");
                    child_inherited.properties = window.content.clone();
                    child_inherited.cull = Some(window.cull);
                } else if page.scale != 1. && child.IsPageBorderBox() {
                    crate::pagination::FitBorder(
                        &mut self.document.property_node_store,
                        &mut child_inherited.properties,
                        child.Cursor().ViewOffsetInContainer(),
                        page.scale,
                    );
                }
            }
            let child_context = WalkContext {
                inherited: child_inherited,
                invalidation: invalidation_context,
                force_subtree: force_children,
                // An embedded frame's LayoutView has no previous context of
                // its owner's to compare with.
                context_changed: is_local_frame || children_context_changed,
                cull_changed: children_cull_changed,
                // The previous cull a child without stored rects inherited
                // is the one the parent handed it. ContextForChild hands an
                // SVG hidden container the infinite resource context
                // (paint_property_tree_builder.cc:4519-4532), never the
                // parent's contents cull: Chromium gives no cull rect to
                // anything under it (cull_rect_updater.cc:293-294) and paints
                // it only as a resource with an infinite cull
                // (SVGObjectPainter::PaintResourceSubtree). Comparing it with
                // the parent's finite contents cull reported a cull change,
                // and a repaint, on every visit of the hidden subtree.
                old_parent_contents_cull: if !is_local_frame
                    && child.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer)
                {
                    Some(None)
                } else {
                    old_children_contents_cull
                },
                auto_dark_mode_paused: child_auto_dark_mode_paused,
            };
            let frame_fixed_context = is_local_frame.then(|| self.document.root_fixed_position.take());
            let previous_wheel_targets = is_local_frame.then(|| {
                std::mem::replace(
                    &mut self.document.active_blocking_wheel_targets,
                    embedded_view
                        .as_ref()
                        .unwrap()
                        .blocking_wheel_targets
                        .clone(),
                )
            });
            self.document.local_frame_depth += u32::from(is_local_frame);
            if is_local_frame {
                // The embedded LocalFrameView's own LayoutShiftTracker.
                self.document.layout_shift_frame_stack.push(client);
            }
            self.document.display_item_fragment_scope = Some(child_display_item_fragment);
            self.document.fragmentainer_scope = Some(child_fragmentainer);
            let t_child = checkpoint();
            let result = self.WalkObject(child, child_context);
            *subtree_has_out_of_flow |= result.subtree_has_out_of_flow;
            children_inherit_cull &= !is_local_frame && !is_fragmentainer && result.subtree_inherits_cull;
            recursion_ns += ProfileNs(t_child, checkpoint());
            if is_local_frame {
                self.document.layout_shift_frame_stack.pop();
            }
            self.document.local_frame_depth -= u32::from(is_local_frame);
            if let Some(previous) = previous_wheel_targets {
                self.document.active_blocking_wheel_targets = previous;
            }
            if is_local_frame {
                self.document.completed_local_frame_prepaint.insert(client);
            }
            if let Some(fixed) = frame_fixed_context {
                self.document.root_fixed_position = fixed;
            }
            if result.table_cell_geometry_changed {
                *table_cell_geometry_changed = fragment.WriteFragmentPaintData(fragment.Id(), |owner| {
                    self.paint_invalidator.InvalidateAncestorAndPropagate(owner)
                });
            }
        }
        self.document.walk_ancestors.pop();
        self.document.physical_ancestor_ids.pop();
        self.document.stats.profile_child_loop_ns +=
            ProfileNs(t_loop, checkpoint()).saturating_sub(recursion_ns);
        children_inherit_cull
    }

    /// The end of one visit: the occurrence's Rechrom-only paint values, walk
    /// record and the LayoutBox gap baseline go to its FragmentData (the
    /// builder already stored PaintOffset, ObjectPaintProperties and
    /// LocalBorderBoxProperties), and the object's consumed paint flags are
    /// cleared after the walk (pre_paint_tree_walk.cc:1584-1585: once every
    /// fragment read them; a display-locked object keeps its descendant
    /// bits).
    fn FinishVisit(
        &mut self,
        node: &mut PaintTreeNode<'static>,
        fragment: PaintFragmentSource<'_>,
        record: PrePaintWalkRecord,
        table_cell_geometry_changed: bool,
    ) -> VisitResult {
        if let Some(slot) = fragment.PrePaintSlot() {
            // SAFETY: the walk is the occurrence's single PrePaint writer
            // here; no reference into the slot is live.
            let data = unsafe { slot.Ensure::<PrePaintFragmentData>() };
            WriteRechromPaintDataTo(node, data);
            data.SetWalkRecord(record);
            data.SetPreviousGapRules(fragment.ViewGapRules());
            self.RegisterCommittedClients(fragment.Cursor(), &*fragment, data);
        }
        self.document.deferred_paint_flag_clears
            .push(&*fragment as *const FragmentPaintData);
        VisitResult {
            table_cell_geometry_changed,
            subtree_inherits_cull: record.subtree_inherits_cull,
            subtree_has_out_of_flow: record.subtree_has_out_of_flow,
        }
    }

    pub(crate) fn viewport_cull_for_special_paint(&self) -> Option<PaintRect> {
        self.document.viewport
    }
    pub(crate) fn viewport_contents_clip_for_special_paint(
        &self,
    ) -> std::sync::Arc<paint_artifact::paint_property_tree::ClipPaintPropertyNode> {
        self.document.root_fixed_position
            .as_ref()
            .expect("resident root fixed-position context")
            .properties
            .nodes
            .clip
            .clone()
    }
    pub(crate) fn viewport_properties_for_special_paint(
        &self,
    ) -> paint_artifact::paint_property_tree::PropertyTreeState {
        self.document.viewport_properties.nodes.clone()
    }
    /// Install current native views before entering the root lifecycle. Old
    /// leases stay live until the existing tree has been rebound and retained.
    pub fn SetLocalFrameViews(&mut self, views: impl IntoIterator<Item = EmbeddedLocalFrameView>) {
        let views: HashMap<_, _> = views
            .into_iter()
            .map(|view| (view.owner_client, view))
            .collect();
        self.document.local_frame_sources_changed |= views.len() != self.document.local_frame_views.len()
            || views.iter().any(|(owner, view)| {
                self.document.local_frame_views.get(owner).is_none_or(|old| {
                    !old.lease.PtrEq(&view.lease)
                        || old.cross_origin_to_parent != view.cross_origin_to_parent
                })
            });
        self.document.local_frame_views = views;
    }
    /// Returns whether the target set changed.
    pub fn SetBlockingWheelEventHandlerTargets(&mut self, targets: Arc<[u64]>) -> bool {
        let changed = *self.document.root_blocking_wheel_targets != *targets;
        self.document.root_blocking_wheel_targets = targets;
        changed
    }

    pub fn LocalFramePrePaintCompleted(&self, owner_client: u64) -> bool {
        self.document.completed_local_frame_prepaint.contains(&owner_client)
    }

    pub fn LocalFrameViews(&self) -> impl Iterator<Item = &EmbeddedLocalFrameView> {
        self.document.local_frame_views.values()
    }

    /// The same-Page child LocalFrameView embedded by the object whose
    /// DisplayItemClient is `owner_client` (LayoutEmbeddedContent::
    /// ChildFrameView, as EmbeddedContentPainter reaches it).
    pub fn LocalFrameView(&self, owner_client: u64) -> Option<&EmbeddedLocalFrameView> {
        self.document.local_frame_views.get(&owner_client)
    }

    // Source: pre_paint_tree_walk.cc:1538-1575 and
    // PaintPropertyTreeBuilder::SetupContextForFrame, source.cc:192-226.
    fn ContextForFrame(
        &self,
        owner: &FragmentPaintData,
        // The owner's LOCAL paint offset (FragmentData::PaintOffset()).
        owner_local_paint_offset: Offset,
        base: &ChildContext,
        view: &EmbeddedLocalFrameView,
    ) -> InheritedContext {
        let replaced = owner.ViewReplacedContent().unwrap();
        let mut properties = base.properties.clone();
        if view.cross_origin_to_parent {
            let candidate = paint_artifact::property_cell::with_access(|access| {
                let mut effect = Some(&properties.nodes.effect);
                let mut candidate = None;
                while let Some(current) = effect {
                    if current.HasReferenceFilter(access) {
                        candidate = current.Parent(access).cloned();
                    }
                    effect = current.Parent(access);
                }
                candidate
            });
            if let Some(effect) = candidate {
                properties.effect_id = effect.id;
                properties.nodes.effect = effect;
            }
        }
        InheritedContext {
            inside_blocking_wheel_event_handler: base.inside_blocking_wheel_event_handler,
            effective_allowed_touch_action_changed: base.effective_allowed_touch_action_changed,
            blocking_wheel_event_handler_changed: base.blocking_wheel_event_handler_changed,
            // The frame's LayoutView starts at the owner's replaced content
            // box, rounded as the frame's location (the frame view's
            // DeprecatedLocation SetupContextForFrame adds, 210-213).
            paint_offset: Offset {
                x: (owner_local_paint_offset.x + replaced.offset.x).round(),
                y: (owner_local_paint_offset.y + replaced.offset.y).round(),
            },
            cull: base.cull,
            fixed_background_acts_as_scroll: false,
            properties,
            canvas_contents: None,
            rendering_context_id: 0,
            should_flatten_inherited_transform: true,
            can_inherit_backface_visibility: true,
            directly_composited_container_paint_offset_subpixel_delta: Offset::default(),
            subtree_should_use_infinite_cull_rect: base.subtree_should_use_infinite_cull_rect,
            root: true,
            flex_or_grid_item: false,
        }
    }

    /// `root` is the walk root's build; a root that took the context-only
    /// path (only the top document's, see CleanVisitChildContext) has none.
    fn CaptureRootFixedPositionContext(
        &mut self,
        base: &ChildContext,
        root: Option<&PaintTreeNode<'_>>,
    ) {
        // Blink paint_property_tree_builder.cc UpdateForChildren creates the
        // LayoutView OverflowClip before UpdateOutOfFlowContext. The latter
        // copies the current state, restoring only the pre-scroll transform.
        // Keep the resolved scrollbar-excluding clip and effect, rather than
        // replacing them with the full host viewport or a nested box's clip.
        // Capture on both traversal paths so retained geometry and scrollbar
        // add/remove/resize updates use the same root-owned context.
        // Source: core/paint/paint_property_tree_builder.cc:3837-3854. Keep
        // LayoutView's actual ScrollTranslation while restoring the fixed
        // context's pre-scroll transform; this non-owning source-node reference
        // is represented by an immutable source Arc lease.
        let scroll_translation = paint_artifact::property_cell::with_access(|access| {
            let mut scroll_translation = Some(&base.properties.nodes.transform);
            while let Some(node) = scroll_translation {
                if node.ScrollNode(access).is_some() && node.id != 0 {
                    break;
                }
                scroll_translation = node.Parent(access);
            }
            scroll_translation.cloned()
        });
        let mut properties = base.properties.clone();
        let paint_offset = if self.document.local_frame_depth != 0 {
            let root = root.expect("an embedded frame's LayoutView is built");
            // Fixed descendants are rooted in this LocalFrame's pre-scroll
            // LayoutView state, not the top document's visual viewport.
            properties.transform_id = root.properties.transform_id;
            properties.nodes.transform = root.properties.nodes.transform.clone();
            root.ExactLocalPaintOffset()
        } else {
            properties.transform_id = self.document.viewport_properties.transform_id;
            properties.nodes.transform = self.document.viewport_properties.nodes.transform.clone();
            Offset::default()
        };
        // A fixed-to-view descendant's cull rect is not its physical paint
        // parent's contents cull: it is the LayoutView's contents clip chain
        // (its OverflowClip and the frame clips above it) in the fixed
        // transform space.
        let cull = ClipChainRectIn(&base.properties.nodes.clip, &properties.nodes.transform);
        self.document.root_fixed_position = Some(RootFixedPositionContext {
            paint_offset,
            cull,
            properties,
            scroll_translation,
        });
    }

    fn ContextForChild(
        &self,
        child: &PaintFragmentSource<'_>,
        base: &ChildContext,
    ) -> InheritedContext {
        // cpp: paint_property_tree_builder.cc:4519-4532.
        if child.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer) {
            return InheritedContext {
                inside_blocking_wheel_event_handler: base.inside_blocking_wheel_event_handler,
                effective_allowed_touch_action_changed: base.effective_allowed_touch_action_changed,
                blocking_wheel_event_handler_changed: base.blocking_wheel_event_handler_changed,
                paint_offset: Offset::default(),
                cull: None,
                fixed_background_acts_as_scroll: false,
                properties: PropertyTreeState::default(),
                canvas_contents: None,
                rendering_context_id: 0,
                should_flatten_inherited_transform: true,
                can_inherit_backface_visibility: true,
                directly_composited_container_paint_offset_subpixel_delta: Offset::default(),
                subtree_should_use_infinite_cull_rect: true,
                root: false,
                flex_or_grid_item: false,
            };
        }
        // Paginated layout already repeats fixed descendants in their
        // respective page areas. Keep each occurrence in stitched space.
        let printed_root = self.document.page.is_some() && self.document.local_frame_depth == 0;
        if !printed_root && crate::compositing_reason_finder::IsFixedToView(child)
            && child.ViewEstablishesPaintState()
        {
            // Blink switches fixed-to-view descendants to the LayoutView's
            // fixed-position context. Its transform is above document scroll,
            // but its clip still excludes classic root scrollbar gutters.
            let fixed = self.document
                .root_fixed_position
                .as_ref()
                .expect("root fixed-position context must precede descendants");
            let properties = fixed.properties.clone();
            return InheritedContext {
                inside_blocking_wheel_event_handler: base.inside_blocking_wheel_event_handler,
                effective_allowed_touch_action_changed: base.effective_allowed_touch_action_changed,
                blocking_wheel_event_handler_changed: base.blocking_wheel_event_handler_changed,
                paint_offset: fixed.paint_offset,
                cull: fixed.cull,
                fixed_background_acts_as_scroll: base.fixed_background_acts_as_scroll,
                properties,
                canvas_contents: base.canvas_contents.clone(),
                rendering_context_id: 0,
                should_flatten_inherited_transform: true,
                can_inherit_backface_visibility: true,
                directly_composited_container_paint_offset_subpixel_delta: Offset::default(),
                subtree_should_use_infinite_cull_rect: base.subtree_should_use_infinite_cull_rect,
                root: false,
                flex_or_grid_item: base.flex_or_grid_items,
            };
        }
        let properties = base.properties.clone();
        InheritedContext {
            inside_blocking_wheel_event_handler: base.inside_blocking_wheel_event_handler,
            effective_allowed_touch_action_changed: base.effective_allowed_touch_action_changed,
            blocking_wheel_event_handler_changed: base.blocking_wheel_event_handler_changed,
            paint_offset: ResolveChildGeometryOrigin(
                child,
                child.Cursor().ViewOffsetInContainer(),
                base.paint_offset,
            ),
            cull: base.cull,
            fixed_background_acts_as_scroll: base.fixed_background_acts_as_scroll,
            properties,
            canvas_contents: base.canvas_contents.clone(),
            rendering_context_id: base.rendering_context_id,
            should_flatten_inherited_transform: base.should_flatten_inherited_transform,
            can_inherit_backface_visibility: base.can_inherit_backface_visibility,
            directly_composited_container_paint_offset_subpixel_delta: base
                .directly_composited_container_paint_offset_subpixel_delta,
            subtree_should_use_infinite_cull_rect: base.subtree_should_use_infinite_cull_rect,
            root: false,
            flex_or_grid_item: base.flex_or_grid_items,
        }
    }
    /// Decision D2. Source: paint_property_tree_builder.cc, where
    /// `context.current_effect` follows the LayoutObject tree while the
    /// containing-block contexts carry an out-of-flow object's transform and
    /// clip. Rechrom walks physical fragments, so an absolute or fixed
    /// object whose logical parent occurrence is not a physical ancestor
    /// takes that occurrence's recorded effect state instead of its physical
    /// parent's.
    fn LogicalOutOfFlowEffectContext(
        &self,
        fragment: &FragmentPaintData,
    ) -> Option<LogicalEffectContext> {
        if !IsOutOfFlowBoxOccurrence(fragment) {
            return None;
        }
        let logical_id = self.LogicalEffectOwnerId(fragment, &self.document.physical_ancestor_ids)?;
        self.LogicalEffectContextFor(fragment, logical_id, self.document.fragmentainer_scope.unwrap_or(0))
    }

    /// The LayoutObject ancestor whose recorded effect context an
    /// out-of-flow `fragment` inherits: the nearest ancestor with a Node
    /// (LiveLogicalParentNodeId first) that has a paint-state occurrence.
    /// Source: paint_property_tree_builder.cc, where `context.current_effect`
    /// passes through every LayoutObject of the tree walk
    /// (PrePaintTreeWalk::WalkLayoutObjectChildren, pre_paint_tree_walk.cc),
    /// so an ancestor that makes no effect node of its own (a culled
    /// LayoutInline, which has no box fragment and so no occurrence) hands
    /// down its own parent's effect. None when the chain first reaches a
    /// physical ancestor (`physical`): the physical context already carries
    /// that effect.
    fn LogicalEffectOwnerId(&self, fragment: &FragmentPaintData, physical: &[u64]) -> Option<u64> {
        // Anonymous out-of-flow objects have no logical position of their own.
        let logical_id = fragment.paint.LogicalParentNodeId()?;
        let mut object = fragment.GetLayoutObject()?.Parent();
        while let Some(ancestor) = unsafe { object.as_ref() } {
            object = ancestor.Parent();
            let Some(id) = ancestor.DOMNodeHandle().map(|node| node.Id()) else {
                continue;
            };
            if physical.contains(&id) {
                return None;
            }
            if self.document.logical_effect_contexts.get(&id).is_some_and(|entries| !entries.is_empty()) {
                return Some(id);
            }
        }
        // No ancestor occurrence recorded yet: the logical parent, as
        // FixupLogicalOutOfFlowEffects resolves it once it is visited.
        (!physical.contains(&logical_id)).then_some(logical_id)
    }

    /// The logical effect context the occurrence `logical_id` gives an
    /// out-of-flow child inside `fragmentainer`: its only recorded
    /// occurrence, preferring the child's fragmentainer.
    fn LogicalEffectContextFor(
        &self,
        fragment: &FragmentPaintData,
        logical_id: u64,
        fragmentainer: u64,
    ) -> Option<LogicalEffectContext> {
        let candidates = self.document.logical_effect_contexts.get(&logical_id)?;
        let own = fragment.ViewFragmentInstanceId();
        let unique = |same_fragmentainer: bool| {
            let mut matches = candidates.iter().filter(|candidate| {
                (own == 0 || candidate.fragment_instance_id != own)
                    && (!same_fragmentainer || candidate.fragmentainer == fragmentainer)
            });
            let first = matches.next()?;
            matches.next().is_none().then(|| first.clone())
        };
        unique(true).or_else(|| unique(false))
    }
}

impl PrePaintDocument {
    /// Lend the selected builder only the current visit's slot machinery.
    pub(crate) fn PropertyWriter<'a>(
        &'a mut self,
        fragment: &FragmentPaintData,
        force_update: bool,
        own_key_start: usize,
        own_slot_nodes: &'a mut Vec<(ObjectPaintPropertySlot, PaintPropertySlotNodeRef)>,
        mask_suppresses_opacity: &'a mut bool,
    ) -> PropertyWriter<'a> {
        PropertyWriter {
            unclipped_layout_view: self.IsUnclippedLayoutView(fragment),
            property_node_store: &mut self.property_node_store,
            property_keys: &mut self.property_keys,
            own_key_log: &mut self.own_key_log,
            own_change_log: &mut self.own_change_log,
            force_update,
            own_key_start,
            own_slot_nodes,
            mask_suppresses_opacity,
            fixed_scroll_translation: self.root_fixed_position.as_ref()
                .and_then(|context| context.scroll_translation.as_ref()),
            viewport_properties: &self.viewport_properties,
            requires_main_thread_for_background_attachment_fixed:
                self.requires_main_thread_for_background_attachment_fixed,
            local_frame_depth: self.local_frame_depth,
        }
    }

    // PrintPage omits compositing information. OverriddenCullRectScope
    // disables scroll and transform expansion for the entire recording
    // (local_frame_view.cc:4352-4360, cull_rect_updater.cc:210-216).
    pub(crate) fn CullExpansionRatio(
        &self,
        updater: &dyn ICullRectUpdater,
        resources: Option<&PaintResources>,
    ) -> f64 {
        if self.page.is_some() {
            0.
        } else {
            updater.ExpansionRatio(resources)
        }
    }

    // LocalFrame::ClipsContent and CullRectUpdater::ShouldUseInfiniteCullRect
    // (cull_rect_updater.cc:108-112,261-275). Without a frame overflow clip
    // there is no scroll cull expansion. Leave both root rects infinite,
    // but let descendants apply their own clips. Page decorations also
    // paint with an infinite cull (box_fragment_painter.cc:1100-1112).
    // Only the document inside each page area uses the stitched window.
    pub(crate) fn IsUnclippedLayoutView(&self, fragment: &FragmentPaintData) -> bool {
        if fragment.IsPaginatedRoot() {
            return true;
        }
        self.local_frame_depth == 0
            && self.visual_viewport_state.is_some_and(|s| !s.main_frame_clips_content)
            && fragment.GetLayoutObject().is_some_and(|object| {
                object.IsLayoutView() && !object.IsPrintingForLayout()
            })
    }
}

impl PrePaintTreeWalk {
    pub fn HasScrolledEnough(
        &self,
        fragment: &FragmentPaintData,
        resources: Option<&PaintResources>,
        current: Offset,
    ) -> bool {
        self.cull_rect_updater.HasScrolledEnough(fragment, resources, current)
    }

    /// Source: PrePaintTreeWalk::WalkTree (pre_paint_tree_walk.cc:82-136).
    ///
    /// PrePaint runs in DocumentLifecycle::kInPrePaint, where no LayoutObject
    /// is created or destroyed; the walk, the builder and the invalidators
    /// read each visited object's LayoutObject and ComputedStyle directly.
    /// Open the same resident-source scope the paint tree walk opens
    /// (LocalFrameView::PaintTree) for the whole pass. The objects whose
    /// transform change PaintLayer::StyleDidChange deferred
    /// (LocalFrameView::ExecuteAllPendingUpdates, local_frame_view.cc:
    /// 5498-5525) have their Transform node updated in place before the
    /// walk (DirectlyUpdateTransformMatrix); one the direct path cannot
    /// update is built by the walk from the current style.
    pub fn Walk(
        &mut self,
        root: PaintFragmentSource<'_>,
        source_lease: PaintFragmentLease,
        page: Option<layout::result::PrintPageContent>,
    ) {
        let _resident_sources = layout::result::ResidentPaintSourceScope::new();
        self.WalkTree(root, source_lease, page);
    }

    fn WalkTree(
        &mut self,
        root: PaintFragmentSource<'_>,
        source_lease: PaintFragmentLease,
        page: Option<layout::result::PrintPageContent>,
    ) {
        let page_changed = self.document.page != page;
        if page_changed {
            self.document.page = page;
            self.document.page_properties = None;
        }
        // Property changes up to here are not the walk's own (see
        // root_context_changed below).
        let walk_start_epoch = paint_artifact::property_cell::PropertyChangeEpoch();
        self.document.active_blocking_wheel_targets = self.document.root_blocking_wheel_targets.clone();
        // Layout keeps its Paint publication state across a replacement
        // LayoutResult (LayoutPaintState::AdoptReplacementResult), as Chromium
        // keeps FragmentData on the LayoutObject across relayout
        // (core/layout/layout_box.cc:2523-2561,2620-2661). A different state
        // has fresh FragmentData: every object is visited.
        let (source_owner_changed, source_result_changed) =
            match self.document.retained_source_lease.as_ref() {
                Some(retained) => (
                    !retained.SameSidecarOwner(&source_lease),
                    !retained.PtrEq(&source_lease),
                ),
                None => (true, true),
            };
        let source_owner_changed = source_owner_changed || self.document.local_frame_sources_changed;
        self.document.source_owner_changed = source_owner_changed;
        self.document.source_result_changed = source_result_changed || source_owner_changed;
        if source_owner_changed {
            // The committed-client directory names occurrences of the
            // previous state's FragmentData; this walk visits every object
            // and registers them again.
            self.document.committed_clients.Clear();
        }
        self.document.pending_source_lease = Some(source_lease);
        // The lease above keeps this root alive until CommitWalk retains it.
        self.document.pending_root = Some(unsafe {
            std::mem::transmute::<PaintFragmentCursor<'_>, PaintFragmentCursor<'static>>(
                root.Cursor(),
            )
        });
        self.document.completed_local_frame_prepaint.clear();
        // Source: LocalFrameView::ExecuteAllPendingUpdates. Taking the set
        // makes each deferred object's style current on its sidecars; the
        // updates run once the walk's environment is known (below).
        self.document.must_visit_clients.clear();
        self.document.must_build_clients.clear();
        let pending_transform_updates = root.Cursor().TakePendingTransformUpdateClientChains();
        self.document.must_visit_clients
            .extend(self.document.local_frame_ancestors.iter().copied());
        self.document.previous_display_lock_walks = std::mem::take(&mut self.document.pending_display_lock_walks);
        for (client, ancestors) in &self.document.previous_display_lock_walks {
            self.document.must_visit_clients.insert(*client);
            self.document.must_visit_clients.extend(ancestors.iter().copied());
        }
        self.document.next_local_frame_ancestors.clear();
        self.document.walk_ancestors.clear();
        let root = unsafe { root.ReadPrePaintInvalidationForVisit() };
        self.document.requires_main_thread_for_background_attachment_fixed = root
            .paint
            .RequiresMainThreadScrollingForBackgroundAttachmentFixed();
        self.document.stats = PrePaintUpdateStats::default();
        self.document.stats.source_result_replaced = self.document.source_result_changed && !source_owner_changed;
        self.document.intersection_observation_state = Default::default();
        // The slots registered by this pass's builds (RegisterProperty); the
        // builders update the resident slot nodes in place. Objects the walk
        // does not visit keep their FragmentData's ObjectPaintProperties.
        self.document.property_keys.clear();
        self.document.released_property_keys.clear();
        self.document.own_key_log.clear();
        self.document.own_change_log.clear();
        self.document.logical_effects_changed.clear();
        self.document.visited_inline_outline = false;
        self.document.property_node_store.BeginUpdate();
        // LocalFrame::ClipsContent (local_frame.cc:2645-2660) is false
        // for paginated layout. The initial containing block describes
        // the first page area. Applying it as a surface clip would cut
        // off the sheet margins and the far edges of the page border.
        let mut viewport = if root.IsPaginatedRoot() {
            None
        } else {
            ArtifactViewport(root.Cursor().DocumentResources().map(|resources| &**resources))
        };
        // The embedding surface clips the underlay. Extending the clip must
        // not extend the scrollport used by fixed and sticky descendants.
        if let (Some(clip), Some(state)) = (&mut viewport, self.document.visual_viewport_state) {
            if !state.main_frame_clips_content {
                clip.height += f64::from(state.origin_y) + f64::from(state.bottom_inset);
            }
        }
        // The device scale factor between Rechrom's DIPs and Blink's space:
        // the frame's DevicePixelRatio over its LayoutZoomFactor
        // (LocalFrame::DevicePixelRatio multiplies the two).
        self.document.layout_shift_device_scale = root
            .Cursor()
            .DocumentResources()
            .map_or(1.0, |resources| {
                resources.device_pixel_ratio / resources.layout_zoom_factor.max(f64::MIN_POSITIVE)
            });
        self.document.layout_shift_parents.clear();
        self.document.layout_shift_frame_stack.clear();
        let viewport_changed = viewport != self.document.viewport;
        let viewport_clip_changed = viewport.is_some() != self.document.viewport.is_some();
        let viewport_clip_key = PaintPropertyKey {
            owner: PaintPropertyOwner::Viewport,
            role: PaintPropertyRole::ViewportClip,
        };
        if viewport_changed || (viewport.is_some() && self.document.viewport_properties.clip_id == 0) {
            if viewport.is_none() {
                // The frame view no longer has a viewport clip.
                self.document.released_property_keys.push(viewport_clip_key);
            }
            self.document.viewport = viewport;
            // Blink updates the viewport-owned clip node in place. Its value
            // changes as the window resizes, but the property slot remains the
            // same node so descendants keep their clip ancestry.
            self.document.viewport_properties = PropertyTreeState::default();
            if let Some(rect) = viewport {
                let id = self.document.property_node_store.SlotId(Some(viewport_clip_key));
                let clip =
                    ClipPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                        layout_clip_rects: Default::default(),
                        parent: Some(self.document.viewport_properties.nodes.clip.clone()),
                        local_transform_space: PropertyTreeState::default().nodes.transform,
                        rect: Some(rect),
                        radii: PaintCornerRadii::default(),
                        clip_path: None,
                        clip_path_error: None,
                        pixel_moving_filter: None,
                    })
                    .with_layout_clips();
                let store = &mut self.document.property_node_store;
                let (clip, _) = paint_artifact::property_cell::with_writer(|writer| {
                    store.UpdateClip(writer, Some(viewport_clip_key), clip)
                });
                self.document.viewport_properties.clip_id = clip.id;
                self.document.viewport_properties.nodes.clip = clip;
            }
        }
        // FragmentData cull rectangles live in their corresponding property
        // state. The initial viewport rectangle is in viewport-properties
        // space; CullRectUpdater maps it once at each descendant boundary.
        let visible_root_cull = viewport;
        if self.document.viewport_properties.clip_id != 0 {
            self.document.property_keys
                .insert(self.document.viewport_properties.clip_id, viewport_clip_key);
        }
        // Source: PrePaintTreeWalk::WalkTree and
        // VisualViewportPaintPropertyTreeBuilder::Update. Chromium updates
        // the visual viewport before walking the LayoutView, then starts the
        // current, absolute and fixed transform contexts at the visual
        // viewport scroll translation.
        if let Some(viewport) = viewport {
            let (scroll_offset, visual_state) =
                (self.document.visual_viewport_scroll_offset, self.document.visual_viewport_state);
            let store = &mut self.document.property_node_store;
            let (_, _, visual_scroll_translation) =
                paint_artifact::property_cell::with_writer(|writer| {
                    store.ensure_single_layout_viewport_nodes(
                        writer,
                        viewport,
                        scroll_offset,
                        visual_state,
                    )
                });
            self.document.viewport_properties.transform_id = visual_scroll_translation.id;
            self.document.viewport_properties.nodes.transform = visual_scroll_translation;
        }
        // A document resource change (an image or font that loaded, a new
        // device scale) reaches every object that paints with it; Chromium
        // marks those objects (ImageChanged, SetNeedsPaintPropertyUpdate).
        // PrePaint compares the catalogs and visits every object instead, except
        // for images and canvases: their clients were marked by Layout's
        // invalidate_paint_resource_clients (ImageResourceObserver::ImageChanged).
        let resources = root.Cursor().DocumentResources().cloned();
        let mut resources_changed = match (&self.document.last_document_resources, &resources) {
            (None, None) => false,
            (Some(a), Some(b)) => !layout::result::SamePaintResourcesFor(
                a,
                b,
                layout::result::RESOURCE_USAGE_FOR_ROOT_PREPAINT,
            ),
            _ => true,
        };
        self.document.last_document_resources = resources;
        let frame_resources: Vec<(u64, Option<Arc<PaintResources>>)> = self.document
            .local_frame_views
            .iter()
            .map(|(owner, view)| (*owner, view.root.DocumentResources().cloned()))
            .collect();
        for (owner, current) in frame_resources {
            let changed = match (self.document.last_frame_resources.get(&owner), &current) {
                (None, None) => false,
                (Some(a), Some(b)) if Arc::ptr_eq(a, b) => false,
                (Some(a), Some(b)) => !layout::result::SamePaintResourcesFor(a, b, layout::result::RESOURCE_USAGE_WITHOUT_IMAGE_CLIENTS),
                _ => true,
            };
            resources_changed |= changed;
            match current {
                Some(current) => {
                    self.document.last_frame_resources.insert(owner, current);
                }
                None => {
                    self.document.last_frame_resources.remove(&owner);
                }
            }
        }
        let local_frame_views = &self.document.local_frame_views;
        self.document.last_frame_resources
            .retain(|owner, _| local_frame_views.contains_key(owner));
        // PrePaintTreeWalk::NeedsTreeBuilderContextUpdate and Walk
        // (pre_paint_tree_walk.cc:398-437,1497-1511). A resized viewport
        // updates the existing clip. Rebuild the root context, then let the
        // children's dirty bits and inherited context decide whether they
        // need a builder, just a cull update, or no visit. Adding/removing
        // the viewport clip changes the ancestry of the entire subtree.
        self.document.full_walk =
            !self.document.walked_once || source_owner_changed || viewport_clip_changed || resources_changed
                || page_changed;
        self.document.root_context_changed = viewport_changed
            || paint_artifact::property_cell::PropertyChangeEpoch() != walk_start_epoch;
        // The viewport was updated by this walk. Its new bounds propagate
        // via children_cull_changed and UpdateCullRectsForCleanVisit. Keep
        // the conservative path for independent property changes.
        if self.document.root_context_changed && !viewport_changed {
            self.document.properties_changed_outside_walk = true;
        }
        // Source: LocalFrameView::RunPrePaintLifecyclePhase runs
        // ExecuteAllPendingUpdates before PrePaintTreeWalk::WalkTree.
        if !pending_transform_updates.is_empty() {
            self.ExecuteAllPendingUpdates(root.Cursor(), &pending_transform_updates);
        }
        let properties = self.document.viewport_properties.clone();
        let context = InheritedContext {
            inside_blocking_wheel_event_handler: false,
            effective_allowed_touch_action_changed: false,
            blocking_wheel_event_handler_changed: false,
            paint_offset: Offset::default(),
            // Blink's CullRect::ChangedEnough keeps an expanded sliding
            // window until the visible viewport approaches its edge.
            cull: visible_root_cull,
            fixed_background_acts_as_scroll: false,
            properties,
            canvas_contents: None,
            rendering_context_id: 0,
            should_flatten_inherited_transform: true,
            can_inherit_backface_visibility: true,
            directly_composited_container_paint_offset_subpixel_delta: Offset::default(),
            subtree_should_use_infinite_cull_rect: false,
            root: true,
            flex_or_grid_item: false,
        };
        self.paint_invalidator.BeginPass(&root);
        // LayoutView's own scope (its layer fragment index); a publication
        // walk starts at 0. The document root is inside no fragmentainer
        // unless it is one.
        let root_display_item_fragment = root.ViewOwnDisplayItemFragment().unwrap_or(0);
        let root_fragmentainer = root.ViewOwnFragmentainerInstanceId().unwrap_or(0);
        // Source: pre_paint_tree_walk.cc:418-437. With no dirty bit on the
        // LayoutView and none below it, no object requires PrePaint.
        let entirely_clean = !self.document.full_walk
            && !viewport_changed
            && self.document.local_frame_views.is_empty()
            && self.document.must_visit_clients.is_empty()
            && !root.pre_paint_invalidation.own()
            && !root.pre_paint_invalidation.descendants()
            && root
                .Cursor()
                .PrePaintData::<PrePaintFragmentData>()
                .is_some_and(|data| {
                    let record = data.WalkRecord();
                    record.last_walk != 0
                        && record.walked_owner == WalkedOwner(root.Cursor())
                        && record.display_item_fragment == root_display_item_fragment
                        && record.fragmentainer == root_fragmentainer
                        && record.size == root.ViewSize()
                });
        if entirely_clean {
            self.document.pending_display_lock_walks = std::mem::take(&mut self.document.previous_display_lock_walks);
            self.paint_invalidator.FinishPass();
            self.document.stats.skipped_subtrees = 1;
            self.document.next_property_id = self.document.property_node_store.next_id();
            return;
        }
        self.document.display_item_fragment_scope = Some(root_display_item_fragment);
        self.document.fragmentainer_scope = Some(root_fragmentainer);
        // This walk visits objects and clears their paint flags.
        self.document.consuming_walks = self.document.consuming_walks.wrapping_add(1).max(1);
        self.WalkObject(
            root,
            WalkContext {
                inherited: context,
                invalidation: PaintInvalidatorContext::default(),
                force_subtree: false,
                context_changed: self.document.root_context_changed,
                cull_changed: false,
                old_parent_contents_cull: None,
                auto_dark_mode_paused: false,
            },
        );
        // Every object this walk visited was built against the current
        // property values.
        self.document.properties_changed_outside_walk = false;
        self.document.display_item_fragment_scope = None;
        self.document.fragmentainer_scope = None;
        // Source: pre_paint_tree_walk.cc:1584-1585. Clear each visited
        // object's consumed flags (children before parents, as recorded).
        for data in std::mem::take(&mut self.document.deferred_paint_flag_clears) {
            // Every recorded sidecar is owned by the source lease this walk
            // holds (pending_source_lease).
            unsafe { &*data }.paint.ClearSourcePaintFlags();
        }
        // Source: pre_paint_tree_walk.cc:106-107. Each visited object's flags
        // were cleared above; schedule the delayed targets for the next pass.
        self.paint_invalidator.FinishPass();
        // Source: cull_rect_updater.cc:279-280,353-354, after the walk.
        self.cull_rect_updater.FinishUpdate(root.Cursor());
        self.document.local_frame_ancestors = std::mem::take(&mut self.document.next_local_frame_ancestors);
        // DisplayLockContext: a pending child walk of an object the walk did
        // not reach went with the object.
        self.document.previous_display_lock_walks.clear();
        // Decision D2: out-of-flow occurrences the walk reached before their
        // logical parent occurrence (or did not reach while that occurrence's
        // effect changed) take the logical parent's effect now.
        if !self.document.logical_effects_changed.is_empty() {
            let mut trace = browser_tracing::span("prepaint", "PrePaint.LogicalEffectFixups");
            let fixups = self.FixupLogicalOutOfFlowEffects(root.Cursor());
            trace.set("logical_effect_fixups", fixups as f64);
            self.document.stats.post_walk |= fixups != 0;
        }
        if self.document.inline_outline_groups || self.document.visited_inline_outline {
            let _trace = browser_tracing::span("prepaint", "PrePaint.PrepareOutlines");
            self.document.inline_outline_groups = self.PrepareOutlines(root.Cursor());
            self.document.stats.post_walk = true;
        }
        browser_tracing::instant(
            "prepaint",
            "PrePaint.Repaint",
            &[("cull_change_repaints", self.document.stats.cull_change_repaints as f64)],
        );
        {
            let mut admission = browser_tracing::span("prepaint", "PrePaint.Admission");
            admission.set("computed_nodes", self.document.stats.computed_nodes as f64);
            admission.set("skipped_subtrees", self.document.stats.skipped_subtrees as f64);
            admission.set("clean_visits", self.document.stats.clean_visits as f64);
            admission.set(
                "direct_transform_updates",
                self.document.stats.direct_transform_updates as f64,
            );
            admission.set("invalidation_nodes", self.document.stats.invalidation_nodes as f64);
            admission.set("full_walk", self.document.full_walk as u8 as f64);
            admission.set(
                "source_result_replaced",
                self.document.stats.source_result_replaced as u8 as f64,
            );
        }
        // Source: ObjectPaintProperties::Clear* and FragmentData destruction.
        // A role a visited object lost is released here unless another
        // object registered the same key in this pass; a slot whose
        // FragmentData Layout destroyed goes with its last reference.
        {
            if !self.document.released_property_keys.is_empty() {
                let registered: HashSet<PaintPropertyKey> =
                    self.document.property_keys.values().copied().collect();
                let released: HashSet<PaintPropertyKey> = self.document
                    .released_property_keys
                    .drain(..)
                    .filter(|key| !registered.contains(key))
                    .collect();
                if !released.is_empty() {
                    self.document.property_node_store
                        .RetainLiveSlots(|key| !released.contains(key));
                }
            }
            // The logical effect contexts of occurrences that are gone hold
            // the last references to their effects (besides the slot map).
            for entries in self.document.logical_effect_contexts.values_mut() {
                entries.retain(|entry| Arc::strong_count(&entry.effect) > 2);
            }
            self.document.logical_effect_contexts
                .retain(|_, entries| !entries.is_empty());
            self.document.property_node_store.ReleaseUnreferencedFragmentSlots();
            self.document.committed_clients.Prune();
            self.document.intersection_observation_state = self.document
                .intersection_observation_state
                .max(self.document.property_node_store.intersection_observation_state);
            self.document.next_property_id = self.document.property_node_store.next_id();
        }
        // LocalFrameView::RunPrePaintLifecyclePhase: each non-throttled
        // LocalFrameView's LayoutShiftTracker::NotifyPrePaintFinished
        // (layout_shift_tracker.cc:537-592), over the frame's visible
        // content rect; each walk reports its own entry.
        self.document.layout_shift_parents.clear();
        self.document.layout_shift_frame_stack.clear();
        let viewport = self.document.viewport;
        if let Some(report) = self.document.layout_shift.tracker.NotifyPrePaintFinished(viewport, None, || 1.0) {
            self.document.layout_shift_reports.push(report);
        }
        // A child frame whose LocalFrameView is gone takes its tracker along.
        let live_frames = &self.document.local_frame_views;
        self.document.layout_shift_subframes
            .retain(|owner, _| live_frames.contains_key(owner));
        let mut owners: Vec<u64> = self.document.layout_shift_subframes.keys().copied().collect();
        owners.stable_sort();
        for owner in owners {
            let weighting = self.LayoutShiftSubframeWeightingFactor(owner);
            let frame = self.document
                .layout_shift_subframes
                .get_mut(&owner)
                .expect("listed above");
            let viewport = frame.viewport;
            if let Some(report) =
                frame.tracker.NotifyPrePaintFinished(viewport, Some(owner), || weighting)
            {
                self.document.layout_shift_reports.push(report);
            }
        }
        self.document.walked_once = true;
    }

    /// A paint property value changed in place outside a walk (a retained
    /// StickyTranslation update, a direct composited transform animation
    /// update; an opacity update maps no cull rect): the
    /// cull rects PrePaint stored below it were mapped through the old value,
    /// so the next walk builds every object it visits (see
    /// properties_changed_outside_walk). A scroll-only change (an object
    /// ScrollTranslation updated in place) is not such a change: the stored
    /// cull rects are in the scroll contents space and CullRectUpdater's
    /// expanded window covers the scroll (HasScrolledEnough).
    pub(crate) fn PropertyValuesChangedOutsideWalk(&mut self) {
        self.document.properties_changed_outside_walk = true;
    }

    /// The walk's results are in use: Paint recorded from them or the
    /// lifecycle reached PrePaintClean. The Layout result the walk visited
    /// stays alive for the queries that read its FragmentData between walks
    /// (hit testing, special painting, the direct property updates); no
    /// PrePaint tree is retained.
    pub fn CommitWalk(&mut self) {
        if let Some(lease) = self.document.pending_source_lease.take() {
            self.document.retained_source_lease = Some(lease);
        }
        if let Some(root) = self.document.pending_root.take() {
            self.document.retained_root = Some(root);
        }
        self.document.retained_local_frame_leases = self.document
            .local_frame_views
            .values()
            .map(|view| view.lease.clone())
            .collect();
        self.document.local_frame_sources_changed = false;
    }

    /// The root of the Layout result the last committed walk visited.
    pub fn RetainedRoot(&self) -> Option<PaintFragmentCursor<'_>> {
        self.document.retained_root
    }

    /// Every occurrence a PrePaint walk produced FragmentData for, below and
    /// including `root`, in fragment tree order; an embedded local frame's
    /// LayoutView follows its owner's children (FramePainter's order).
    pub fn VisitWalkedOccurrences<'a>(
        &'a self,
        root: PaintFragmentCursor<'a>,
        visit: &mut dyn FnMut(PaintFragmentCursor<'a>, &'a PrePaintFragmentData),
    ) {
        let Some(data) = root
            .PrePaintData::<PrePaintFragmentData>()
            .filter(|data| data.WasWalked())
        else {
            return;
        };
        visit(root, data);
        for child in root.Children() {
            self.VisitWalkedOccurrences(child, visit);
        }
        if let Some(view) = self.document
            .local_frame_views
            .get(&root.PaintData().paint.DisplayItemClientId())
        {
            self.VisitWalkedOccurrences(view.Root(), visit);
        }
    }

    /// Joins the outline of each inline continuation group onto its first
    /// occurrence (OutlinePainter paints the united outline once). Returns
    /// whether any group exists. Only grouped inline outlines are prepared;
    /// Chromium collects every other outline at paint time
    /// (BoxFragmentPainter::PaintObject -> FragmentPainter::PaintOutline ->
    /// AddOutlineRects, core/paint/fragment_painter.cc).
    fn PrepareOutlines(&self, root: PaintFragmentCursor<'_>) -> bool {
        let mut groups: BTreeMap<InlineOutlineKey, Vec<PaintFragmentCursor<'_>>> = BTreeMap::new();
        self.VisitWalkedOccurrences(root, &mut |cursor, data| {
            let fragment = cursor.PaintData();
            if InlineOutlineCandidate(fragment) {
                groups
                    .entry((fragment.ViewNodeId(), data.WalkRecord().fragmentainer))
                    .or_default()
                    .push(cursor);
            }
        });
        let any_group = !groups.is_empty();
        for occurrences in groups.into_values() {
            let mut outline_rects = Vec::new();
            for occurrence in &occurrences {
                // The occurrence's LOCAL paint offset: the united rects are
                // painted in the first occurrence's LocalBorderBox transform
                // space, as LayoutInline::OutlineRects are relative to its
                // FragmentData::PaintOffset().
                let paint_offset = occurrence
                    .PrePaintData::<PrePaintFragmentData>()
                    .map_or(Offset::default(), FragmentPaintOffset);
                AppendSelfOutlineRects(occurrence.PaintData(), paint_offset, &mut outline_rects);
            }
            let united: Option<Arc<[PaintRect]>> =
                (!outline_rects.is_empty()).then(|| Arc::from(outline_rects));
            for (index, occurrence) in occurrences.iter().enumerate() {
                // SAFETY: the post-walk pass is the occurrence's single
                // PrePaint writer; no reference into the slot is live.
                let data = unsafe { occurrence.PrePaintDataMut::<PrePaintFragmentData>() };
                let values = data.RechromPaintMut();
                let rects = if index == 0 { united.clone() } else { None };
                let unchanged = values.paints_outline == (index == 0)
                    && values.Rare().and_then(|rare| rare.outline_rects.as_ref()).map(|rects| &**rects)
                        == rects.as_deref();
                if !unchanged {
                    values.SetOutline(index == 0, rects);
                }
            }
        }
        any_group
    }

    /// Decision D2 fix-up over the walked tree (see RebindLogicalEffect)
    /// for the out-of-flow occurrences whose logical parent's effect context
    /// this walk created or changed. Returns the number of fix-ups.
    fn FixupLogicalOutOfFlowEffects(&mut self, root: PaintFragmentCursor<'_>) -> usize {
        let mut ancestors = Vec::new();
        let mut fixups = 0;
        self.FixupLogicalOutOfFlowEffectsIn(root, &mut ancestors, &mut fixups);
        fixups
    }

    fn FixupLogicalOutOfFlowEffectsIn(
        &mut self,
        cursor: PaintFragmentCursor<'_>,
        ancestors: &mut Vec<u64>,
        fixups: &mut usize,
    ) {
        // PrePaintTreeWalk::WalkLayoutObjectChildren passes effects along
        // logical ancestry. Only out-of-flow boxes may need that ancestry
        // repaired after our physical-fragment walk. Skipped children kept
        // the same summary on their FragmentData.
        let Some(fragmentainer) = cursor
            .PrePaintData::<PrePaintFragmentData>()
            .filter(|data| data.WasWalked() && data.WalkRecord().subtree_has_out_of_flow)
            .map(|data| data.WalkRecord().fragmentainer)
        else {
            return;
        };
        let fragment = cursor.PaintData();
        if IsOutOfFlowBoxOccurrence(fragment) {
            if let Some(logical_id) = self
                .LogicalEffectOwnerId(fragment, ancestors)
                .filter(|id| self.document.logical_effects_changed.contains(id))
            {
                if let Some(context) =
                    self.LogicalEffectContextFor(fragment, logical_id, fragmentainer)
                {
                    if RebindLogicalEffect(cursor, &context.effect, &mut self.document.property_node_store) {
                        *fixups += 1;
                    }
                }
            }
        }
        ancestors.push(if fragment.ViewEstablishesPaintState() {
            fragment.ViewNodeId()
        } else {
            0
        });
        for child in cursor.Children() {
            self.FixupLogicalOutOfFlowEffectsIn(child, ancestors, fixups);
        }
        let frame_root = self.document
            .local_frame_views
            .get(&fragment.paint.DisplayItemClientId())
            .map(|view| view.root);
        if let Some(frame_root) = frame_root {
            self.FixupLogicalOutOfFlowEffectsIn(frame_root, ancestors, fixups);
        }
        ancestors.pop();
    }

    /// Source: LocalFrameView::ExecuteAllPendingUpdates
    /// (local_frame_view.cc:5498-5525), run before the walk, with
    /// PaintPropertyTreeBuilder::DirectlyUpdateTransformMatrix
    /// (paint_property_tree_builder.cc:4842-4888) for each object
    /// ScheduleDeferredTransformNodeUpdate deferred. Each chain is the
    /// object's DisplayItemClient id followed by those of its LayoutObject
    /// ancestors. An object the direct path cannot update (the PrePaint half
    /// of CanDoDeferredTransformNodeUpdate, 4953-5002, an occurrence the
    /// FragmentData does not describe, or a cull rect that left its expanded
    /// window) is built by the walk from its current style, as the
    /// SetNeedsPaintPropertyUpdate that Chromium's caller falls back to.
    fn ExecuteAllPendingUpdates(&mut self, root: PaintFragmentCursor<'_>, chains: &[Vec<u64>]) {
        let mut trace = browser_tracing::span("prepaint", "PrePaint.ExecutePendingUpdates");
        trace.set("transform_updates", chains.len() as f64);
        let mut rejected = 0usize;
        let mut rejection = 0u8;
        for chain in chains {
            let Some(&client) = chain.first() else {
                continue;
            };
            // A walk that visits every object builds each from its style.
            let outcome = if self.document.full_walk {
                Err(1)
            } else {
                self.DirectlyUpdateTransformMatrix(root, chain)
            };
            match outcome {
                Ok(updated) => self.document.stats.direct_transform_updates += usize::from(updated),
                Err(code) => {
                    rejected += 1;
                    rejection = code;
                    self.document.must_visit_clients.extend(chain.iter().copied());
                    self.document.must_build_clients.insert(client);
                }
            }
        }
        trace.set("updated", self.document.stats.direct_transform_updates as f64);
        trace.set("rejected", rejected as f64);
        trace.set("rejection", rejection as f64);
    }

    /// PaintPropertyTreeBuilder::DirectlyUpdateTransformMatrix for the object
    /// `chain[0]`, over its FragmentData. Ok(false): the Transform node
    /// already had the value. Err: the walk must build the object.
    ///
    /// The object's Transform slot is updated in place from the current
    /// style; nothing else of its property state depends on the `transform`
    /// value (Layout schedules the deferred update only when the transform
    /// alone changed). The descendants' FragmentData names the same live
    /// node, so none of it changes.
    fn DirectlyUpdateTransformMatrix(
        &mut self,
        root: PaintFragmentCursor<'_>,
        chain: &[u64],
    ) -> Result<bool, u8> {
        let (path, cursor) = FindPendingTransformOccurrence(root, chain).ok_or(1u8)?;
        let fragment = cursor.PaintDataOption().ok_or(2u8)?;
        let data = cursor
            .PrePaintData::<PrePaintFragmentData>()
            .filter(|data| data.WasWalked())
            .ok_or(2u8)?;
        // The FragmentData describes this fragment, outside any fragmentation
        // scope (IsFragmented, 4974-4978).
        let record = *data.WalkRecord();
        if record.walked_owner != WalkedOwner(cursor)
            || record.link_offset != cursor.ViewOffsetInContainer()
            || record.size != fragment.ViewSize()
            || record.display_item_fragment != 0
            || record.fragmentainer != 0
            || fragment.paint.LivePaintLayerFacts().is_fragmented
        {
            return Err(1);
        }
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return Err(2);
        }
        // The cull rects below are mapped from the paint parent's context,
        // which a fixed-to-view object does not inherit.
        if crate::compositing_reason_finder::IsFixedToView(fragment) || fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer) {
            return Err(2);
        }
        let style = SourceStyle(fragment).ok_or(2u8)?;
        // SVG children (4959-4962) and canvas-rendered subtrees (4993-5000).
        if IsSvgLayoutChild(fragment.paint.SourceKind())
            || fragment.GetLayoutObject().and_then(LayoutObject::PaintSvgLocalTransform).is_some()
            || (fragment.GetLayoutObject().is_some_and(|object| object.CanvasDrawElementEnabledForLayout() && object.IsInCanvasSubtree()))
        {
            return Err(3);
        }
        // Not Chromium: a text-combine or element canvas transform beside the
        // Transform node is left to the build.
        if fragment.GetLayoutObject().is_some_and(|object| {
            layout::object::DispatchIsLayoutTextCombine(object)
                || object.ElementCanvasTransformInput().is_some()
        }) {
            return Err(4);
        }
        // Cannot directly update properties that were not created
        // (4980-4983): the existing ObjectPaintProperties Transform, the same
        // live node the keyed store holds for the slot.
        let client = fragment.paint.DisplayItemClientId();
        let properties = data.PaintProperties().ok_or(4u8)?;
        let current = properties.Transform().cloned().ok_or(4u8)?;
        let key = PaintPropertyKey {
            owner: PaintPropertyOwner::Fragment {
                client,
                fragment: fragment.ViewPaintPropertyFragment(),
            },
            role: PaintPropertyRole::Transform,
        };
        if !self.document
            .property_node_store
            .TransformOwnerForKey(key)
            .is_some_and(|node| Arc::ptr_eq(node, &current))
        {
            return Err(4);
        }
        // `transform: none` keeps the Transform slot only for an animation,
        // 3D context, backface or direct compositing reason (NeedsTransform,
        // 1388-1410); the full build would remove it otherwise.
        if !style.HasTransformOperations() {
            let _direct_reasons = CompositingReasonFinder::DirectReasonsScope();
            if !TransformPropertyRoles(fragment, style).contains(&PaintPropertyRole::Transform) {
                return Err(4);
            }
        }
        // An Effect allocated for a 2D scale transform (4985-4992).
        if properties.Effect().is_some_and(|effect| {
            paint_artifact::property_cell::with_access(|access| {
                effect.state(access).NeedsEffectFor2DScaleTransform()
            })
        }) {
            return Err(5);
        }
        // The builder derives the node's backface visibility from whether the
        // transform has 3D operations; keep the direct update to values that
        // cannot change it.
        let (old_backface, is_running_animation_on_compositor) =
            paint_artifact::property_cell::with_access(|access| {
                let state = current.state(access);
                (
                    state.backface_visibility,
                    current.HasActiveTransformAnimation(access),
                )
            });
        if style.Has3DTransformOperation() || old_backface == PaintBackfaceVisibility::Visible {
            return Err(6);
        }
        // The cull rects below are mapped from the context the paint parent
        // hands this object, derived from the ancestors' FragmentData; a
        // property value changed outside the walk left those stale.
        if self.document.properties_changed_outside_walk {
            return Err(9);
        }
        let (parent_cull, parent_state, parent_subtree_infinite) =
            self.DerivedPaintParentContext(&path).ok_or(9u8)?;

        // ComputedStyle::ApplyTransform with kIncludeTransformOperations,
        // kExcludeTransformOrigin, kExcludeMotionPath and
        // kExcludeIndependentTransformProperties, around the reference box,
        // as UpdateIndividualTransform resolves it in the builder
        // (ComputeReferenceBox, 4849; ResolveFragmentGeometry).
        let reference_rect = ResolveTransformReferenceRect(
            TransformReferenceBoxForStyle(style),
            fragment.ViewSize(),
            fragment.Borders(),
            fragment.Padding(),
        );
        let (matrix, origin) = TransformAndOrigin(
            fragment, style, PaintPropertyRole::Transform, FragmentPaintOffset(data), reference_rect,
        );
        let store = &mut self.document.property_node_store;
        let change = paint_artifact::property_cell::with_writer(|writer| {
            store.DirectlyUpdateTransform(
                writer,
                &current,
                matrix,
                origin,
                TransformAnimationState {
                    is_running_animation_on_compositor,
                },
            )
        });
        if change == PaintPropertyChangeType::Unchanged {
            return Ok(false);
        }
        // 4873-4875.
        self.document.intersection_observation_state = self.document
            .intersection_observation_state
            .max(dom_values::intersection_observation_state::IntersectionObservationState::Desired);
        // FragmentData values outside the walk changed: the retained scroll
        // coverage captured from them is stale (PaintEngine).
        self.document.stats.post_walk = true;
        // CullRectUpdater::PaintPropertiesChanged (cull_rect_updater.cc:
        // 558-620): a simple-value transform change updates this object's
        // cull rects. Descendant cull rects are relative to its contents cull
        // rect, so they stay valid while it does; a rect that moved past its
        // expanded window needs the walk (repaint and descendant updates).
        if change >= PaintPropertyChangeType::ChangedOnlySimpleValues {
            let data = cursor
                .PrePaintData::<PrePaintFragmentData>()
                .ok_or(8u8)?;
            let (old_self, old_contents) = StoredCullRects(data, Some(parent_cull));
            let previous_paint_result = PreviousPaintResult(cursor, record.is_paint_layer);
            let inputs = record.cull_decision_inputs.into();
            let infinite = self.cull_rect_updater.ShouldUseInfiniteCullRect(
                fragment,
                parent_subtree_infinite,
                inputs,
                previous_paint_result,
            );
            if infinite.use_infinite || self.document.IsUnclippedLayoutView(fragment) {
                if old_self.is_some() || old_contents.is_some() {
                    return Err(8);
                }
            } else {
                let expansion_ratio = self.document.CullExpansionRatio(
                    self.cull_rect_updater.as_ref(),
                    cursor.DocumentResources().map(|resources| &**resources),
                );
                let local_state = data.LocalBorderBoxProperties();
                let contents_state = data.ContentsProperties();
                let (self_cull, _) = self.cull_rect_updater.MapCullRect(
                    parent_cull,
                    Some(old_self),
                    &self.document.viewport_properties.nodes,
                    &parent_state,
                    &local_state,
                    expansion_ratio,
                );
                let (contents_cull, _) = self.cull_rect_updater.MapCullRect(
                    self_cull,
                    Some(old_contents),
                    &self.document.viewport_properties.nodes,
                    &local_state,
                    &contents_state,
                    expansion_ratio,
                );
                if self_cull != old_self || contents_cull != old_contents {
                    return Err(8);
                }
            }
        }
        Ok(true)
    }

    /// The cull rect, property state and infinite-cull subtree bit the paint
    /// parent hands its child (ContextForChild over the parent's
    /// DeriveChildContext), from the FragmentData of the occurrences on the
    /// paint path `path` (the walk root first, the paint parent last), as
    /// Chromium's builder advances the context past their existing nodes.
    /// None when an occurrence on the path has no walked FragmentData or
    /// enters a context its ancestors do not hand it (a fixed-to-view object
    /// without the root's fixed-position context, an SVG hidden container).
    fn DerivedPaintParentContext(
        &self,
        path: &[PaintFragmentCursor<'_>],
    ) -> Option<(
        Option<PaintRect>,
        paint_artifact::paint_property_tree::PropertyTreeState,
        bool,
    )> {
        let parent = *path.last()?;
        // The walk root inherits the viewport cull rect (WalkTree).
        let mut cull = self.document.viewport;
        let mut subtree_should_use_infinite_cull_rect = false;
        for cursor in path {
            let fragment = cursor.PaintDataOption()?;
            let data = cursor
                .PrePaintData::<PrePaintFragmentData>()
                .filter(|data| data.WasWalked() && data.HasLocalBorderBoxProperties())?;
            if fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer) {
                return None;
            }
            if crate::compositing_reason_finder::IsFixedToView(fragment)
                && fragment.ViewEstablishesPaintState()
            {
                cull = self.document.root_fixed_position.as_ref()?.cull;
            }
            let inputs = data.WalkRecord().cull_decision_inputs.into();
            subtree_should_use_infinite_cull_rect = self.cull_rect_updater.ShouldUseInfiniteCullRect(
                fragment,
                subtree_should_use_infinite_cull_rect,
                inputs,
                paint_artifact::PaintResult::kMayBeClippedByCullRect,
            )
            .subtree_should_use_infinite;
            cull = StoredCullRects(data, Some(cull)).1;
        }
        let state = parent
            .PrePaintData::<PrePaintFragmentData>()?
            .ContentsProperties();
        Some((cull, state, subtree_should_use_infinite_cull_rect))
    }

    /// Source: LocalFrameView::ExecuteAllPendingUpdates and
    /// PaintPropertyTreeBuilder::DirectlyUpdate{TransformMatrix,OpacityValue}.
    ///
    /// Layout has already refreshed the canonical FragmentData sidecars for
    /// these objects. Update only their existing ObjectPaintProperties slots;
    /// topology, compositing-reason, or owner changes reject this path so the
    /// caller can run the ordinary complete PrePaint walk.
    /// Source: object_paint_properties.h:503-522 and
    /// paint_property_tree_builder.cc DirectlyUpdateCompositedOpacityValue:
    /// a running compositor opacity animation.
    const OPACITY_ANIMATION: EffectAnimationState = EffectAnimationState {
        is_running_opacity_animation_on_compositor: true,
        is_running_filter_animation_on_compositor: false,
        is_running_backdrop_filter_animation_on_compositor: false,
    };

    pub fn DirectlyUpdateCompositedAnimationProperties(
        &mut self,
        targeted_nodes: &[u64],
    ) -> Option<DirectCompositedAnimationPropertyUpdate> {
        let mut trace = browser_tracing::span("prepaint", "PrePaint.DirectAnimationPropertyUpdate");
        let targeted = targeted_nodes.iter().copied().collect::<BTreeSet<_>>();
        trace.set("targeted_nodes", targeted.len() as f64);
        let Some(root) = self.document.retained_root.filter(|_| !targeted.is_empty()) else {
            trace.set("rejection", 1.0);
            return None;
        };

        let mut matched = BTreeSet::new();
        let mut active = BTreeSet::new();
        let mut transform_proposals = BTreeMap::new();
        let mut effect_proposals = BTreeMap::new();
        let mut rejection = 0u8;

        // The targeted objects' occurrences, through the committed walk's
        // FragmentData (Chromium reaches each pending LayoutObject directly).
        let mut occurrences = Vec::new();
        self.VisitWalkedOccurrences(root, &mut |cursor, data| {
            if targeted.contains(&cursor.PaintData().ViewNodeId()) {
                occurrences.push((cursor, data));
            }
        });
        for (cursor, data) in occurrences {
            let fragment = cursor.PaintData();
            trace.set(
                "fragment_opacity",
                fragment.Style().map_or(1.0, |style| style.Opacity()) as f64,
            );
            matched.insert(fragment.ViewNodeId());
            if !fragment.ViewEstablishesPaintState() {
                continue;
            }
            let Some(style) = SourceStyle(fragment) else {
                continue;
            };
            let client = fragment.paint.DisplayItemClientId();
            if client == 0 {
                rejection = 2;
                break;
            }
            let owner = PaintPropertyOwner::Fragment {
                client,
                fragment: fragment.ViewPaintPropertyFragment(),
            };
            // The LOCAL FragmentData::PaintOffset the builder resolved the
            // transform origin around (ResolveFragmentGeometry).
            let local_paint_offset = FragmentPaintOffset(data);

            let active_transform_roles = [
                (PaintPropertyRole::Translate, style.HasCurrentTranslateAnimation()),
                (PaintPropertyRole::Rotate, style.HasCurrentRotateAnimation()),
                (PaintPropertyRole::Scale, style.HasCurrentScaleAnimation()),
                (PaintPropertyRole::Transform, style.HasCurrentTransformAnimation()),
            ];
            let reference_rect = ResolveTransformReferenceRect(
                TransformReferenceBoxForStyle(style),
                fragment.ViewSize(),
                fragment.Borders(),
                fragment.Padding(),
            );
            for (role, is_active) in active_transform_roles {
                if !is_active {
                    continue;
                }
                active.insert(fragment.ViewNodeId());
                if IsSvgLayoutChild(fragment.paint.SourceKind())
                    || !data.HasPropertyRole(role)
                    || !TransformPropertyRoles(fragment, style).contains(&role)
                {
                    rejection = 2;
                    break;
                }
                let key = PaintPropertyKey { owner, role };
                if transform_proposals.contains_key(&key) {
                    continue;
                }
                let Some(current) = self.document.property_node_store.TransformOwnerForKey(key) else {
                    rejection = 2;
                    break;
                };
                if !paint_artifact::property_cell::with_access(|access| current.HasActiveTransformAnimation(access))
                    || paint_artifact::property_cell::with_access(|access| current.state(access).direct_compositing_reasons)
                        != CompositingReasonFinder::TransformReasons(fragment, role, false)
                {
                    rejection = 3;
                    break;
                }
                let (matrix, origin) = TransformAndOrigin(
                    fragment, style, role, local_paint_offset, reference_rect,
                );
                let change = paint_artifact::property_cell::with_access(|access| {
                    current.DirectTransformAndOriginChange(
                        access,
                        matrix,
                        origin,
                        TransformAnimationState {
                            is_running_animation_on_compositor: true,
                        },
                    )
                });
                if !matches!(
                    change,
                    PaintPropertyChangeType::Unchanged
                        | PaintPropertyChangeType::ChangedOnlyCompositedValues
                ) {
                    rejection = 4;
                    break;
                }
                transform_proposals.insert(
                    key, (current.clone(), matrix, origin, fragment.ViewNodeId(), reference_rect.size),
                );
            }
            if rejection != 0 {
                break;
            }

            if CompositingReasonFinder::HasActiveOpacityAnimation(style) {
                active.insert(fragment.ViewNodeId());
                let key = PaintPropertyKey {
                    owner,
                    role: PaintPropertyRole::Effect,
                };
                if !effect_proposals.contains_key(&key) {
                    let Some(current) = self.document.property_node_store.EffectOwnerForKey(key) else {
                        rejection = 2;
                        break;
                    };
                    let mut reasons = CompositingReasonFinder::EffectReasons(fragment);
                    reasons.PutAll(CompositingReasonFinder::AdditionalEffectCompositingTrigger(
                        fragment,
                    ));
                    if paint_artifact::property_cell::with_access(|access| {
                        !current.HasActiveOpacityAnimation(access)
                            || current.state(access).direct_compositing_reasons != reasons
                    })
                    {
                        rejection = 3;
                        break;
                    }
                    let opacity = MaskAdjustedOpacityOf(fragment, style, Some(data));
                    let change = paint_artifact::property_cell::with_access(|access| {
                        current.ComputeOpacityChange(access, opacity, Self::OPACITY_ANIMATION)
                    });
                    if !matches!(
                        change,
                        PaintPropertyChangeType::Unchanged
                            | PaintPropertyChangeType::ChangedOnlyCompositedValues
                    ) {
                        rejection = 4;
                        break;
                    }
                    effect_proposals.insert(key, (current.clone(), opacity, fragment.ViewNodeId()));
                }
            }
        }

        if rejection == 0 && matched != targeted {
            rejection = 5;
        }
        if rejection == 0 && active != targeted {
            rejection = 6;
        }
        trace.set("matched_targets", matched.len() as f64);
        trace.set("active_targets", active.len() as f64);
        trace.set("transform_updates", transform_proposals.len() as f64);
        trace.set("effect_updates", effect_proposals.len() as f64);
        trace.set("rejection", rejection as f64);
        if rejection != 0 || (transform_proposals.is_empty() && effect_proposals.is_empty()) {
            return None;
        }

        // Every proposal was admitted: update the resident slot nodes in
        // place; the update carries the same live nodes. Only a transform
        // value moves the cull rects mapped through it: CullRectUpdater::
        // PaintPropertiesChanged reads transform, clip and scroll changes,
        // never an effect's (cull_rect_updater.cc:589-596), so an opacity
        // update leaves every stored cull rect current.
        if !transform_proposals.is_empty() {
            self.PropertyValuesChangedOutsideWalk();
        }
        let mut update = DirectCompositedAnimationPropertyUpdate::default();
        for (_, (node, matrix, origin, node_id, size)) in transform_proposals {
            let store = &mut self.document.property_node_store;
            paint_artifact::property_cell::with_writer(|writer| {
                store.DirectlyUpdateTransform(
                    writer,
                    &node,
                    matrix,
                    origin,
                    TransformAnimationState {
                        is_running_animation_on_compositor: true,
                    },
                )
            });
            update.transforms.push(node);
            let element_id = paint_artifact::property_cell::with_access(|access| {
                update.transforms.last().unwrap().state(access).compositor.compositor_element_id
            });
            if foundation::CompositorElementId::IsValidInternalValue(element_id.GetInternalValue())
            {
                update.bindings.push(CompositedAnimationPropertyBinding {
                    node_id,
                    property: CompositedAnimationProperty::Transform,
                    element_id,
                    reference_box: Some(size),
                    is_for_svg_child: false,
                });
            }
        }
        for (_, (node, opacity, node_id)) in effect_proposals {
            let store = &mut self.document.property_node_store;
            paint_artifact::property_cell::with_writer(|writer| {
                store.DirectlyUpdateOpacity(writer, &node, opacity, Self::OPACITY_ANIMATION)
            });
            update.effects.push(node);
            let element_id = paint_artifact::property_cell::with_access(|access| {
                update.effects.last().unwrap().state(access).compositor.compositor_element_id
            });
            if foundation::CompositorElementId::IsValidInternalValue(element_id.GetInternalValue())
            {
                update.bindings.push(CompositedAnimationPropertyBinding {
                    node_id,
                    property: CompositedAnimationProperty::Opacity,
                    element_id,
                    reference_box: None,
                    is_for_svg_child: false,
                });
            }
        }
        trace.set("admitted", 1.0);
        Some(update)
    }

    /// Record that Paint recorded an artifact from the current PrePaint
    /// state. See `PrePaintConsumedSinceRecording`.
    pub fn MarkPrePaintRecorded(&mut self) {
        self.document.recorded_consuming_walks = self.document.consuming_walks;
    }

    /// LayoutView's PaintLayer::SelfOrDescendantNeedsRepaint() as
    /// LocalFrameView::PaintTree reads it: the live Layout-owned layer bits.
    /// Every client invalidation since the last committed Paint marked its
    /// painting layer's container chain, and only that commit clears them
    /// (PaintLayer::ClearNeedsRepaintRecursively).
    // cpp: third_party/blink/renderer/core/frame/local_frame_view.cc:3185-3188
    // cpp: third_party/blink/renderer/core/paint/paint_layer.cc:2688-2785
    pub fn RootNeedsRepaint(&self, root: PaintFragmentCursor<'_>) -> bool {
        !root
            .PrePaintData::<PrePaintFragmentData>()
            .is_some_and(|data| data.WasWalked() && data.WalkRecord().is_paint_layer)
            || root.PaintData().paint.PaintLayerSelfOrDescendantNeedsRepaint()
    }

    pub fn HasLocalFrameViews(&self) -> bool {
        !self.document.local_frame_views.is_empty() || !self.document.retained_local_frame_leases.is_empty()
    }

    /// Whether a PrePaint walk visited (and therefore cleared the paint
    /// flags of) any object since the last recorded Paint. A walk consumes
    /// LayoutObject dirty bits (pre_paint_tree_walk.cc:1584-1585), so after
    /// a PrePaint-only lifecycle (hit-test preparation, a composited
    /// animation fallback) clean bits no longer prove that the published
    /// artifact reflects the source: it was recorded before that walk.
    pub fn PrePaintConsumedSinceRecording(&self) -> bool {
        self.document.consuming_walks != self.document.recorded_consuming_walks
    }

    /// The compositor element ids of each target's animated property
    /// nodes. Each target is a node with the cursor of its LayoutObject's
    /// first fragment (None without one), whose FragmentData the walk
    /// committed; CompositorAnimations reads the element's own FragmentData.
    pub fn CompositedAnimationPropertyBindings(
        &self,
        targets: &[(u64, Option<PaintFragmentCursor<'_>>)],
    ) -> Vec<CompositedAnimationPropertyBinding> {
        fn collect_transform(
            node_id: u64,
            cursor: PaintFragmentCursor<'_>,
            node: Option<&Arc<TransformPaintPropertyNode>>,
            seen: &mut HashSet<u64>,
            output: &mut Vec<CompositedAnimationPropertyBinding>,
        ) {
            paint_artifact::property_cell::with_access(|access| {
            let mut node = node;
            while let Some(current) = node {
                let element_id = current.state(access).compositor.compositor_element_id;
                let internal = element_id.GetInternalValue();
                if current.HasActiveTransformAnimation(access)
                    && foundation::CompositorElementId::IsValidInternalValue(internal)
                    && seen.insert(internal)
                {
                    output.extend(CompositedAnimationPropertyBinding::Transform(
                        node_id, element_id, cursor,
                    ));
                }
                node = current.Parent(access);
            }
            })
        }

        fn collect_effect(
            node_id: u64,
            node: Option<&Arc<EffectPaintPropertyNode>>,
            seen: &mut HashSet<u64>,
            output: &mut Vec<CompositedAnimationPropertyBinding>,
        ) {
            paint_artifact::property_cell::with_access(|access| {
            let mut node = node;
            while let Some(current) = node {
                let element_id = current.state(access).compositor.compositor_element_id;
                let internal = element_id.GetInternalValue();
                if current.HasActiveOpacityAnimation(access)
                    && foundation::CompositorElementId::IsValidInternalValue(internal)
                    && seen.insert(internal)
                {
                    output.push(CompositedAnimationPropertyBinding {
                        node_id,
                        property: CompositedAnimationProperty::Opacity,
                        element_id,
                        reference_box: None,
                        is_for_svg_child: false,
                    });
                }
                node = current.Parent(access);
            }
            })
        }

        if self.document.retained_root.is_none() {
            return Vec::new();
        }
        let targeted = targets.iter().map(|(node_id, _)| *node_id).collect::<HashSet<_>>();
        let mut matched = HashSet::new();
        let mut output = Vec::new();
        let mut seen_transforms = HashSet::new();
        let mut seen_effects = HashSet::new();
        // The targeted objects' FragmentData and their LocalBorderBoxProperties
        // (fragment_data.h:137-142); `applies_transform` is whether the
        // occurrence owns a transform node of its own transform scope, and
        // `applies_opacity` the builder's fact the walk recorded for it.
        let walked = targets.iter().filter_map(|(node_id, cursor)| {
            let cursor = (*cursor)?;
            let data = cursor
                .PrePaintData::<PrePaintFragmentData>()
                .filter(|data| data.WasWalked())?;
            Some((*node_id, cursor, data))
        });
        for (node_id, cursor, data) in walked {
            matched.insert(node_id);
            let Some(state) = data.LocalBorderBoxPropertiesRef() else {
                continue;
            };
            let applies_transform = data.PaintProperties().is_some_and(|properties| {
                properties.PaintOffsetTranslation().is_some()
                    || properties.StickyTranslation().is_some()
                    || properties.ElementCanvasTransform().is_some()
                    || properties.TextCombineTransform().is_some()
                    || properties.HasCSSTransformPropertyNode()
                    || properties.SvgLocalTransform().is_some()
            });
            let applies_opacity = data.WalkRecord().applies_opacity;
            browser_tracing::instant(
                "prepaint",
                "PrePaint.CompositedAnimationTarget",
                &[
                    ("node_id", node_id as f64),
                    ("present", 1.0),
                    ("applies_transform", applies_transform as u8 as f64),
                    ("applies_opacity", applies_opacity as u8 as f64),
                    (
                        "active_transform",
                        paint_artifact::property_cell::with_access(|access| {
                            state.transform.HasActiveTransformAnimation(access)
                        }) as u8 as f64,
                    ),
                    (
                        "active_opacity",
                        paint_artifact::property_cell::with_access(|access| {
                            state.effect.HasActiveOpacityAnimation(access)
                        }) as u8 as f64,
                    ),
                ],
            );
            if applies_transform {
                collect_transform(node_id, cursor, Some(&state.transform), &mut seen_transforms, &mut output);
            }
            if applies_opacity {
                collect_effect(node_id, Some(&state.effect), &mut seen_effects, &mut output);
            }
        }
        for node_id in targeted.difference(&matched) {
            browser_tracing::instant(
                "prepaint",
                "PrePaint.CompositedAnimationTarget",
                &[
                    ("node_id", *node_id as f64),
                    ("present", 0.0),
                    ("applies_transform", 0.0),
                    ("applies_opacity", 0.0),
                    ("active_transform", 0.0),
                    ("active_opacity", 0.0),
                ],
            );
        }
        output
    }

    /// PaintController validation changes client metadata even without a new
    /// layout snapshot. Update the occurrence carrying each committed client
    /// in detached payload state (live source clients were validated through
    /// ValidateLiveClientsForCommittedPaint or the Layout commit). Each id is
    /// resolved through the committed-client directory, as
    /// ~PaintController reaches its clients through their pointers
    /// (paint_controller.cc:127-143); nothing walks the fragment tree.
    pub fn CommitClients(&mut self, clients: impl IntoIterator<Item = u64>) {
        for id in clients {
            let Some(cursor) = self.CommittedClientOccurrence(id) else {
                continue;
            };
            if cursor.PaintDataOption().is_none() {
                continue;
            }
            // SAFETY: the visiting walk's lease keeps the payload alive and
            // PrePaint is its single lifecycle writer here.
            unsafe { cursor.WriteFragmentPaintData(cursor.FragmentId(), |data| CommitDetachedClient(data, id)) }
                .expect("current detached client");
        }
    }

}
