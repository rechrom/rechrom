#![allow(non_snake_case)]

use foundation::StableSort;
use std::cell::Cell;
use memory_allocator::MemoryAllocator;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use foundation::{PaintInvalidationReason, TrustedIdentityHashMap as HashMap};

use layout::result::FragmentKind;
use layout::object::LayoutObject;
use layout::result::{FragmentPaintData, TextCombinePaintData};
use paint_input_types::PaintResources;
use style_values::EPosition;
use layout::values::NodeKind;
use paint_input_types::layout_input::{
    BorderLineStyle, Edges, Offset, PaintClipPathChild, PaintImage, PaintPathCommand, PaintPathVerb,
    Size, TransformMatrix,
};
use paint_input_types::paint_input::{
    BackgroundBox, ClipPathLength, ClipPathPaint, ClipPathRadiusKind, ClipPathReferenceBox,
    ClipPathShapeRadius, PaintBlendMode, PaintCornerRadii, PaintCornerRadius, PaintFilterOperation,
    PaintFilterType, PaintMaskImageState, PaintMaskLayer, PaintReflectionDirection, PaintTransform,
    PaintTransformOrigin, PaintTransformReferenceBox, SvgFilterPrimitiveKind,
};
use layout_style::style::computed_style::ComputedStyle;
use layout::result::{PaintFragmentCursor, PaintFragmentLease, PrePaintSlot};

use crate::background_geometry::{ResolveBackgroundTile, ResolveBackgroundTileSize};
use crate::compositing_reason_finder::CompositingReasonFinder;
use crate::cull_rect_updater::{CullRectUpdater, ICullRectUpdater};
use crate::fragment_data::{PrePaintFragmentData, PrePaintWalkRecord};
use crate::object_paint_properties::ObjectPaintPropertySlot;
use crate::nine_piece_geometry::NinePieceImageGeometry;
use crate::paint_invalidator::{IPaintInvalidator, PaintInvalidationInput, PaintInvalidator, PaintInvalidatorContext};
use crate::contoured_border_geometry::{
    ConicRoundedRectPath, ExpandCornerRadiiEdges, IncludedBorderEdges,
    OutsetCornerRadiiWithCorrection, ResolveCornerRadiiForStyle,
};
use paint_artifact::geometry_mapper::{
    MultiplyTransforms, ResolveLocalTransformAroundReferenceBox,
    ResolvePaintTransform, ResolveTransformReferenceRect, TranslationTransform,
};
use crate::paint_order::ClassifyFragmentPaintLayer;
use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, EffectAnimationState, EffectPaintPropertyNode, PaintBackfaceVisibility,
    PaintCompositorStickyConstraint, PaintPropertyChangeType, PaintPropertyKey,
    PaintPropertyNodeStore, PaintPropertyOwner, PaintPropertyRole,
    ScrollPaintPropertyNode, TransformAnimationState,
    TransformPaintPropertyNode,
};
use paint_artifact::{DisplayMaskLayer, ResolveDocumentImageContainerKey};

mod paint_property_tree_builder;

use paint_property_tree_builder::FragmentPaintPropertyTreeBuilder;
pub use paint_property_tree_builder::{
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
    Option<(*mut FragmentPaintData, &'a PrePaintSlot)>,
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
        // Keep the mutable provenance for ReadPrePaintInvalidationForVisit.
        let (data, slot) = unsafe { self.0.PaintDataAndPrePaintSlot() };
        Self(self.0, Some((data, slot)))
    }

    fn PrePaintSlot(self) -> Option<&'a PrePaintSlot> {
        match self.1 {
            Some((_, slot)) => Some(slot),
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
        let (data, _) = resolved.1.expect("resolved above");
        unsafe { resolved.0.ReadPrePaintInvalidationForResolvedVisit(data) };
        resolved
    }

    pub fn PaintData(self) -> &'a FragmentPaintData {
        match self.1 {
            // The sidecar lives on the owner's FragmentData for the whole
            // publication this cursor's lease keeps alive.
            Some((data, _)) => unsafe { &*data },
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
            Some((data, _)) => unsafe { &*data },
            None => &self.0,
        }
    }
}
use paint_artifact::PaintRect;

// Source: paint_property_tree_builder.cc:935-937,1286-1288. IDs come from the
// original FragmentData/box owner, never a dump-local property label.
fn TransformCompositorState(
    fragment: &FragmentPaintData,
    role: PaintPropertyRole,
) -> paint_artifact::paint_property_tree::TransformCompositorState {
    use foundation::{CompositorElementIdFromUniqueObjectId, CompositorElementIdNamespace as Ns};
    let mut value = paint_artifact::paint_property_tree::TransformCompositorState::default();
    value.is_for_svg_child = role == PaintPropertyRole::SvgLocalTransform
        && fragment.paint.SourceKind() != NodeKind::kSvgRoot;
    value.is_frame_paint_offset_translation =
        role == PaintPropertyRole::PaintOffsetTranslation && fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView);
    // TransformCompositorState::is_scroll_translation.
    value.is_scroll_translation = role == PaintPropertyRole::ScrollTranslation;
    let ns = match role {
        PaintPropertyRole::StickyTranslation => Some(Ns::kStickyTranslation),
        PaintPropertyRole::ElementCanvasTransform => Some(Ns::kElementCanvasTransform),
        PaintPropertyRole::Translate => Some(Ns::kTranslateTransform),
        PaintPropertyRole::Rotate => Some(Ns::kRotateTransform),
        PaintPropertyRole::Scale => Some(Ns::kScaleTransform),
        PaintPropertyRole::Transform | PaintPropertyRole::SvgLocalTransform => {
            Some(Ns::kPrimaryTransform)
        }
        _ => None,
    };
    if let Some(ns) = ns {
        if fragment.ViewPropertyFragmentUniqueId() != 0 {
            value.compositor_element_id = CompositorElementIdFromUniqueObjectId(
                fragment.ViewPropertyFragmentUniqueId(),
                ns,
            );
        }
    }
    value
}

// Source: paint_property_tree_builder.cc:889-1045. Blink resolves Layout's
// sticky client identities against the resident Paint property tree before it
// publishes the constraint to cc. Keep that resolution on the Paint side of
// the PaintArtifact boundary.
fn ScrollElementIdForStickyClient(
    parent: &Arc<TransformPaintPropertyNode>,
    owner_client_id: u64,
) -> foundation::CompositorElementId {
    let mut transform = Some(parent.clone());
    while let Some(node) = transform {
        let found = paint_artifact::property_cell::with_access(|access| {
            let mut scroll = node.ScrollNode(access);
            while let Some(candidate) = scroll {
                let state = candidate.state(access);
                if state.owner_client_id == owner_client_id {
                    return Some(state.compositor.compositor_element_id);
                }
                scroll = state.parent.as_ref();
            }
            None
        });
        if let Some(element_id) = found {
            return element_id;
        }
        transform = paint_artifact::property_cell::with_access(|access| node.Parent(access).cloned());
    }
    Default::default()
}

fn StickyElementIdForClient(
    parent: &Arc<TransformPaintPropertyNode>,
    owner_client_id: u64,
) -> foundation::CompositorElementId {
    paint_artifact::property_cell::with_access(|access| {
        let mut transform = Some(parent);
        while let Some(node) = transform {
            let state = node.state(access);
            if state
                .sticky_constraint
                .is_some_and(|constraint| constraint.owner_client_id == owner_client_id)
            {
                return state.compositor.compositor_element_id;
            }
            transform = state.parent.as_ref();
        }
        Default::default()
    })
}

fn BuildCompositorStickyConstraint(
    sticky: layout::result::StickyPositionPaintData,
    parent: &Arc<TransformPaintPropertyNode>,
    pixel_snap_offset: Offset,
) -> Option<PaintCompositorStickyConstraint> {
    let mut result = PaintCompositorStickyConstraint::default();
    if let Some(axis) = sticky.horizontal {
        result.anchored[0] = axis.min_inset.is_some();
        result.anchored[1] = axis.max_inset.is_some();
        result.offsets[0] = axis.min_inset.unwrap_or_default() as f32;
        result.offsets[1] = axis.max_inset.unwrap_or_default() as f32;
        result.constraint_box_rect.x = axis.constraining_offset;
        result.constraint_box_rect.width = axis.constraining_size;
        result.sticky_box_rect.x = axis.scroll_container_relative_sticky_box_offset;
        result.sticky_box_rect.width = axis.scroll_container_relative_sticky_box_size;
        result.containing_block_rect.x = axis.scroll_container_relative_containing_block_offset;
        result.containing_block_rect.width = axis.scroll_container_relative_containing_block_size;
        result.x_scroll_ancestor =
            ScrollElementIdForStickyClient(parent, axis.scroll_container_client_id);
        result.nearest_shifting_sticky_box =
            StickyElementIdForClient(parent, axis.nearest_sticky_box_client_id);
        result.nearest_shifting_containing_block =
            StickyElementIdForClient(parent, axis.nearest_containing_block_client_id);
    }
    if let Some(axis) = sticky.vertical {
        result.anchored[2] = axis.min_inset.is_some();
        result.anchored[3] = axis.max_inset.is_some();
        result.offsets[2] = axis.min_inset.unwrap_or_default() as f32;
        result.offsets[3] = axis.max_inset.unwrap_or_default() as f32;
        result.constraint_box_rect.y = axis.constraining_offset;
        result.constraint_box_rect.height = axis.constraining_size;
        result.sticky_box_rect.y = axis.scroll_container_relative_sticky_box_offset;
        result.sticky_box_rect.height = axis.scroll_container_relative_sticky_box_size;
        result.containing_block_rect.y = axis.scroll_container_relative_containing_block_offset;
        result.containing_block_rect.height = axis.scroll_container_relative_containing_block_size;
        result.y_scroll_ancestor =
            ScrollElementIdForStickyClient(parent, axis.scroll_container_client_id);
        if axis.nearest_sticky_box_client_id != 0 {
            result.nearest_shifting_sticky_box =
                StickyElementIdForClient(parent, axis.nearest_sticky_box_client_id);
        }
        if axis.nearest_containing_block_client_id != 0 {
            result.nearest_shifting_containing_block =
                StickyElementIdForClient(parent, axis.nearest_containing_block_client_id);
        }
    }
    result.pixel_snap_offset = [pixel_snap_offset.x as f32, pixel_snap_offset.y as f32];
    // Source: paint_property_tree_builder.cc:991-1007. Match gfx's rounding
    // workaround for negative half-integral LayoutUnit values.
    if pixel_snap_offset.x == -0.5 {
        result.pixel_snap_offset[0] += 0.001;
    }
    if pixel_snap_offset.y == -0.5 {
        result.pixel_snap_offset[1] += 0.001;
    }
    (foundation::CompositorElementId::IsValidInternalValue(
        result.x_scroll_ancestor.GetInternalValue(),
    ) || foundation::CompositorElementId::IsValidInternalValue(
        result.y_scroll_ancestor.GetInternalValue(),
    ))
    .then_some(result)
}

// Source: paint_property_tree_builder.cc:2246-2261,2301,2687-2688.
fn EffectCompositorState(
    fragment: &FragmentPaintData,
    role: PaintPropertyRole,
    has_direct_reasons: bool,
    backdrop_mask: bool,
    is_in_tainted_subtree: bool,
    is_in_drawable_canvas_subtree: bool,
) -> paint_artifact::paint_property_tree::EffectCompositorState {
    use foundation::{CompositorElementIdFromUniqueObjectId, CompositorElementIdNamespace as Ns};
    let mut value = paint_artifact::paint_property_tree::EffectCompositorState::default();
    value.is_in_tainted_subtree = is_in_tainted_subtree;
    value.is_in_drawable_canvas_subtree = is_in_drawable_canvas_subtree;
    if fragment.ViewPropertyFragmentUniqueId() != 0 {
        let namespace = match role {
            PaintPropertyRole::Filter => Ns::kEffectFilter,
            PaintPropertyRole::Mask => Ns::kEffectMask,
            _ => {
                if has_direct_reasons {
                    Ns::kPrimaryEffect
                } else {
                    Ns::kPrimary
                }
            }
        };
        value.compositor_element_id = CompositorElementIdFromUniqueObjectId(
            fragment.ViewPropertyFragmentUniqueId(),
            namespace,
        );
        if backdrop_mask {
            value.backdrop_mask_element_id = CompositorElementIdFromUniqueObjectId(
                fragment.ViewPropertyFragmentUniqueId(),
                Ns::kEffectMask,
            );
        }
    }
    value
}
use crate::paint_shader_resolver::ResolvePaintShader;

#[derive(Clone, Default)]
pub struct PropertyTreeState {
    pub transform_id: u64,
    pub clip_id: u64,
    pub effect_id: u64,
    pub scroll_id: u64,
    pub nodes: paint_artifact::paint_property_tree::PropertyTreeState,
}

/// Direct reference to Chromium's canonical FragmentData sidecar. The source
/// lease retained by PrePaint keeps this address alive across incremental
/// frames; no FragmentPaintData fields are copied into Paint.
#[doc(hidden)]
pub enum ResidentFragment {
    Borrowed(*const FragmentPaintData),
    /// Hand-built PaintTreeNode values are used only by focused package tests.
    /// Keeping their fixture data here prevents a test helper from returning a
    /// dangling reference; production construction always uses `Borrowed`.
    Fixture(Box<FragmentPaintData>),
}

impl ResidentFragment {
    fn FromSource(source: &FragmentPaintData) -> Self {
        Self::Borrowed(source as *const FragmentPaintData)
    }
}

impl std::ops::Deref for ResidentFragment {
    type Target = FragmentPaintData;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(pointer) => {
                // The pointer names the stable sidecar on its owner's
                // FragmentData. A PaintFragmentLease is retained for every tree
                // that can reach it.
                unsafe { &**pointer }
            }
            Self::Fixture(fragment) => fragment,
        }
    }
}

impl std::ops::DerefMut for ResidentFragment {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Borrowed(pointer) => {
                // FragmentPaintData lives in the owner FragmentData's
                // sidecar UnsafeCell; PrePaint is the single
                // lifecycle writer while this lease is active.
                unsafe { &mut *(*pointer as *mut FragmentPaintData) }
            }
            Self::Fixture(fragment) => fragment,
        }
    }
}

pub struct PaintTreeNode<'a> {
    // This cursor borrows the exact source retained by PaintFragmentLease.
    source_cursor: Option<PaintFragmentCursor<'static>>,

    pub fragment: Option<ResidentFragment>,
    pub source_lifetime: std::marker::PhantomData<&'a FragmentPaintData>,
    /// The ScopedDisplayItemFragment this node paints in: traversal state the
    /// PrePaint walk derives from the paint parent (see DisplayItemFragment).
    display_item_fragment: Option<u32>,
    cache: Option<NodeCache>,
    /// The exact LOCAL paint offset the builder accumulated
    /// (context_.current.paint_offset, LOCAL to the LocalBorderBoxProperties
    /// transform; FragmentData::PaintOffset() is its LayoutUnit form).
    pub paint_offset: Offset,
    /// Source: PaintPropertyTreeBuilderFragmentContext::current.
    /// Propagated to PaintInvalidator for the composited subpixel movement
    /// optimization; zero means the optimization is not applicable.
    pub directly_composited_container_paint_offset_subpixel_delta: Offset,
    // Blink snaps paint geometry to physical pixels. LayoutNG coordinates in
    // this crate remain CSS pixels, so retain the root device scale while
    // applying the same snap instead of rounding to whole CSS pixels.
    pub pixel_snap_scale: f64,
    /// Chromium's InnerBorderRadiusClip precedes OverflowClip and remains a
    /// distinct persistent property node.
    pub local_inner_border_radius_clip: Option<PaintRect>,
    pub local_inner_border_radius_radii: PaintCornerRadii,
    pub local_clip: Option<PaintRect>,
    pub local_css_clip: Option<PaintRect>,
    pub local_clip_radii: PaintCornerRadii,
    pub local_clip_path: Vec<PaintPathCommand>,
    pub local_clip_path_children: Vec<PaintClipPathChild>,
    pub clip_path_even_odd: bool,
    pub clip_path_error: Option<String>,
    pub cull_rect: Option<PaintRect>,
    pub self_cull_rect: Option<PaintRect>,
    pub(crate) cull_decision_inputs: crate::cull_rect_updater::CullRectDecisionInputs,
    /// Whether ApplyPaintProperties expanded the self and the contents cull
    /// rect (CullRect::ApplyPaintProperties' return value); trace input only.
    pub(crate) cull_rect_expanded: (bool, bool),
    /// ObjectPaintProperties::PaintOffsetTranslation. Keeping the source slot
    /// separate lets ScopedPaintState emit this one node as a raw drawing
    /// translation when it is entered inside a DrawingRecorder.
    pub paint_offset_translation: Option<Arc<TransformPaintPropertyNode>>,
    /// CSS transforms on non-root ancestors make background-attachment:fixed
    /// behave as scroll. Root transforms are deliberately excluded: Chromium
    /// keeps the viewport attachment and applies the root transform to it.
    pub fixed_background_acts_as_scroll: bool,
    pub is_paint_layer: bool,
    pub is_self_painting_layer: bool,
    pub paint_layer_is_fragmented: bool,
    pub is_stacking_context: bool,
    pub is_root: bool,
    /// PaintLayer::NeedsReorderOverlayOverflowControls(). The stacking-node
    /// rebuild mutates this paint-lifecycle bit before any foreground pass.
    pub needs_reorder_overlay_overflow_controls: Cell<bool>,
    /// PaintLayer::PreviousPaintResult for the current traversal. Persistent
    /// cache reuse is carried by SubsequenceMarkers at the recording boundary.
    pub previous_paint_result: Cell<paint_artifact::PaintResult>,
    /// The object owns a transform node of its own transform scope
    /// (PaintOffsetTranslation, sticky, CSS / SVG / text-combine transform).
    pub applies_transform: bool,
    pub applies_overflow_clip: bool,
    pub applies_css_clip: bool,
    pub applies_clip_path: bool,
    pub applies_effect: bool,
    pub applies_opacity: bool,
    pub applies_blend: bool,
    pub applies_filter: bool,
    pub applies_backdrop_filter: bool,
    pub applies_mask: bool,
    pub paints_outline: bool,
    pub outline_rects: Vec<PaintRect>,
    pub mask_layers: Vec<DisplayMaskLayer>,
    /// The independent SaveLayerFilter drawing-record payload. Effect property
    /// nodes own only their canonical compositor operations, never this list.
    pub recording_filters: Vec<PaintFilterOperation>,
    pub properties: PropertyTreeState,
    /// ObjectPaintProperties::LocalBorderBoxProperties().PreTransform().
    /// Canvas background painting keeps the document element's clip/effect
    /// state while replacing its CSS transform with this parent space.
    pub pre_transform: Arc<TransformPaintPropertyNode>,
    pub contents_properties: PropertyTreeState,
    /// The composited fixed background paints in the LayoutView transform,
    /// while its BackgroundClip remains in this box's local transform space.
    pub fixed_background_properties: Option<paint_artifact::paint_property_tree::PropertyTreeState>,
    /// ScrollableAreaPainter's optional border-box clip for controls that
    /// extend outside the pixel-snapped border box.
    pub overflow_controls_properties: Option<paint_artifact::paint_property_tree::PropertyTreeState>,
    /// Overlay scrollbars animate opacity independently from page contents.
    /// These are ObjectPaintProperties' horizontal/vertical scrollbar effects.
    pub horizontal_scrollbar_properties:
        Option<paint_artifact::paint_property_tree::PropertyTreeState>,
    pub vertical_scrollbar_properties: Option<paint_artifact::paint_property_tree::PropertyTreeState>,
    /// Mask source uses a separate DstIn effect and the pre-MaskClip output
    /// clip, matching PaintLayerPainter::PaintFragmentWithPhase(kMask).
    pub mask_properties: Option<paint_artifact::paint_property_tree::PropertyTreeState>,
    pub children: Vec<Box<PaintTreeNode<'a>>>,
}

/// Source: `cull_rect_updater.cc:44-48,51-64`.
///
/// A changed cull rect exposes potentially unrecorded pixels only when the
/// previous traversal reported that it may have clipped this layer.
fn CullRectChangeNeedsRepaint(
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
fn SetLayerNeedsRepaintOnCullRectChange(fragment: &FragmentPaintData) {
    fragment.paint.SetPaintingLayerNeedsRepaint();
}

impl<'a> Default for PaintTreeNode<'a> {
    fn default() -> Self {
        Self::WithProperties(PropertyTreeState::default())
    }
}

impl<'a> PaintTreeNode<'a> {
    /// A node whose property slots start at `properties`. PrePaint seeds a
    /// built node with its parent's state instead of referencing the shared
    /// root sentinels and replacing them moments later, which cost contended
    /// reference-count traffic on those process-wide nodes for every object.
    pub(crate) fn WithProperties(properties: PropertyTreeState) -> Self {
        let pre_transform = properties.nodes.transform.clone();
        let contents_properties = properties.clone();
        Self {
            source_cursor: None,

            fragment: None,
            source_lifetime: std::marker::PhantomData,
            display_item_fragment: None,
            cache: None,
            paint_offset: Offset::default(),
            directly_composited_container_paint_offset_subpixel_delta: Offset::default(),
            pixel_snap_scale: 1.0,
            local_inner_border_radius_clip: None,
            local_inner_border_radius_radii: PaintCornerRadii::default(),
            local_clip: None,
            local_css_clip: None,
            local_clip_radii: PaintCornerRadii::default(),
            local_clip_path: Vec::new(),
            local_clip_path_children: Vec::new(),
            clip_path_even_odd: false,
            clip_path_error: None,
            cull_rect: None,
            self_cull_rect: None,
            cull_decision_inputs: Default::default(),
            cull_rect_expanded: (false, false),
            paint_offset_translation: None,
            fixed_background_acts_as_scroll: false,
            is_paint_layer: false,
            is_self_painting_layer: false,
            paint_layer_is_fragmented: false,
            is_stacking_context: false,
            is_root: false,
            needs_reorder_overlay_overflow_controls: Cell::new(false),
            // Source: paint_layer.cc:187. A new layer is conservative until
            // its first complete PaintLayerPainter traversal finishes.
            previous_paint_result: Cell::new(paint_artifact::PaintResult::kMayBeClippedByCullRect),
            applies_transform: false,
            applies_overflow_clip: false,
            applies_css_clip: false,
            applies_clip_path: false,
            applies_effect: false,
            applies_opacity: false,
            applies_blend: false,
            applies_filter: false,
            applies_backdrop_filter: false,
            applies_mask: false,
            paints_outline: true,
            outline_rects: Vec::new(),
            mask_layers: Vec::new(),
            recording_filters: Vec::new(),
            properties,
            pre_transform,
            contents_properties,
            fixed_background_properties: None,
            overflow_controls_properties: None,
            horizontal_scrollbar_properties: None,
            vertical_scrollbar_properties: None,
            mask_properties: None,
            children: Vec::new(),
        }
    }
}

impl PaintTreeNode<'_> {
    pub fn SourceCursor(&self) -> Option<PaintFragmentCursor<'_>> {
        self.source_cursor
    }

    /// The paint side of Chromium's FragmentData for this node's occurrence
    /// (core/paint/fragment_data.h), which PrePaint keeps current for every
    /// visited and retained node. Painters read paint offset, paint
    /// properties, local border box / contents properties and cull rects
    /// from here instead of the node's copies. None for fixture nodes
    /// without a result state.
    pub fn FragmentData(&self) -> Option<&PrePaintFragmentData> {
        self.source_cursor?.PrePaintData::<PrePaintFragmentData>()
    }

    /// The active ScopedDisplayItemFragment of this node's display items.
    /// Chromium keeps it as paint traversal state: a fragmentainer opens its
    /// break token's SequenceNumber()+1 (box_fragment_painter.cc:394-403), a
    /// layer box its index in LayoutBox::PhysicalFragments()
    /// (paint_layer_painter.cc:776-778), an inline item its FragmentId()
    /// (inline_box_fragment_painter.cc:63-64), and everything else inherits
    /// its paint parent's scope. The PrePaint walk records it per node;
    /// hand-built nodes outside a walk read the fragment's value.
    pub fn DisplayItemFragment(&self) -> u32 {
        match self.display_item_fragment {
            Some(fragment) => fragment,
            None => self
                .fragment
                .as_deref()
                .map_or(0, |fragment| fragment.ViewDisplayItemFragment()),
        }
    }

    /// The paint resources of the document this node's fragment belongs to
    /// (Chromium reads them from the LayoutObject's Document / LocalFrameView).
    /// Production nodes resolve them through their source result; hand-built
    /// fixture nodes without a source keep their fixture value.
    pub fn DocumentResources(
        &self,
    ) -> Option<&Arc<paint_input_types::PaintResources>> {
        match self.source_cursor {
            Some(cursor) => cursor.DocumentResources(),
            None => self.fragment.as_deref()?.resources.as_ref(),
        }
    }
    pub fn SetFragment(&mut self, source: &FragmentPaintData) {
        self.fragment = Some(ResidentFragment::FromSource(source));
    }

    #[doc(hidden)]
    pub fn SetOwnedFragmentForTesting(&mut self, source: &FragmentPaintData) {
        self.fragment = Some(ResidentFragment::Fixture(Box::new(source.clone())));
    }

    /// Exact resolved source of ObjectPaintProperties::MaskClip, LOCAL to
    /// the occurrence's LocalBorderBox transform (the exact local paint
    /// offset with the local `mask_layers`). The property node encloses this
    /// same rect; SVGMaskPainter reads it unenclosed, avoiding round-trip
    /// drift.
    pub fn ResolvedMaskClipRect(&self) -> Option<PaintRect> {
        ResolveMaskClipRect(
            self.fragment.as_deref()?,
            self.ExactLocalPaintOffset(),
            &self.mask_layers,
        )
    }

    /// The exact LOCAL paint offset (context_.current.paint_offset) of this
    /// node.
    pub fn ExactLocalPaintOffset(&self) -> Offset {
        self.paint_offset
    }
}

/// The source rect of ObjectPaintProperties::MaskClip for an occurrence at
/// the LOCAL `paint_offset` with its resolved `mask_layers`
/// (PaintTreeNode::ResolvedMaskClipRect).
pub fn ResolveMaskClipRect(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    mask_layers: &[DisplayMaskLayer],
) -> Option<PaintRect> {
    let is_svg_effect_child = IsSvgEffectChild(fragment.paint.SourceKind());
    if !is_svg_effect_child {
        let bounds = fragment.GetLayoutObject()?.PaintCssMaskBoundingBox()?;
        return Some(PaintRect {
            x: paint_offset.x + bounds.offset.x,
            y: paint_offset.y + bounds.offset.y,
            width: bounds.size.width,
            height: bounds.size.height,
        });
    }
    let mut rect = mask_layers.first().map(|layer| layer.clip_rect);
    for layer in mask_layers.iter().skip(1) {
        rect = Some(Union(rect.as_ref().unwrap().to_owned(), &layer.clip_rect));
    }
    // SVGMaskPainter::ResourceBoundsForSVGChild unions every live mask
    // resource with VisualRectInLocalSVGCoordinates. Chromium fragment ink
    // overflow is the boundary projection of that visual rect; keep it in
    // the same paint space as the resolved mask regions.
    if is_svg_effect_child {
        if let Some(visual) = fragment
            .ViewInkOverflow()
            .or(fragment.ViewContentsInkOverflow())
            .or(fragment.ViewSelfInkOverflow())
        {
            let visual = PaintRect {
                x: paint_offset.x + visual.offset.x,
                y: paint_offset.y + visual.offset.y,
                width: visual.size.width,
                height: visual.size.height,
            };
            rect = Some(rect.map_or(visual, |rect| Union(rect, &visual)));
        }
    }
    rect
}

impl PaintTreeNode<'_> {
    pub fn PixelSnappedRect(&self, rect: &PaintRect) -> PaintRect {
        PixelSnappedRect(rect, self.pixel_snap_scale)
    }

    pub fn RoundedPaintY(&self, y: f64) -> f64 {
        // third_party/blink/renderer/core/paint/text_fragment_painter.cc
        // ComputePhysicalBoxGeometry rounds the CSS LayoutUnit line top before
        // projection into device pixels. LayoutUnit::Round is floor(value +
        // 0.5), including negative half values; DPR is deliberately irrelevant.
        (y + 0.5).floor()
    }
}


/// The physical parent's actual builder context. A dirty bit permits work;
/// these values decide whether that work must propagate into clean children.
#[derive(Clone)]
struct CanvasContentsContext {
    layout_object: usize,
    properties: PropertyTreeState,
}

/// Source: PaintPropertyTreeBuilderFragmentContext (paint_property_tree_
/// builder.h) as the paint parent hands it to this object, before its own
/// UpdateForSelf: the current paint offset, property nodes and the
/// containing-block / 3D / subpixel / cull state the builder threads through.
#[derive(Clone)]
struct InheritedContext {
    inside_blocking_wheel_event_handler: bool,
    blocking_wheel_event_handler_changed: bool,
    /// context_.current.paint_offset before this object's UpdatePaintOffset:
    /// LOCAL to the inherited transform (`properties.nodes.transform`).
    paint_offset: Offset,
    /// The paint parent's contents cull rect (CullRectUpdater), in the
    /// inherited transform space; None is infinite.
    cull: Option<PaintRect>,
    /// Not Chromium: see RechromPaintData::fixed_background_acts_as_scroll.
    fixed_background_acts_as_scroll: bool,
    properties: PropertyTreeState,
    canvas_contents: Option<CanvasContentsContext>,
    rendering_context_id: u64,
    should_flatten_inherited_transform: bool,
    can_inherit_backface_visibility: bool,
    directly_composited_container_paint_offset_subpixel_delta: Offset,
    subtree_should_use_infinite_cull_rect: bool,
    root: bool,
    flex_or_grid_item: bool,
}

/// The context an object hands its children (UpdateForChildren's output):
/// the same Chromium fields as InheritedContext, advanced past the object's
/// own nodes. A build produces it; a visit that needs no property update
/// derives it from the object's FragmentData (DeriveChildContext).
#[derive(Clone)]
struct ChildContext {
    inside_blocking_wheel_event_handler: bool,
    blocking_wheel_event_handler_changed: bool,
    /// The children's context_.current.paint_offset (ChildGeometryOrigin),
    /// LOCAL to `properties.nodes.transform`.
    paint_offset: Offset,
    /// The object's contents cull rect; None is infinite.
    cull: Option<PaintRect>,
    fixed_background_acts_as_scroll: bool,
    properties: PropertyTreeState,
    canvas_contents: Option<CanvasContentsContext>,
    rendering_context_id: u64,
    should_flatten_inherited_transform: bool,
    can_inherit_backface_visibility: bool,
    directly_composited_container_paint_offset_subpixel_delta: Offset,
    subtree_should_use_infinite_cull_rect: bool,
    flex_or_grid_items: bool,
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
/// The PaintPropertyTreeBuilder output contexts of one visit. Walk-local:
/// the PaintTreeNode that carries it lives for the visit only (Chromium's
/// PaintPropertyTreeBuilderContext is a stack value of PrePaintTreeWalk::
/// Walk, pre_paint_tree_walk.cc:1470-1590).
struct NodeCache {
    /// Only the incoming cull rect is needed after property construction.
    inherited_cull: Option<PaintRect>,
    /// The context its children inherit (UpdateForChildren's output).
    children: ChildContext,
    /// The maximum change the in-place `Update` of this object's own
    /// property slots reported (PaintPropertyTreeBuilder `properties_changed_`).
    own_change: PaintPropertyChangeType,
    /// The ObjectPaintProperties slots this build registered.
    own_keys: Vec<(u64, PaintPropertyKey)>,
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

/// The slot ids a builder state names are its nodes' ids (the resident
/// ObjectPaintProperties nodes), and its scroll id is the nearest scroll.
fn SyncPropertyIds(state: &mut PropertyTreeState) {
    state.transform_id = state.nodes.transform.id;
    state.clip_id = state.nodes.clip.id;
    state.effect_id = state.nodes.effect.id;
    state.scroll_id = state.nodes.nearest_scroll().map_or(0, |scroll| scroll.id);
}

fn HasOwnPropertyRole(node: &PaintTreeNode<'_>, role: PaintPropertyRole) -> bool {
    node.HasOwnPropertyRole(role)
}

impl PaintTreeNode<'_> {
    /// ObjectPaintProperties slot query for Paint consumers that must
    /// distinguish an own node from an inherited final PropertyTreeState.
    pub fn HasOwnPropertyRole(&self, role: PaintPropertyRole) -> bool {
        self.cache
            .as_ref()
            .is_some_and(|cache| cache.own_keys.iter().any(|(_, key)| key.role == role))
    }
}

// Source: paint_property_tree_builder.cc:2632-2633,2713-2730. Chromium
// compares only ObjectPaintProperties::Filter's own operation list. An
// ancestor's inherited tainted-subtree bit must not make this object look as
// though its own Filter changed taint.
fn OwnFilterOriginTainted(node: &PaintTreeNode<'_>) -> bool {
    HasOwnPropertyRole(node, PaintPropertyRole::Filter)
        && paint_artifact::property_cell::with_access(|access| {
            node.properties.nodes.effect.state(access).filters.origin_tainted()
        })
}

fn FilterTaintChanged(was_origin_tainted: bool, current: &PaintTreeNode<'_>) -> bool {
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
    ) -> Self {
        let fragment = cursor.PaintData();
        let reference_box = fragment.Style()
            .filter(|_| !IsSvgLayoutChild(fragment.paint.SourceKind()))
            .map(|style| ResolveTransformReferenceRect(
                TransformReferenceBoxForStyle(style),
                fragment.ViewSize(),
                fragment.Borders(),
                fragment.Padding(),
            ).size);
        Self { node_id, property: CompositedAnimationProperty::Transform, element_id, reference_box }
    }
}

/// Component instances survive navigation. The fragment leases, live
/// property nodes and all incremental proofs belong to just one document.
pub struct PrePaintTreeWalk {
    property_builder: Box<dyn IPaintPropertyTreeBuilder>,
    paint_invalidator: Box<dyn IPaintInvalidator>,
    pub(crate) cull_rect_updater: Box<dyn ICullRectUpdater>,
    pub(crate) document: PrePaintDocument,
}

pub(crate) struct PrePaintDocument {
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
    viewport_properties: PropertyTreeState,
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
    own_key_log: Vec<(u64, PaintPropertyKey), MemoryAllocator>,
    own_change_log: Vec<PaintPropertyChangeType, MemoryAllocator>,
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
        Self::new(
            MemoryAllocator::default(),
            Box::new(PaintPropertyTreeBuilder),
            Box::new(PaintInvalidator::default()),
            Box::new(CullRectUpdater),
        )
    }
}

impl PrePaintTreeWalk {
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
    pub fn PropertyNodes(&self) -> &PaintPropertyNodeStore { &self.document.property_node_store }
    pub fn PropertyNodesMut(&mut self) -> &mut PaintPropertyNodeStore { &mut self.document.property_node_store }
    pub fn NextPropertyId(&self) -> u64 { self.document.next_property_id }
}

impl PrePaintDocument {
    fn new_in(owner: MemoryAllocator) -> Self {
        Self {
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

fn Intersect(mut a: PaintRect, b: &PaintRect) -> PaintRect {
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    a.x = a.x.max(b.x);
    a.y = a.y.max(b.y);
    a.width = (right - a.x).max(0.0);
    a.height = (bottom - a.y).max(0.0);
    a
}

pub fn SvgViewBoxTransform(fragment: &FragmentPaintData) -> Option<TransformMatrix> {
    (fragment.paint.SourceKind() == NodeKind::kSvgRoot)
        .then(|| {
            fragment
                .GetLayoutObject()?
                .PaintSvgViewport()
                .map(|v| v.content_transform)
        })
        .flatten()
}

// Source: core/paint/svg_root_painter.cc:22-65,
// SVGRootPainter::PixelSnappedSize/TransformToPixelSnappedBorderBox. The
// caller supplies context_.current.paint_offset after PaintOffsetTranslation
// (LOCAL to the svg root's LocalBorderBox transform), so this consumes only
// the retained subpixel accumulation. DOM geometry uses SvgViewBoxTransform
// above and intentionally remains unsnapped.
pub fn SvgTransformToPixelSnappedBorderBox(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    pixel_snap_scale: f64,
) -> Option<TransformMatrix> {
    if fragment.paint.SourceKind() != NodeKind::kSvgRoot {
        return None;
    }
    let viewport = fragment.GetLayoutObject()?.PaintSvgViewport()?;
    let pixel_snap_scale = if pixel_snap_scale.is_finite() && pixel_snap_scale > 0.0 {
        pixel_snap_scale
    } else {
        1.0
    };
    // Chromium snaps this rect after effective zoom/device scale has entered
    // layout coordinates. Rechrom retains CSS paint coordinates, so project
    // through the same artifact-to-device scale as every other pixel-snapped
    // paint rect.
    let snapped_x = SnapToPixel(paint_offset.x, pixel_snap_scale);
    let snapped_y = SnapToPixel(paint_offset.y, pixel_snap_scale);
    let snap_size = |size: f64, location: f64| {
        let mut snapped = SnapToPixel(location + size, pixel_snap_scale)
            - SnapToPixel(location, pixel_snap_scale);
        // foundation/blink_geometry/geometry/layout_unit.h:807-815.
        // Keep a non-trivial LayoutUnit extent from disappearing when both
        // edges round to the same CSS pixel.
        if snapped == 0.0 && size.abs() * pixel_snap_scale > 4.0 / 64.0 {
            snapped = size.signum() / pixel_snap_scale;
        }
        snapped
    };
    let snapped_width = snap_size(fragment.ViewSize().width, paint_offset.x);
    let snapped_height = snap_size(fragment.ViewSize().height, paint_offset.y);
    let mut offset_to_border_box = TranslationTransform(snapped_x, snapped_y);
    if fragment.ViewSize().width != 0.0 && fragment.ViewSize().height != 0.0 {
        let scale = if viewport.is_document_element {
            Some((
                snapped_width / fragment.ViewSize().width,
                snapped_height / fragment.ViewSize().height,
            ))
        } else if viewport.inline_root_pixel_snapping_scale_adjustment
            && (fragment.ViewSize().width > snapped_width || fragment.ViewSize().height > snapped_height)
        {
            let scale_x = snapped_width / fragment.ViewSize().width;
            let scale_y = snapped_height / fragment.ViewSize().height;
            let uniform_scale = scale_x.min(scale_y);
            let scaled_width = fragment.ViewSize().width * uniform_scale;
            let scaled_height = fragment.ViewSize().height * uniform_scale;
            if snapped_width - scaled_width > 1.0 || snapped_height - scaled_height > 1.0 {
                Some((scale_x, scale_y))
            } else {
                Some((uniform_scale, uniform_scale))
            }
        } else {
            None
        };
        if let Some((scale_x, scale_y)) = scale {
            let mut scale = TransformMatrix::default();
            scale.values[0] = scale_x;
            scale.values[5] = scale_y;
            offset_to_border_box = MultiplyTransforms(&offset_to_border_box, &scale);
        }
    }
    Some(MultiplyTransforms(
        &offset_to_border_box,
        &viewport.content_transform,
    ))
}

/// The location half of FragmentPaintPropertyTreeBuilder::UpdateForSelf for
/// one fragment: `context_.current.paint_offset` after UpdateForObjectLocation
/// and the transform steps (paint_property_tree_builder.cc:3957-4028,
/// 738-803, 4143-4168, UpdateTransform / UpdateTransformForSVGChild), LOCAL to
/// the fragment's local border box transform node, and the matrices of the
/// transform nodes the fragment creates, each in its property parent's
/// space. Clips, effects and logical paint parenting do not change it.
#[derive(Clone)]
pub struct FragmentGeometry {
    /// context_.current.paint_offset, which FragmentData::PaintOffset()
    /// stores (fragment_data.h:32-38).
    pub paint_offset: Offset,
    pub applies_transform: bool,
    pub applies_paint_offset_translation: bool,
    pub directly_composited_container_paint_offset_subpixel_delta: Offset,
    /// Paint offset captured immediately before StickyTranslation. Chromium
    /// records this in CompositorStickyConstraint while the transform matrix
    /// receives the rounded sum of this value and StickyPositionOffset.
    pub sticky_pixel_snap_offset: Offset,
    /// The object's own transform node matrices in creation order
    /// (PaintOffsetTranslation, StickyTranslation, Translate / Rotate /
    /// Scale / Offset / Transform or SvgLocalTransform, the SVG shape's local
    /// matrix, TextCombineTransform), each the node's `matrix` in the space
    /// of the node before it.
    pub transforms: Vec<TransformMatrix>,
}

// Source: paint_property_tree_builder.cc:558-578. The local-subframe
// LayoutView branch remains unsupported until the frame-tree relationship is
// an explicit Layout boundary fact.
pub(crate) fn NeedsIsolationNodes(fragment: &FragmentPaintData) -> bool {
    fragment.paint.PaintLayerClientId() != 0
        && (fragment.GetLayoutObject().is_some_and(LayoutObject::ShouldApplyPaintContainment)
            || (fragment.GetLayoutObject().is_some_and(|object| object.ShouldApplyStyleContainment()
                && object.ShouldApplyLayoutContainment())))
}

fn IsSvgLayoutChild(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::kSvgGroup
            | NodeKind::kSvgHiddenContainer
            | NodeKind::kSvgResourceClipper
            | NodeKind::kSvgResourceMasker
            | NodeKind::kSvgResourceGradient
            | NodeKind::kSvgResourcePattern
            | NodeKind::kSvgResourceFilter
            | NodeKind::kSvgResourceMarker
            | NodeKind::kSvgForeignObject
            | NodeKind::kSvgText
            | NodeKind::kSvgInline
            | NodeKind::kSvgTSpan
            | NodeKind::kSvgTextPath
            | NodeKind::kSvgShape
            | NodeKind::kSvgImage
            | NodeKind::kSvgViewportContainer
    )
}

/// The object's live `ComputedStyle` (`object.StyleRef()`), which
/// PaintPropertyTreeBuilder and PrePaintTreeWalk read directly
/// (paint_property_tree_builder.cc, pre_paint_tree_walk.cc). None for a slot
/// without a source object.
#[inline]
pub(crate) fn SourceStyle(fragment: &FragmentPaintData) -> Option<&ComputedStyle> {
    if fragment.paint.HasSource() {
        fragment.Style()
    } else {
        None
    }
}

fn HasReferenceFilterOrReflection(style: &ComputedStyle) -> bool {
    style.HasReferenceFilter() || style.HasBoxReflect()
}

fn HasSupportedDirectCompositingReasons(fragment: &FragmentPaintData) -> bool {
    !CompositingReasonFinder::DirectReasonsForPaintProperties(fragment).IsEmpty()
}

fn IsBackfaceHidden(style: &ComputedStyle) -> bool {
    style.BackfaceVisibility() == style_values::EBackfaceVisibility::kHidden
}

/// The LayoutBox an Offset (motion-path) node resolves against: Chromium's
/// UpdateOffset reads `To<LayoutBox>(object_)` (paint_property_tree_builder.cc
/// NeedsOffset / UpdateOffset). Only a box whose style has an offset has one.
fn OffsetLayoutBox<'a>(
    fragment: &'a FragmentPaintData,
    style: &ComputedStyle,
) -> Option<&'a layout::object::LayoutBox> {
    if !style.HasOffset() {
        return None;
    }
    let object = fragment.GetLayoutObject()?;
    unsafe { foundation::DynamicTo::<layout::object::LayoutBox>(object).as_ref() }
}

fn HasOffsetTransform(fragment: &FragmentPaintData, style: &ComputedStyle) -> bool {
    OffsetLayoutBox(fragment, style).is_some()
}

/// UpdateOffset's motion-path matrix: `style.ApplyTransform(matrix, &box,
/// ComputeReferenceBox(box), kExcludeTransformOperations,
/// kExcludeTransformOrigin, kIncludeMotionPath,
/// kExcludeIndependentTransformProperties)` (paint_property_tree_builder.cc
/// UpdateOffset; ComputedStyle::ApplyTransform). Resolved only while the
/// node's transform updates; the node stores the matrix.
fn OffsetTransform(fragment: &FragmentPaintData, style: &ComputedStyle) -> Option<PaintTransform> {
    use layout_style::style::style_transform::{
        ApplyIndependentTransformProperties, ApplyMotionPath, ApplyTransformOperations,
        ApplyTransformOrigin,
    };
    let layout_box = OffsetLayoutBox(fragment, style)?;
    let reference_box = layout::object::ComputeReferenceBoxForLayoutBox(layout_box);
    let mut offset = gfx::Transform::default();
    style.ApplyTransformPhysicalRect(
        &mut offset,
        Some(layout_box),
        &reference_box,
        ApplyTransformOperations::kExcludeTransformOperations,
        ApplyTransformOrigin::kExcludeTransformOrigin,
        ApplyMotionPath::kIncludeMotionPath,
        ApplyIndependentTransformProperties::kExcludeIndependentTransformProperties,
    );
    let mut transform = PaintTransform::default();
    layout_style_paint::style_paint_values::PushMatrix(&mut transform, offset);
    Some(transform)
}

// Source: paint_property_tree_builder.cc NeedsTransform / NeedsTranslate /
// NeedsRotate / NeedsScale / NeedsOffset over `object.StyleRef()`.
fn HasTransformPayload(fragment: &FragmentPaintData, style: &ComputedStyle) -> bool {
    !style.Translate().is_null()
        || !style.Rotate().is_null()
        || !style.Scale().is_null()
        || style.HasTransformOperations()
        || HasOffsetTransform(fragment, style)
}

/// The transform operations of one transform role, converted from the live
/// style. Called only while the role's node updates (NeedsPaintPropertyUpdate
/// or a direct transform update), never per paint read; the node stores the
/// resolved matrix.
pub(crate) fn TransformPayloadForRole(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    role: PaintPropertyRole,
) -> Option<PaintTransform> {
    use layout_style_paint::style_paint_values as convert;
    match role {
        PaintPropertyRole::Translate => convert::Translate(style),
        PaintPropertyRole::Rotate => convert::Rotate(style),
        PaintPropertyRole::Scale => convert::Scale(style),
        PaintPropertyRole::Offset => OffsetTransform(fragment, style),
        PaintPropertyRole::Transform => convert::Transform(style),
        _ => None,
    }
}

// paint_property_tree_builder.cc:1310-1323,1440. The property node owns
// its pivot separately: cc replaces only the local matrix on each sample.
// Flat geometry consumers still need the matrix with its pivot applied.
fn TransformAndOrigin(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    role: PaintPropertyRole,
    paint_offset: Offset,
    reference: paint_artifact::geometry_mapper::TransformReferenceRect,
) -> (TransformMatrix, [f64; 3]) {
    let matrix = TransformPayloadForRole(fragment, style, role)
        .map(|value| ResolvePaintTransform(&value, reference.size))
        .unwrap_or_default();
    let origin = layout_style_paint::style_paint_values::TransformOrigin(style);
    let x = paint_offset.x + reference.offset.x + origin.pixels.x
        + reference.size.width * origin.percentages.x / 100.0;
    let y = paint_offset.y + reference.offset.y + origin.pixels.y
        + reference.size.height * origin.percentages.y / 100.0;
    (matrix, [x, y, origin.z])
}

/// `ComputedStyle::GetTransformOrigin()` for an object with any transform
/// role (paint_property_tree_builder.cc TransformOrigin()).
pub(crate) fn TransformOriginForStyle(style: &ComputedStyle) -> Option<PaintTransformOrigin> {
    (!style.Translate().is_null()
        || !style.Rotate().is_null()
        || !style.Scale().is_null()
        || style.HasTransformOperations()
        || style.HasOffset())
    .then(|| layout_style_paint::style_paint_values::TransformOrigin(style))
}

/// `ComputedStyle::UsedTransformBox(kLayoutBox)` (ComputedStyle::
/// TransformReferenceBox, paint_property_tree_builder.cc UpdateTransform).
pub(crate) fn TransformReferenceBoxForStyle(style: &ComputedStyle) -> PaintTransformReferenceBox {
    use style_values::ETransformBox;
    use layout_style::style::style_transform::TransformBoxContext;
    match style.UsedTransformBox(TransformBoxContext::kLayoutBox) {
        ETransformBox::kContentBox => PaintTransformReferenceBox::kContentBox,
        ETransformBox::kBorderBox => PaintTransformReferenceBox::kBorderBox,
        ETransformBox::kFillBox | ETransformBox::kStrokeBox | ETransformBox::kViewBox => {
            panic!("layout transform-box must be normalized to content-box or border-box")
        }
    }
}

// Source: paint_property_tree_builder.cc:1326-1410,1601-1714. These roles are
// created independently and in this exact order. A direct reason or active
// animation retains an identity slot even when the current style value is
// absent, matching NeedsIndividualTransform/NeedsTransform.
pub(crate) fn TransformPropertyRoles(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
) -> Vec<PaintPropertyRole> {
    if IsSvgLayoutChild(fragment.paint.SourceKind()) {
        return Vec::new();
    }
    let mut roles = Vec::new();
    for (role, has_style_value, has_active_animation) in [
        (
            PaintPropertyRole::Translate,
            !style.Translate().is_null(),
            style.HasCurrentTranslateAnimation(),
        ),
        (
            PaintPropertyRole::Rotate,
            !style.Rotate().is_null(),
            style.HasCurrentRotateAnimation(),
        ),
        (
            PaintPropertyRole::Scale,
            !style.Scale().is_null(),
            style.HasCurrentScaleAnimation(),
        ),
    ] {
        if has_style_value
            || has_active_animation
            || !CompositingReasonFinder::TransformReasons(fragment, role, false).IsEmpty()
        {
            roles.push(role);
        }
    }
    if HasOffsetTransform(fragment, style) {
        roles.push(PaintPropertyRole::Offset);
    }
    if style.HasTransformOperations()
        || style.HasCurrentTransformAnimation()
        || style.Preserves3D()
        || IsBackfaceHidden(style)
        || !CompositingReasonFinder::TransformReasons(fragment, PaintPropertyRole::Transform, false)
            .IsEmpty()
    {
        roles.push(PaintPropertyRole::Transform);
    }
    roles
}

// Source: paint_property_tree_builder.cc:609-702. Canvas draw-element,
// anchor-position scroll adjustment, resizer-only overflow controls,
// frozen embedded frames, local-subframe isolation and direct compositing
// reasons not represented by the typed boundary remain explicitly
// unsupported; no style/display proxy is substituted for them.
pub(crate) fn NeedsPaintOffsetTranslation(fragment: &FragmentPaintData, style: Option<&ComputedStyle>) -> bool {
    if !fragment.GetLayoutObject().is_some_and(LayoutObject::IsBoxModelObject) || IsSvgLayoutChild(fragment.paint.SourceKind()) {
        return false;
    }
    if fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView) {
        return true;
    }
    let Some(style) = style else {
        return false;
    };
    if NeedsIsolationNodes(fragment)
        || HasTransformPayload(fragment, style)
        || fragment.ViewHasScrollContainer()
        || fragment.GetLayoutObject().is_some_and(|object| {
            // NeedsStickyTranslation: the live sticky box's constraints, or
            // a non-zero StickyPositionOffset.
            object.HasStickyPaintConstraint() || {
                let sticky_offset = object.StickyPaintOffset();
                sticky_offset.x != 0.0 || sticky_offset.y != 0.0
            }
        })
        || crate::compositing_reason_finder::NeedsAnchorPositionScrollAdjustment(fragment)
        || fragment.ViewScrollbarsPaintAsOverlay().is_some()
        || fragment.paint.SourceKind() == NodeKind::kSvgRoot
        || (fragment.paint.PaintLayerClientId() != 0
            && (HasReferenceFilterOrReflection(style) || style.HasBackdropFilter()))
        || crate::compositing_reason_finder::IsFixedToView(fragment)
    {
        return true;
    }
    if HasSupportedDirectCompositingReasons(fragment) || IsBackfaceHidden(style) {
        return !fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutInline) || fragment.paint.PaintLayerIsSelfPainting();
    }
    false
}

// Source: cull_rect_updater.cc:129-140 and
// cc/paint/filter_operations.cc:90-159. Reference and reflection filters keep
// their moving-pixel classification even when their raster owner is
// explicitly unsupported; they must never fall back to a guessed finite
// outset.
fn HasFilterThatMovesPixels(filters: &[PaintFilterOperation]) -> bool {
    filters.iter().any(|filter| {
        matches!(
            filter.r#type,
            PaintFilterType::kBlur
                | PaintFilterType::kDropShadow
                | PaintFilterType::kReference
                | PaintFilterType::kBoxReflect
        )
    })
}

fn HasPerspective(matrix: &TransformMatrix) -> bool {
    matrix.values[3] != 0.0
        || matrix.values[7] != 0.0
        || matrix.values[11] != 0.0
        || matrix.values[15] != 1.0
}

fn IsScaleOrTranslation(matrix: &TransformMatrix) -> bool {
    let v = matrix.values;
    v[1] == 0.0
        && v[2] == 0.0
        && v[3] == 0.0
        && v[4] == 0.0
        && v[6] == 0.0
        && v[7] == 0.0
        && v[8] == 0.0
        && v[9] == 0.0
        && v[11] == 0.0
        && v[15] == 1.0
}

// Source: paint_property_tree_builder.cc:704-736.
pub(crate) fn CanPropagateSubpixelAccumulation(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
) -> (bool, bool) {
    if fragment.paint.PaintLayerClientId() == 0 {
        return (true, true);
    }
    let direct = CompositingReasonFinder::DirectReasonsForPaintProperties(fragment);
    if !direct
        .Intersection(foundation::CompositingReasonCombos::kPreventingSubpixelAccumulationReasons)
        .IsEmpty()
        || style.HasCurrentTransformAnimation()
        || style.HasCurrentScaleAnimation()
        || style.HasCurrentRotateAnimation()
    {
        return (false, false);
    }
    // Only an object with a transform-related property has a layer transform
    // (paint_property_tree_builder.cc:716-733 reads PaintLayer::Transform()).
    if !HasTransformPayload(fragment, style) {
        return (true, true);
    }
    let translate = TransformPayloadForRole(fragment, style, PaintPropertyRole::Translate);
    let rotate = TransformPayloadForRole(fragment, style, PaintPropertyRole::Rotate);
    let scale = TransformPayloadForRole(fragment, style, PaintPropertyRole::Scale);
    let transform = TransformPayloadForRole(fragment, style, PaintPropertyRole::Transform);
    let offset = OffsetTransform(fragment, style);
    let matrix = [
        translate.as_ref(),
        rotate.as_ref(),
        scale.as_ref(),
        offset.as_ref(),
        transform.as_ref(),
    ]
    .into_iter()
    .flatten()
    .fold(TransformMatrix::default(), |matrix, transform| {
        MultiplyTransforms(&matrix, &ResolvePaintTransform(transform, fragment.ViewSize()))
    });
    if !IsScaleOrTranslation(&matrix) {
        return (false, false);
    }
    (matrix.values[0] == 1.0, matrix.values[5] == 1.0)
}

// Source: paint_property_tree_builder.cc FragmentPaintPropertyTreeBuilder::
// UpdateForObjectLocation (4143-4168: UpdatePaintOffset 3957-4028,
// UpdateForPaintOffsetTranslation 738-803, the sticky reset), then the
// transform steps of UpdateForSelf (UpdateStickyTranslation, UpdateTranslate
// / Rotate / Scale / Offset / Transform, UpdateTransformForSVGChild). The
// paint offset accumulates LOCALLY: `parent_paint_offset` is the context the
// paint parent handed this object (its children's
// `context_.current.paint_offset`, ChildGeometryOrigin), to which
// UpdatePaintOffset adds the location; PaintOffsetTranslation takes the
// rounded part and leaves the subpixel accumulation (or nothing, when it
// cannot propagate), StickyTranslation takes the rounded total, and an SVG
// local transform resets it.
pub fn ResolveFragmentGeometry(
    fragment: &FragmentPaintData,
    // The fragment's offset in its paint-tree parent
    // (PaintFragmentCursor::ViewOffsetInContainer).
    link_offset: Offset,
    parent_paint_offset: Offset,
    inherited_directly_composited_subpixel_delta: Offset,
) -> FragmentGeometry {
    // UpdatePaintOffset: context_.current.paint_offset += PhysicalLocation().
    let mut geometry = FragmentGeometry {
        paint_offset: Offset {
            x: parent_paint_offset.x + link_offset.x,
            y: parent_paint_offset.y + link_offset.y,
        },
        applies_transform: false,
        applies_paint_offset_translation: false,
        directly_composited_container_paint_offset_subpixel_delta:
            inherited_directly_composited_subpixel_delta,
        sticky_pixel_snap_offset: Offset::default(),
        transforms: Vec::new(),
    };
    if !fragment.ViewEstablishesPaintState() {
        return geometry;
    }
    let style = SourceStyle(fragment);
    let position = match fragment.GetLayoutObject() {
        Some(object) if fragment.paint.HasSource() => object.StyleRef().GetPosition(),
        _ => EPosition::kStatic,
    };
    // NeedsStickyTranslation is driven by sticky constraints, not by the
    // current offset. At scroll origin the offset is commonly zero, but the
    // identity property node is still required for impl-side scrolling.
    // Read on the live source object (To<LayoutBoxModelObject>(object_)
    // StickyPositionOffset / StickyConstraints, LayoutTextCombine, the
    // LayoutSVG transforms), as PaintPropertyTreeBuilder does.
    let source_object = fragment.GetLayoutObject();
    let sticky_offset = if position == EPosition::kSticky {
        source_object.map_or(Offset::default(), LayoutObject::StickyPaintOffset)
    } else {
        Offset::default()
    };
    let has_sticky_translation = position == EPosition::kSticky
        && (source_object.is_some_and(LayoutObject::HasStickyPaintConstraint)
            || sticky_offset.x != 0.0
            || sticky_offset.y != 0.0);
    let has_paint_offset_translation = NeedsPaintOffsetTranslation(fragment, style);
    let text_combine = source_object.and_then(LayoutObject::PaintTextCombine);
    if !(has_paint_offset_translation
        || text_combine.is_some()
        || style.is_some_and(|style| {
            has_sticky_translation
                || source_object
                    .and_then(LayoutObject::PaintSvgLocalTransform)
                    .is_some()
                || !TransformPropertyRoles(fragment, style).is_empty()
                || source_object
                    .and_then(LayoutObject::PaintSvgShape)
                    .is_some_and(|shape| shape.local_transform.is_some())
        }))
    {
        return geometry;
    }
    geometry.applies_transform = true;
    if has_paint_offset_translation {
        // Source: paint_property_tree_builder.cc:738-803. Blink uses
        // ToRoundedVector2d on the LayoutUnit paint offset: this is CSS
        // layout-pixel rounding, independent of device scale. The residual
        // fractional component is the subpixel accumulation the transformed
        // content paints with; SVGRootPainter consumes it in its
        // ReplacedContentTransform.
        let translation = Offset {
            x: SnapToPixel(geometry.paint_offset.x, 1.0),
            y: SnapToPixel(geometry.paint_offset.y, 1.0),
        };
        geometry
            .transforms
            .push(TranslationTransform(translation.x, translation.y));
        if NeedsIsolationNodes(fragment) {
            // Don't propagate subpixel accumulation through paint isolation.
            geometry.paint_offset = Offset::default();
            geometry.directly_composited_container_paint_offset_subpixel_delta = Offset::default();
        } else {
            geometry.paint_offset.x -= translation.x;
            geometry.paint_offset.y -= translation.y;
            if let Some(style) = style {
                // Discard the subpixel accumulation in the direction that the
                // paint offset can't be transformed.
                let can_propagate = CanPropagateSubpixelAccumulation(fragment, style);
                if !can_propagate.0 {
                    geometry.paint_offset.x = 0.0;
                    geometry
                        .directly_composited_container_paint_offset_subpixel_delta
                        .x = 0.0;
                }
                if !can_propagate.1 {
                    geometry.paint_offset.y = 0.0;
                    geometry
                        .directly_composited_container_paint_offset_subpixel_delta
                        .y = 0.0;
                }
            }
        }
        geometry.applies_paint_offset_translation = true;
    }
    if has_sticky_translation {
        if !sticky_offset.x.is_finite() || !sticky_offset.y.is_finite() {
            panic!("sticky offset must be finite");
        }
        // Source: paint_property_tree_builder.cc:917-940, 4150-4157.
        // StickyTranslation owns the pixel-rounded total, while local
        // painting retains the remainder. Use Blink's floor(x + .5)
        // rounding, including its negative half-integral behavior.
        geometry.sticky_pixel_snap_offset = geometry.paint_offset;
        let total = Offset {
            x: geometry.paint_offset.x + sticky_offset.x,
            y: geometry.paint_offset.y + sticky_offset.y,
        };
        let rounded = Offset {
            x: SnapToPixel(total.x, 1.0),
            y: SnapToPixel(total.y, 1.0),
        };
        geometry
            .transforms
            .push(TranslationTransform(rounded.x, rounded.y));
        geometry.paint_offset = Offset {
            x: total.x - rounded.x,
            y: total.y - rounded.y,
        };
    }
    let svg_local_transform = source_object.and_then(LayoutObject::PaintSvgLocalTransform);
    if let Some(style) = style.filter(|_| svg_local_transform.is_none()) {
        // UpdateIndividualTransform / UpdateTransform: the matrix is resolved
        // around the transform origin at the LOCAL paint offset, in the
        // space of the node before it.
        let reference_rect = ResolveTransformReferenceRect(
            TransformReferenceBoxForStyle(style),
            fragment.ViewSize(),
            fragment.Borders(),
            fragment.Padding(),
        );
        let transform_origin = TransformOriginForStyle(style);
        for role in TransformPropertyRoles(fragment, style) {
            let payload = TransformPayloadForRole(fragment, style, role);
            geometry.transforms.push(payload.as_ref().map_or_else(
                TransformMatrix::default,
                |transform| {
                    ResolveLocalTransformAroundReferenceBox(
                        transform,
                        geometry.paint_offset,
                        reference_rect,
                        transform_origin.as_ref(),
                    )
                },
            ));
        }
    }
    if let Some(transform) = svg_local_transform {
        // UpdateTransformForSVGChild: SVG children paint in their local SVG
        // coordinates; the paint offset is baked into the transform.
        geometry.transforms.push(transform);
        geometry.paint_offset = Offset::default();
    }
    if let Some(local_transform) = source_object
        .and_then(LayoutObject::PaintSvgShape)
        .and_then(|shape| shape.local_transform)
    {
        geometry.transforms.push(local_transform);
    }
    if let Some(text_combine) = &text_combine {
        geometry
            .transforms
            .push(TextCombineTransform(text_combine, geometry.paint_offset));
    }
    geometry
}
// layout_text_combine.cc:189-212. Keep the anonymous wrapper's canvas
// transform as a real PrePaint transform; canonical record and raster replay
// already consume this typed matrix path.
pub(crate) fn TextCombineTransform(data: &TextCombinePaintData, paint_offset: Offset) -> TransformMatrix {
    let around = |matrix: TransformMatrix, pivot: Offset| {
        MultiplyTransforms(
            &TranslationTransform(pivot.x, pivot.y),
            &MultiplyTransforms(&matrix, &TranslationTransform(-pivot.x, -pivot.y)),
        )
    };
    let mut output = TransformMatrix::default();
    if data.synthetic_oblique {
        let mut skew = TransformMatrix::default();
        skew.values[1] = (-15.0_f64).to_radians().tan();
        let inline_offset = data
            .scale_x
            .map_or(0.0, |scale_x| data.inline_spacing / scale_x);
        output = MultiplyTransforms(
            &output,
            &around(
                skew,
                Offset {
                    x: paint_offset.x + inline_offset,
                    y: paint_offset.y + data.text_top_offset,
                },
            ),
        );
    }
    if let Some(scale_x) = data.scale_x {
        let mut scale = TransformMatrix::default();
        scale.values[0] = scale_x;
        output = MultiplyTransforms(&output, &around(scale, paint_offset));
    }
    output
}

/// The `context_.current.paint_offset` an object hands its children, LOCAL
/// to its contents transform: its own paint offset, reset by an SVG root
/// (UpdateReplacedContentTransform, paint_property_tree_builder.cc:3420-3426:
/// "SVG painters don't use paint offset. The paint offset is baked into the
/// transform node instead.") and moved by ScrollOrigin below a
/// ScrollTranslation (UpdateScrollAndScrollTranslation, 3556-3561). The
/// scroll offset itself never enters it: ScrollTranslation alone moves the
/// scroll contents.
pub fn ChildGeometryOrigin(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    scroll_origin: Option<Offset>,
) -> Offset {
    let mut child = if fragment.paint.HasSource()
        && fragment.paint.SourceKind() == NodeKind::kSvgRoot
    {
        Offset::default()
    } else {
        paint_offset
    };
    if let Some(origin) = scroll_origin {
        child.x += origin.x;
        child.y += origin.y;
    }
    child
}

/// The paint offset the child's UpdatePaintOffset starts from, given the
/// context `child_paint_offset` its paint parent hands it. SVG shapes,
/// groups and nested viewports are positioned by their SVG local transforms
/// only: their paint offset stays zero (LayoutSVGModelObject is no LayoutBox,
/// so UpdatePaintOffset adds no location, and an SVG root's children start
/// at the zero ChildGeometryOrigin), whatever offset the fragment boundary
/// reports for them.
pub fn ResolveChildGeometryOrigin(
    child: &FragmentPaintData,
    // The child's offset in this parent (PaintFragmentCursor::ViewOffsetInContainer).
    child_link_offset: Offset,
    child_paint_offset: Offset,
) -> Offset {
    if child.paint.HasSource()
        && matches!(
            child.paint.SourceKind(),
            NodeKind::kSvgShape
                | NodeKind::kSvgImage
                | NodeKind::kSvgGroup
                | NodeKind::kSvgViewportContainer
        )
    {
        // ResolveFragmentGeometry adds the link offset back: zero.
        Offset {
            x: -child_link_offset.x,
            y: -child_link_offset.y,
        }
    } else {
        child_paint_offset
    }
}

pub fn SnapToPixel(value: f64, scale: f64) -> f64 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (value * scale + 0.5).floor() / scale
}

/// ToPixelSnappedRect of a local rect, at the device `scale`.
pub fn PixelSnappedRect(rect: &PaintRect, scale: f64) -> PaintRect {
    let left = SnapToPixel(rect.x, scale);
    let top = SnapToPixel(rect.y, scale);
    let right = SnapToPixel(rect.x + rect.width, scale);
    let bottom = SnapToPixel(rect.y + rect.height, scale);
    PaintRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// MaskClip's FloatRoundedRect(ToEnclosingRect(combined_clip))
/// (paint_property_tree_builder.cc UpdateEffect).
fn EnclosingMaskClipRect(rect: PaintRect) -> PaintRect {
    rect.enclosing()
}

fn Union(a: PaintRect, b: &PaintRect) -> PaintRect {
    let left = a.x.min(b.x);
    let top = a.y.min(b.y);
    let right = (a.x + a.width).max(b.x + b.width);
    let bottom = (a.y + a.height).max(b.y + b.height);
    PaintRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

fn ResolveReflectionOffset(filter: &PaintFilterOperation, basis: f64) -> f64 {
    filter
        .reflection_offset_calculation
        .as_ref()
        .map(|calculation| {
            calculation.Evaluate(basis as f32, &foundation::EvaluationInput::default()) as f64
        })
        .unwrap_or_else(|| {
            filter.reflection_offset + basis * filter.reflection_offset_percentage / 100.0
        })
}

// Source: paint_property_tree_builder.cc:2894-2926.
fn ReplacedElementAlwaysClipsToContentBox(node: &FragmentPaintData) -> bool {
    node.ViewReplacedContent()
        .is_some_and(|replaced| !replaced.respects_css_overflow)
}

fn NeedsOverflowClipForReplacedContents(node: &FragmentPaintData) -> bool {
    let Some(replaced) = node.ViewReplacedContent() else {
        return false;
    };
    if replaced.is_svg_root {
        return replaced.clips_to_content_box;
    }
    // paint_property_tree_builder.cc NeedsOverflowClipForReplacedContents:
    // `replaced.StyleRef().HasBorderRadius()`.
    if node.Style().is_some_and(ComputedStyle::HasBorderRadius) {
        return true;
    }
    if replaced.is_image && !replaced.is_media {
        return false;
    }
    if replaced.is_layout_embedded_content && !replaced.is_embedded_object {
        return false;
    }
    true
}

// Source: paint_property_tree_builder.cc:2928-2952. The property builder
// checks LocalFrame::ClipsContent separately to keep scroll node geometry.
fn NeedsOverflowClip(node: &FragmentPaintData) -> bool {
    if !node.paint.HasSource() || !node.ViewEstablishesPaintState() {
        return false;
    }
    if let Some(replaced) = node.ViewReplacedContent() {
        if ReplacedElementAlwaysClipsToContentBox(node) || replaced.clips_to_content_box {
            return NeedsOverflowClipForReplacedContents(node);
        }
    }
    if node.paint.SourceKind() == NodeKind::kSvgViewportContainer {
        return node
            .GetLayoutObject()
            .and_then(LayoutObject::PaintSvgViewport)
            .is_some_and(|v| v.clip.is_some());
    }
    if !node.GetLayoutObject().is_some_and(LayoutObject::IsBox) {
        return false;
    }
    if node.GetLayoutObject().is_some_and(LayoutObject::IsOverscrollContainer) {
        return true;
    }
    node.GetLayoutObject().is_some_and(LayoutObject::ShouldClipOverflowAlongEitherAxis)
}

// Source: paint_property_tree_builder.cc:3015-3034. Border-shape has no
// boundary representation yet and is handled as unsupported rather than
// being inferred from border-radius geometry.
fn NeedsInnerBorderRadiusClip(node: &FragmentPaintData) -> bool {
    if node.ViewReplacedContent().is_some() && ReplacedElementAlwaysClipsToContentBox(node) {
        return false;
    }
    node.Style().is_some_and(ComputedStyle::HasBorderRadius)
        && node.GetLayoutObject().is_some_and(LayoutObject::IsBox)
        && NeedsOverflowClip(node)
        && node.GetLayoutObject().is_some_and(LayoutObject::ShouldClipOverflowAlongBothAxis)
}

fn ClipsOverflow(node: &FragmentPaintData) -> bool {
    NeedsOverflowClip(node)
}

fn ValidateFilters(filters: &[PaintFilterOperation]) {
    for filter in filters {
        if !filter.amount.is_finite()
            || !filter.offset.x.is_finite()
            || !filter.offset.y.is_finite()
            || !filter.blur_radius.is_finite()
            || filter.blur_radius < 0.0
            || !filter.color_matrix.iter().all(|value| value.is_finite())
        {
            panic!("filter geometry must be finite and nonnegative");
        }
        match filter.r#type {
            PaintFilterType::kBlur
            | PaintFilterType::kBrightness
            | PaintFilterType::kContrast
            | PaintFilterType::kSaturate => {
                if filter.amount < 0.0 {
                    panic!("filter amount must be nonnegative");
                }
            }
            PaintFilterType::kGrayscale
            | PaintFilterType::kInvert
            | PaintFilterType::kOpacity
            | PaintFilterType::kSepia => {
                if filter.amount < 0.0 || filter.amount > 1.0 {
                    panic!("filter amount must be in [0, 1]");
                }
            }
            PaintFilterType::kReference
            | PaintFilterType::kHueRotate
            | PaintFilterType::kLuminanceToAlpha
            | PaintFilterType::kColorMatrix
            | PaintFilterType::kConvolveMatrix
            | PaintFilterType::kComponentTransfer
            | PaintFilterType::kTurbulence
            | PaintFilterType::kDropShadow
            | PaintFilterType::kBoxReflect => {}
        }
    }
}
fn ResolveFilterImages(
    node: &PaintTreeNode<'_>,
    filters: &[PaintFilterOperation],
) -> Vec<PaintFilterOperation> {
    let fragment = node
        .fragment
        .as_deref()
        .expect("filter paint tree node has a fragment");
    let mut output = filters.to_vec();
    for filter in &mut output {
        if filter.r#type == PaintFilterType::kBoxReflect {
            // BoxReflectionUtils builds a fragment-local matrix from the
            // pixel-snapped stitched size. The first-fragment paint offset
            // affects rounding of the size, but is not part of the matrix.
            let reference = NinePieceImageGeometry::ReflectionReferenceRect(node);
            // The LOCAL paint offset (FragmentData::PaintOffset), whose
            // fraction the snapped size rounds with.
            let paint_offset = node.ExactLocalPaintOffset();
            let stitched_origin =
                fragment
                    .ViewStitchedDecoration()
                    .as_ref()
                    .map_or(paint_offset, |stitched| Offset {
                        x: paint_offset.x + stitched.fragment_origin.x
                            - stitched.fragment_offset.x,
                        y: paint_offset.y + stitched.fragment_origin.y
                            - stitched.fragment_offset.y,
                    });
            // PhysicalRect::PixelSnappedSize rounds LayoutUnit coordinates;
            // device scale belongs to the later compositor transform.
            let snap_size = |size: f64, origin: f64| {
                let result = (origin.fract() + size).round() - origin.fract().round();
                if result == 0.0 && size.abs() > 4.0 / 64.0 {
                    size.signum()
                } else {
                    result
                }
            };
            let snapped_width = snap_size(reference.width, stitched_origin.x);
            let snapped_height = snap_size(reference.height, stitched_origin.y);
            let (basis, edge) = match filter.reflection_direction {
                PaintReflectionDirection::kAbove => (snapped_height, 0.0),
                PaintReflectionDirection::kBelow => (snapped_height, 2.0 * snapped_height),
                PaintReflectionDirection::kLeft => (snapped_width, 0.0),
                PaintReflectionDirection::kRight => (snapped_width, 2.0 * snapped_width),
            };
            let gap = ResolveReflectionOffset(filter, basis);
            filter.reflection_offset = match filter.reflection_direction {
                PaintReflectionDirection::kAbove | PaintReflectionDirection::kLeft => edge - gap,
                PaintReflectionDirection::kBelow | PaintReflectionDirection::kRight => edge + gap,
            };
            filter.reflection_offset_percentage = 0.0;
            filter.reflection_offset_calculation = None;
            if let Some(image) = filter.reflection_mask_image.take() {
                filter.reflection_mask_layers =
                    NinePieceImageGeometry::ResolveReflectionMask(node, &image);
            }
            continue;
        }
        let Some(graph) = filter.reference_graph.as_mut() else {
            continue;
        };
        let graph = Arc::make_mut(graph);
        for primitive in &mut graph.primitives {
            let SvgFilterPrimitiveKind::kImage {
                resource_id,
                width,
                height,
                orientation,
                pixels,
                ..
            } = &mut primitive.kind
            else {
                continue;
            };
            let Some(id) = *resource_id else { continue };
            let Some(resources) = node.DocumentResources() else {
                graph
                    .unsupported
                    .get_or_insert("feImage bitmap has no PaintResources".into());
                continue;
            };
            let Some(image) = resources.images.iter().find(|image| image.id == id) else {
                graph
                    .unsupported
                    .get_or_insert("feImage bitmap resource is missing".into());
                continue;
            };
            if let Ok(bitmap) = image.AcquireBitmapPixels() {
                *width = image.width;
                *height = image.height;
                *orientation = image.orientation;
                *pixels = bitmap
            } else {
                graph.unsupported.get_or_insert(
                    "feImage document image recording is not raster-resolved".into(),
                );
            }
        }
    }
    // Keep masked reflection explicit. Raster consumes the resolved private
    // record layers; a pending mask stays an empty/transparent reflected
    // branch and can never become the visually much stronger unmasked form.
    output
}

fn ResolveClipLength(value: ClipPathLength, reference: f64, pixel_scale: f64) -> f64 {
    let resolved = value.pixels * pixel_scale + value.percentage * reference / 100.0;
    if !resolved.is_finite() {
        panic!("clip-path geometry must be finite");
    }
    resolved
}

fn ResolveShapeRadius(
    radius: ClipPathShapeRadius,
    center: Offset,
    reference_box: Size,
    axis: Option<bool>,
    pixel_scale: f64,
) -> f64 {
    use ClipPathRadiusKind::*;
    let dx0 = center.x;
    let dx1 = reference_box.width - center.x;
    let dy0 = center.y;
    let dy1 = reference_box.height - center.y;
    let closest_corner = dx0.min(dx1).hypot(dy0.min(dy1));
    let farthest_corner = dx0.max(dx1).hypot(dy0.max(dy1));
    let result = match radius.kind {
        kValue => ResolveClipLength(
            radius.value,
            match axis {
                Some(true) => reference_box.width,
                Some(false) => reference_box.height,
                None => reference_box.width.hypot(reference_box.height) / 2.0_f64.sqrt(),
            },
            pixel_scale,
        ),
        kClosestCorner => closest_corner,
        kFarthestCorner => farthest_corner,
        kClosestSide => match axis {
            Some(true) => center.x.abs().min((reference_box.width - center.x).abs()),
            Some(false) => center.y.abs().min((reference_box.height - center.y).abs()),
            None => center
                .x
                .abs()
                .min((reference_box.width - center.x).abs())
                .min(center.y.abs())
                .min((reference_box.height - center.y).abs()),
        },
        kFarthestSide => match axis {
            Some(true) => center.x.max((reference_box.width - center.x).abs()),
            Some(false) => center.y.max((reference_box.height - center.y).abs()),
            None => center
                .x
                .max((reference_box.width - center.x).abs())
                .max(center.y)
                .max((reference_box.height - center.y).abs()),
        },
    };
    result.max(0.0)
}

fn EllipsePath(
    origin: Offset,
    center: Offset,
    radius_x: f64,
    radius_y: f64,
) -> (PaintRect, Vec<PaintPathCommand>) {
    let rect = PaintRect {
        x: origin.x + center.x - radius_x,
        y: origin.y + center.y - radius_y,
        width: radius_x * 2.0,
        height: radius_y * 2.0,
    };
    let radii = PaintCornerRadii {
        top_left: paint_input_types::paint_input::PaintCornerRadius {
            x: radius_x,
            y: radius_y,
        },
        top_right: paint_input_types::paint_input::PaintCornerRadius {
            x: radius_x,
            y: radius_y,
        },
        bottom_right: paint_input_types::paint_input::PaintCornerRadius {
            x: radius_x,
            y: radius_y,
        },
        bottom_left: paint_input_types::paint_input::PaintCornerRadius {
            x: radius_x,
            y: radius_y,
        },
    };
    let path = ConicRoundedRectPath(&rect, &radii);
    (rect, path)
}

fn RoundedPolygonPath(points: &[Offset], requested_radius: f64) -> Vec<PaintPathCommand> {
    const MIN_ROUNDING_THRESHOLD: f64 = 0.5;
    let mut output = Vec::new();
    if points.is_empty() {
        return output;
    }
    fn line_to(output: &mut Vec<PaintPathCommand>, point: Offset) {
        output.push(PaintPathCommand {
            verb: PaintPathVerb::kLineTo,
            point,
            ..PaintPathCommand::default()
        });
    }
    if requested_radius <= MIN_ROUNDING_THRESHOLD || points.len() < 3 {
        output.push(PaintPathCommand {
            point: points[0],
            ..PaintPathCommand::default()
        });
        for &point in &points[1..] {
            line_to(&mut output, point);
        }
        output.push(PaintPathCommand {
            verb: PaintPathVerb::kClose,
            ..PaintPathCommand::default()
        });
        return output;
    }
    #[derive(Clone, Copy)]
    struct Edge {
        unit: Offset,
        length: f64,
        valid: bool,
    }
    let edge = |from: Offset, to: Offset| {
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let length = dx.hypot(dy);
        Edge {
            unit: if length > MIN_ROUNDING_THRESHOLD {
                Offset {
                    x: dx / length,
                    y: dy / length,
                }
            } else {
                Offset::default()
            },
            length,
            valid: length > MIN_ROUNDING_THRESHOLD,
        }
    };
    output.push(PaintPathCommand {
        point: Offset {
            x: 0.5 * (points[points.len() - 1].x + points[0].x),
            y: 0.5 * (points[points.len() - 1].y + points[0].y),
        },
        ..PaintPathCommand::default()
    });
    let mut incoming = edge(points[points.len() - 1], points[0]);
    for index in 0..points.len() {
        let current = points[index];
        let next = points[(index + 1) % points.len()];
        let outgoing = edge(current, next);
        let cos_interior = (-(incoming.unit.x * outgoing.unit.x
            + incoming.unit.y * outgoing.unit.y))
            .clamp(-1.0, 1.0);
        let interior = cos_interior.acos();
        let tan_half = (interior * 0.5).tan();
        let radius = if !incoming.valid
            || !outgoing.valid
            || interior <= f64::EPSILON
            || (interior - std::f64::consts::PI).abs() <= f64::EPSILON
            || !tan_half.is_finite()
            || tan_half <= f64::EPSILON
        {
            0.0
        } else {
            requested_radius
                .min(tan_half * incoming.length * 0.5)
                .min(tan_half * outgoing.length * 0.5)
        };
        if radius > f64::EPSILON {
            let tangent_distance = radius / tan_half;
            line_to(
                &mut output,
                Offset {
                    x: current.x - incoming.unit.x * tangent_distance,
                    y: current.y - incoming.unit.y * tangent_distance,
                },
            );
            output.push(PaintPathCommand {
                verb: PaintPathVerb::kConicTo,
                control1: current,
                point: Offset {
                    x: current.x + outgoing.unit.x * tangent_distance,
                    y: current.y + outgoing.unit.y * tangent_distance,
                },
                conic_weight: (interior * 0.5).sin(),
                ..PaintPathCommand::default()
            });
        } else {
            line_to(&mut output, current);
        }
        incoming = outgoing;
    }
    output.push(PaintPathCommand {
        verb: PaintPathVerb::kClose,
        ..PaintPathCommand::default()
    });
    output
}

// cpp: core/style/basic_shapes.cc:136-320; style_path.cc:53-64.
// Source: clip_path_clipper.cc:478-488; style_shape.cc:151-177.
fn ResolveComputedShapeClipPath(
    source: &ComputedStyle,
    reference: PaintRect,
    svg_effect_child: bool,
    output: &mut Vec<PaintPathCommand>,
) -> Result<(PaintRect, bool), &'static str> {
    use layout_style::style::{
        basic_shapes::ShapeType,
        clip_path_operation::{ClipPathOperation, OperationType},
        shape_clip_path_operation::ShapeClipPathOperation,
        style_shape::StyleShape,
    };
    let operation = source
        .ClipPath()
        .and_then(|raw| unsafe { raw.as_ref() })
        .filter(|operation| operation.GetType() == OperationType::kShape)
        .ok_or("compiled clip-path requires its shape operation")?;
    let operation =
        unsafe { &*(operation as *const dyn ClipPathOperation as *const ShapeClipPathOperation) };
    let shape = operation.GetBasicShape();
    if shape.GetType() != ShapeType::kStyleShapeType {
        return Err("compiled shape clip-path has an invalid style owner");
    }
    let shape = unsafe {
        &*(shape as *const dyn layout_style::style::basic_shapes::BasicShape as *const StyleShape)
    };
    let zoom = source.EffectiveZoom().max(f32::MIN_POSITIVE);
    let reference_scale = if svg_effect_child { zoom } else { 1. };
    let rect = gfx::RectF::new(
        gfx::PointF::new(
            reference.x as f32 * reference_scale,
            reference.y as f32 * reference_scale,
        ),
        gfx::SizeF::new(
            reference.width as f32 * reference_scale,
            reference.height as f32 * reference_scale,
        ),
    );
    let mut sink = paint_shape::basic_shape_commands::BasicShapeCommands::default();
    paint_shape::style_shape_path::BuildStyleShapePath(
        shape,
        rect,
        if svg_effect_child { 1. / zoom } else { 1. },
        &mut sink,
    );
    let even_odd = sink.even_odd;
    let resolved = sink.Finish();
    let commands = paint_shape::basic_shape_commands::IntoPaintCommands(&resolved);
    let bounds = resolved.Bounds();
    let bounds = PaintRect {
        x: f64::from(bounds.x()),
        y: f64::from(bounds.y()),
        width: f64::from(bounds.width()),
        height: f64::from(bounds.height()),
    };
    output.extend(commands);
    Ok((bounds, even_odd))
}

fn ResolveClipPath(
    input: &ClipPathPaint,
    origin: Offset,
    reference_box: Size,
    pixel_scale: f64,
    output: &mut Vec<PaintPathCommand>,
) -> PaintRect {
    if let Some(inset) = input.inset {
        let length = ResolveClipLength;
        let top = length(inset.top, reference_box.height, pixel_scale);
        let right = length(inset.right, reference_box.width, pixel_scale);
        let bottom = length(inset.bottom, reference_box.height, pixel_scale);
        let left = length(inset.left, reference_box.width, pixel_scale);
        let rect = PaintRect {
            x: origin.x + left,
            y: origin.y + top,
            width: (reference_box.width - left - right).max(0.0),
            height: (reference_box.height - top - bottom).max(0.0),
        };
        let radius = |value: paint_input_types::paint_input::ClipPathRadius| {
            paint_input_types::paint_input::PaintCornerRadius {
                x: length(value.x, reference_box.width, pixel_scale).max(0.0),
                y: length(value.y, reference_box.height, pixel_scale).max(0.0),
            }
        };
        let mut radii = PaintCornerRadii {
            top_left: radius(inset.top_left_radius),
            top_right: radius(inset.top_right_radius),
            bottom_right: radius(inset.bottom_right_radius),
            bottom_left: radius(inset.bottom_left_radius),
        };
        // FloatRoundedRect::ConstrainRadii: use one common scale so adjacent
        // corner radii never exceed the inset rectangle's corresponding side.
        let mut scale = 1.0_f64;
        for (available, sum) in [
            (rect.width, radii.top_left.x + radii.top_right.x),
            (rect.width, radii.bottom_left.x + radii.bottom_right.x),
            (rect.height, radii.top_left.y + radii.bottom_left.y),
            (rect.height, radii.top_right.y + radii.bottom_right.y),
        ] {
            if sum > 0.0 {
                scale = scale.min(available / sum);
            }
        }
        if scale < 1.0 {
            for corner in [
                &mut radii.top_left,
                &mut radii.top_right,
                &mut radii.bottom_right,
                &mut radii.bottom_left,
            ] {
                corner.x *= scale;
                corner.y *= scale;
            }
        }
        output.extend(ConicRoundedRectPath(&rect, &radii));
        return rect;
    }
    if let Some(circle) = input.circle {
        let center = Offset {
            x: ResolveClipLength(circle.center_x, reference_box.width, pixel_scale),
            y: ResolveClipLength(circle.center_y, reference_box.height, pixel_scale),
        };
        let radius = ResolveShapeRadius(circle.radius, center, reference_box, None, pixel_scale);
        let (rect, path) = EllipsePath(origin, center, radius, radius);
        output.extend(path);
        return rect;
    }
    if let Some(ellipse) = input.ellipse {
        let center = Offset {
            x: ResolveClipLength(ellipse.center_x, reference_box.width, pixel_scale),
            y: ResolveClipLength(ellipse.center_y, reference_box.height, pixel_scale),
        };
        let radius_x = ResolveShapeRadius(
            ellipse.radius_x,
            center,
            reference_box,
            Some(true),
            pixel_scale,
        );
        let radius_y = ResolveShapeRadius(
            ellipse.radius_y,
            center,
            reference_box,
            Some(false),
            pixel_scale,
        );
        let (rect, path) = EllipsePath(origin, center, radius_x, radius_y);
        output.extend(path);
        return rect;
    }
    if input.polygon_rounding_radius.is_some() && input.commands.is_empty() {
        return PaintRect {
            x: origin.x,
            y: origin.y,
            width: 0.0,
            height: 0.0,
        };
    }
    if input.commands.is_empty() || input.commands[0].verb != PaintPathVerb::kMoveTo {
        panic!("clip path must start with move-to");
    }
    let mut left = f64::INFINITY;
    let mut top = f64::INFINITY;
    let mut right = f64::NEG_INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    fn resolve(
        mut point: Offset,
        origin: Offset,
        left: &mut f64,
        top: &mut f64,
        right: &mut f64,
        bottom: &mut f64,
    ) -> Offset {
        if !point.x.is_finite() || !point.y.is_finite() {
            panic!("clip path coordinates must be finite");
        }
        point.x += origin.x;
        point.y += origin.y;
        *left = (*left).min(point.x);
        *top = (*top).min(point.y);
        *right = (*right).max(point.x);
        *bottom = (*bottom).max(point.y);
        point
    }
    output.reserve(input.commands.len());
    let mut has_geometry = false;
    if !input.percentage_commands.is_empty()
        && input.percentage_commands.len() != input.commands.len()
    {
        panic!("clip path percentage geometry is invalid");
    }
    for (index, source) in input.commands.iter().enumerate() {
        let mut command = *source;
        let percentage = if input.percentage_commands.is_empty() {
            PaintPathCommand {
                verb: command.verb,
                ..Default::default()
            }
        } else {
            input.percentage_commands[index]
        };
        let with_percentage = |pixels: Offset, fractions: Offset| Offset {
            x: pixels.x * input.path_zoom * pixel_scale + fractions.x * reference_box.width,
            y: pixels.y * input.path_zoom * pixel_scale + fractions.y * reference_box.height,
        };
        match command.verb {
            PaintPathVerb::kMoveTo | PaintPathVerb::kLineTo => {
                command.point = resolve(
                    with_percentage(command.point, percentage.point),
                    origin,
                    &mut left,
                    &mut top,
                    &mut right,
                    &mut bottom,
                );
                has_geometry |= command.verb == PaintPathVerb::kLineTo;
            }
            PaintPathVerb::kQuadraticTo | PaintPathVerb::kConicTo => {
                command.control1 = resolve(
                    with_percentage(command.control1, percentage.control1),
                    origin,
                    &mut left,
                    &mut top,
                    &mut right,
                    &mut bottom,
                );
                command.point = resolve(
                    with_percentage(command.point, percentage.point),
                    origin,
                    &mut left,
                    &mut top,
                    &mut right,
                    &mut bottom,
                );
                has_geometry = true;
            }
            PaintPathVerb::kCubicTo => {
                command.control1 = resolve(
                    with_percentage(command.control1, percentage.control1),
                    origin,
                    &mut left,
                    &mut top,
                    &mut right,
                    &mut bottom,
                );
                command.control2 = resolve(
                    with_percentage(command.control2, percentage.control2),
                    origin,
                    &mut left,
                    &mut top,
                    &mut right,
                    &mut bottom,
                );
                command.point = resolve(
                    with_percentage(command.point, percentage.point),
                    origin,
                    &mut left,
                    &mut top,
                    &mut right,
                    &mut bottom,
                );
                has_geometry = true;
            }
            PaintPathVerb::kClose => {
                has_geometry = true;
            }
        }
        output.push(command);
    }
    if !has_geometry || !left.is_finite() || !top.is_finite() {
        panic!("clip path has no drawable geometry");
    }
    let bounds = PaintRect {
        x: left,
        y: top,
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
    };
    if let Some(radius) = input.polygon_rounding_radius {
        let points: Vec<_> = output
            .iter()
            .filter(|command| command.verb != PaintPathVerb::kClose)
            .map(|command| command.point)
            .collect();
        output.clear();
        output.extend(RoundedPolygonPath(
            &points,
            ResolveClipLength(radius, 0.0, pixel_scale),
        ));
    }
    bounds
}

fn TransformClipPoint(
    point: Offset,
    transform: paint_input_types::paint_input::SvgClipTransform,
) -> Offset {
    let [a, b, c, d, e, f] = transform.values;
    Offset {
        x: a * point.x + c * point.y + e,
        y: b * point.x + d * point.y + f,
    }
}
fn MultiplyClipTransform(
    a: paint_input_types::paint_input::SvgClipTransform,
    b: paint_input_types::paint_input::SvgClipTransform,
) -> paint_input_types::paint_input::SvgClipTransform {
    let [a0, a1, a2, a3, a4, a5] = a.values;
    let [b0, b1, b2, b3, b4, b5] = b.values;
    paint_input_types::paint_input::SvgClipTransform {
        values: [
            a0 * b0 + a2 * b1,
            a1 * b0 + a3 * b1,
            a0 * b2 + a2 * b3,
            a1 * b2 + a3 * b3,
            a0 * b4 + a2 * b5 + a4,
            a1 * b4 + a3 * b5 + a5,
        ],
        percentages: [
            a0 * b.percentages[0] + a2 * b.percentages[2] + a.percentages[0],
            a0 * b.percentages[1] + a2 * b.percentages[3] + a.percentages[1],
            a1 * b.percentages[0] + a3 * b.percentages[2] + a.percentages[2],
            a1 * b.percentages[1] + a3 * b.percentages[3] + a.percentages[3],
        ],
    }
}
fn ResolveClipTransformPercentages(
    mut transform: paint_input_types::paint_input::SvgClipTransform,
    width: f64,
    height: f64,
) -> paint_input_types::paint_input::SvgClipTransform {
    transform.values[4] += transform.percentages[0] * width + transform.percentages[1] * height;
    transform.values[5] += transform.percentages[2] * width + transform.percentages[3] * height;
    transform.percentages = [0.0; 4];
    transform
}
fn ResolveSvgClipGeometry(
    geometry: &paint_input_types::paint_input::SvgClipGeometry,
    width: f64,
    height: f64,
) -> Vec<PaintPathCommand> {
    use paint_input_types::paint_input::{SvgClipGeometry as G, SvgClipLength};
    let x = |v: SvgClipLength| v.value + v.percentage * width;
    let y = |v: SvgClipLength| v.value + v.percentage * height;
    let diagonal = ((width * width + height * height) * 0.5).sqrt();
    let r = |v: SvgClipLength| v.value + v.percentage * diagonal;
    let ellipse_path = |cx: f64, cy: f64, rx: f64, ry: f64| {
        if rx <= 0.0 || ry <= 0.0 {
            return Vec::new();
        }
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let mut out = vec![PaintPathCommand {
            verb: PaintPathVerb::kMoveTo,
            point: Offset { x: cx + rx, y: cy },
            ..Default::default()
        }];
        for (control1, point) in [
            (
                Offset {
                    x: cx + rx,
                    y: cy + ry,
                },
                Offset { x: cx, y: cy + ry },
            ),
            (
                Offset {
                    x: cx - rx,
                    y: cy + ry,
                },
                Offset { x: cx - rx, y: cy },
            ),
            (
                Offset {
                    x: cx - rx,
                    y: cy - ry,
                },
                Offset { x: cx, y: cy - ry },
            ),
            (
                Offset {
                    x: cx + rx,
                    y: cy - ry,
                },
                Offset { x: cx + rx, y: cy },
            ),
        ] {
            out.push(PaintPathCommand {
                verb: PaintPathVerb::kConicTo,
                control1,
                point,
                conic_weight: w,
                ..Default::default()
            });
        }
        out.push(PaintPathCommand {
            verb: PaintPathVerb::kClose,
            ..Default::default()
        });
        out
    };
    let poly = |points: Vec<Offset>, close: bool| {
        let mut out = Vec::new();
        if let Some(first) = points.first() {
            out.push(PaintPathCommand {
                verb: PaintPathVerb::kMoveTo,
                point: *first,
                ..Default::default()
            });
            out.extend(points.iter().skip(1).map(|point| PaintPathCommand {
                verb: PaintPathVerb::kLineTo,
                point: *point,
                ..Default::default()
            }));
            if close {
                out.push(PaintPathCommand {
                    verb: PaintPathVerb::kClose,
                    ..Default::default()
                });
            }
        }
        out
    };
    match geometry {
        G::kCircle { cx, cy, r: radius } => ellipse_path(x(*cx), y(*cy), r(*radius), r(*radius)),
        G::kEllipse { cx, cy, rx, ry } => ellipse_path(x(*cx), y(*cy), x(*rx), y(*ry)),
        G::kRect {
            x: left,
            y: top,
            width: w,
            height: h,
            rx,
            ry,
        } => {
            let rect = PaintRect {
                x: x(*left),
                y: y(*top),
                width: x(*w).max(0.0),
                height: y(*h).max(0.0),
            };
            let mut radius_x = rx
                .map(x)
                .or_else(|| ry.map(y))
                .unwrap_or(0.0)
                .max(0.0)
                .min(rect.width * 0.5);
            let mut radius_y = ry
                .map(y)
                .or_else(|| rx.map(x))
                .unwrap_or(0.0)
                .max(0.0)
                .min(rect.height * 0.5);
            if radius_x == 0.0 || radius_y == 0.0 {
                radius_x = 0.0;
                radius_y = 0.0;
            }
            let radius = PaintCornerRadius {
                x: radius_x,
                y: radius_y,
            };
            ConicRoundedRectPath(
                &rect,
                &PaintCornerRadii {
                    top_left: radius,
                    top_right: radius,
                    bottom_right: radius,
                    bottom_left: radius,
                },
            )
        }
        G::kPolygon { points, close } => poly(
            points
                .iter()
                .map(|(px, py)| Offset {
                    x: x(*px),
                    y: y(*py),
                })
                .collect(),
            *close,
        ),
        G::kLine { x1, y1, x2, y2 } => poly(
            vec![
                Offset {
                    x: x(*x1),
                    y: y(*y1),
                },
                Offset {
                    x: x(*x2),
                    y: y(*y2),
                },
            ],
            false,
        ),
    }
}
fn ResolveSvgClipViewport(
    viewport: paint_input_types::paint_input::SvgClipViewport,
    reference_width: f64,
    reference_height: f64,
) -> paint_input_types::paint_input::SvgClipTransform {
    use paint_input_types::paint_input::{SvgClipPreserveAspectRatio as P, SvgClipTransform};
    let resolve = |length: paint_input_types::paint_input::SvgClipLength, basis| {
        length.value + length.percentage * basis
    };
    let width = resolve(viewport.width, reference_width).max(0.0);
    let height = resolve(viewport.height, reference_height).max(0.0);
    let [x, y, view_width, view_height] = viewport.view_box;
    if width == 0.0 || height == 0.0 || view_width <= 0.0 || view_height <= 0.0 {
        return SvgClipTransform {
            values: [0.0; 6],
            percentages: [0.0; 4],
        };
    }
    let sx = width / view_width;
    let sy = height / view_height;
    let (sx, sy, tx, ty) = match viewport.preserve {
        P::kNone => (sx, sy, -x * sx, -y * sy),
        P::kMeet { align_x, align_y } | P::kSlice { align_x, align_y } => {
            let scale = if matches!(viewport.preserve, P::kSlice { .. }) {
                sx.max(sy)
            } else {
                sx.min(sy)
            };
            (
                scale,
                scale,
                (width - view_width * scale) * align_x - x * scale,
                (height - view_height * scale) * align_y - y * scale,
            )
        }
    };
    SvgClipTransform {
        values: [sx, 0.0, 0.0, sy, tx, ty],
        percentages: [0.0; 4],
    }
}

pub fn ResolveSvgClipText(
    text: &paint_input_types::paint_input::SvgClipText,
    resources: Option<&PaintResources>,
    geometry_size: (f64, f64),
    cursor: &mut Offset,
) -> Result<Vec<Vec<PaintPathCommand>>, String> {
    use font_engine::embedder::{ClipTextRequest, OutlineVerb, TextDirection};
    use paint_input_types::paint_input::SvgClipTextAnchor;
    let Some(resources) = resources else { return Ok(Vec::new()) };
    let Some(outlines) = resources.font_outlines.as_deref() else {
        // Disabled vector text contributes no path to the clip or pattern.
        return Ok(Vec::new());
    };
    let glyphs = outlines.Shape(
        &ClipTextRequest {
            text: &text.text,
            families: &text.font_families,
            size: text.font_size,
            weight: text.font_weight,
            italic: text.italic,
            direction: if text.rtl {
                TextDirection::kRtl
            } else {
                TextDirection::kLtr
            },
            language: &text.language,
        },
        &resources.fonts,
    )?;
    // svg_text_layout_attributes_builder.cc:321-382. Only rotate repeats
    // its final value. Exhausted positioning lists leave the pen alone.
    let resolve = |values: &[paint_input_types::paint_input::SvgClipLength],
                   index: usize,
                   basis: f64| {
        values
            .get(index)
            .map(|value| value.value + value.percentage * basis)
    };
    if let Some(x) = resolve(&text.x, 0, geometry_size.0) {
        cursor.x = x;
    }
    if let Some(y) = resolve(&text.y, 0, geometry_size.1) {
        cursor.y = y;
    }
    cursor.x += resolve(&text.dx, 0, geometry_size.0).unwrap_or(0.0);
    cursor.y += resolve(&text.dy, 0, geometry_size.1).unwrap_or(0.0);
    let advances = glyphs
        .iter()
        .map(|glyph| {
            let character = text
                .text
                .get(glyph.cluster as usize..)
                .and_then(|tail| tail.chars().next());
            glyph.advance
                + text.letter_spacing
                + if character.is_some_and(char::is_whitespace) {
                    text.word_spacing
                } else {
                    0.0
                }
        })
        .collect::<Vec<_>>();
    let total = advances.iter().sum::<f64>();
    let anchor = match text.anchor {
        SvgClipTextAnchor::kStart => 0.0,
        SvgClipTextAnchor::kMiddle => total * 0.5,
        SvgClipTextAnchor::kEnd => total,
    };
    let mut path_points = text.text_path.as_ref().map(|path| path.points.clone());
    if text
        .text_path
        .as_ref()
        .is_some_and(|path| path.reverse_direction)
    {
        path_points.as_mut().unwrap().reverse();
    }
    let path_lengths = path_points.as_ref().map(|points| {
        let mut lengths = vec![0.0];
        for pair in points.windows(2) {
            lengths.push(
                lengths.last().copied().unwrap()
                    + ((pair[1].x - pair[0].x).powi(2) + (pair[1].y - pair[0].y).powi(2)).sqrt(),
            );
        }
        lengths
    });
    let path_total = path_lengths
        .as_ref()
        .and_then(|values| values.last())
        .copied()
        .unwrap_or(0.0);
    let mut advance_cursor = text.text_path.as_ref().map_or(cursor.x, |path| {
        path.start_offset.value + path.start_offset.percentage * path_total
    }) - anchor;
    let mut result = Vec::new();
    for (index, glyph) in glyphs.into_iter().enumerate() {
        // The initial position and delta were applied before anchoring.
        if index > 0 {
            if let Some(x) = resolve(&text.x, index, geometry_size.0) {
                cursor.x = x;
                advance_cursor = x - anchor;
            }
            if let Some(y) = resolve(&text.y, index, geometry_size.1) {
                cursor.y = y;
            }
            advance_cursor += resolve(&text.dx, index, geometry_size.0).unwrap_or(0.0);
            cursor.y += resolve(&text.dy, index, geometry_size.1).unwrap_or(0.0);
        }
        let rotation = text
            .rotate
            .get(index)
            .or_else(|| text.rotate.last())
            .copied()
            .unwrap_or(0.0)
            .to_radians();
        let (mut angle, mut origin_x, mut origin_y) = (
            rotation,
            advance_cursor + glyph.x_offset,
            cursor.y + glyph.y_offset,
        );
        if let (Some(points), Some(lengths)) = (&path_points, &path_lengths) {
            let distance = advance_cursor + advances[index] * 0.5;
            if distance < 0.0 || distance > path_total {
                advance_cursor += advances[index];
                continue;
            }
            let segment = lengths
                .windows(2)
                .position(|pair| distance <= pair[1])
                .unwrap_or(lengths.len().saturating_sub(2));
            let span = (lengths[segment + 1] - lengths[segment]).max(f64::MIN_POSITIVE);
            let t = (distance - lengths[segment]) / span;
            let dx = points[segment + 1].x - points[segment].x;
            let dy = points[segment + 1].y - points[segment].y;
            angle += dy.atan2(dx);
            origin_x = points[segment].x + dx * t - glyph.advance * 0.5 + glyph.x_offset;
            origin_y = points[segment].y + dy * t + cursor.y + glyph.y_offset;
        }
        let (sin, cos) = angle.sin_cos();
        let point = |x: f64, y: f64| Offset {
            x: origin_x + cos * x - sin * y,
            y: origin_y + sin * x + cos * y,
        };
        let commands = glyph
            .commands
            .into_iter()
            .map(|command| {
                let mut paint = PaintPathCommand::default();
                paint.verb = match command.verb {
                    OutlineVerb::MoveTo => PaintPathVerb::kMoveTo,
                    OutlineVerb::LineTo => PaintPathVerb::kLineTo,
                    OutlineVerb::QuadraticTo => PaintPathVerb::kQuadraticTo,
                    OutlineVerb::CubicTo => PaintPathVerb::kCubicTo,
                    OutlineVerb::Close => PaintPathVerb::kClose,
                };
                if paint.verb != PaintPathVerb::kClose {
                    match paint.verb {
                        PaintPathVerb::kQuadraticTo => {
                            paint.control1 = point(command.values[0], command.values[1]);
                            paint.point = point(command.values[2], command.values[3]);
                        }
                        PaintPathVerb::kCubicTo => {
                            paint.control1 = point(command.values[0], command.values[1]);
                            paint.control2 = point(command.values[2], command.values[3]);
                            paint.point = point(command.values[4], command.values[5]);
                        }
                        _ => paint.point = point(command.values[0], command.values[1]),
                    }
                }
                paint
            })
            .collect::<Vec<_>>();
        if !commands.is_empty() {
            result.push(commands);
        }
        advance_cursor += advances[index];
    }
    cursor.x = advance_cursor + anchor;
    Ok(result)
}
pub fn ResolveReferenceClipPath(
    graph: &paint_input_types::paint_input::SvgClipPathGraph,
    reference: PaintRect,
    paint_offset: Offset,
    effective_zoom: f64,
    svg_owner: bool,
    resource_viewport: Option<Size>,
    to_resource: Option<paint_input_types::paint_input::SvgClipTransform>,
    resources: Option<&PaintResources>,
    runtime_error: &mut Option<String>,
    output: &mut Vec<PaintPathCommand>,
    children: &mut Vec<PaintClipPathChild>,
) -> PaintRect {
    use paint_input_types::paint_input::{SvgClipPathUnits, SvgClipTransform, SvgClipTransformStep};
    let first_output_child = children.len();
    // A single outlined glyph is already one clip path. The union check
    // below still rejects multiple children when a mask would be required.
    let unit = match graph.units {
        SvgClipPathUnits::kObjectBoundingBox => SvgClipTransform {
            values: [
                reference.width,
                0.0,
                0.0,
                reference.height,
                reference.x,
                reference.y,
            ],
            percentages: [0.0; 4],
        },
        SvgClipPathUnits::kUserSpaceOnUse => {
            let zoom = if svg_owner { 1.0 } else { effective_zoom };
            SvgClipTransform {
                values: [zoom, 0.0, 0.0, zoom, paint_offset.x, paint_offset.y],
                percentages: [0.0; 4],
            }
        }
    };
    let geometry_size = match graph.units {
        SvgClipPathUnits::kObjectBoundingBox => (1.0, 1.0),
        SvgClipPathUnits::kUserSpaceOnUse => {
            let zoom = if svg_owner {
                1.0
            } else {
                effective_zoom.max(f64::MIN_POSITIVE)
            };
            resource_viewport.map_or(
                (reference.width / zoom, reference.height / zoom),
                |viewport| (viewport.width, viewport.height),
            )
        }
    };
    let resource_transform =
        ResolveClipTransformPercentages(graph.transform, geometry_size.0, geometry_size.1);
    // LayoutSVGResourceClipper::CalculateClipTransform starts with the
    // resource transform, then applies the object-bounding-box translation
    // and scale. User-space clips instead enter the consumer paint space.
    let resource = match graph.units {
        SvgClipPathUnits::kObjectBoundingBox => MultiplyClipTransform(resource_transform, unit),
        SvgClipPathUnits::kUserSpaceOnUse => MultiplyClipTransform(unit, resource_transform),
    };
    // ScopedSVGPaintState applies the client's transform outside its clip.
    let resource = to_resource.map_or(resource, |matrix| MultiplyClipTransform(matrix, resource));
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    let mut text_cursor = Offset::default();
    for child in &graph.children {
        let mut transform = resource;
        for step in &child.transforms {
            let step = match step {
                SvgClipTransformStep::kMatrix(matrix) => {
                    ResolveClipTransformPercentages(*matrix, geometry_size.0, geometry_size.1)
                }
                SvgClipTransformStep::kViewport(viewport) => {
                    ResolveSvgClipViewport(*viewport, geometry_size.0, geometry_size.1)
                }
            };
            transform = MultiplyClipTransform(transform, step);
        }
        let geometry_commands;
        let text_commands;
        let command_groups: Vec<&[PaintPathCommand]> = if let Some(text) = child.text.as_ref() {
            match ResolveSvgClipText(text, resources, geometry_size, &mut text_cursor) {
                Ok(commands) => {
                    text_commands = commands;
                    text_commands.iter().map(Vec::as_slice).collect()
                }
                Err(error) => {
                    runtime_error.get_or_insert(error);
                    Vec::new()
                }
            }
        } else if let Some(geometry) = child.geometry.as_ref() {
            geometry_commands = ResolveSvgClipGeometry(geometry, geometry_size.0, geometry_size.1);
            vec![&geometry_commands]
        } else {
            vec![&child.commands]
        };
        for commands in command_groups {
            let mut resolved_child = Vec::with_capacity(commands.len());
            for command in commands {
                let mut command = command.clone();
                if command.verb != PaintPathVerb::kClose {
                    command.point = TransformClipPoint(command.point, transform);
                    if matches!(
                        command.verb,
                        PaintPathVerb::kQuadraticTo
                            | PaintPathVerb::kConicTo
                            | PaintPathVerb::kCubicTo
                    ) {
                        command.control1 = TransformClipPoint(command.control1, transform)
                    }
                    if command.verb == PaintPathVerb::kCubicTo {
                        command.control2 = TransformClipPoint(command.control2, transform)
                    }
                    let mut points = vec![command.point];
                    if matches!(
                        command.verb,
                        PaintPathVerb::kQuadraticTo
                            | PaintPathVerb::kConicTo
                            | PaintPathVerb::kCubicTo
                    ) {
                        points.push(command.control1);
                    }
                    if command.verb == PaintPathVerb::kCubicTo {
                        points.push(command.control2);
                    }
                    for point in points {
                        if point.x.is_finite() && point.y.is_finite() {
                            bounds = Some(bounds.map_or(
                                (point.x, point.y, point.x, point.y),
                                |(l, t, r, b)| {
                                    (
                                        l.min(point.x),
                                        t.min(point.y),
                                        r.max(point.x),
                                        b.max(point.y),
                                    )
                                },
                            ))
                        }
                    }
                }
                resolved_child.push(command.clone());
                output.push(command)
            }
            if !resolved_child.is_empty() {
                children.push(PaintClipPathChild {
                    commands: resolved_child,
                    even_odd: child.even_odd,
                });
            }
        }
    }
    if children.len().saturating_sub(first_output_child) > 1 {
        // LayoutSVGResourceClipper::AsPath unions multiple shapes with
        // SkPathOps and falls back to a mask when that is not possible. The
        // local compositor has no path-union or clip mask path yet.
        runtime_error
            .get_or_insert_with(|| "SVG clip-path union/mask fallback is unsupported".into());
    }
    bounds.map_or(
        PaintRect {
            x: reference.x,
            y: reference.y,
            width: 0.0,
            height: 0.0,
        },
        |(l, t, r, b)| PaintRect {
            x: l,
            y: t,
            width: r - l,
            height: b - t,
        },
    )
}

fn IsSvgEffectChild(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::kSvgGroup
            | NodeKind::kSvgResourceMarker
            | NodeKind::kSvgViewportContainer
            | NodeKind::kSvgText
            | NodeKind::kSvgInline
            | NodeKind::kSvgTSpan
            | NodeKind::kSvgTextPath
            | NodeKind::kSvgShape
            | NodeKind::kSvgImage
    )
}

/// Resolve GeometryBoxUtils/SVGResources' reference-box choice where final
/// fragment geometry is available. The returned origin and size are fed into
/// the unchanged typed BasicShape resolver below.
fn ClipPathReferenceRect(
    fragment: &FragmentPaintData,
    paint_offset: Offset,
    reference_box: ClipPathReferenceBox,
) -> PaintRect {
    let paint = &fragment.paint;
    let source_object = fragment.GetLayoutObject();
    if IsSvgEffectChild(paint.SourceKind()) {
        // SVGResources::ReferenceBoxForEffects: the object bounding box of
        // the SVG child (a shape's path bounds, a container's union of its
        // children), in its local user space.
        let fill = match source_object.and_then(LayoutObject::PaintSvgShape) {
            Some(shape) => PaintRect {
                x: paint_offset.x + shape.bounds_offset.x,
                y: paint_offset.y + shape.bounds_offset.y,
                width: shape.bounds_width,
                height: shape.bounds_height,
            },
            None => source_object
                .and_then(LayoutObject::PaintSvgObjectBoundingBox)
                .map_or(
                    PaintRect {
                        x: paint_offset.x,
                        y: paint_offset.y,
                        width: fragment.ViewSize().width,
                        height: fragment.ViewSize().height,
                    },
                    |bounds| PaintRect {
                        x: paint_offset.x + f64::from(bounds.x()),
                        y: paint_offset.y + f64::from(bounds.y()),
                        width: f64::from(bounds.width()),
                        height: f64::from(bounds.height()),
                    },
                ),
        };
        return match reference_box {
            // LayoutObject::StrokeBoundingBox owns this geometry (the
            // shape's path/cap/join-aware bounds, a container's union); never
            // reconstruct it from stroke width here.
            ClipPathReferenceBox::kStrokeBox => source_object
                .and_then(LayoutObject::PaintSvgStrokeBoundingBox)
                .map_or(fill, |bounds| PaintRect {
                    x: paint_offset.x + f64::from(bounds.x()),
                    y: paint_offset.y + f64::from(bounds.y()),
                    width: f64::from(bounds.width()),
                    height: f64::from(bounds.height()),
                }),
            ClipPathReferenceBox::kViewBox => source_object.and_then(LayoutObject::PaintSvgViewBox).map_or(
                PaintRect {
                    x: paint_offset.x,
                    y: paint_offset.y,
                    width: fragment.ViewSize().width,
                    height: fragment.ViewSize().height,
                },
                |view| PaintRect {
                    x: paint_offset.x + view.x,
                    y: paint_offset.y + view.y,
                    width: view.width,
                    height: view.height,
                },
            ),
            // CSS layout-box keywords on an SVG child use its object bounding
            // box in Blink's ReferenceBoxForEffects path.
            _ => fill,
        };
    }

    let border = IncludedBorderEdges(fragment);
    let border_box = PaintRect {
        x: paint_offset.x,
        y: paint_offset.y,
        width: fragment.ViewSize().width,
        height: fragment.ViewSize().height,
    };
    match reference_box {
        ClipPathReferenceBox::kPaddingBox => PaintRect {
            x: border_box.x + border.left,
            y: border_box.y + border.top,
            width: (border_box.width - border.left - border.right).max(0.0),
            height: (border_box.height - border.top - border.bottom).max(0.0),
        },
        ClipPathReferenceBox::kContentBox | ClipPathReferenceBox::kFillBox => PaintRect {
            x: border_box.x + border.left + fragment.Padding().left,
            y: border_box.y + border.top + fragment.Padding().top,
            width: fragment.ViewContentSize().width,
            height: fragment.ViewContentSize().height,
        },
        ClipPathReferenceBox::kMarginBox => {
            // LayoutBox::MarginOutsets() (clip_path_clipper.cc kMarginBox).
            let margin = source_object.map_or(Edges::default(), LayoutObject::PaintMarginOutsets);
            PaintRect {
                x: border_box.x - margin.left,
                y: border_box.y - margin.top,
                width: border_box.width + margin.left + margin.right,
                height: border_box.height + margin.top + margin.bottom,
            }
        }
        ClipPathReferenceBox::kHalfBorderBox => PaintRect {
            x: border_box.x + border.left * 0.5,
            y: border_box.y + border.top * 0.5,
            width: (border_box.width - (border.left + border.right) * 0.5).max(0.0),
            height: (border_box.height - (border.top + border.bottom) * 0.5).max(0.0),
        },
        // stroke-box/view-box have no distinct CSS box for an HTML element.
        ClipPathReferenceBox::kBorderBox
        | ClipPathReferenceBox::kStrokeBox
        | ClipPathReferenceBox::kViewBox => border_box,
    }
}

/// Source: ClipPathClipper::RoundedReferenceBox and
/// ContouredBorderGeometry::ContouredBorder. Non-round ContouredRect paths
/// remain explicit until the paint path model carries corner curvature.
fn GeometryBoxClipPathRadii(
    fragment: &FragmentPaintData,
    reference_box: ClipPathReferenceBox,
) -> Result<PaintCornerRadii, &'static str> {
    if IsSvgEffectChild(fragment.paint.SourceKind()) {
        return Ok(PaintCornerRadii::default());
    }
    let Some(style) = fragment.Style() else {
        return Ok(PaintCornerRadii::default());
    };
    if style.HasBorderRadius()
        && [
            style.CornerTopLeftShape(),
            style.CornerTopRightShape(),
            style.CornerBottomRightShape(),
            style.CornerBottomLeftShape(),
        ]
        .iter()
        .any(|shape| shape.Exponent() != 2.0)
    {
        return Err("clip-path geometry-box with non-round corner-shape");
    }
    let border = IncludedBorderEdges(fragment);
    let inset = match reference_box {
        ClipPathReferenceBox::kPaddingBox => border,
        ClipPathReferenceBox::kContentBox | ClipPathReferenceBox::kFillBox => Edges {
            top: border.top + fragment.Padding().top,
            right: border.right + fragment.Padding().right,
            bottom: border.bottom + fragment.Padding().bottom,
            left: border.left + fragment.Padding().left,
        },
        ClipPathReferenceBox::kHalfBorderBox => Edges {
            top: border.top * 0.5,
            right: border.right * 0.5,
            bottom: border.bottom * 0.5,
            left: border.left * 0.5,
        },
        _ => Edges::default(),
    };
    let radii =
        ResolveCornerRadiiForStyle(style, &fragment.BorderSides(), fragment.ViewSize(), inset);
    if reference_box == ClipPathReferenceBox::kMarginBox {
        return Ok(OutsetCornerRadiiWithCorrection(
            radii,
            fragment
                .GetLayoutObject()
                .map_or(Edges::default(), LayoutObject::PaintMarginOutsets),
            fragment.ViewSize(),
        ));
    }
    Ok(radii)
}

/// A table's grid rect relative to its fragment: TablePainter paints the
/// table's background and mask on `WritingModeConverter(fragment_.Style()
/// .GetWritingDirection(), fragment_.Size()).ToPhysical(fragment_
/// .TableGridRect())` (core/paint/table_painters.cc:421-429), read from the
/// resident table fragment. None for anything but a table.
fn TableGridPhysicalRect(fragment: &FragmentPaintData) -> Option<PaintRect> {
    let table = fragment.ResidentBoxFragment().filter(|table| table.IsTable())?;
    let grid = layout_geometry::geometry::writing_mode_converter::WritingModeConverter::new(
        table.Style().GetWritingDirection(),
        table.Size(),
    )
    .ToPhysicalRect(table.TableGridRect());
    Some(PaintRect {
        x: grid.offset.left.ToDouble(),
        y: grid.offset.top.ToDouble(),
        width: grid.size.width.ToDouble(),
        height: grid.size.height.ToDouble(),
    })
}

fn MaskBox(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    box_type: BackgroundBox,
) -> PaintRect {
    let box_type = UsedMaskGeometryBox(box_type);
    let mut rect = PaintRect {
        x: absolute_offset.x,
        y: absolute_offset.y,
        width: fragment.ViewSize().width,
        height: fragment.ViewSize().height,
    };
    if let Some(grid) = TableGridPhysicalRect(fragment) {
        rect = PaintRect {
            x: absolute_offset.x + grid.x,
            y: absolute_offset.y + grid.y,
            width: grid.width,
            height: grid.height,
        };
    } else if let Some(fieldset) = fragment.ViewFieldset() {
        // FieldsetPainter::PaintMask contracts the paint rect by the same
        // legend-derived outsets used for its decoration background. Resolve
        // CSS mask-origin/mask-clip against that contracted border box while
        // the immutable fragment geometry is still available.
        rect.x += fieldset.border_outsets.left;
        rect.y += fieldset.border_outsets.top;
        rect.width =
            (rect.width - fieldset.border_outsets.left - fieldset.border_outsets.right).max(0.0);
        rect.height =
            (rect.height - fieldset.border_outsets.top - fieldset.border_outsets.bottom).max(0.0);
    }
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    let border = IncludedBorderEdges(fragment);
    rect = PaintRect {
        x: rect.x + border.left,
        y: rect.y + border.top,
        width: (rect.width - border.left - border.right).max(0.0),
        height: (rect.height - border.top - border.bottom).max(0.0),
    };
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    PaintRect {
        x: rect.x + fragment.Padding().left,
        y: rect.y + fragment.Padding().top,
        width: fragment.ViewContentSize().width,
        height: fragment.ViewContentSize().height,
    }
}

fn MaskPositioningBox(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    box_type: BackgroundBox,
) -> PaintRect {
    let box_type = UsedMaskGeometryBox(box_type);
    let Some(stitched) = fragment.ViewStitchedDecoration() else {
        return MaskBox(fragment, absolute_offset, box_type);
    };
    let mut rect = PaintRect {
        x: absolute_offset.x + stitched.fragment_origin.x - stitched.fragment_offset.x,
        y: absolute_offset.y + stitched.fragment_origin.y - stitched.fragment_offset.y,
        width: stitched.size.width,
        height: stitched.size.height,
    };
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    rect = PaintRect {
        x: rect.x + fragment.Borders().left,
        y: rect.y + fragment.Borders().top,
        width: (rect.width - fragment.Borders().left - fragment.Borders().right).max(0.0),
        height: (rect.height - fragment.Borders().top - fragment.Borders().bottom).max(0.0),
    };
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    PaintRect {
        x: rect.x + fragment.Padding().left,
        y: rect.y + fragment.Padding().top,
        width: (rect.width - fragment.Padding().left - fragment.Padding().right).max(0.0),
        height: (rect.height - fragment.Padding().top - fragment.Padding().bottom).max(0.0),
    }
}

fn SvgMaskReferenceBox(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    box_type: BackgroundBox,
) -> Result<PaintRect, &'static str> {
    let reference_box = match box_type {
        BackgroundBox::kBorderBox
        | BackgroundBox::kPaddingBox
        | BackgroundBox::kContentBox
        | BackgroundBox::kFillBox => ClipPathReferenceBox::kFillBox,
        BackgroundBox::kStrokeBox => ClipPathReferenceBox::kStrokeBox,
        BackgroundBox::kViewBox => ClipPathReferenceBox::kViewBox,
        BackgroundBox::kText
        | BackgroundBox::kNoClip
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => return Err("mask-origin geometry is invalid for SVG"),
    };
    if matches!(
        reference_box,
        ClipPathReferenceBox::kFillBox | ClipPathReferenceBox::kStrokeBox
    ) && fragment.GetLayoutObject().is_none_or(|object| {
        object.PaintSvgShape().is_none() && object.PaintSvgObjectBoundingBox().is_none()
    }) {
        return Err("SVG container mask reference-box geometry");
    }
    // SVGResources::ReferenceBoxForEffects(kStrokeBox) reads the Layout
    // owner's StrokeBoundingBox, which ClipPathReferenceRect borrows.
    if reference_box == ClipPathReferenceBox::kStrokeBox
        && fragment
            .GetLayoutObject()
            .and_then(LayoutObject::PaintSvgStrokeBoundingBox)
            .is_none()
    {
        return Err("exact SVG stroke-box geometry");
    }
    Ok(ClipPathReferenceRect(
        fragment,
        absolute_offset,
        reference_box,
    ))
}

fn SvgMaskPaintingArea(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    clip: BackgroundBox,
    positioning: PaintRect,
) -> Result<(PaintRect, bool), &'static str> {
    match clip {
        BackgroundBox::kText | BackgroundBox::kNoClip => {
            let visual = fragment
                .ViewInkOverflow()
                .or(fragment.ViewContentsInkOverflow())
                .or(fragment.ViewSelfInkOverflow())
                .ok_or("source SVG visual-overflow geometry")?;
            Ok((
                PaintRect {
                    x: absolute_offset.x + visual.offset.x,
                    y: absolute_offset.y + visual.offset.y,
                    width: visual.size.width,
                    height: visual.size.height,
                },
                false,
            ))
        }
        BackgroundBox::kContentBox | BackgroundBox::kFillBox | BackgroundBox::kPaddingBox => {
            Ok((positioning, true))
        }
        BackgroundBox::kBorderBox
        | BackgroundBox::kStrokeBox
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => Ok((
            SvgMaskReferenceBox(fragment, absolute_offset, BackgroundBox::kStrokeBox)?,
            true,
        )),
        BackgroundBox::kViewBox => Ok((
            SvgMaskReferenceBox(fragment, absolute_offset, BackgroundBox::kViewBox)?,
            true,
        )),
    }
}

fn MaskClipRadii(fragment: &FragmentPaintData, box_type: BackgroundBox) -> PaintCornerRadii {
    let box_type = UsedMaskGeometryBox(box_type);
    let mut inset = Edges::default();
    if box_type != BackgroundBox::kBorderBox {
        inset = IncludedBorderEdges(fragment);
    }
    if box_type == BackgroundBox::kContentBox {
        inset.top += fragment.Padding().top;
        inset.right += fragment.Padding().right;
        inset.bottom += fragment.Padding().bottom;
        inset.left += fragment.Padding().left;
    }
    let outer_size = TableGridPhysicalRect(fragment).map(|grid| Size {
        width: grid.width,
        height: grid.height,
    });
    let outer_size = outer_size.map_or_else(
        || {
            fragment
                .ViewFieldset()
                .map_or(fragment.ViewSize(), |fieldset| Size {
                    width: (fragment.ViewSize().width
                        - fieldset.border_outsets.left
                        - fieldset.border_outsets.right)
                        .max(0.0),
                    height: (fragment.ViewSize().height
                        - fieldset.border_outsets.top
                        - fieldset.border_outsets.bottom)
                        .max(0.0),
                })
        },
        |grid_size| grid_size,
    );
    match fragment.Style() {
        Some(style) => {
            ResolveCornerRadiiForStyle(style, &fragment.BorderSides(), outer_size, inset)
        }
        None => PaintCornerRadii::default(),
    }
}

fn UsedMaskGeometryBox(box_type: BackgroundBox) -> BackgroundBox {
    match box_type {
        BackgroundBox::kPaddingBox => BackgroundBox::kPaddingBox,
        BackgroundBox::kContentBox => BackgroundBox::kContentBox,
        BackgroundBox::kBorderBox
        | BackgroundBox::kFillBox
        | BackgroundBox::kStrokeBox
        | BackgroundBox::kViewBox
        | BackgroundBox::kNoClip
        | BackgroundBox::kText
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => BackgroundBox::kBorderBox,
    }
}

fn FindMaskImage(resources: Option<&PaintResources>, id: u64) -> &PaintImage {
    let Some(resources) = resources else {
        panic!("mask paint has no PaintResources");
    };
    let images = &resources.images;
    let Some(found) = images.iter().find(|image| image.id == id) else {
        panic!("mask image resource id is missing");
    };
    if found.width == 0
        || found.height == 0
        || !found.resolution_scale.is_finite()
        || found.resolution_scale <= 0.0
        || found
            .BitmapPixels()
            .is_some_and(|pixels| pixels.len() != found.width as usize * found.height as usize * 4)
    {
        panic!("mask image resource is invalid");
    }
    found
}

fn ResolveMaskLayers(
    fragment: &FragmentPaintData,
    resources: Option<&PaintResources>,
    absolute_offset: Offset,
    pixel_snap_scale: f64,
    layers: &[PaintMaskLayer],
) -> Vec<DisplayMaskLayer> {
    let mut output = Vec::with_capacity(layers.len());
    // CSSMaskPainter / BoxPainterBase read these from the masked object's
    // `StyleRef()` (image-orientation, image-rendering, color-scheme).
    let style = fragment.Style();
    let respect_image_orientation = style.is_some_and(|style| {
        style.ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation
    });
    let image_interpolation_quality = style.map_or(
        foundation::InterpolationQuality::kInterpolationMedium,
        ComputedStyle::GetInterpolationQuality,
    );
    let dark_color_scheme = style.filter(|style| !style.ColorSchemeFlagsIsNormal()).map(|style| {
        u8::from(matches!(
            style.UsedColorScheme(),
            layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
        ))
    });
    for layer in layers {
        if let Some(reason) = layer.source_error.as_ref() {
            std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                "unsupported SVG mask resource: {reason}"
            )));
        }
        if let Some(reference) = layer.svg_reference.as_ref().filter(|_| foundation::WEB_MODULES.svg.is_some()) {
            let object = ClipPathReferenceRect(
                fragment,
                absolute_offset,
                if IsSvgEffectChild(fragment.paint.SourceKind()) {
                    ClipPathReferenceBox::kFillBox
                } else {
                    ClipPathReferenceBox::kBorderBox
                },
            );
            let mut resolved = DisplayMaskLayer {
                clip_rect: object,
                tile_rect: object,
                mode: layer.mode,
                composite: layer.composite,
                source_error: layer.source_error.clone(),
                ..Default::default()
            };
            if let Some(graph) = reference.graph.as_deref() {
                // Source: core/paint/svg_mask_painter.cc (SVGMaskPainter::
                // Paint) and core/layout/svg/svg_resources.cc
                // (SVGResources::ReferenceBoxForEffects): the reference box
                // of a masked SVG child is its ObjectBoundingBox, for a
                // container LayoutSVGContainer::ObjectBoundingBox (the union
                // of its children). `object` above is that box
                // (ClipPathReferenceRect kFillBox reads
                // LayoutObject::PaintSvgObjectBoundingBox), so
                // objectBoundingBox maskUnits / maskContentUnits resolve
                // against it for groups as for shapes
                // (LayoutSVGResourceMasker::ResourceBoundingBox; an empty
                // box yields an empty mask region, as in Chromium).
                if resolved.source_error.is_none() {
                    if let Some(viewport) = reference.viewport {
                        let zoom = if IsSvgEffectChild(fragment.paint.SourceKind()) {
                            1.0
                        } else {
                            f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom()))
                        };
                        let (region, shader) = crate::paint_shader_resolver::ResolveLocalSvgMask(
                            graph,
                            object,
                            absolute_offset,
                            zoom,
                            viewport,
                            resources,
                        );
                        resolved.clip_rect = region;
                        resolved.tile_rect = region;
                        resolved.paint_shader = shader;
                    } else {
                        resolved.source_error = Some("missing SVG mask resource viewport".into());
                    }
                }
            }
            if let Some(reason) = resolved.source_error.as_ref() {
                // Validate before culling: a zero-sized SVG group must not turn
                // unsupported resource content into a successful empty mask.
                std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                    "unsupported SVG mask resource: {reason}"
                )));
            }
            output.push(resolved);
            continue;
        }
        if !layer.image.position.x.is_finite() || !layer.image.position.y.is_finite() {
            panic!("mask position must be finite");
        }
        let svg_effect_child = IsSvgEffectChild(fragment.paint.SourceKind());
        let (positioning, clip, has_clip) = if svg_effect_child {
            let positioning = SvgMaskReferenceBox(fragment, absolute_offset, layer.image.origin)
                .unwrap_or_else(|reason| {
                    std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                        "unsupported SVG mask image geometry: {reason}"
                    )))
                });
            let (clip, has_clip) =
                SvgMaskPaintingArea(fragment, absolute_offset, layer.image.clip, positioning)
                    .unwrap_or_else(|reason| {
                        std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                            "unsupported SVG mask image geometry: {reason}"
                        )))
                    });
            (positioning, clip, has_clip)
        } else {
            let positioning = MaskPositioningBox(fragment, absolute_offset, layer.image.origin);
            if layer.image.clip == BackgroundBox::kNoClip {
                let bounds = fragment
                    .GetLayoutObject()
                    .and_then(LayoutObject::PaintCssMaskBoundingBox)
                    .expect("source CSS mask bounding box");
                (
                    positioning,
                    PaintRect {
                        x: absolute_offset.x + bounds.offset.x,
                        y: absolute_offset.y + bounds.offset.y,
                        width: bounds.size.width,
                        height: bounds.size.height,
                    },
                    false,
                )
            } else {
                (
                    positioning,
                    MaskBox(fragment, absolute_offset, layer.image.clip),
                    true,
                )
            }
        };
        // Source: BoxPainterBase::PaintFillLayer clips CSS padding/content
        // mask boxes through ToPixelSnappedRect, while border-box image
        // geometry is likewise painted into BackgroundImageGeometry's
        // SnappedDestRect. Keep the clip in the same property-space pixel
        // phase as the already-snapped tile; an unsnapped clip would apply
        // fractional coverage a second time at the mask's top/left edges.
        let clip = if !svg_effect_child && has_clip {
            PixelSnappedRect(&clip, pixel_snap_scale)
        } else {
            clip
        };
        let image =
            if layer.image_state == PaintMaskImageState::kReady && layer.image.shader.is_none() {
                Some(FindMaskImage(resources, layer.image.resource_id))
            } else {
                None
            };
        let image_orientation = image.map_or(image_resource::ImageOrientation::kDefault, |image| {
            if respect_image_orientation {
                image.orientation
            } else {
                image_resource::ImageOrientation::kDefault
            }
        });
        let tile_size = ResolveBackgroundTileSize(
            &layer.image,
            &positioning,
            image,
            image_orientation,
            f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom())),
        );
        let tile_geometry = ResolveBackgroundTile(&layer.image, &positioning, tile_size);
        let tile = if layer.image.shader.is_some()
            || (image.is_some() && !tile_geometry.repeat_x && !tile_geometry.repeat_y)
        {
            // Source: background_image_geometry.cc SetNoRepeatX/Y and
            // box_painter_base.cc DrawTiledBackground. A single bitmap tile
            // paints into SnappedDestRect; keeping the unsnapped mask origin
            // here makes software playback filter the already-scaled image a
            // second time at the layout-unit phase.
            PixelSnappedRect(&tile_geometry.tile_rect, pixel_snap_scale)
        } else {
            tile_geometry.tile_rect
        };
        let bitmap_tile_scale = if let Some(image) = image {
            let (width, height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            Offset {
                x: tile.width / width,
                y: tile.height / height,
            }
        } else {
            tile_geometry.tile_scale
        };
        let mut resolved = DisplayMaskLayer {
            resource_id: image.map_or(0, |image| image.id),
            image_interpolation_quality,
            image_orientation,
            document_image_container_key: image.and_then(|image| {
                ResolveDocumentImageContainerKey(
                    image,
                    Size {
                        width: tile.width,
                        height: tile.height,
                    },
                    f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom())),
                    resources,
                    dark_color_scheme,
                )
            }),
            clip_rect: clip,
            clip_radii: if svg_effect_child {
                PaintCornerRadii::default()
            } else {
                MaskClipRadii(fragment, layer.image.clip)
            },
            has_clip,
            source_rect: image.map_or_else(
                || {
                    if layer.image.shader.is_some() {
                        // Generated images without intrinsic dimensions are
                        // created at BackgroundImageGeometry::TileSize.
                        PaintRect {
                            x: 0.0,
                            y: 0.0,
                            width: tile_size.width,
                            height: tile_size.height,
                        }
                    } else {
                        PaintRect::default()
                    }
                },
                |image| {
                    let (width, height) = image_orientation
                        .oriented_size(f64::from(image.width), f64::from(image.height));
                    PaintRect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    }
                },
            ),
            tile_rect: tile,
            repeat_x: tile_geometry.repeat_x,
            repeat_y: tile_geometry.repeat_y,
            repeat_rule_x: tile_geometry.rule_x,
            repeat_rule_y: tile_geometry.rule_y,
            tile_scale: bitmap_tile_scale,
            tile_spacing: tile_geometry.tile_spacing,
            mode: layer.mode,
            composite: layer.composite,
            ..Default::default()
        };
        if let Some(shader) = layer.image.shader.as_deref() {
            resolved.paint_shader = Some(ResolvePaintShader(
                shader,
                resources,
                Offset {
                    x: tile.x,
                    y: tile.y,
                },
                Some(Size {
                    width: tile.width,
                    height: tile.height,
                }),
            ));
            resolved.tile_rect = tile;
        }
        output.push(resolved);
    }
    output
}

// core/paint/paint_property_tree_builder.cc, UpdateEffect: mask resources
// suppress the whole element until every image has finished loading. An error
// is terminal and contributes transparent black through its retained mask layer.
// The live-style form PrePaint uses: `mask_images` are the object's mask
// layers this update already resolved (empty without a mask image).
pub fn MaskAdjustedOpacityForStyle(style: &ComputedStyle, mask_images: &[PaintMaskLayer]) -> f32 {
    if MaskSuppressesOpacity(style, mask_images) {
        0.0
    } else {
        style.Opacity()
    }
}

/// Whether the resolved mask layers suppress the element (a loading mask
/// image, or only invalid ones under backdrop-filter); see
/// `MaskAdjustedOpacityForStyle`.
pub(crate) fn MaskSuppressesOpacity(style: &ComputedStyle, mask_images: &[PaintMaskLayer]) -> bool {
    if mask_images.is_empty() {
        return false;
    }
    let any_loading = mask_images
        .iter()
        .any(|layer| layer.image_state == PaintMaskImageState::kLoading);
    let all_invalid = mask_images
        .iter()
        .all(|layer| layer.image_state != PaintMaskImageState::kReady);
    any_loading || (style.HasBackdropFilter() && all_invalid)
}

/// `MaskAdjustedOpacityForStyle` for a caller outside a property update. A
/// style without a mask image (the common case, and every scroll-only or
/// opacity-only direct update of one) reads only `Opacity()`. A masked
/// occurrence reads the suppression its last property update stored on its
/// FragmentData (`data`), as the Effect node it built holds that opacity;
/// the mask layers and their SVG resources are not rebound here. Only an
/// occurrence no update has written resolves them.
pub(crate) fn MaskAdjustedOpacityOf(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    data: Option<&PrePaintFragmentData>,
) -> f32 {
    if !style.MaskLayers().AnyLayerHasImage() {
        return style.Opacity();
    }
    if let Some(data) = data.filter(|data| data.WasWalked()) {
        return if data.MaskSuppressesOpacity() {
            0.0
        } else {
            style.Opacity()
        };
    }
    // The mask image load states, with local SVG masks bound to the
    // LayoutSVGResourceMasker (FragmentPaintData::MaskLayers).
    MaskAdjustedOpacityForStyle(style, &fragment.MaskLayers())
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
    use layout_style_paint::visited_dependent_color::{VisitedDependentColorFast, ColorLonghand};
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

/// The LayoutUnit form PaintPropertyTreeBuilder::WriteFragmentData stores
/// (`SetPaintOffset(context_.current.paint_offset)`) of an exact offset, so
/// the invalidators compare values in FragmentData::PaintOffset()'s units.
pub(crate) fn LayoutUnitPaintOffset(offset: Offset) -> Offset {
    Offset {
        x: foundation::LayoutUnit::FromDoubleRound(offset.x).ToDouble(),
        y: foundation::LayoutUnit::FromDoubleRound(offset.y).ToDouble(),
    }
}

impl PaintTreeNode<'_> {
    /// The LOCAL FragmentData::PaintOffset() this node's build writes
    /// (`SetPaintOffset(context_.current.paint_offset)`), in LayoutUnits.
    pub(crate) fn LocalPaintOffset(&self) -> Offset {
        LayoutUnitPaintOffset(self.ExactLocalPaintOffset())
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
    let fragment = unsafe { cursor.PaintDataMut() };
    let child_paused = ApplyAutoDarkModeState(
        fragment,
        paint_offset,
        cursor.DocumentResources(),
        inherited_paused,
    );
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
        .source_cursor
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
        base: &ChildContext,
        parent_invalidation: &PaintInvalidatorContext,
        display_item_fragment: u32,
        fragmentainer: u64,
    ) -> Result<(), usize> {
        let record = data.WalkRecord();
        let invalidation = fragment.pre_paint_invalidation;
        let client = fragment.paint.DisplayItemClientId();
        if self.document.full_walk || force_subtree || context_changed || !record.walked {
            return Err(SKIP_REJECT_FORCED);
        }
        if invalidation.own() {
            return Err(SKIP_REJECT_OWN);
        }
        if invalidation.descendants() {
            return Err(SKIP_REJECT_DESCENDANTS);
        }
        if base.blocking_wheel_event_handler_changed
            || base.canvas_contents.is_some()
            || parent_invalidation.NeedsSubtreeWalk()
            || fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer)
            || (crate::compositing_reason_finder::IsFixedToView(fragment) && fragment.ViewEstablishesPaintState())
            || self.document.local_frame_views.contains_key(&client)
            || self.document.must_visit_clients.contains(&client)
        {
            return Err(SKIP_REJECT_WALK_STATE);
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
        // Source pre_paint_tree_walk.cc:270-282,725-730. The source registry
        // invalidates the affected native subtree; this walk updates its
        // resident LayoutObject/FragmentData before paint invalidation.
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
        let mut resident = ResidentFragment::FromSource(&fragment);
        // The payload is shared copy-on-write with the previous publication.
        // Its stored bit and the LayoutObject's are written together, so an
        // equal bit needs no update.
        let blocking_wheel_changed = resident.paint.InsideBlockingWheelEventHandler() != inside
            && resident.paint.UpdateInsideBlockingWheelEventHandler(inside);
        if ctx.inherited.blocking_wheel_event_handler_changed || blocking_wheel_changed {
            resident.paint.InvalidatePaintForHitTest();
        }
        if blocking_wheel_changed {
            resident
                .pre_paint_invalidation
                .should_check_for_paint_invalidation = true;
        }
        drop(resident);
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
        // PaintLayer::PreviousPaintResult (paint_layer.h:400-405), written by
        // PaintLayerPainter::Paint (paint_layer_painter.cc:589-596); only a
        // painting-layer object has one.
        let old_previous_paint_result = previous
            .as_ref()
            .filter(|previous| previous.record.is_paint_layer)
            .and_then(|_| cursor.OwnPaintLayer())
            .map_or(paint_artifact::PaintResult::kMayBeClippedByCullRect, |layer| {
                layer.PreviousPaintResult()
            });
        let mut invalidation_context = ctx.invalidation;
        let should_run_invalidation =
            self.paint_invalidator.UpdateContext(&fragment, &mut invalidation_context);
        PaintInvalidator::UpdatePaintingLayer(&fragment, cursor, &mut invalidation_context);
        self.document.stats.invalidation_nodes += should_run_invalidation as usize;
        let t_admitted = checkpoint();
        self.document.stats.profile_admission_ns += ProfileNs(t_start, t_admitted);
        let inherited = ctx.inherited;
        let mut node = FragmentPaintPropertyTreeBuilder::new(self)
            .with_previous_paint_result(old_previous_paint_result)
            .with_link_offset(cursor.ViewOffsetInContainer())
            .with_parent_paint_offset(inherited.paint_offset)
            .with_source(fragment)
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
        node.display_item_fragment = Some(display_item_fragment);
        node.source_cursor = Some(unsafe {
            std::mem::transmute::<PaintFragmentCursor<'_>, PaintFragmentCursor<'static>>(cursor)
        });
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
        CullRectUpdater::PaintPropertiesChanged(
            self.cull_rect_updater.as_ref(),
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
                            fragment: previous.record.display_item_fragment,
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
        let old_paint_offset = PaintInvalidator::UpdateFromTreeBuilderContext(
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
                node.fragment
                    .as_mut()
                    .expect("PrePaint node must own a fragment"),
                previous.as_ref().and_then(|previous| previous.gap_rules.as_deref()),
                old_paint_offset,
                new_paint_offset,
                invalidation_context,
            );
        let t_invalidated = checkpoint();
        self.document.stats.profile_invalidation_ns += ProfileNs(t_built, t_invalidated);
        // This visit's final cull rects, also on the occurrence's FragmentData.
        unsafe {
            CullRectUpdater::SetFragmentCullRects(cursor, node.self_cull_rect, node.cull_rect)
        };
        // The context the children inherit (WalkChildren).
        {
            let children = &mut node.cache.as_mut().unwrap().children;
            children.inside_blocking_wheel_event_handler = inside;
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
        let child_auto_dark_mode_paused = {
            let paint_offset = node.LocalPaintOffset();
            ApplyAutoDarkModeState(
                node.fragment
                    .as_deref_mut()
                    .expect("PrePaint node must own a fragment"),
                paint_offset,
                cursor.DocumentResources(),
                ctx.auto_dark_mode_paused,
            )
        };
        let mut record = PrePaintWalkRecord {
            walked: true,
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
            node.fragment
                .as_mut()
                .expect("PrePaint node must own a fragment"),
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
    /// `resident` is the object's resident fragment.
    #[allow(clippy::too_many_arguments)]
    fn InvalidatePaintForVisit(
        &mut self,
        fragment: PaintFragmentSource<'_>,
        resident: &mut ResidentFragment,
        old_gap_rules: Option<&layout::result::GapRulePaintData>,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
        invalidation_context: PaintInvalidatorContext,
    ) -> bool {
        let cursor = fragment.Cursor();
        let resident_fragment = &mut **resident;
        let table_cell_geometry_changed = self.paint_invalidator.InvalidatePaint(
            resident_fragment,
            PaintInvalidationInput {
                cursor,
                old_gap_rules,
                old_paint_offset,
                new_paint_offset,
                invalidation_context,
            },
        );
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
    /// inputs a build reads beside the context: the previous paint result of
    /// a non-composited transform (ShouldUseInfiniteCullRect), the composited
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
            || invalidation.blocking_wheel_event_handler_changed
        {
            return Err(CLEAN_REJECT_OWN_PROPERTY);
        }
        let is_box = fragment.ViewKind() == FragmentKind::kBox && fragment.paint.HasSource();
        if invalidation.subtree_should_check_for_paint_invalidation
            || invalidation.subtree_should_do_full_paint_invalidation
            || (invalidation.should_check_layout_for_paint_invalidation && !is_box)
        {
            return Err(CLEAN_REJECT_OWN_LAYOUT);
        }
        if invalidation.child_pre_paint_blocked_by_display_lock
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
            // has_non_composited_transform: the infinite-cull decision reads
            // the PaintLayer's previous paint result.
            || record.cull_decision_inputs[3]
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
    ) -> ChildContext {
        let slots = data.PaintProperties();
        let has_scroll_translation =
            slots.is_some_and(|properties| properties.ScrollTranslation().is_some());
        let scroll_origin = has_scroll_translation.then(|| {
            fragment
                .ViewScrollContainer()
                .map_or(Offset::default(), |scroll| scroll.scroll_origin)
        });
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
        let record = data.WalkRecord();
        let inputs = record.cull_decision_inputs.into();
        let subtree_should_use_infinite_cull_rect = self.cull_rect_updater.ShouldUseInfiniteCullRect(
            fragment,
            inherited.subtree_should_use_infinite_cull_rect,
            inputs,
            paint_artifact::PaintResult::kMayBeClippedByCullRect,
        )
        .subtree_should_use_infinite;
        ChildContext {
            inside_blocking_wheel_event_handler: inside,
            blocking_wheel_event_handler_changed: inherited.blocking_wheel_event_handler_changed,
            paint_offset: ChildGeometryOrigin(fragment, FragmentPaintOffset(data), scroll_origin),
            cull: StoredCullRects(data, Some(inherited.cull)).1,
            fixed_background_acts_as_scroll: inherited.fixed_background_acts_as_scroll
                || paint_property_tree_builder::EstablishesFixedBackgroundContainingBlock(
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
            flex_or_grid_items: paint_property_tree_builder::ChildrenAreFlexOrGridItems(fragment),
        }
    }

    /// Source: cull_rect_updater.cc:393-541 (CullRectUpdater::UpdateForSelf
    /// with ComputeFragmentCullRect / ComputeFragmentContentsCullRect and
    /// SetFragmentCullRect / SetFragmentContentsCullRect, cc:44-90) for an
    /// object CleanVisitChildContext admitted whose paint parent's contents
    /// cull rect moved (force_update_children): the object's cull rects are
    /// mapped again from the new parent cull rect through its unchanged
    /// LocalBorderBoxProperties and ContentsProperties, as the builder maps
    /// them, without a paint property update. A changed rect of a layer the
    /// last paint may have clipped repaints it
    /// (SetLayerNeedsRepaintOnCullRectChange, cc:44-49). The infinite-cull
    /// decision reads the inputs of the last build: the context besides the
    /// cull rect is unchanged and a non-composited transform, whose decision
    /// reads the previous paint result, is never admitted clean.
    fn UpdateCullRectsForCleanVisit(&mut self, fragment: &PaintFragmentSource<'_>, ctx: &WalkContext) {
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
        let inputs = record.cull_decision_inputs.into();
        let infinite = self.cull_rect_updater.ShouldUseInfiniteCullRect(
            fragment,
            ctx.inherited.subtree_should_use_infinite_cull_rect,
            inputs,
            paint_artifact::PaintResult::kMayBeClippedByCullRect,
        );
        let (new_self, new_contents, expanded) = if infinite.use_infinite || self.document.IsUnclippedLayoutView(fragment) {
            (None, None, (false, false))
        } else {
            let expansion_ratio = crate::cull_rect_updater::ExpansionRatio(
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
        let own_previous_paint_result = if record.is_paint_layer {
            cursor
                .OwnPaintLayer()
                .map_or(paint_artifact::PaintResult::kMayBeClippedByCullRect, |layer| {
                    layer.PreviousPaintResult()
                })
        } else {
            paint_artifact::PaintResult::kMayBeClippedByCullRect
        };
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
            unsafe { CullRectUpdater::SetFragmentCullRects(cursor, new_self, new_contents) };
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
    /// node, PaintOffset, LocalBorderBoxProperties or cull rect of the object
    /// changes and no PaintTreeNode is built; the painting layer is updated,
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
        PaintInvalidator::UpdatePaintingLayer(&fragment, cursor, &mut invalidation_context);
        self.document.stats.invalidation_nodes += invalidate as usize;
        // The first step of every build (BuildNode).
        fragment
            .paint
            .UpdateSourcePaintLayerDescendantDependentFlags();
        // The previous contents cull rect, the children's old parent cull.
        let old_children_contents_cull = Some(
            StoredCullRects(
                fragment
                    .PrePaintData()
                    .expect("a clean visit has FragmentData"),
                ctx.old_parent_contents_cull,
            )
            .1,
        );
        if ctx.cull_changed {
            self.UpdateCullRectsForCleanVisit(&fragment, &ctx);
        }
        let has_children = OrdinaryPaintSourceChildren(fragment).next().is_some();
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
                has_children
                    .then(|| self.DeriveChildContext(&fragment, data, &ctx.inherited, inside)),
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
        let mut owner = ResidentFragment::FromSource(&fragment);
        let t_admitted = checkpoint();
        self.document.stats.profile_admission_ns += ProfileNs(t_start, t_admitted);
        if invalidate {
            // The PaintOffset the builder would recompute is the stored one:
            // the context, link offset and size are those of the last build.
            self.InvalidatePaintForVisit(
                fragment,
                &mut owner,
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
        let child_auto_dark_mode_paused = ApplyAutoDarkModeState(
            &mut owner,
            local_paint_offset,
            cursor.DocumentResources(),
            ctx.auto_dark_mode_paused,
        );
        let mut table_cell_geometry_changed = false;
        let mut subtree_inherits_cull = record.subtree_inherits_cull;
        let mut subtree_has_out_of_flow = IsOutOfFlowBoxOccurrence(&fragment);
        if let Some(base) = base.as_ref() {
            // A clean object did not move: its children's local movement is
            // their own (UpdateLayoutShiftTracking's parent context).
            self.document.layout_shift_parents.push(layout_shift_context);
            subtree_inherits_cull &= self.WalkChildren(
                fragment,
                &mut owner,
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
            if record.walked_owner != walked_owner
                || record.child_context_digest != child_context_digest
                || record.child_cull != child_cull
                || record.subtree_inherits_cull != subtree_inherits_cull
                || record.subtree_has_out_of_flow != subtree_has_out_of_flow
            {
                data.SetWalkRecord(PrePaintWalkRecord {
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
    /// context is built (CanSkipSubtree). `owner` is the object's resident
    /// fragment, which table cell invalidation updates.
    #[allow(clippy::too_many_arguments)]
    fn WalkChildren(
        &mut self,
        fragment: PaintFragmentSource<'_>,
        owner: &mut ResidentFragment,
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
                        // A cull-only change needs a walk only down to
                        // independent cull rects (CullRectUpdater::UpdateForSelf).
                        children_context_changed
                            || (children_cull_changed && !data.WalkRecord().subtree_inherits_cull),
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
            let child_inherited = if is_local_frame {
                self.ContextForFrame(
                    &fragment,
                    owner_local_paint_offset,
                    base,
                    embedded_view.as_ref().unwrap(),
                )
            } else {
                self.ContextForChild(&child, base)
            };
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
                *table_cell_geometry_changed =
                    self.paint_invalidator.InvalidateAncestorAndPropagate(owner);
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
        if crate::compositing_reason_finder::IsFixedToView(child) && child.ViewEstablishesPaintState() {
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
    // LocalFrame::ClipsContent and CullRectUpdater::ShouldUseInfiniteCullRect
    // (cull_rect_updater.cc:108-112,261-275). Without a frame overflow clip
    // there is no scroll cull expansion. Leave both root rects infinite,
    // but let descendants apply their own clips. Printing uses a page cull.
    fn IsUnclippedLayoutView(&self, fragment: &FragmentPaintData) -> bool {
        self.local_frame_depth == 0
            && self.visual_viewport_state.is_some_and(|s| !s.main_frame_clips_content)
            && fragment.GetLayoutObject().is_some_and(|object| {
                object.IsLayoutView() && !object.IsPrintingForLayout()
            })
    }

    /// The ObjectPaintProperties slot `role` of the fragment being built: its
    /// resident node id (or a new one) for the `Update*Property` that
    /// follows. A fragment without a source DisplayItemClient has no slot.
    fn RegisterProperty(&mut self, fragment: &FragmentPaintData, role: PaintPropertyRole) -> u64 {
        let client = fragment.paint.DisplayItemClientId();
        if client == 0 {
            return self.property_node_store.SlotId(None);
        }
        // BuildNode runs while UpdateNode visits this fragment's node, so the
        // walk's scope is the node's ScopedDisplayItemFragment.
        let owner = PaintPropertyOwner::Fragment {
            client,
            fragment: self
                .display_item_fragment_scope
                .unwrap_or_else(|| fragment.ViewDisplayItemFragment()),
        };
        // Chromium client creation is the lifetime boundary, including
        // allocator address reuse. The owner key is the process-unique client
        // id (DisplayItemClient::Id), never a recycled pointer, so slots the
        // store holds for it are this same client's own.
        let key = PaintPropertyKey { owner, role };
        let id = self.property_node_store.SlotId(Some(key));
        self.property_keys.insert(id, key);
        self.own_key_log.push((id, key));
        id
    }

    /// The slot key `RegisterProperty` gave the node id `id` in this pass.
    fn PropertySlotKey(&self, id: u64) -> Option<PaintPropertyKey> {
        self.property_keys.get(&id).copied()
    }

}

macro_rules! update_property {
    ($name:ident, $node:ty, $update:ident) => {
        impl PrePaintDocument {
            /// Source: paint_property_tree_builder.cc `OnUpdate*` around
            /// ObjectPaintProperties::Update*: updates the registered slot
            /// of `node.id` in place (or creates it) and records the change
            /// for the object being built.
            pub(crate) fn $name(&mut self, node: $node) -> Arc<$node> {
                let key = self.PropertySlotKey(node.id);
                let store = &mut self.property_node_store;
                let (node, change) = paint_artifact::property_cell::with_writer(|writer| {
                    store.$update(writer, key, node)
                });
                self.own_change_log.push(change);
                node
            }
        }
    };
}
update_property!(UpdateTransformProperty, TransformPaintPropertyNode, UpdateTransform);
update_property!(UpdateClipProperty, ClipPaintPropertyNode, UpdateClip);
update_property!(UpdateEffectProperty, EffectPaintPropertyNode, UpdateEffect);
update_property!(UpdateScrollProperty, ScrollPaintPropertyNode, UpdateScroll);

impl PrePaintTreeWalk {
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
    pub fn Walk(&mut self, root: PaintFragmentSource<'_>, source_lease: PaintFragmentLease) {
        let _resident_sources = layout::result::ResidentPaintSourceScope::new();
        self.WalkTree(root, source_lease);
    }

    fn WalkTree(&mut self, root: PaintFragmentSource<'_>, source_lease: PaintFragmentLease) {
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
        let mut viewport = ArtifactViewport(root.Cursor().DocumentResources().map(|resources| &**resources));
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
            !self.document.walked_once || source_owner_changed || viewport_clip_changed || resources_changed;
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
                    record.walked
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
        self.document.consuming_walks = self.document.consuming_walks.wrapping_add(1);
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
        CullRectUpdater::FinishUpdate(root.Cursor());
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
    pub fn PropertyValuesChangedOutsideWalk(&mut self) {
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
                fragment: record.display_item_fragment,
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
            let previous_paint_result = if record.is_paint_layer {
                cursor
                    .OwnPaintLayer()
                    .map_or(paint_artifact::PaintResult::kMayBeClippedByCullRect, |layer| {
                        layer.PreviousPaintResult()
                    })
            } else {
                paint_artifact::PaintResult::kMayBeClippedByCullRect
            };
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
                let expansion_ratio = crate::cull_rect_updater::ExpansionRatio(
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
                fragment: data.WalkRecord().display_item_fragment,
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
                });
            }
        }
        trace.set("admitted", 1.0);
        Some(update)
    }

    /// Objects whose full invalidation remains delayed after this PrePaint
    /// pass. The walk has already re-armed them on their LayoutObjects.
    pub fn PendingDelayedPaintInvalidations(&self) -> &HashSet<u64> {
        self.paint_invalidator.PendingDelayedPaintInvalidations()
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
                    output.push(CompositedAnimationPropertyBinding::Transform(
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
            let f = unsafe { cursor.PaintDataMut() };
            CommitDetachedClient(f, id);
        }
    }

}

#[cfg(test)]
mod tests {
    use super::{
        ClipsOverflow, CullRectChangeNeedsRepaint, EnclosingMaskClipRect,
        FilterTaintChanged, HasFilterThatMovesPixels, HasPerspective,
        SetLayerNeedsRepaintOnCullRectChange, NeedsOverflowClip, NeedsPaintOffsetTranslation,
        OwnFilterOriginTainted, PaintPropertyRole, FragmentPaintPropertyTreeBuilder, PaintRect,
        PaintTreeNode, PixelSnappedRect, PrePaintTreeWalk, PropertyTreeState,
        ResolveClipPath, ResolveFragmentGeometry, ResolveMaskLayers,
        SvgTransformToPixelSnappedBorderBox, TransformPropertyRoles,
    };
    use layout::result::FragmentKind;
    use layout::result::{FieldsetPaintData, FragmentPaintData, ScrollContainerPaintData, ScrollbarPaintAxis, ScrollbarPaintData, SelfOutlinePaintData};
    use paint_input_types::{FragmentPaintRect, PaintResources};
    use layout::values::{Display, FloatSide, NodeKind, Overflow, Position};
    use paint_input_types::layout_input::{
        BorderLineStyle, Offset, PaintPathCommand, PaintPathVerb, Size, SvgShapeData,
        SvgShapeGeometry, TransformMatrix,
    };
    use paint_input_types::layout_input_types::Color;
    use paint_input_types::paint_input::{
        BackgroundBox, BackgroundImageLayer, ClipPathCircle, ClipPathLength, ClipPathPaint,
        ClipPathRadiusKind, ClipPathShapeRadius, PaintColorStop, PaintCornerRadii,
        PaintFilterOperation, PaintFilterType, PaintMaskImageState, PaintMaskLayer, PaintShader,
    };
    use std::sync::Arc;

    #[test]
    fn cull_change_preserves_drawing_and_selection_invalidation_reasons() {
        use foundation::PaintInvalidationReason::{kJustCreated, kNone};
        let mut fragment = FragmentPaintData::default();
        fragment.paint.selection_client_id = 42;
        fragment.paint.selection_client_invalidation_reason = Some(kNone);
        for reason in [kNone, kJustCreated] {
            fragment.paint.display_item_client_invalidation_reason = Some(reason);
            SetLayerNeedsRepaintOnCullRectChange(&fragment);
            assert_eq!(fragment.paint.display_item_client_invalidation_reason, Some(reason));
            assert_eq!(fragment.paint.selection_client_invalidation_reason, Some(kNone));
        }
    }

    #[test]
    fn incomplete_previous_paint_repaints_when_cull_rect_changes() {
        let old = PaintRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        };
        let expanded = PaintRect { width: 20.0, ..old };
        assert!(CullRectChangeNeedsRepaint(
            paint_artifact::PaintResult::kMayBeClippedByCullRect,
            Some(Some(old)),
            Some(Some(old)),
            Some(expanded),
            Some(old),
        ));
        assert!(!CullRectChangeNeedsRepaint(
            paint_artifact::PaintResult::kFullyPainted,
            Some(Some(old)),
            Some(Some(old)),
            Some(expanded),
            Some(old),
        ));
    }

    #[test]
    fn pixel_snapping_uses_physical_pixels() {
        let rect = PaintRect {
            x: 20.0,
            y: 20.5,
            width: 272.0,
            height: 14.0,
        };
        assert_eq!(PixelSnappedRect(&rect, 1.0).y, 21.0);
        assert_eq!(PixelSnappedRect(&rect, 2.0), rect);
    }

    #[test]
    fn text_line_top_snap_precedes_transform_subpixel_projection() {
        let mut node = PaintTreeNode::default();
        // Chromium rounds the CSS LayoutUnit line top, before device scaling.
        assert_eq!(node.RoundedPaintY(184.5), 185.0);
        assert_eq!(node.RoundedPaintY(-1.5), -1.0);

        // DPR does not participate in LayoutUnit::Round.
        node.pixel_snap_scale = 2.0;
        assert_eq!(node.RoundedPaintY(184.5), 185.0);
        assert_eq!(node.RoundedPaintY(-1.5), -1.0);
        assert_eq!(node.RoundedPaintY(114.75), 115.0);

        // Fractional DPR likewise leaves CSS rounding unchanged.
        node.pixel_snap_scale = 1.25;
        assert_eq!(node.RoundedPaintY(58.0), 58.0);
        assert_eq!(node.RoundedPaintY(276.4), 276.0);
    }

    #[test]
    fn moving_pixel_filters_and_perspective_require_infinite_cull() {
        let mut filter = PaintFilterOperation::default();
        filter.r#type = PaintFilterType::kBrightness;
        assert!(!HasFilterThatMovesPixels(&[filter.clone()]));
        filter.r#type = PaintFilterType::kBlur;
        assert!(HasFilterThatMovesPixels(&[filter]));

        let mut matrix = TransformMatrix::default();
        assert!(!HasPerspective(&matrix));
        matrix.values[11] = -0.01;
        assert!(HasPerspective(&matrix));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn moving_filter_is_infinite_locally_without_setting_the_subtree_flag() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.paint_layer_state_is_authoritative = true;
        fragment.paint.paint_layer_client_id = 41;
        fragment.paint.paint_layer_is_self_painting = true;
        fragment.paint.effective_zoom = 2.0;
        fragment.paint.paint_layer_filter_reference_box =
            Some(paint_input_types::FragmentPaintRect {
                offset: Offset { x: 3.0, y: 4.0 },
                size: Size {
                    width: 40.0,
                    height: 50.0,
                },
            });
        fragment.paint.paint_layer_filter_viewport = Some(Size {
            width: 100.0,
            height: 80.0,
        });
        fragment.paint.overflow_x = Overflow::kHidden;
        fragment.paint.overflow_y = Overflow::kHidden;
        fragment.size = Size {
            width: 20.0,
            height: 20.0,
        };
        let mut blur = PaintFilterOperation::default();
        blur.r#type = PaintFilterType::kBlur;
        let cull = PaintRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            Some(cull),
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );
        assert!(node.cull_rect.is_none());
        assert!(node.self_cull_rect.is_none());
        assert!(
            !node
                .cache
                .as_ref()
                .unwrap()
                .children
                .subtree_should_use_infinite_cull_rect
        );
        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                node.properties.nodes.effect.state(access).filter_reference_box,
                Some(PaintRect {
                    x: 1.5,
                    y: 2.0,
                    width: 20.0,
                    height: 25.0,
                })
            );
            assert_eq!(
                node.properties.nodes.effect.state(access).filter_viewport,
                Some(PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: 50.0,
                    height: 40.0,
                })
            );
        });
    }

    #[test]
    fn layout_view_gets_a_paint_offset_translation_slot_at_zero_offset() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_view = true;
        assert!(NeedsPaintOffsetTranslation(
            &fragment,
            fragment.Style()
        ));

        let geometry = ResolveFragmentGeometry(
            &fragment,
            fragment.offset,
            Offset::default(),
            Offset::default(),
        );
        let transforms = &geometry.transforms;
        assert!(geometry.applies_paint_offset_translation);
        assert_eq!(transforms.len(), 1);
        assert_eq!(transforms[0], Default::default());
    }

    #[test]
    fn paint_offset_translation_rounds_in_css_pixels_at_high_dpr() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_view = true;
        fragment.resources = Some(Arc::new(PaintResources {
            device_pixel_ratio: 2.0,
            ..Default::default()
        }));

        let geometry = ResolveFragmentGeometry(
            &fragment,
            fragment.offset,
            Offset { x: 0.3, y: 0.0 },
            Offset::default(),
        );
        let transforms = &geometry.transforms;
        assert_eq!(transforms[0].values[12], 0.0);
        assert_eq!(geometry.paint_offset.x, 0.3);
    }

    #[test]
    fn svg_root_transform_snaps_residual_and_scales_only_document_root() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.source_kind = NodeKind::kSvgRoot;
        fragment.size = Size {
            width: 100.0,
            height: 99.984375,
        };
        fragment.paint.svg_viewport = Some(Default::default());
        let paint_offset = Offset { x: 0.0, y: 0.5 };

        let inline =
            SvgTransformToPixelSnappedBorderBox(&fragment, paint_offset, 1.0)
                .unwrap();
        assert_eq!(inline.values[12], 0.0);
        assert_eq!(inline.values[13], 1.0);
        assert_eq!(inline.values[0], 1.0);
        assert_eq!(inline.values[5], 1.0);

        fragment
            .paint
            .svg_viewport
            .as_mut()
            .unwrap()
            .is_document_element = true;
        let document =
            SvgTransformToPixelSnappedBorderBox(&fragment, paint_offset, 1.0)
                .unwrap();
        assert_eq!(document.values[12], 0.0);
        assert_eq!(document.values[13], 1.0);
        assert_eq!(document.values[0], 1.0);
        assert_eq!(document.values[5], 99.0 / 99.984375);
    }

    #[test]
    fn inline_svg_pixel_snap_adjustment_chooses_uniform_or_nonuniform_scale() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.source_kind = NodeKind::kSvgRoot;
        fragment.paint.svg_viewport = Some(Default::default());
        fragment
            .paint
            .svg_viewport
            .as_mut()
            .unwrap()
            .inline_root_pixel_snapping_scale_adjustment = true;
        fragment.size = Size {
            width: 100.4,
            height: 99.8,
        };

        let uniform = SvgTransformToPixelSnappedBorderBox(
            &fragment,
            Offset::default(),
            1.0,
        )
        .unwrap();
        assert_eq!(uniform.values[0], 100.0 / 100.4);
        assert_eq!(uniform.values[5], 100.0 / 100.4);

        fragment.size = Size {
            width: 1000.4,
            height: 10.4,
        };
        let nonuniform = SvgTransformToPixelSnappedBorderBox(
            &fragment,
            Offset::default(),
            1.0,
        )
        .unwrap();
        assert_eq!(nonuniform.values[0], 1000.0 / 1000.4);
        assert_eq!(nonuniform.values[5], 10.0 / 10.4);
    }

    #[test]
    fn svg_root_transform_snaps_in_artifact_device_space() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.source_kind = NodeKind::kSvgRoot;
        fragment.size = Size {
            width: 100.0,
            height: 100.0,
        };
        fragment.paint.svg_viewport = Some(Default::default());

        let transform = SvgTransformToPixelSnappedBorderBox(
            &fragment,
            Offset { x: 0.0, y: 1314.5 },
            2.0,
        )
        .unwrap();

        assert_eq!(transform.values[13], 1314.5);

        // The LOCAL paint offset snaps in device space.
        let property_space =
            SvgTransformToPixelSnappedBorderBox(&fragment, Offset { x: 0.4, y: 0.4 }, 2.0)
                .unwrap();
        assert_eq!(property_space.values[12], 0.5);
        assert_eq!(property_space.values[13], 0.5);

        fragment.size.width = 0.04;
        fragment
            .paint
            .svg_viewport
            .as_mut()
            .unwrap()
            .is_document_element = true;
        let tiny_document = SvgTransformToPixelSnappedBorderBox(
            &fragment,
            Offset::default(),
            2.0,
        )
        .unwrap();
        assert_eq!(tiny_document.values[0] * fragment.ViewSize().width, 0.5);
    }

    #[test]
    fn sticky_translation_rounds_total_and_retains_local_remainder() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.position = Position::kSticky;
        fragment.paint.sticky_constraint = Some(Default::default());
        fragment.paint.sticky_offset.x = 0.5;

        let geometry = ResolveFragmentGeometry(
            &fragment,
            fragment.offset,
            Offset { x: 0.25, y: 0.0 },
            Offset::default(),
        );
        let transforms = &geometry.transforms;
        assert_eq!(transforms.len(), 2);
        assert_eq!(transforms[1].values[12], 1.0);
        assert_eq!(geometry.sticky_pixel_snap_offset.x, 0.25);
        assert_eq!(geometry.paint_offset.x, -0.25);

        fragment.paint.sticky_offset.x = 0.0;
        let geometry = ResolveFragmentGeometry(
            &fragment,
            fragment.offset,
            Offset { x: -0.5, y: 0.0 },
            Offset::default(),
        );
        let transforms = &geometry.transforms;
        assert_eq!(transforms[1].values[12], 0.0);
        assert_eq!(geometry.sticky_pixel_snap_offset.x, -0.5);
        assert_eq!(geometry.paint_offset.x, -0.5);
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn independent_transform_properties_keep_source_order_and_slots() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;

        assert_eq!(
            TransformPropertyRoles(&fragment, fragment.Style().expect("live source style")),
            vec![
                PaintPropertyRole::Translate,
                PaintPropertyRole::Rotate,
                PaintPropertyRole::Scale,
                PaintPropertyRole::Offset,
                PaintPropertyRole::Transform,
            ]
        );
        let geometry = ResolveFragmentGeometry(
            &fragment,
            fragment.offset,
            Offset::default(),
            Offset::default(),
        );
        let transforms = &geometry.transforms;
        assert!(geometry.applies_paint_offset_translation);
        assert_eq!(transforms.len(), 6);

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );
        assert!(Arc::ptr_eq(
            &node.pre_transform,
            node.paint_offset_translation
                .as_ref()
                .expect("CSS transform properties follow paint-offset translation"),
        ));
        assert!(!Arc::ptr_eq(
            &node.pre_transform,
            &node.properties.nodes.transform,
        ));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn will_change_effects_retain_identity_nodes_and_additional_transform_reason() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.display_item_client_id = 1;

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );
        let roles: Vec<_> = node
            .cache
            .as_ref()
            .unwrap()
            .own_keys
            .iter()
            .map(|(_, key)| key.role)
            .collect();
        assert!(roles.contains(&PaintPropertyRole::Effect));
        assert!(roles.contains(&PaintPropertyRole::Filter));
        paint_artifact::property_cell::with_access(|access| {
            let filter = node.properties.nodes.effect.state(access);
            assert!(filter
                .direct_compositing_reasons
                .Has(foundation::CompositingReason::kWillChangeFilter));
            assert!(filter
                .direct_compositing_reasons
                .Has(foundation::CompositingReason::kWillChangeTransform));
            let effect = filter.parent.as_ref().expect("filter parent effect").state(access);
            assert!(effect
                .direct_compositing_reasons
                .Has(foundation::CompositingReason::kWillChangeOpacity));
            assert!(effect
                .direct_compositing_reasons
                .Has(foundation::CompositingReason::kWillChangeTransform));
        });
    }

    #[test]
    fn printing_does_not_create_a_backdrop_filter_effect() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_printing = true;
        fragment.paint.display_item_client_id = 1;
        use super::paint_property_tree_builder::AppliesBackdropFilter;
        let filters = [PaintFilterOperation::default()];
        assert!(AppliesBackdropFilter(false, &filters));
        assert!(!AppliesBackdropFilter(true, &filters));

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        assert_eq!(node.properties.nodes.effect.id, 0);
        assert!(!node.applies_backdrop_filter);
        assert!(node
            .cache
            .as_ref()
            .unwrap()
            .own_keys
            .iter()
            .all(|(_, key)| key.role != PaintPropertyRole::BackdropFilterClip
                && key.role != PaintPropertyRole::Effect));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn backdrop_effect_appends_foreground_filters_but_not_box_reflection() {
        use paint_artifact::cc::paint::filter_operation::FilterType;

        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.display_item_client_id = 1;
        fragment.size = Size {
            width: 40.0,
            height: 30.0,
        };
        // TODO(LB-fixture): supply backdrop_filters opacity(0.25) on the live ComputedStyle.

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        paint_artifact::property_cell::with_access(|access| {
            let foreground = node.properties.nodes.effect.state(access);
            let backdrop = foreground
                .parent
                .as_ref()
                .expect("foreground filter must follow the primary backdrop effect").state(access);
            let operations = backdrop
                .backdrop_filters
                .canonical()
                .expect("box reflection belongs only to the foreground chain");
            assert_eq!(operations.size(), 2);
            assert_eq!(operations.at(0).r#type(), FilterType::OPACITY);
            assert_eq!(operations.at(1).r#type(), FilterType::GRAYSCALE);
            assert_eq!(
                backdrop.filter_reference_box,
                Some(PaintRect {
                    width: 40.0,
                    height: 30.0,
                    ..PaintRect::default()
                })
            );
            let foreground_operations = foreground
                .filters
                .canonical()
                .expect("resolved box reflection is a canonical reference filter");
            assert_eq!(foreground_operations.size(), 2);
            assert_eq!(foreground_operations.at(0).r#type(), FilterType::GRAYSCALE);
            assert_eq!(foreground_operations.at(1).r#type(), FilterType::REFERENCE);
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn transform_cull_optimization_consumes_the_retained_paint_result() {
        let cull = PaintRect {
            width: 100.0,
            height: 100.0,
            ..PaintRect::default()
        };
        let build = |active_animation, previous_paint_result| {
            let mut fragment = FragmentPaintData::default();
            fragment.paint.has_source = true;
            fragment.paint.establishes_paint_state = true;
            fragment.paint.is_box_model_object = true;
            fragment.size = Size {
                width: 20.0,
                height: 20.0,
            };
            let mut walk = PrePaintTreeWalk::default();
            FragmentPaintPropertyTreeBuilder::new(&mut walk)
                .with_previous_paint_result(previous_paint_result)
                .BuildNode(
                    &fragment,
                    Some(cull),
                    false,
                    PropertyTreeState::default(),
                    None,
                    0,
                    true,
                    true,
                    Offset::default(),
                    false,
                    None,
                    false,
                    None,
                    None,
                    false,
                    false,
                )
        };

        let incomplete = build(false, paint_artifact::PaintResult::kMayBeClippedByCullRect);
        assert!(incomplete.cull_rect.is_some());
        let fully_painted = build(false, paint_artifact::PaintResult::kFullyPainted);
        assert!(fully_painted.cull_rect.is_none());
        assert!(
            !fully_painted
                .cache
                .as_ref()
                .unwrap()
                .children
                .subtree_should_use_infinite_cull_rect
        );
        let active = build(true, paint_artifact::PaintResult::kMayBeClippedByCullRect);
        assert!(active.cull_rect.is_none());
        assert!(
            !active
                .cache
                .as_ref()
                .unwrap()
                .children
                .subtree_should_use_infinite_cull_rect
        );
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn canvas_subtree_rejects_tainted_filters_and_foreground_taint_propagates() {
        let build = |mut fragment: FragmentPaintData| {
            fragment.paint.has_source = true;
            fragment.paint.establishes_paint_state = true;
            fragment.paint.is_box_model_object = true;
            fragment.paint.display_item_client_id = 1;
            fragment.size = Size {
                width: 40.0,
                height: 30.0,
            };
            let mut walk = PrePaintTreeWalk::default();
            FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
                &fragment,
                None,
                false,
                PropertyTreeState::default(),
                None,
                0,
                true,
                true,
                Offset::default(),
                false,
                None,
                false,
                None,
                None,
                false,
                false,
            )
        };
        let mut untainted = FragmentPaintData::default();
        let untainted = build(untainted);
        assert!(!OwnFilterOriginTainted(&untainted));

        let shadow = PaintFilterOperation {
            r#type: PaintFilterType::kDropShadow,
            uses_current_color: true,
            ..Default::default()
        };

        let mut foreground = FragmentPaintData::default();
        let foreground = build(foreground);
        paint_artifact::property_cell::with_access(|access| {
            assert!(foreground.properties.nodes.effect.state(access).filters.origin_tainted());
            assert!(
                foreground
                    .properties
                    .nodes
                    .effect.state(access)
                    .compositor
                    .is_in_tainted_subtree
            );
        });
        assert!(OwnFilterOriginTainted(&foreground));
        assert!(FilterTaintChanged(false, &foreground));
        assert!(FilterTaintChanged(true, &untainted));
        let mut inherited_only = PaintTreeNode::default();
        inherited_only.properties.nodes.effect = foreground.properties.nodes.effect.clone();
        assert!(!OwnFilterOriginTainted(&inherited_only));

        let mut canvas_foreground = FragmentPaintData::default();
        canvas_foreground.paint.canvas_draw_element_enabled = true;
        canvas_foreground.paint.is_in_canvas_subtree = true;
        let canvas_foreground = build(canvas_foreground);
        paint_artifact::property_cell::with_access(|access| {
            assert!(canvas_foreground.properties.nodes.effect.state(access).filters.is_empty());
            assert!(
                !canvas_foreground
                    .properties
                    .nodes
                    .effect.state(access)
                    .compositor
                    .has_filter_info
            );
            assert!(
                !canvas_foreground
                    .properties
                    .nodes
                    .effect.state(access)
                    .compositor
                    .is_in_tainted_subtree
            );
        });

        let mut drawable_canvas = FragmentPaintData::default();
        drawable_canvas
            .paint
            .additional_compositing_reasons
            .Put(foundation::CompositingReason::kCanvasChild);
        // TODO(LB-fixture): supply filters opacity(0.5) on the live ComputedStyle.
        drawable_canvas.paint.scrollbars = Some(Arc::new(ScrollbarPaintData {
            horizontal: Some(ScrollbarPaintAxis::default()),
            uses_overlay_scrollbars: true,
            ..Default::default()
        }));
        let drawable_canvas = build(drawable_canvas);
        paint_artifact::property_cell::with_access(|access| {
            assert!(
                drawable_canvas
                    .properties
                    .nodes
                    .effect.state(access)
                    .compositor
                    .is_in_drawable_canvas_subtree
            );
            let scrollbar_effect = drawable_canvas
                .horizontal_scrollbar_properties
                .as_ref()
                .expect("overlay canvas scrollbar effect")
                .effect.state(access);
            assert!(scrollbar_effect.compositor.is_in_drawable_canvas_subtree);
            assert!(!scrollbar_effect
                .direct_compositing_reasons
                .Has(foundation::CompositingReason::kActiveOpacityAnimation));
        });

        let mut canvas_backdrop = FragmentPaintData::default();
        canvas_backdrop.paint.canvas_draw_element_enabled = true;
        canvas_backdrop.paint.is_in_canvas_subtree = true;
        let canvas_backdrop = build(canvas_backdrop);
        paint_artifact::property_cell::with_access(|access| {
            assert!(canvas_backdrop
                .properties
                .nodes
                .effect.state(access)
                .backdrop_filters
                .is_empty());
            assert!(
                !canvas_backdrop
                    .properties
                    .nodes
                    .effect.state(access)
                    .compositor
                    .has_backdrop_filter_info
            );
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn svg_children_do_not_get_html_paint_offset_translation() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.source_kind = NodeKind::kSvgForeignObject;
        assert!(!NeedsPaintOffsetTranslation(
            &fragment,
            fragment.Style()
        ));
    }

    #[test]
    fn svg_foreign_object_mask_clip_uses_css_descendant_overflow_bounds() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.source_kind = NodeKind::kSvgForeignObject;
        // Layout exports LocalBoundingBoxIncludingSelfPaintingDescendants for
        // a no-clip foreignObject mask. The negative origin and oversized
        // extent represent descendant overflow outside the element itself.
        fragment.paint.css_mask_bounding_box = Some(FragmentPaintRect {
            offset: Offset { x: -8.0, y: -6.0 },
            size: Size {
                width: 140.0,
                height: 120.0,
            },
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 20.0, y: 30.0 };

        assert_eq!(
            node.ResolvedMaskClipRect(),
            Some(PaintRect {
                x: 12.0,
                y: 24.0,
                width: 140.0,
                height: 120.0,
            })
        );
    }

    #[test]
    #[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
    fn svg_clip_path_does_not_reapply_parent_paint_offset() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.size = Size {
            width: 100.0,
            height: 60.0,
        };

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                node.properties.nodes.clip.state(access).rect,
                Some(PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 60.0,
                })
            );
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
    fn svg_clip_path_stroke_box_requires_exact_layout_geometry() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.size = Size {
            width: 100.0,
            height: 60.0,
        };

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                node.properties.nodes.clip.state(access).clip_path_error.as_deref(),
                Some("exact SVG stroke-box geometry is not exported by Layout")
            );
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
    fn geometry_box_clip_path_uses_contoured_border_geometry() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.size = Size {
            width: 100.0,
            height: 60.0,
        };

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        paint_artifact::property_cell::with_access(|access| {
            assert!(node.properties.nodes.clip.state(access).clip_path_error.is_none());
            assert!(!node.local_clip_path.is_empty());
            assert_eq!(
                node.properties.nodes.clip.state(access).rect,
                Some(PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 60.0,
                })
            );
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn geometry_box_clip_path_rejects_unrepresented_corner_curvature() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.size = Size {
            width: 100.0,
            height: 60.0,
        };

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                node.properties.nodes.clip.state(access).clip_path_error.as_deref(),
                Some("clip-path geometry-box with non-round corner-shape")
            );
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): the clip-path is read from a live source style"]
    fn unavailable_shape_clip_path_does_not_become_none_or_a_fabricated_path() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.size = Size {
            width: 100.0,
            height: 60.0,
        };

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );

        assert!(node.applies_clip_path);
        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                node.properties.nodes.clip.state(access).clip_path_error.as_deref(),
                Some("clip-path shape()/ray() is unsupported")
            );
        });
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn direct_reason_on_layout_inline_requires_self_painting_layer() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_inline = true;
        assert!(!NeedsPaintOffsetTranslation(
            &fragment,
            fragment.Style()
        ));
        fragment.paint.paint_layer_is_self_painting = true;
        assert!(NeedsPaintOffsetTranslation(
            &fragment,
            fragment.Style()
        ));
    }

    #[test]
    fn svg_root_overflow_clip_follows_computed_overflow() {
        let mut svg = FragmentPaintData::default();
        svg.paint.has_source = true;
        svg.paint.establishes_paint_state = true;
        svg.paint.source_kind = NodeKind::kSvgRoot;
        svg.paint.is_layout_box = true;

        // Chromium's NeedsOverflowClip(LayoutSVGRoot) permits outermost SVG
        // ink overflow when the computed overflow axes are visible.
        assert!(!ClipsOverflow(&svg));
        svg.paint.overflow_x = Overflow::kHidden;
        svg.paint.overflow_y = Overflow::kHidden;
        svg.paint.should_clip_overflow_along_either_axis = true;
        svg.paint.should_clip_overflow_along_both_axes = true;
        assert!(ClipsOverflow(&svg));
    }

    #[test]
    fn replaced_image_without_rounding_does_not_create_redundant_overflow_clip() {
        let mut image = FragmentPaintData::default();
        image.paint.has_source = true;
        image.paint.establishes_paint_state = true;
        image.paint.is_layout_box = true;
        image.paint.replaced_content =
            Some(layout::result::ReplacedContentPaintData {
                respects_css_overflow: false,
                clips_to_content_box: true,
                is_image: true,
                ..Default::default()
            });
        assert!(!NeedsOverflowClip(&image));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn inner_border_radius_clip_precedes_rectangular_overflow_clip() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_box = true;
        fragment.paint.should_clip_overflow_along_either_axis = true;
        fragment.paint.should_clip_overflow_along_both_axes = true;
        fragment.paint.display_item_client_id = 1;
        fragment.paint.overflow_x = Overflow::kHidden;
        fragment.paint.overflow_y = Overflow::kHidden;
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        let radius = paint_input_types::paint_input::PaintCornerRadius { x: 8.0, y: 8.0 };

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );
        let roles: Vec<_> = node
            .cache
            .as_ref()
            .unwrap()
            .own_keys
            .iter()
            .map(|(_, key)| key.role)
            .collect();
        let inner = roles
            .iter()
            .position(|role| *role == PaintPropertyRole::InnerBorderRadiusClip)
            .unwrap();
        let overflow = roles
            .iter()
            .position(|role| *role == PaintPropertyRole::OverflowClip)
            .unwrap();
        assert!(inner < overflow);
        assert!(node.local_inner_border_radius_clip.is_some());
        assert!(node.local_inner_border_radius_radii.HasRadius());
        paint_artifact::property_cell::with_access(|access| {
            assert!(!node.contents_properties.nodes.clip.state(access).radii.HasRadius());
            assert!(node
                .contents_properties
                .nodes
                .clip.state(access)
                .parent
                .as_ref()
                .is_some_and(|clip| clip.state(access).radii.HasRadius()));
        });
    }

    #[test]
    fn overflow_controls_outside_border_get_their_own_clip_slot() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_box = true;
        fragment.paint.display_item_client_id = 1;
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        for scrollbars in [
            ScrollbarPaintData {
                vertical: Some(ScrollbarPaintAxis {
                    track_offset: Offset { x: 95.0, y: 0.0 },
                    track_size: Size {
                        width: 10.0,
                        height: 80.0,
                    },
                    ..Default::default()
                }),
                ..Default::default()
            },
            // PaintLayerScrollableArea::ScrollCornerAndResizerRect() falls
            // back to the pointer resizer when there is no scroll corner.
            ScrollbarPaintData {
                resizer_pointer_offset: Offset { x: 95.0, y: 65.0 },
                resizer_pointer_size: Size {
                    width: 10.0,
                    height: 15.0,
                },
                ..Default::default()
            },
        ] {
            fragment.paint.scrollbars = Some(Arc::new(scrollbars));
            let mut walk = PrePaintTreeWalk::default();
            let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
                &fragment,
                None,
                false,
                PropertyTreeState::default(),
                None,
                0,
                true,
                true,
                Offset::default(),
                false,
                None,
                false,
                None,
                None,
                false,
                false,
            );
            assert!(node.overflow_controls_properties.is_some());
            assert!(node
                .cache
                .as_ref()
                .unwrap()
                .own_keys
                .iter()
                .any(|(_, key)| { key.role == PaintPropertyRole::OverflowControlsClip }));
        }
    }

    #[test]
    fn scroll_translation_uses_position_and_child_paint_offset_uses_origin() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_box_model_object = true;
        fragment.paint.is_layout_box = true;
        fragment.paint.scroll_offset = Offset { x: 7.0, y: 11.0 };
        fragment.paint.scroll_container = Some(ScrollContainerPaintData {
            compositor_element_id: Default::default(),
            scrollable_axes: [true, true],
            scroll_origin: Offset { x: 40.0, y: 30.0 },
            scroll_position: Offset { x: 47.0, y: 41.0 },
            background_needs_repaint_on_scroll: Some(false),
            prefers_non_composited_scrolling: Some(false),
            scroll_snap_type: Some(Default::default()),
            container_rect: Default::default(),
            scrolling_background_visual_rect: Default::default(),
            minimum_scroll_offset: Offset::default(),
            maximum_scroll_offset: Offset { x: 100.0, y: 80.0 },
            user_scrollable_horizontal: true,
            user_scrollable_vertical: true,
            scrolling_background_client_id: 0,
            scrolling_background_client_invalidation_reason: None,
            scrolling_background_client_is_cacheable: true,
            scrolling_background_client_is_just_created: std::cell::Cell::new(false),
        });

        let mut walk = PrePaintTreeWalk::default();
        let node = FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
            &fragment,
            None,
            false,
            PropertyTreeState::default(),
            None,
            0,
            true,
            true,
            Offset::default(),
            false,
            None,
            false,
            None,
            None,
            false,
            false,
        );
        let translation = paint_artifact::property_cell::with_access(|access| {
            let matrix = &node.contents_properties.nodes.transform.state(access).matrix;
            (matrix.values[12], matrix.values[13])
        });
        assert_eq!(translation, (-47.0, -41.0));

        let child_context = &node.cache.as_ref().unwrap().children;
        assert_eq!(child_context.paint_offset, Offset { x: 40.0, y: 30.0 });
        let mut child = FragmentPaintData::default();
        child.offset = Offset { x: 5.0, y: 6.0 };
        let geometry = ResolveFragmentGeometry(
            &child,
            child.offset,
            child_context.paint_offset,
            Offset::default(),
        );
        assert_eq!(geometry.paint_offset, Offset { x: 45.0, y: 36.0 });
        assert_eq!(
            (
                geometry.paint_offset.x + translation.0,
                geometry.paint_offset.y + translation.1,
            ),
            (-2.0, -5.0)
        );
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn scroll_node_uses_source_composited_scrolling_preference() {
        fn build(
            prefers_non_composited: bool,
            force_preferred: bool,
        ) -> Box<PaintTreeNode<'static>> {
            let mut fragment = FragmentPaintData::default();
            fragment.paint.has_source = true;
            fragment.paint.establishes_paint_state = true;
            fragment.paint.is_box_model_object = true;
            fragment.paint.is_layout_box = true;
            fragment.paint.should_clip_overflow_along_either_axis = true;
            fragment.paint.should_clip_overflow_along_both_axes = true;
            fragment.paint.overflow_x = Overflow::kAuto;
            fragment.paint.overflow_y = Overflow::kAuto;
            fragment.size = Size {
                width: 100.0,
                height: 80.0,
            };
            fragment.paint.scroll_size = Size {
                width: 200.0,
                height: 160.0,
            };
            fragment.paint.scroll_container =
                Some(layout::result::ScrollContainerPaintData {
                    compositor_element_id: Default::default(),
                    scrollable_axes: [true, true],
                    scroll_origin: Offset::default(),
                    scroll_position: fragment.paint.ScrollOffset(),
                    background_needs_repaint_on_scroll: Some(false),
                    prefers_non_composited_scrolling: Some(prefers_non_composited),
                    scroll_snap_type: Some(Default::default()),
                    container_rect: Default::default(),
                    scrolling_background_visual_rect: Default::default(),
                    minimum_scroll_offset: Offset::default(),
                    maximum_scroll_offset: Offset { x: 100.0, y: 80.0 },
                    user_scrollable_horizontal: true,
                    user_scrollable_vertical: true,
                    scrolling_background_client_id: 0,
                    scrolling_background_client_invalidation_reason: Some(
                        foundation::PaintInvalidationReason::kNone,
                    ),
                    scrolling_background_client_is_cacheable: true,
                    scrolling_background_client_is_just_created: std::cell::Cell::new(false),
                });

            let mut walk = PrePaintTreeWalk::default();
            Box::new(FragmentPaintPropertyTreeBuilder::new(&mut walk).BuildNode(
                &fragment,
                None,
                false,
                PropertyTreeState::default(),
                None,
                0,
                true,
                true,
                Offset::default(),
                false,
                None,
                false,
                None,
                None,
                false,
                false,
            ))
        }

        let not_preferred = build(true, false);
        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                not_preferred
                    .contents_properties
                    .nodes
                    .nearest_scroll()
                    .expect("scroll node").state(access)
                    .compositor
                    .composited_scrolling_preference,
                paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::NotPreferred
            );
        });

        let preferred = build(true, true);
        paint_artifact::property_cell::with_access(|access| {
            assert_eq!(
                preferred
                    .contents_properties
                    .nodes
                    .nearest_scroll()
                    .expect("scroll node").state(access)
                    .compositor
                    .composited_scrolling_preference,
                paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::Preferred
            );
        });
    }

    #[test]
    fn clip_shapes_resolve_percentages_and_polygon_rounding() {
        let circle = ClipPathPaint {
            circle: Some(ClipPathCircle {
                center_x: ClipPathLength {
                    pixels: 0.0,
                    percentage: 50.0,
                },
                center_y: ClipPathLength {
                    pixels: 0.0,
                    percentage: 50.0,
                },
                radius: ClipPathShapeRadius {
                    kind: ClipPathRadiusKind::kValue,
                    value: ClipPathLength {
                        pixels: 0.0,
                        percentage: 25.0,
                    },
                },
            }),
            ..ClipPathPaint::default()
        };
        let mut path = Vec::new();
        let bounds = ResolveClipPath(
            &circle,
            Offset { x: 10.0, y: 20.0 },
            Size {
                width: 100.0,
                height: 100.0,
            },
            1.0,
            &mut path,
        );
        assert_eq!(
            bounds,
            PaintRect {
                x: 35.0,
                y: 45.0,
                width: 50.0,
                height: 50.0
            }
        );
        assert_eq!(
            path.iter()
                .filter(|command| command.verb == PaintPathVerb::kConicTo)
                .count(),
            4
        );

        let mut polygon = ClipPathPaint {
            polygon_rounding_radius: Some(ClipPathLength {
                pixels: 10.0,
                percentage: 0.0,
            }),
            ..ClipPathPaint::default()
        };
        polygon.commands = [
            (PaintPathVerb::kMoveTo, Offset { x: 0.0, y: 0.0 }),
            (PaintPathVerb::kLineTo, Offset { x: 100.0, y: 0.0 }),
            (PaintPathVerb::kLineTo, Offset { x: 100.0, y: 100.0 }),
            (PaintPathVerb::kLineTo, Offset { x: 0.0, y: 100.0 }),
        ]
        .into_iter()
        .map(|(verb, point)| PaintPathCommand {
            verb,
            point,
            ..PaintPathCommand::default()
        })
        .chain([PaintPathCommand {
            verb: PaintPathVerb::kClose,
            ..PaintPathCommand::default()
        }])
        .collect();
        path.clear();
        ResolveClipPath(
            &polygon,
            Offset::default(),
            Size {
                width: 100.0,
                height: 100.0,
            },
            1.0,
            &mut path,
        );
        assert_eq!(path[0].point, Offset { x: 0.0, y: 50.0 });
        assert_eq!(
            path.iter()
                .filter(|command| command.verb == PaintPathVerb::kConicTo)
                .count(),
            4
        );
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn svg_bitmap_mask_retains_orientation_and_no_clip_painting_area() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.paint.svg_shape = Some(Arc::new(SvgShapeData {
            geometry: SvgShapeGeometry::kRectangle,
            bounds_offset: Offset { x: 3.0, y: 4.0 },
            bounds_width: 10.0,
            bounds_height: 20.0,
            ..SvgShapeData::default()
        }));
        fragment.paint.ink_overflow = Some(FragmentPaintRect {
            offset: Offset { x: 1.0, y: 2.0 },
            size: Size {
                width: 30.0,
                height: 40.0,
            },
        });
        fragment.resources = Some(Arc::new(PaintResources {
            fonts: Default::default(),
            font_outlines: None,
            images: vec![image_resource::PaintImage {
                id: 9,
                width: 2,
                height: 1,
                orientation: image_resource::ImageOrientation::kRotate90,
                content: image_resource::PaintImageContent::bitmap(vec![255_u8; 2 * 1 * 4]),
                ..Default::default()
            }].into(),
            canvases: Default::default(),
            device_pixel_ratio: 1.0,
            preferred_color_scheme: 0,
            layout_zoom_factor: 1.0,
            base_background_color: Default::default(),
            paints_opaque_base_background: false,
            should_clear_document_background: true,
            viewport: None,
        }));
        let layer = PaintMaskLayer {
            image_state: PaintMaskImageState::kReady,
            image: BackgroundImageLayer {
                resource_id: 9,
                origin: BackgroundBox::kFillBox,
                clip: BackgroundBox::kNoClip,
                ..BackgroundImageLayer::default()
            },
            ..PaintMaskLayer::default()
        };

        let resolved = ResolveMaskLayers(
            &fragment,
            fragment.resources.as_deref(),
            Offset { x: 10.0, y: 20.0 },
            1.0,
            &[layer],
        );
        assert_eq!(resolved.len(), 1);
        assert_eq!(
            resolved[0].image_orientation,
            image_resource::ImageOrientation::kRotate90
        );
        assert_eq!(
            resolved[0].source_rect,
            PaintRect {
                width: 1.0,
                height: 2.0,
                ..PaintRect::default()
            }
        );
        assert!(!resolved[0].has_clip);
        assert_eq!(
            resolved[0].clip_rect,
            PaintRect {
                x: 11.0,
                y: 22.0,
                width: 30.0,
                height: 40.0,
            }
        );
    }

    #[test]
    fn generated_mask_image_retains_its_tile_as_the_classifier_source_rect() {
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 40.0,
            height: 30.0,
        };
        let layer = PaintMaskLayer {
            image: BackgroundImageLayer {
                shader: Some(Arc::new(PaintShader {
                    stops: vec![
                        PaintColorStop {
                            offset: 0.0,
                            ..Default::default()
                        },
                        PaintColorStop {
                            offset: 1.0,
                            ..Default::default()
                        },
                    ],
                    ..PaintShader::default()
                })),
                can_render: true,
                ..BackgroundImageLayer::default()
            },
            ..PaintMaskLayer::default()
        };

        let resolved = ResolveMaskLayers(
            &fragment,
            fragment.resources.as_deref(),
            Offset::default(),
            1.0,
            &[layer],
        );
        assert_eq!(resolved.len(), 1);
        assert!(resolved[0].paint_shader.is_some());
        assert_eq!(resolved[0].source_rect.width, resolved[0].tile_rect.width);
        assert_eq!(resolved[0].source_rect.height, resolved[0].tile_rect.height);
        assert!(resolved[0].source_rect.width > 0.0);
        assert!(resolved[0].source_rect.height > 0.0);
    }

    #[test]
    fn css_mask_clip_is_pixel_snapped_in_property_space() {
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 160.0,
            height: 28.0,
        };
        let layer = PaintMaskLayer {
            image_state: PaintMaskImageState::kInvalid,
            image: BackgroundImageLayer {
                origin: BackgroundBox::kBorderBox,
                clip: BackgroundBox::kBorderBox,
                ..BackgroundImageLayer::default()
            },
            ..PaintMaskLayer::default()
        };

        let resolved = ResolveMaskLayers(
            &fragment,
            fragment.resources.as_deref(),
            Offset {
                x: 534.328125,
                y: 145.4375,
            },
            1.0,
            &[layer],
        );

        assert_eq!(
            resolved[0].clip_rect,
            PaintRect {
                x: 534.0,
                y: 145.0,
                width: 160.0,
                height: 28.0,
            }
        );
    }

    #[test]
    fn css_mask_property_clip_encloses_fractional_border_box() {
        assert_eq!(
            EnclosingMaskClipRect(PaintRect {
                x: 534.328125,
                y: 145.4375,
                width: 160.0,
                height: 28.0,
            }),
            PaintRect {
                x: 534.0,
                y: 145.0,
                width: 161.0,
                height: 29.0,
            }
        );
    }

    #[test]
    fn css_no_clip_mask_uses_source_maximum_region_without_clipping() {
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.paint.css_mask_bounding_box = Some(FragmentPaintRect {
            offset: Offset { x: -7.0, y: -9.0 },
            size: Size {
                width: 140.0,
                height: 120.0,
            },
        });
        let layer = PaintMaskLayer {
            image_state: PaintMaskImageState::kInvalid,
            image: BackgroundImageLayer {
                origin: BackgroundBox::kContentBox,
                clip: BackgroundBox::kNoClip,
                ..BackgroundImageLayer::default()
            },
            ..PaintMaskLayer::default()
        };

        let resolved = ResolveMaskLayers(
            &fragment,
            fragment.resources.as_deref(),
            Offset { x: 20.0, y: 30.0 },
            1.0,
            &[layer],
        );
        assert_eq!(resolved.len(), 1);
        assert!(!resolved[0].has_clip);
        assert_eq!(
            resolved[0].clip_rect,
            PaintRect {
                x: 13.0,
                y: 21.0,
                width: 140.0,
                height: 120.0,
            }
        );

        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 20.0, y: 30.0 };
        node.mask_layers = resolved;
        assert_eq!(
            node.ResolvedMaskClipRect(),
            Some(PaintRect {
                x: 13.0,
                y: 21.0,
                width: 140.0,
                height: 120.0,
            })
        );
    }

    #[test]
    fn fieldset_css_mask_uses_the_legend_contracted_border_box() {
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.paint.fieldset = Some(Arc::new(FieldsetPaintData {
            border_outsets: paint_input_types::layout_input::Edges {
                top: 7.0,
                right: 4.0,
                bottom: 3.0,
                left: 6.0,
            },
            ..FieldsetPaintData::default()
        }));
        fragment.paint.border.top = 4.0;
        fragment.paint.border.right = 3.0;
        fragment.paint.border.bottom = 5.0;
        fragment.paint.border.left = 2.0;
        fragment.paint.padding.top = 8.0;
        fragment.paint.padding.right = 7.0;
        fragment.paint.padding.bottom = 9.0;
        fragment.paint.padding.left = 6.0;
        fragment.content_size = Size {
            width: 72.0,
            height: 44.0,
        };
        let layer = PaintMaskLayer {
            image_state: PaintMaskImageState::kInvalid,
            image: BackgroundImageLayer {
                origin: BackgroundBox::kBorderBox,
                clip: BackgroundBox::kContentBox,
                ..BackgroundImageLayer::default()
            },
            ..PaintMaskLayer::default()
        };

        let resolved = ResolveMaskLayers(
            &fragment,
            fragment.resources.as_deref(),
            Offset { x: 20.0, y: 30.0 },
            1.0,
            &[layer],
        );

        assert_eq!(resolved.len(), 1);
        assert_eq!(
            resolved[0].clip_rect,
            PaintRect {
                x: 34.0,
                y: 49.0,
                width: 72.0,
                height: 44.0,
            }
        );
    }
}
