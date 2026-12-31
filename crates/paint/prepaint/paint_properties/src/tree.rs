use crate::*;

// Source: paint_property_tree_builder.cc:935-937,1286-1288. IDs come from the
// original FragmentData/box owner, never a dump-local property label.
pub(crate) fn TransformCompositorState(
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
pub(crate) fn ScrollElementIdForStickyClient(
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

pub(crate) fn StickyElementIdForClient(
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

pub(crate) fn BuildCompositorStickyConstraint(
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
pub(crate) fn EffectCompositorState(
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
    pub cache: Option<NodeCache>,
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
    pub cull_decision_inputs: prepaint_data::cull::CullRectDecisionInputs,
    /// Whether ApplyPaintProperties expanded the self and the contents cull
    /// rect (CullRect::ApplyPaintProperties' return value); trace input only.
    pub cull_rect_expanded: (bool, bool),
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
    pub fn WithProperties(properties: PropertyTreeState) -> Self {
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
    /// The enclosing walk retains the source lease throughout all uses of this node.
    pub fn BindSource(&mut self, cursor: Option<PaintFragmentCursor<'static>>, scope: Option<u32>) {
        self.source_cursor = cursor;
        self.display_item_fragment = scope;
    }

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
pub struct CanvasContentsContext {
    pub layout_object: usize,
    pub properties: PropertyTreeState,
}

/// Source: PaintPropertyTreeBuilderFragmentContext (paint_property_tree_
/// builder.h) as the paint parent hands it to this object, before its own
/// UpdateForSelf: the current paint offset, property nodes and the
/// containing-block / 3D / subpixel / cull state the builder threads through.
#[derive(Clone)]
pub struct InheritedContext {
    pub inside_blocking_wheel_event_handler: bool,
    pub blocking_wheel_event_handler_changed: bool,
    /// context_.current.paint_offset before this object's UpdatePaintOffset:
    /// LOCAL to the inherited transform (`properties.nodes.transform`).
    pub paint_offset: Offset,
    /// The paint parent's contents cull rect (CullRectUpdater), in the
    /// inherited transform space; None is infinite.
    pub cull: Option<PaintRect>,
    /// Not Chromium: see RechromPaintData::fixed_background_acts_as_scroll.
    pub fixed_background_acts_as_scroll: bool,
    pub properties: PropertyTreeState,
    pub canvas_contents: Option<CanvasContentsContext>,
    pub rendering_context_id: u64,
    pub should_flatten_inherited_transform: bool,
    pub can_inherit_backface_visibility: bool,
    pub directly_composited_container_paint_offset_subpixel_delta: Offset,
    pub subtree_should_use_infinite_cull_rect: bool,
    pub root: bool,
    pub flex_or_grid_item: bool,
}

/// The context an object hands its children (UpdateForChildren's output):
/// the same Chromium fields as InheritedContext, advanced past the object's
/// own nodes. A build produces it; a visit that needs no property update
/// derives it from the object's FragmentData (DeriveChildContext).
#[derive(Clone)]
pub struct ChildContext {
    pub inside_blocking_wheel_event_handler: bool,
    pub blocking_wheel_event_handler_changed: bool,
    /// The children's context_.current.paint_offset (ChildGeometryOrigin),
    /// LOCAL to `properties.nodes.transform`.
    pub paint_offset: Offset,
    /// The object's contents cull rect; None is infinite.
    pub cull: Option<PaintRect>,
    pub fixed_background_acts_as_scroll: bool,
    pub properties: PropertyTreeState,
    pub canvas_contents: Option<CanvasContentsContext>,
    pub rendering_context_id: u64,
    pub should_flatten_inherited_transform: bool,
    pub can_inherit_backface_visibility: bool,
    pub directly_composited_container_paint_offset_subpixel_delta: Offset,
    pub subtree_should_use_infinite_cull_rect: bool,
    pub flex_or_grid_items: bool,
}

/// The PaintPropertyTreeBuilder output contexts of one visit. Walk-local:
/// the PaintTreeNode that carries it lives for the visit only (Chromium's
/// PaintPropertyTreeBuilderContext is a stack value of PrePaintTreeWalk::
/// Walk, pre_paint_tree_walk.cc:1470-1590).
pub struct NodeCache {
    /// Only the incoming cull rect is needed after property construction.
    pub inherited_cull: Option<PaintRect>,
    /// The context its children inherit (UpdateForChildren's output).
    pub children: ChildContext,
    /// The maximum change the in-place `Update` of this object's own
    /// property slots reported (PaintPropertyTreeBuilder `properties_changed_`).
    pub own_change: PaintPropertyChangeType,
    /// The ObjectPaintProperties slots this build registered.
    pub own_keys: Vec<(u64, PaintPropertyKey)>,
}

/// The slot ids a builder state names are its nodes' ids (the resident
/// ObjectPaintProperties nodes), and its scroll id is the nearest scroll.
pub fn SyncPropertyIds(state: &mut PropertyTreeState) {
    state.transform_id = state.nodes.transform.id;
    state.clip_id = state.nodes.clip.id;
    state.effect_id = state.nodes.effect.id;
    state.scroll_id = state.nodes.nearest_scroll().map_or(0, |scroll| scroll.id);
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

/// The LayoutUnit form PaintPropertyTreeBuilder::WriteFragmentData stores
/// (`SetPaintOffset(context_.current.paint_offset)`) of an exact offset, so
/// the invalidators compare values in FragmentData::PaintOffset()'s units.
pub fn LayoutUnitPaintOffset(offset: Offset) -> Offset {
    Offset {
        x: foundation::LayoutUnit::FromDoubleRound(offset.x).ToDouble(),
        y: foundation::LayoutUnit::FromDoubleRound(offset.y).ToDouble(),
    }
}

impl PaintTreeNode<'_> {
    /// The LOCAL FragmentData::PaintOffset() this node's build writes
    /// (`SetPaintOffset(context_.current.paint_offset)`), in LayoutUnits.
    pub fn LocalPaintOffset(&self) -> Offset {
        LayoutUnitPaintOffset(self.ExactLocalPaintOffset())
    }
}
