//! Fragment paint-property tree construction.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/paint_property_tree_builder.{h,cc}`.

use super::*;

use crate::compositing_reason_finder::CompositingReasonFinder;
use crate::fragment_data::PrePaintFragmentData;
use crate::object_paint_properties::{ObjectPaintPropertySlot, PaintPropertySlotNodeRef};

// Source: core/paint/paint_property_tree_builder.cc ToCCOverscrollBehaviorType,
// over the cc::OverscrollBehavior value the scroll node carries.
fn ToCcOverscrollBehaviorType(
    behavior: style_values::EOverscrollBehavior,
) -> paint_artifact::paint_property_tree::LayoutOverscrollBehavior {
    use paint_artifact::paint_property_tree::LayoutOverscrollBehavior;
    match behavior {
        style_values::EOverscrollBehavior::kAuto => LayoutOverscrollBehavior::kAuto,
        style_values::EOverscrollBehavior::kContain => LayoutOverscrollBehavior::kContain,
        style_values::EOverscrollBehavior::kNone => LayoutOverscrollBehavior::kNone,
        style_values::EOverscrollBehavior::kChain => LayoutOverscrollBehavior::kChain,
    }
}

// Source: core/paint/paint_property_tree_builder.cc:499-530. The Layout
// boundary materializes ScrollContainerPaintData from the source predicate,
// including root-scroller, non-zero-position and non-propagating cases.
fn NeedsScrollAndScrollTranslation(fragment: &FragmentPaintData) -> bool {
    fragment.GetLayoutObject().is_some_and(LayoutObject::IsOverscrollContainer) || fragment.ViewHasScrollContainer()
}

// Source: paint_property_tree_builder.cc UpdateFilter, which stores
// `PaintLayer::FilterOperationsIncludingReflection()` (the object's
// `StyleRef().Filter()` plus its -webkit-box-reflect) in the Filter node.
// Converted only while the node updates. SVG reference filter graphs and the
// reflection mask image are the fragment's document resources
// (FragmentPaintData::FilterOperations).
fn StyleFilterOperations(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    resources: Option<&PaintResources>,
) -> Vec<PaintFilterOperation> {
    if !style.HasFilter() && !style.HasBoxReflect() {
        return Vec::new();
    }
    if style.HasReferenceFilter() || style.HasBoxReflect() {
        return fragment.FilterOperations(resources);
    }
    layout_style_paint::style_paint_values::Filters(style, style.Filter())
}

// Source: paint_property_tree_builder.cc UpdateEffect, backdrop filter from
// `StyleRef().BackdropFilter()`.
fn StyleBackdropFilterOperations(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
) -> Vec<PaintFilterOperation> {
    if !style.HasBackdropFilter() {
        return Vec::new();
    }
    if style.BackdropFilter().HasReferenceFilter() {
        return fragment.BackdropFilterOperations();
    }
    layout_style_paint::style_paint_values::Filters(style, style.BackdropFilter())
}

// Source: paint_property_tree_builder.cc UpdateEffect / CSSMaskPainter over
// `StyleRef().MaskLayers()`; local SVG masks bind the document's
// LayoutSVGResourceMasker (FragmentPaintData::MaskLayers).
fn StyleMaskLayers(fragment: &FragmentPaintData, style: &ComputedStyle) -> Vec<PaintMaskLayer> {
    if !style.MaskLayers().AnyLayerHasImage() {
        return Vec::new();
    }
    let layers = layout_style_paint::style_paint_values::Masks(style);
    if layers.iter().any(|layer| layer.svg_reference.is_some()) {
        return fragment.MaskLayers();
    }
    layers
}

// Source: core/paint/paint_property_tree_builder.cc,
// NeedsEffectIgnoringClipPathAnd2DScale(). Isolation establishes the boundary
// for descendant blending, but does not by itself require an Effect/saveLayer.
fn NeedsCssBlendEffect(
    blend_mode: PaintBlendMode,
    is_paint_layer: bool,
    is_stacking_context: bool,
    has_non_isolated_blending_descendant: bool,
) -> bool {
    blend_mode != PaintBlendMode::kNormal
        || (is_paint_layer && is_stacking_context && has_non_isolated_blending_descendant)
}

pub(super) struct PaintPropertyTreeBuilder<'a> {
    /// The walk owns the ObjectPaintProperties slots this builder updates in
    /// place. The builder holds no property proof across a build: each read
    /// takes the shared proof for its expression and each slot `Update` the
    /// exclusive one (`PrePaintTreeWalk::Update*Property`).
    walk: &'a mut PrePaintTreeWalk,
    previous_paint_result: paint_artifact::PaintResult,
    // The node's offset in its paint-tree parent from its source cursor;
    // fixtures without a cursor use their recorded offset.
    link_offset: Option<Offset>,
    // The context_.current.paint_offset the paint parent handed this object
    // (LOCAL to the inherited transform); fixtures without one start from
    // their flat offset in a paint space without delta.
    parent_paint_offset: Option<Offset>,
    // The node's source cursor, through which it reads its document's paint
    // resources while it is built; fixtures without a cursor keep theirs.
    source_cursor: Option<PaintFragmentCursor<'static>>,
    // S2 dual-write: where this build's registrations start in the walk's
    // `own_key_log`, and the live node each registered fragment slot holds
    // after its `Update*Property`, in update order. BuildNode adopts these
    // same `Arc`s into the occurrence's ObjectPaintProperties.
    own_key_start: usize,
    own_slot_nodes: Vec<(ObjectPaintPropertySlot, PaintPropertySlotNodeRef)>,
    // The mask-image opacity suppression this build stored in its Effect
    // node, written to the occurrence's FragmentData with the slots.
    mask_suppresses_opacity: bool,
}

impl<'a> PaintPropertyTreeBuilder<'a> {
    pub(super) fn new(walk: &'a mut PrePaintTreeWalk) -> Self {
        Self {
            walk,
            previous_paint_result: paint_artifact::PaintResult::kMayBeClippedByCullRect,
            link_offset: None,
            parent_paint_offset: None,
            source_cursor: None,
            own_key_start: 0,
            own_slot_nodes: Vec::new(),
            mask_suppresses_opacity: false,
        }
    }

    /// The ObjectPaintProperties slot that this build's `RegisterProperty`
    /// gave the node id `id`, if it is a fragment-owned slot. Unowned nodes
    /// (no DisplayItemClient) and the frame-level viewport roles have none.
    fn OwnPropertySlot(&self, id: u64) -> Option<ObjectPaintPropertySlot> {
        let (_, key) = self.walk.own_key_log[self.own_key_start..]
            .iter()
            .rev()
            .find(|(own_id, _)| *own_id == id)?;
        match key.owner {
            PaintPropertyOwner::Fragment { .. } => ObjectPaintPropertySlot::FromRole(key.role),
            _ => None,
        }
    }

    // Source: paint_property_tree_builder.cc OnUpdateTransform / OnUpdateClip
    // / OnUpdateEffect / OnUpdateScroll around ObjectPaintProperties::Update*
    // (object_paint_properties.h:68-87,528-551). The walk's keyed store still
    // performs the update and its change bookkeeping; the resulting live node
    // is recorded for the occurrence's slot so both name the same node.
    fn UpdateTransformProperty(
        &mut self,
        node: TransformPaintPropertyNode,
    ) -> Arc<TransformPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.walk.UpdateTransformProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Transform(node.clone())));
        }
        node
    }

    fn UpdateClipProperty(&mut self, node: ClipPaintPropertyNode) -> Arc<ClipPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.walk.UpdateClipProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Clip(node.clone())));
        }
        node
    }

    fn UpdateEffectProperty(
        &mut self,
        node: EffectPaintPropertyNode,
    ) -> Arc<EffectPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.walk.UpdateEffectProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Effect(node.clone())));
        }
        node
    }

    fn UpdateScrollProperty(
        &mut self,
        node: ScrollPaintPropertyNode,
    ) -> Arc<ScrollPaintPropertyNode> {
        let slot = self.OwnPropertySlot(node.id);
        let node = self.walk.UpdateScrollProperty(node);
        if let Some(slot) = slot {
            self.own_slot_nodes
                .push((slot, PaintPropertySlotNodeRef::Scroll(node.clone())));
        }
        node
    }

    /// S2 dual-write of this build into the occurrence's PrePaint
    /// FragmentData (fragment_data.h:32-38,104-155): the LOCAL PaintOffset,
    /// the ObjectPaintProperties slots (the same live nodes the keyed store
    /// holds) and LocalBorderBoxProperties. A cursor without a result state
    /// (hand-built fixtures) has no slot.
    fn WriteFragmentData(
        &mut self,
        local_paint_offset: Offset,
        local_border_box_properties: &paint_artifact::paint_property_tree::PropertyTreeState,
    ) {
        let Some(slot) = self.source_cursor.and_then(|cursor| cursor.PrePaintSlot()) else {
            self.own_slot_nodes.clear();
            return;
        };
        // SAFETY: BuildNode is the occurrence's single PrePaint writer while
        // UpdateNode visits it; no reference into the slot is live here.
        let data = unsafe { slot.Ensure::<PrePaintFragmentData>() };
        // Source: paint_property_tree_builder.cc:3957 UpdatePaintOffset and
        // 4143-4168 UpdateForObjectLocation, which ends in
        // `fragment_data_.SetPaintOffset(context_.current.paint_offset)`:
        // a LayoutUnit PhysicalOffset in the space of the local border box
        // transform node (after PaintOffsetTranslation and sticky resets).
        data.SetPaintOffset(foundation::PhysicalOffset::new(
            foundation::LayoutUnit::FromDoubleRound(local_paint_offset.x),
            foundation::LayoutUnit::FromDoubleRound(local_paint_offset.y),
        ));
        data.SetMaskSuppressesOpacity(self.mask_suppresses_opacity);
        // Source: paint_property_tree_builder.cc:4495-4516
        // InitPaintProperties (EnsurePaintProperties, or ClearPaintProperties
        // when the object needs none) and the per-node Update* / Clear*
        // calls of FragmentPaintPropertyTreeBuilder::UpdateForSelf (4220).
        // A slot this build did not update was cleared by it, as the keyed
        // store releases the keys this build did not register.
        if self.own_slot_nodes.is_empty() {
            data.ClearPaintProperties();
        } else {
            let properties = data.EnsurePaintProperties();
            let mut updated = [false; ObjectPaintPropertySlot::ALL.len()];
            for (slot, node) in self.own_slot_nodes.drain(..) {
                updated[slot as usize] = true;
                properties.AdoptSlotNode(slot, node);
            }
            for slot in ObjectPaintPropertySlot::ALL {
                if !updated[*slot as usize] {
                    properties.ClearSlot(*slot);
                }
            }
        }
        // Source: paint_property_tree_builder.cc:2955-2981
        // UpdateLocalBorderBoxContext -> SetLocalBorderBoxProperties
        // (fragment_data.h:152-155). Chromium clears it for objects with no
        // layer, properties or containing-block role; PaintTreeNode always
        // carries its state, and the dual write mirrors that.
        data.SetLocalBorderBoxProperties(local_border_box_properties.clone());
    }

    pub(super) fn with_previous_paint_result(
        mut self,
        previous_paint_result: paint_artifact::PaintResult,
    ) -> Self {
        self.previous_paint_result = previous_paint_result;
        self
    }

    pub(super) fn with_link_offset(mut self, link_offset: Offset) -> Self {
        self.link_offset = Some(link_offset);
        self
    }

    pub(super) fn with_parent_paint_offset(mut self, paint_offset: Offset) -> Self {
        self.parent_paint_offset = Some(paint_offset);
        self
    }

    pub(super) fn with_source_cursor(mut self, cursor: PaintFragmentCursor<'_>) -> Self {
        // Same opaque retained lifetime as the node's ResidentFragment: the
        // caller keeps this result's PaintFragmentLease while the node lives.
        self.source_cursor = Some(unsafe {
            std::mem::transmute::<PaintFragmentCursor<'_>, PaintFragmentCursor<'static>>(cursor)
        });
        self
    }

    // Source: core/paint/paint_property_tree_builder.{h,cc}.
    pub(super) fn BuildNode(
        &mut self,
        fragment: &FragmentPaintData,
        parent_offset: Offset,
        paint_space_origin: Offset,
        parent_clip: Option<PaintRect>,
        parent_cull_rect: Option<PaintRect>,
        transforms: FlatTransforms,
        parent_opacity: f32,
        // A fixture's flat scroll anchor (PaintTreeNode::scroll_offset); the
        // walk passes zero, as no flat value carries a scroll offset.
        scroll_offset: Offset,
        inherited_fixed_background_acts_as_scroll: bool,
        parent_properties: PropertyTreeState,
        canvas_contents: Option<CanvasContentsContext>,
        inherited_rendering_context_id: u64,
        inherited_should_flatten_transform: bool,
        inherited_can_inherit_backface: bool,
        inherited_directly_composited_subpixel_delta: Offset,
        inherited_subtree_should_use_infinite_cull_rect: bool,
        old_paint_offset: Option<Offset>,
        old_had_paint_offset_translation: bool,
        old_self_cull_rect: Option<Option<PaintRect>>,
        old_contents_cull_rect: Option<Option<PaintRect>>,
        is_root: bool,
        is_flex_or_grid_item: bool,
    ) -> PaintTreeNode<'static> {
        self.walk.stats.computed_nodes += 1;
        // One direct-compositing-reasons computation per object, reused by
        // the transform, effect and filter updates of this node.
        let _direct_reasons =
            crate::compositing_reason_finder::CompositingReasonFinder::DirectReasonsScope();
        fragment
            .paint
            .UpdateSourcePaintLayerDescendantDependentFlags();
        // Source: paint_property_tree_builder.cc:4172-4175. The property
        // update positions the box's overflow controls (scrollbar and corner
        // frame rects) before any overflow-control node of this object is
        // built and before Paint reads them.
        if let Some(cursor) = self.source_cursor {
            cursor.PositionOverflowControlsForPrePaint();
        }
        // Source: PaintPropertyTreeBuilder reads the box's PaintLayerScrollableArea
        // directly for every scroll and overflow-control update of this object.
        // Materialize the positioned control payload and the scroll container
        // facts once per object visit rather than once per reading site.
        let scrollbars_once = std::cell::OnceCell::new();
        let view_scrollbars = || scrollbars_once.get_or_init(|| fragment.ViewScrollbars()).clone();
        let scroll_container_once = std::cell::OnceCell::new();
        let view_scroll_container =
            || scroll_container_once.get_or_init(|| fragment.ViewScrollContainer()).clone();
        let own_key_start = self.walk.own_key_log.len();
        let own_change_start = self.walk.own_change_log.len();
        self.own_key_start = own_key_start;
        self.own_slot_nodes.clear();
        let mut shadow = BuilderShadow::Begin(fragment);
        let link_offset = self.link_offset.unwrap_or(fragment.offset);
        let parent_paint_offset = self.parent_paint_offset.unwrap_or(Offset {
            x: parent_offset.x - paint_space_origin.x,
            y: parent_offset.y - paint_space_origin.y,
        });
        let inherited = InheritedContext {
            inside_blocking_wheel_event_handler: false,
            blocking_wheel_event_handler_changed: false,
            paint_offset: parent_paint_offset,
            offset: parent_offset,
            paint_space: paint_space_origin,
            clip: parent_clip,
            cull: parent_cull_rect,
            transforms: transforms.clone(),
            opacity: parent_opacity,
            fixed_background_acts_as_scroll: inherited_fixed_background_acts_as_scroll,
            properties: parent_properties.clone(),
            canvas_contents: canvas_contents.clone(),
            rendering_context_id: inherited_rendering_context_id,
            should_flatten_inherited_transform: inherited_should_flatten_transform,
            can_inherit_backface_visibility: inherited_can_inherit_backface,
            directly_composited_container_paint_offset_subpixel_delta:
                inherited_directly_composited_subpixel_delta,
            subtree_should_use_infinite_cull_rect: inherited_subtree_should_use_infinite_cull_rect,
            root: is_root,
            flex_or_grid_item: is_flex_or_grid_item,
        };
        let mut node = PaintTreeNode::WithProperties(parent_properties.clone());
        node.SetFragment(fragment);
        node.source_cursor = self.source_cursor;
        // The Document / LocalFrameView paint resources (device scale, fonts,
        // images) this object paints with; shared by every fragment.
        let document_resources = match self.source_cursor {
            Some(cursor) => cursor.DocumentResources(),
            None => fragment.resources.as_ref(),
        };
        node.is_root = is_root;
        // The object's live ComputedStyle (`object_.StyleRef()`): every
        // style-derived node value below is converted here, once per
        // property update, and stored in its node.
        let style: Option<&ComputedStyle> = SourceStyle(fragment);
        let local_establishes_fixed_background_containing_block = !is_root
            && fragment.ViewEstablishesPaintState()
            && style.is_some_and(|style| {
                HasTransformPayload(fragment, style) || style.HasWillChangeAnyTransformProperty()
            });
        node.fixed_background_acts_as_scroll = inherited_fixed_background_acts_as_scroll
            || local_establishes_fixed_background_containing_block;
        let inherited_transform_count = transforms.len();
        let inherited_transforms = transforms;
        let mut transforms: Vec<TransformMatrix> = inherited_transforms.to_vec();
        // UpdateForObjectLocation and the transform steps, accumulating the
        // LOCAL context_.current.paint_offset (paint_property_tree_builder.cc
        // 4143-4168).
        let mut geometry = ResolveFragmentGeometry(
            fragment,
            link_offset,
            parent_paint_offset,
            inherited.directly_composited_container_paint_offset_subpixel_delta,
        );
        // Not Chromium: the flat replay values (FlatReplayData, S7.D2 deletes
        // them). The flat space enters the object at the delta between its
        // two offsets, so its PaintOffsetTranslation rounds the same local
        // value.
        let flat_entry_delta = DerivedSpaceDelta(
            Offset {
                x: parent_paint_offset.x + link_offset.x,
                y: parent_paint_offset.y + link_offset.y,
            },
            Offset {
                x: parent_offset.x + link_offset.x - paint_space_origin.x,
                y: parent_offset.y + link_offset.y - paint_space_origin.y,
            },
        );
        let flat_geometry = crate::client_rects::ResolveFlatFragmentGeometry(
            fragment,
            link_offset,
            parent_offset,
            paint_space_origin,
            &mut transforms,
            flat_entry_delta,
        );
        debug_assert_eq!(
            transforms.len() - inherited_transform_count,
            geometry.transforms.len(),
            "the flat and the property transform lists name the same nodes"
        );
        // RECHROM_S7_BUILDER_SHADOW: the retired builder's flat offset and
        // flat list, entered at the projected (not the derived) delta.
        let shadow_retired = shadow.as_ref().map(|_| {
            let entry = self
                .walk
                .FlatToPropertySpaceOffsetMemo(&inherited_transforms, &parent_properties.nodes.transform)
                .unwrap_or_default();
            let mut list = inherited_transforms.to_vec();
            let flat = crate::client_rects::ResolveFlatFragmentGeometry(
                fragment,
                link_offset,
                parent_offset,
                paint_space_origin,
                &mut list,
                entry,
            );
            (flat.paint_offset, list)
        });
        if style.is_some() && HasSupportedDirectCompositingReasons(fragment) {
            // paint_property_tree_builder.cc UpdateForPaintOffsetTranslation:
            // `context_.current.paint_offset - context_.old_paint_offset`,
            // both LOCAL below the PaintOffsetTranslation.
            geometry.directly_composited_container_paint_offset_subpixel_delta =
                if geometry.applies_paint_offset_translation && old_had_paint_offset_translation {
                    let current = super::LayoutUnitPaintOffset(geometry.paint_offset);
                    old_paint_offset.map_or_else(Offset::default, |old| Offset {
                        x: current.x - old.x,
                        y: current.y - old.y,
                    })
                } else {
                    Offset::default()
                };
        }
        let paint_space_origin = flat_geometry.paint_space_origin;
        node.absolute_offset = flat_geometry.absolute_offset;
        node.paint_offset = flat_geometry.paint_offset;
        node.local_paint_offset = Some(geometry.paint_offset);
        // The flat replay space's delta into the property space: local =
        // flat + paint_snap_offset (FlatReplayData, S7.D2 deletes it). Every
        // flat-derived rect below enters its property node through it.
        let property_space_delta = DerivedSpaceDelta(geometry.paint_offset, node.paint_offset);
        node.paint_snap_offset = property_space_delta;
        node.directly_composited_container_paint_offset_subpixel_delta =
            geometry.directly_composited_container_paint_offset_subpixel_delta;
        node.pixel_snap_scale = document_resources
            .map_or(1.0, |resources| resources.ArtifactToDeviceScale())
            .max(f64::MIN_POSITIVE);
        node.clip = parent_clip;
        node.cull_rect = parent_cull_rect;
        node.self_cull_rect = parent_cull_rect;
        // Share the parent's list unless this node appended its own matrices.
        node.transforms = if transforms.len() == inherited_transform_count {
            inherited_transforms.clone()
        } else {
            FlatTransforms::from(transforms)
        };
        node.scroll_offset = scroll_offset;
        let (inherited_tainted_subtree, inherited_drawable_canvas_subtree) =
            paint_artifact::property_cell::with_access(|a| {
                let effect = &parent_properties.nodes.effect;
                (effect.IsInTaintedSubtree(a), effect.IsInDrawableCanvasSubtree(a))
            });
        let is_in_drawable_canvas_subtree = inherited_drawable_canvas_subtree
            || CompositingReasonFinder::DirectReasonsForPaintProperties(fragment)
                .Has(foundation::CompositingReason::kCanvasChild);
        node.applies_root_clip = is_root && parent_clip.is_some();
        if node.applies_root_clip {
            node.root_clip = parent_clip;
        }

        let establishes = fragment.ViewEstablishesPaintState();
        let authored_filters = style
            .filter(|_| establishes)
            .map(|style| {
                StyleFilterOperations(
                    fragment,
                    style,
                    document_resources.map(|resources| &**resources),
                )
            })
            .unwrap_or_default();
        let authored_backdrop_filters = style
            .filter(|_| establishes)
            .map(|style| StyleBackdropFilterOperations(fragment, style))
            .unwrap_or_default();
        let backdrop_filter_has_reference = authored_backdrop_filters.iter().any(|filter| {
            filter.r#type == PaintFilterType::kReference && filter.reference_graph.is_none()
        });
        let authored_mask_images = style
            .filter(|_| establishes)
            .map(|style| StyleMaskLayers(fragment, style))
            .unwrap_or_default();
        // Resolved once per property update and kept on the FragmentData
        // (MaskAdjustedOpacityOf reads it outside an update).
        self.mask_suppresses_opacity =
            style.is_some_and(|style| MaskSuppressesOpacity(style, &authored_mask_images));
        node.opacity = parent_opacity
            * if establishes {
                style.map_or(1.0, |style| {
                    MaskAdjustedOpacityForStyle(style, &authored_mask_images)
                })
            } else {
                1.0
            };
        let position = match fragment.GetLayoutObject() {
            Some(object) if fragment.paint.HasSource() => object.StyleRef().GetPosition(),
            _ => EPosition::kStatic,
        };
        let layer = ClassifyFragmentPaintLayer(fragment, is_root, is_flex_or_grid_item);
        node.is_paint_layer = layer.is_paint_layer;
        let facts = fragment.paint.LivePaintLayerFacts();
        node.is_self_painting_layer = if facts.authoritative {
            facts.is_self_painting
        } else {
            layer.is_paint_layer
        };
        node.paint_layer_is_fragmented = facts.is_fragmented;
        node.is_stacking_context = layer.is_stacking_context;

        let mut has_active_transform_animation = false;
        let mut has_non_composited_transform = false;
        let mut pre_transform = None;
        // The live source object (`object_`): NeedsElementCanvasTransform,
        // StickyConstraints / StickyPositionOffset and the LayoutSVG
        // transforms are read on it, as PaintPropertyTreeBuilder does.
        let source_object = fragment.GetLayoutObject();
        let canvas_transform =
            source_object.and_then(LayoutObject::ElementCanvasTransformInput);
        if geometry.applies_transform || canvas_transform.is_some() {
            node.applies_transform = true;
            node.local_transforms
                .extend_from_slice(&node.transforms[inherited_transform_count..]);
            // Distinct source roles retain their identities when a preceding
            // sticky/viewport translation is added or removed. Assigning slots
            // by flat replay index would accidentally recycle another role.
            let mut source_roles = Vec::new();
            if geometry.applies_paint_offset_translation {
                source_roles.push(PaintPropertyRole::PaintOffsetTranslation);
            }
            if position == EPosition::kSticky
                && source_object.is_some_and(|object| {
                    object.HasStickyPaintConstraint() || {
                        let sticky_offset = object.StickyPaintOffset();
                        sticky_offset.x != 0.0 || sticky_offset.y != 0.0
                    }
                })
            {
                source_roles.push(PaintPropertyRole::StickyTranslation);
            }
            let has_svg_local_transform = source_object
                .and_then(LayoutObject::PaintSvgLocalTransform)
                .is_some();
            if !has_svg_local_transform {
                if let Some(style) = style {
                    source_roles.extend(TransformPropertyRoles(fragment, style));
                }
            }
            if has_svg_local_transform {
                source_roles.push(PaintPropertyRole::SvgLocalTransform);
            }
            if source_object
                .and_then(LayoutObject::PaintSvgShape)
                .is_some_and(|shape| shape.local_transform.is_some())
            {
                // The source SVG affine matrix is a distinct existing replay
                // input. Mixed CSS+SVG transform lowering is still adapted;
                // it is not claimed to match LocalToSVGParentTransform fully.
                source_roles.push(PaintPropertyRole::SvgLocalTransform);
            }
            if fragment.GetLayoutObject().is_some_and(layout::object::DispatchIsLayoutTextCombine) {
                source_roles.push(PaintPropertyRole::TextCombineTransform);
            }
            debug_assert_eq!(source_roles.len(), geometry.transforms.len());
            debug_assert_eq!(source_roles.len(), node.local_transforms.len());
            // (role, the node's matrix in its property parent's space, the
            // same node's flat replay matrix). The element canvas transform
            // is not in the flat list.
            let mut operations: Vec<(PaintPropertyRole, TransformMatrix, Option<TransformMatrix>)> =
                source_roles
                    .into_iter()
                    .zip(geometry.transforms.iter().copied())
                    .zip(node.local_transforms.iter().copied())
                    .map(|((role, matrix), flat)| (role, matrix, Some(flat)))
                    .collect();
            if let Some((_, matrix)) = canvas_transform {
                let index = operations
                    .iter()
                    .take_while(|(role, _, _)| {
                        matches!(
                            role,
                            PaintPropertyRole::PaintOffsetTranslation
                                | PaintPropertyRole::StickyTranslation
                        )
                    })
                    .count();
                operations.insert(index, (PaintPropertyRole::ElementCanvasTransform, matrix, None));
            }
            // RECHROM_S7_BUILDER_SHADOW: the retired flat list prefix each
            // PaintOffsetTranslation was projected through, and the index of
            // the next retired own matrix.
            let mut shadow_flat_context = shadow
                .as_ref()
                .map(|_| node.transforms[..inherited_transform_count].to_vec());
            let mut shadow_flat_index = inherited_transform_count;
            let mut current_rendering_context_id = inherited_rendering_context_id;
            for (role, property_matrix, flat_matrix) in operations.iter() {
                let (role, property_matrix) = (role, *property_matrix);
                let retired_flat = flat_matrix.and_then(|_| {
                    let (_, list) = shadow_retired.as_ref()?;
                    shadow_flat_index += 1;
                    list.get(shadow_flat_index - 1).copied()
                });
                if let (Some(shadow), Some(context), Some(flat)) =
                    (shadow.as_mut(), shadow_flat_context.as_ref(), retired_flat.as_ref())
                {
                    // The retired matrix: a PaintOffsetTranslation's flat
                    // matrix carried into its property parent's space, every
                    // other role's flat matrix itself.
                    let retired = if *role == PaintPropertyRole::PaintOffsetTranslation {
                        self.walk
                            .FlatToPropertySpaceOffsetMemo(context, &node.properties.nodes.transform)
                            .map(|delta| {
                                MultiplyTransforms(&TranslationTransform(delta.x, delta.y), flat)
                            })
                            .unwrap_or(*flat)
                    } else {
                        *flat
                    };
                    shadow.CompareMatrix(*role, &retired, &property_matrix);
                }
                let id = self.walk.RegisterProperty(fragment, *role);
                // The constraint conversion runs only while the
                // StickyTranslation node itself is built.
                let sticky_constraint = (*role == PaintPropertyRole::StickyTranslation)
                    .then(|| source_object.and_then(LayoutObject::StickyPaintConstraint))
                    .flatten();
                let mut parent_transform = node.properties.nodes.transform.clone();
                if *role == PaintPropertyRole::ElementCanvasTransform {
                    if let Some(native_canvas) = canvas_transform.and_then(|(canvas, _)| canvas) {
                        let canvas = canvas_contents.as_ref().filter(|context| context.layout_object == native_canvas)
                            .expect("canvas FirstFragment ContentsProperties precede its drawable descendants");
                        parent_transform = canvas.properties.nodes.transform.clone();
                        node.properties.nodes.clip = canvas.properties.nodes.clip.clone();
                        node.properties.clip_id = canvas.properties.clip_id;
                    }
                }
                let is_css_transform_property = matches!(
                    role,
                    PaintPropertyRole::Transform
                        | PaintPropertyRole::Offset
                        | PaintPropertyRole::Scale
                        | PaintPropertyRole::Rotate
                        | PaintPropertyRole::Translate
                );
                if is_css_transform_property && pre_transform.is_none() {
                    pre_transform = Some(parent_transform.clone());
                }
                let mut compositor = TransformCompositorState(fragment, *role);
                if let Some(sticky) = sticky_constraint {
                    compositor.sticky_constraint = BuildCompositorStickyConstraint(
                        sticky,
                        &parent_transform,
                        geometry.sticky_pixel_snap_offset,
                    );
                }
                let reasons = CompositingReasonFinder::TransformReasons(
                    fragment,
                    *role,
                    compositor.sticky_constraint.is_some(),
                );
                if matches!(
                    role,
                    PaintPropertyRole::Transform
                        | PaintPropertyRole::Offset
                        | PaintPropertyRole::Scale
                        | PaintPropertyRole::Rotate
                        | PaintPropertyRole::Translate
                ) {
                    has_non_composited_transform |= reasons.IsEmpty();
                    has_active_transform_animation |= [
                        foundation::CompositingReason::kActiveTransformAnimation,
                        foundation::CompositingReason::kActiveScaleAnimation,
                        foundation::CompositingReason::kActiveRotateAnimation,
                        foundation::CompositingReason::kActiveTranslateAnimation,
                    ]
                    .into_iter()
                    .any(|reason| reasons.Has(reason));
                }
                let is_css_transform = *role == PaintPropertyRole::Transform;
                let style_3d = style.filter(|_| is_css_transform);
                let establishes_3d_context = style_3d
                    .is_some_and(|style| style.Preserves3D() && current_rendering_context_id == 0);
                let rendering_context_id = if establishes_3d_context {
                    id
                } else {
                    current_rendering_context_id
                };
                let backface_visibility =
                    if style_3d.is_some_and(IsBackfaceHidden) {
                        PaintBackfaceVisibility::Hidden
                    } else if style_3d.is_some_and(|style| {
                        establishes_3d_context
                            || !inherited_can_inherit_backface
                            || style.Has3DTransformOperation()
                    }) {
                        PaintBackfaceVisibility::Visible
                    } else {
                        PaintBackfaceVisibility::Inherited
                    };
                let scroll_parent_scroll_translation = if *role
                    == PaintPropertyRole::PaintOffsetTranslation
                    && crate::compositing_reason_finder::IsFixedToView(fragment)
                {
                    self.walk
                        .root_fixed_position
                        .as_ref()
                        .and_then(|context| context.scroll_translation.clone())
                } else {
                    None
                };
                let transform_node = self.UpdateTransformProperty(TransformPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::TransformPaintPropertyNodeState {
                    compositor,
                    scroll_parent_scroll_translation,
                    parent: Some(parent_transform),
                    matrix: property_matrix,
                    origin: [0.0; 3],
                    flattens_inherited_transform: inherited_should_flatten_transform,
                    rendering_context_id,
                    backface_visibility,
                    scroll: None,
                    sticky_constraint,
                    direct_compositing_reasons: reasons,
                }));
                node.properties.transform_id = id;
                if *role == PaintPropertyRole::PaintOffsetTranslation {
                    node.paint_offset_translation = Some(transform_node.clone());
                }
                node.properties.nodes.transform = transform_node;
                current_rendering_context_id = rendering_context_id;
                if let (Some(context), Some(flat)) =
                    (shadow_flat_context.as_mut(), retired_flat.as_ref())
                {
                    context.push(*flat);
                }
            }
        }
        node.pre_transform =
            pre_transform.unwrap_or_else(|| node.properties.nodes.transform.clone());
        // The retired projection of the flat replay space into the property
        // space (FlatToPropertySpaceOffset), for the S7.0 evidence counter
        // and the S7.D1 shadow only.
        if paint_artifact::s7_evidence::Enabled() || shadow.is_some() {
            let projection = self.walk.FlatToPropertySpaceOffsetMemo(
                &node.transforms,
                if geometry.applies_transform {
                    &node.properties.nodes.transform
                } else {
                    &parent_properties.nodes.transform
                },
            );
            let retired_delta = projection.unwrap_or_default();
            // S7.0 evidence (S7 design F2, section 4 counter 1): this
            // occurrence recorded in a flat space that is not its chunk's
            // local property space. The ElementCanvasTransform is left out of
            // the flat list; a non-translation mismatch projects to None.
            if paint_artifact::s7_evidence::Enabled() {
                let nonzero = retired_delta.x != 0.0 || retired_delta.y != 0.0;
                let cause = if canvas_transform.is_some() && (projection.is_none() || nonzero) {
                    Some(0)
                } else if projection.is_none() {
                    Some(1)
                } else if nonzero {
                    Some(2)
                } else {
                    None
                };
                if let Some(cause) = cause {
                    self.walk.stats.s7_flat_delta[cause] += 1;
                }
            }
            if let (Some(shadow), Some((retired_flat_offset, retired_list))) =
                (shadow.as_mut(), shadow_retired.as_ref())
            {
                let retired_projection = self.walk.FlatToPropertySpaceOffsetMemo(
                    retired_list,
                    if geometry.applies_transform {
                        &node.properties.nodes.transform
                    } else {
                        &parent_properties.nodes.transform
                    },
                );
                shadow.ComparePaintOffset(
                    *retired_flat_offset,
                    retired_projection.unwrap_or_default(),
                    node.paint_offset,
                    geometry.paint_offset,
                    retired_projection.is_none(),
                    canvas_transform.is_some(),
                );
            }
        }
        let mut has_filter_that_moves_pixels = false;
        let mut has_perspective = false;
        let mut isolates_descendant_blending = false;
        let mut primary_effect_reasons = Default::default();
        let mut filter_reasons = Default::default();
        if let Some(style) = style.filter(|_| establishes) {
            if !authored_filters.is_empty() {
                ValidateFilters(&authored_filters);
                has_filter_that_moves_pixels = HasFilterThatMovesPixels(&authored_filters);
            }
            if style.HasPerspective() || geometry.transforms.iter().any(HasPerspective)
            {
                has_perspective = true;
            }
            node.applies_opacity =
                MaskAdjustedOpacityForStyle(style, &authored_mask_images) != 1.0;
            // Source: paint_property_tree_builder.cc
            // NeedsEffectIgnoringClipPathAnd2DScale(). A CSS isolated group
            // needs an Effect only when a non-isolated descendant actually
            // blends. `isolation:isolate` alone merely establishes the
            // stacking-context boundary and must not introduce a saveLayer.
            isolates_descendant_blending = node.is_paint_layer
                && node.is_stacking_context
                && fragment
                    .paint
                    .PaintLayerHasNonIsolatedDescendantWithBlendMode();
            node.applies_blend = NeedsCssBlendEffect(
                layout_style_paint::style_paint_values::BlendValue(style.GetBlendMode()),
                node.is_paint_layer,
                node.is_stacking_context,
                fragment
                    .paint
                    .PaintLayerHasNonIsolatedDescendantWithBlendMode(),
            );
            primary_effect_reasons = CompositingReasonFinder::EffectReasons(fragment);
            filter_reasons = CompositingReasonFinder::FilterReasons(fragment);
            node.applies_filter = !authored_filters.is_empty() || !filter_reasons.IsEmpty();
            if !authored_backdrop_filters.is_empty() {
                ValidateFilters(&authored_backdrop_filters);
            }
            // Source: paint_property_tree_builder.cc:4408-4414.
            // Printing does not establish a backdrop-filter effect even
            // though the computed style still retains the authored value.
            node.applies_backdrop_filter = !fragment.GetLayoutObject().is_some_and(LayoutObject::IsPrintingForLayout)
                && (!authored_backdrop_filters.is_empty() || backdrop_filter_has_reference);
            if !authored_mask_images.is_empty() {
                // Resolved at the LOCAL paint offset, the space
                // CSSMaskPainter / SVGMaskPainter paint in under the mask's
                // chunk state; the pixel snapping is plain local snapping.
                node.mask_layers = ResolveMaskLayers(
                    fragment,
                    document_resources.map(|resources| &**resources),
                    geometry.paint_offset,
                    Offset::default(),
                    node.pixel_snap_scale,
                    &authored_mask_images,
                );
            } else {
                node.mask_layers.clear();
            }
            node.applies_mask = !node.mask_layers.is_empty()
                || !style.MaskBoxImage().GetImage().is_null();
        }
        if establishes {
            if let Some(style) = style {
                // ClipPathClipper reads `StyleRef().ClipPath()` and, for a
                // local `url()`, the document's LayoutSVGResourceClipper;
                // converted only when the live style has a clip-path.
                let clip_path = if style.ClipPath().is_some() {
                    fragment.ClipPath()
                } else {
                    None
                };
                if let Some(clip_path) = clip_path.as_ref() {
                    // Source: paint_property_tree_builder.cc:2835-2844.
                    // Ordinary SVG children already paint in local SVG
                    // coordinates and therefore do not add paint_offset to a
                    // clip-path. foreignObject is a CSS box and stays on the
                    // ordinary paint-offset path.
                    let svg_effect_child = IsSvgEffectChild(fragment.paint.SourceKind());
                    node.clip_path_error = clip_path.reference_error.clone();
                    if svg_effect_child
                        && clip_path.reference_box == ClipPathReferenceBox::kStrokeBox
                    {
                        node.clip_path_error.get_or_insert_with(|| {
                            "exact SVG stroke-box geometry is not exported by Layout".into()
                        });
                    }
                    let clip_path_paint_offset = if svg_effect_child {
                        Offset::default()
                    } else {
                        node.paint_offset
                    };
                    let reference = ClipPathReferenceRect(
                        fragment,
                        clip_path_paint_offset,
                        clip_path.reference_box,
                    );
                    let path_bounds = if clip_path.geometry_box_only {
                        match GeometryBoxClipPathRadii(fragment, clip_path.reference_box) {
                            Ok(radii) => node
                                .local_clip_path
                                .extend(ConicRoundedRectPath(&reference, &radii)),
                            Err(error) => {
                                node.clip_path_error.get_or_insert_with(|| error.into());
                            }
                        }
                        reference
                    } else if clip_path.compiled_shape {
                        // Source: ClipPathClipper::GetPathWithObjectZoom and
                        // StyleShape::GetPath. The actual compiled owner is
                        // borrowed after the resident reference box is known.
                        match ResolveComputedShapeClipPath(
                            style,
                            reference,
                            svg_effect_child,
                            &mut node.local_clip_path,
                        ) {
                            Ok((bounds, even_odd)) => {
                                node.clip_path_even_odd = even_odd;
                                bounds
                            }
                            Err(error) => {
                                node.clip_path_error.get_or_insert_with(|| error.into());
                                reference
                            }
                        }
                    } else if let Some(graph) = clip_path.reference_graph.as_ref() {
                        if node.clip_path_error.is_none() {
                            node.clip_path_error = graph.unsupported.clone()
                        }
                        node.clip_path_even_odd =
                            graph.children.first().is_some_and(|child| child.even_odd);
                        ResolveReferenceClipPath(
                            graph,
                            reference,
                            clip_path_paint_offset,
                            f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom())),
                            svg_effect_child,
                            clip_path.reference_viewport,
                            document_resources
                                .map_or(&[], |resources| resources.fonts.as_slice()),
                            &mut node.clip_path_error,
                            &mut node.local_clip_path,
                            &mut node.local_clip_path_children,
                        )
                    } else if clip_path.reference_url.is_some() {
                        PaintRect {
                            x: reference.x,
                            y: reference.y,
                            width: 0.0,
                            height: 0.0,
                        }
                    } else if clip_path.reference_error.is_some()
                        && clip_path.inset.is_none()
                        && clip_path.circle.is_none()
                        && clip_path.ellipse.is_none()
                        && clip_path.commands.is_empty()
                        && clip_path.polygon_rounding_radius.is_none()
                    {
                        // An unavailable document resource does not become a
                        // fabricated empty/basic-shape path.
                        reference
                    } else {
                        node.clip_path_even_odd = clip_path.even_odd;
                        ResolveClipPath(
                            clip_path,
                            Offset {
                                x: reference.x,
                                y: reference.y,
                            },
                            Size {
                                width: reference.width,
                                height: reference.height,
                            },
                            if svg_effect_child {
                                1.0 / f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom()))
                                    .max(f64::MIN_POSITIVE)
                            } else {
                                1.0
                            },
                            &mut node.local_clip_path,
                        )
                    };
                    if let Some(mapped) = MapRectToRoot(path_bounds, &node.transforms) {
                        node.clip = Some(node.clip.map_or(mapped, |clip| Intersect(clip, &mapped)));
                    }
                    node.properties.clip_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::ClipPathClip);
                    node.properties.nodes.clip = self.UpdateClipProperty(
                        ClipPaintPropertyNode::new(Default::default(), node.properties.clip_id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                            layout_clip_rects: Default::default(),
                            parent: Some(node.properties.nodes.clip.clone()),
                            local_transform_space: node.properties.nodes.transform.clone(),
                            rect: Some(PropertySpaceRect(path_bounds, property_space_delta)),
                            radii: PaintCornerRadii::default(),
                            clip_path: Some(Arc::new(
                                paint_artifact::paint_clip_path::PaintClipPath::from_authored(
                                    &node.local_clip_path,
                                    &node.local_clip_path_children,
                                    node.clip_path_even_odd,
                                    property_space_delta,
                                ),
                            )),
                            clip_path_error: node.clip_path_error.clone(),
                            pixel_moving_filter: None,
                        })
                        .with_layout_clips(),
                    );
                    node.applies_clip_path = true;
                }
            }
        }

        // UpdateEffect/UpdateMask use the ancestor output clip; MaskClip
        // restricts the contents only, never the mask source itself.
        let mask_output_clip = node.properties.nodes.clip.clone();
        let has_primary_effect = node.applies_opacity
            || node.applies_blend
            || node.applies_backdrop_filter
            || node.applies_mask
            || !primary_effect_reasons.IsEmpty();
        node.applies_effect = has_primary_effect || node.applies_filter;
        if has_primary_effect {
            let style = style.expect("effect must have source style");
            let backdrop_filter_clip = if node.applies_backdrop_filter {
                let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::BackdropFilterClip);
                Some(self.UpdateClipProperty(
                    ClipPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                        layout_clip_rects: Default::default(),
                        parent: Some(node.properties.nodes.clip.clone()),
                        local_transform_space: node.properties.nodes.transform.clone(),
                        rect: Some(PropertySpaceRect(
                            node.PixelSnappedRect(&PaintRect {
                                x: node.paint_offset.x,
                                y: node.paint_offset.y,
                                width: fragment.ViewSize().width,
                                height: fragment.ViewSize().height,
                            }),
                            property_space_delta,
                        )),
                        radii: ResolveCornerRadiiForStyle(
                            style,
                            &fragment.BorderSides(),
                            fragment.ViewSize(),
                            Edges::default(),
                        ),
                        clip_path: None,
                        clip_path_error: None,
                        pixel_moving_filter: None,
                    })
                    .with_layout_clips(),
                ))
            } else {
                None
            };
            node.properties.effect_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::Effect);
            // Source: paint_layer.cc:2618-2636. Blink's backdrop effect owns
            // the authored backdrop chain followed by the ordinary CSS filter
            // chain. Box reflection is appended only by
            // FilterOperationsIncludingReflection() for the foreground filter
            // node, so it must not leak into this combined backdrop chain.
            let backdrop_filter_inputs = if node.applies_backdrop_filter {
                let mut inputs = authored_backdrop_filters.clone();
                inputs.extend(
                    authored_filters
                        .iter()
                        .filter(|filter| filter.r#type != PaintFilterType::kBoxReflect)
                        .cloned(),
                );
                ResolveFilterImages(&node, &inputs)
            } else {
                Vec::new()
            };
            let filter_reference_scale = if IsSvgEffectChild(fragment.paint.SourceKind()) {
                1.0
            } else {
                f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom()))
            };
            let inverse_filter_scale = 1.0 / filter_reference_scale.max(f64::MIN_POSITIVE);
            // Sources: paint_layer.cc:2606-2611 and
            // filter_effect_builder.cc:527-537. Compositor reference geometry
            // is unzoomed before SVG filter resolution, and the viewport is a
            // SizeF rather than a positioned rectangle.
            // The LOCAL decoration rect (NinePieceImageGeometry::ReferenceRect
            // reads the node's local paint offset).
            let filter_reference_box = (!backdrop_filter_inputs.is_empty()).then(|| {
                let mut rect = NinePieceImageGeometry::ReferenceRect(&node);
                rect.x *= inverse_filter_scale;
                rect.y *= inverse_filter_scale;
                rect.width *= inverse_filter_scale;
                rect.height *= inverse_filter_scale;
                rect
            });
            if let (Some(shadow), Some(rect)) = (shadow.as_mut(), filter_reference_box) {
                shadow.CompareScaledRect(
                    "backdrop_filter_reference_box",
                    rect,
                    inverse_filter_scale,
                );
            }
            let filter_viewport =
                fragment
                    .paint
                    .PaintLayerFilterViewport()
                    .map(|size| PaintRect {
                        x: 0.0,
                        y: 0.0,
                        width: size.width * inverse_filter_scale,
                        height: size.height * inverse_filter_scale,
                    });
            let filter_space_origin = Offset::default();
            let mut backdrop_filters = if node.applies_backdrop_filter {
                paint_artifact::property_filter_operations::PropertyFilterOperations::from_authored(
                    &backdrop_filter_inputs,
                    filter_reference_box,
                    filter_viewport,
                    filter_space_origin,
                    filter_reference_scale,
                )
            } else {
                Default::default()
            };
            // Source: paint_property_tree_builder.cc:4423-4433. Canvas
            // draw-element must not expose a backdrop whose filter depends on
            // currentColor/origin-tainted input. Keep the effect node and its
            // other properties, but publish no backdrop FilterInfo.
            let backdrop_filter_disallowed = fragment.GetLayoutObject().is_some_and(|object| object.CanvasDrawElementEnabledForLayout()
                && object.IsInCanvasSubtree())
                && backdrop_filters.origin_tainted();
            if backdrop_filter_disallowed {
                backdrop_filters = Default::default();
            }
            let mut effect_reasons = primary_effect_reasons;
            effect_reasons.PutAll(CompositingReasonFinder::AdditionalEffectCompositingTrigger(
                fragment,
            ));
            let mut compositor = EffectCompositorState(
                fragment,
                PaintPropertyRole::Effect,
                !effect_reasons.IsEmpty(),
                node.applies_mask && node.applies_backdrop_filter,
                inherited_tainted_subtree,
                is_in_drawable_canvas_subtree,
            );
            compositor.filter_output_bounds = filter_reference_box
                .and_then(|reference| backdrop_filters.reference_output_bounds(reference));
            node.properties.nodes.effect = self.UpdateEffectProperty(
                EffectPaintPropertyNode::new(Default::default(), node.properties.effect_id, paint_artifact::paint_property_tree::EffectPaintPropertyNodeState {
                    compositor,

                    self_or_ancestor_participates_in_view_transition: false,
                    parent: Some(node.properties.nodes.effect.clone()),
                    local_transform_space: node.properties.nodes.transform.clone(),
                    output_clip: Some(node.properties.nodes.clip.clone()),
                    filter_reference_box,
                    filter_viewport,
                    filter_space_origin,
                    filter_reference_scale,
                    opacity: MaskAdjustedOpacityForStyle(style, &authored_mask_images),
                    blend_mode: layout_style_paint::style_paint_values::BlendValue(
                        style.GetBlendMode(),
                    ),
                    filters: Default::default(),
                    backdrop_filters,
                    backdrop_filter_has_reference: backdrop_filter_has_reference
                        && !backdrop_filter_disallowed,
                    backdrop_filter_bounds: backdrop_filter_clip.as_ref().map(|clip| {
                        let (rect, radii) = paint_artifact::property_cell::with_access(|a| {
                            let state = clip.state(a);
                            (state.rect, state.radii)
                        });
                        paint_artifact::paint_clip_path::rounded_bounds(
                            rect.expect("source finite backdrop bounds"),
                            radii,
                        )
                    }),
                    backdrop_filter_clip,
                    isolates_blending: isolates_descendant_blending,
                    has_mask: false,
                    is_mask: false,
                    // Source: core/paint/compositing/compositing_reason_finder.cc:461-462;
                    // core/paint/paint_property_tree_builder.cc:2232-2240.
                    // BackdropFilter is a direct effect reason: decompositing it
                    // would restrict backdrop reads to individual raster tiles.
                    // The additional effect trigger also carries transform hints.
                    direct_compositing_reasons: effect_reasons,
                })
                .with_filter_presence()
                .with_inherited_view_transition(),
            );
        }
        if node.applies_mask {
            // CSS masks establish a stacking context and isolated layer even
            // when a standalone source owner has no exported PaintLayer yet.
            // An SVG child never has a PaintLayer (LayoutSVGModelObject /
            // LayoutSVGBlock / LayoutSVGInline LayerTypeRequired is
            // kNoPaintLayer): its mask is ScopedSVGPaintState's SVGMaskPainter
            // scope inside the parent's walk (scoped_svg_paint_state.cc).
            if !IsSvgEffectChild(fragment.paint.SourceKind()) {
                node.is_paint_layer = true;
                node.is_stacking_context = true;
            }
            let mask_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::Mask);
            let mask_effect = self.UpdateEffectProperty(
                EffectPaintPropertyNode::new(Default::default(), mask_id, paint_artifact::paint_property_tree::EffectPaintPropertyNodeState {
                    compositor: EffectCompositorState(
                        fragment,
                        PaintPropertyRole::Mask,
                        false,
                        false,
                        paint_artifact::property_cell::with_access(|a| {
                            node.properties.nodes.effect.IsInTaintedSubtree(a)
                        }),
                        is_in_drawable_canvas_subtree,
                    ),
                    backdrop_filter_bounds: None,
                    self_or_ancestor_participates_in_view_transition: false,
                    parent: Some(node.properties.nodes.effect.clone()),
                    local_transform_space: node.properties.nodes.transform.clone(),
                    output_clip: Some(mask_output_clip.clone()),
                    filter_reference_box: None,
                    filter_viewport: None,
                    filter_space_origin: Offset::default(),
                    filter_reference_scale: 1.0,
                    opacity: 1.0,
                    blend_mode: PaintBlendMode::kNormal,
                    filters: Default::default(),
                    backdrop_filters: Default::default(),
                    backdrop_filter_has_reference: false,
                    backdrop_filter_clip: None,
                    isolates_blending: false,
                    has_mask: false,
                    is_mask: true,
                    direct_compositing_reasons: Default::default(),
                })
                .with_filter_presence()
                .with_inherited_view_transition(),
            );
            node.mask_properties = Some(paint_artifact::paint_property_tree::PropertyTreeState {
                transform: node.properties.nodes.transform.clone(),
                clip: mask_output_clip.clone(),
                effect: mask_effect,
            });
            let mask_bounds = node.ResolvedMaskClipRect().expect("resolved MaskClip");
            let clip_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::MaskClip);
            node.properties.clip_id = clip_id;
            node.properties.nodes.clip = self.UpdateClipProperty(
                ClipPaintPropertyNode::new(Default::default(), clip_id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                    layout_clip_rects: Default::default(),
                    parent: Some(mask_output_clip),
                    local_transform_space: node.properties.nodes.transform.clone(),
                    // Source: paint_property_tree_builder.cc UpdateEffect.
                    // Chromium retains the precise MaskBoundingBox separately,
                    // but supplies MaskClip's raster geometry through
                    // FloatRoundedRect(ToEnclosingRect(combined_clip)).  Using
                    // the fractional bounds directly clips the first content
                    // row/column before the mask source is composited.
                    // `mask_bounds` is already LOCAL (ResolvedMaskClipRect).
                    rect: Some(EnclosingMaskClipRectInPropertySpace(
                        mask_bounds,
                        Offset::default(),
                    )),
                    radii: PaintCornerRadii::default(),
                    clip_path: None,
                    clip_path_error: None,
                    pixel_moving_filter: None,
                })
                .with_layout_clips(),
            );
        }
        // Blink UpdateCssClip runs after UpdateEffect and before UpdateFilter.
        // Unlike overflow clipping, the legacy positioned-box clip applies to
        // the box's own background as well as all descendants.
        if establishes {
            if let Some(css_clip) = fragment.GetLayoutObject().and_then(LayoutObject::PaintCssClip) {
                let local = node.PixelSnappedRect(&PaintRect {
                    x: node.paint_offset.x + css_clip.offset.x,
                    y: node.paint_offset.y + css_clip.offset.y,
                    width: css_clip.size.width.max(0.0),
                    height: css_clip.size.height.max(0.0),
                });
                node.local_css_clip = Some(local);
                if let Some(mapped) = MapRectToRoot(local, &node.transforms) {
                    node.clip = Some(node.clip.map_or(mapped, |clip| Intersect(clip, &mapped)));
                }
                node.properties.clip_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::CssClip);
                node.properties.nodes.clip = self.UpdateClipProperty(
                    ClipPaintPropertyNode::new(Default::default(), node.properties.clip_id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                        layout_clip_rects: Default::default(),
                        parent: Some(node.properties.nodes.clip.clone()),
                        local_transform_space: node.properties.nodes.transform.clone(),
                        rect: Some(PropertySpaceRect(local, property_space_delta)),
                        radii: PaintCornerRadii::default(),
                        clip_path: None,
                        clip_path_error: None,
                        pixel_moving_filter: None,
                    })
                    .with_layout_clips(),
                );
                node.applies_css_clip = true;
            }
        }
        if node.applies_filter {
            style.expect("filter must have source style");
            node.recording_filters = ResolveFilterImages(&node, &authored_filters);
            node.properties.effect_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::Filter);
            // Source: paint_layer.cc:2044-2047 and
            // paint_property_tree_builder.cc:2602,2609-2612. A pixel-moving layer
            // uses its stitched visual overflow including self-painting layer
            // descendants, not this physical fragment's border box.
            let local_reference_box = if IsSvgEffectChild(fragment.paint.SourceKind()) {
                // Source: paint_property_tree_builder.cc:2615-2627 and
                // LayoutSVGModelObject::VisualRectInLocalSVGCoordinates().
                // SVG children do not use a PaintLayer filter reference box;
                // their decorated local SVG visual rect is the filter input
                // and output-bounds reference.  The anonymous NG fragment can
                // be empty, so a box-decoration reference rect is not an
                // equivalent fallback.
                fragment
                    .GetLayoutObject()
                    .and_then(LayoutObject::PaintSvgVisualRect)
                    .map_or_else(PaintRect::default, |rect| PaintRect {
                        x: geometry.paint_offset.x + rect.offset.x,
                        y: geometry.paint_offset.y + rect.offset.y,
                        width: rect.size.width,
                        height: rect.size.height,
                    })
            } else {
                fragment
                    .paint
                    .PaintLayerFilterReferenceBox()
                    .map(|rect| PaintRect {
                        x: geometry.paint_offset.x + rect.offset.x,
                        y: geometry.paint_offset.y + rect.offset.y,
                        width: rect.size.width,
                        height: rect.size.height,
                    })
                    .unwrap_or_else(|| {
                        if fragment.paint.PaintLayerStateIsAuthoritative() && node.is_paint_layer {
                            PaintRect::default()
                        } else {
                            NinePieceImageGeometry::ReferenceRect(&node)
                        }
                    })
            };
            let filter_reference_scale = if IsSvgEffectChild(fragment.paint.SourceKind()) {
                1.0
            } else {
                f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom()))
            };
            let inverse_filter_scale = 1.0 / filter_reference_scale.max(f64::MIN_POSITIVE);
            // Sources: paint_layer.cc:2575-2589 and
            // filter_effect_builder.cc:527-537. Keep Blink's unzoomed builder
            // inputs; Filter::Scale() is applied exactly once downstream.
            let mut local_reference_box = local_reference_box;
            local_reference_box.x *= inverse_filter_scale;
            local_reference_box.y *= inverse_filter_scale;
            local_reference_box.width *= inverse_filter_scale;
            local_reference_box.height *= inverse_filter_scale;
            // LOCAL to the filter's transform space, as built above.
            let filter_reference_box = local_reference_box;
            if let Some(shadow) = shadow.as_mut() {
                shadow.CompareScaledRect(
                    "filter_reference_box",
                    filter_reference_box,
                    inverse_filter_scale,
                );
            }
            let filter_viewport =
                fragment
                    .paint
                    .PaintLayerFilterViewport()
                    .map(|size| PaintRect {
                        x: 0.0,
                        y: 0.0,
                        width: size.width * inverse_filter_scale,
                        height: size.height * inverse_filter_scale,
                    });
            let filter_space_origin = Offset::default();
            let mut filters =
                paint_artifact::property_filter_operations::PropertyFilterOperations::from_authored(
                    &node.recording_filters,
                    Some(filter_reference_box),
                    filter_viewport,
                    filter_space_origin,
                    filter_reference_scale,
                );
            // Source: paint_property_tree_builder.cc:2632-2653. A tainted CSS
            // filter is omitted inside a Canvas draw-element subtree. Outside
            // that restricted subtree its taint becomes inherited Effect
            // state for descendants.
            let filter_disallowed = fragment.GetLayoutObject().is_some_and(|object| object.CanvasDrawElementEnabledForLayout()
                && object.IsInCanvasSubtree())
                && filters.origin_tainted();
            if filter_disallowed {
                filters = Default::default();
            }
            filter_reasons.PutAll(CompositingReasonFinder::AdditionalEffectCompositingTrigger(
                fragment,
            ));
            let filter_taints_subtree = filters.origin_tainted();
            let mut compositor = EffectCompositorState(
                fragment,
                PaintPropertyRole::Filter,
                !filter_reasons.IsEmpty(),
                false,
                paint_artifact::property_cell::with_access(|a| {
                    node.properties.nodes.effect.IsInTaintedSubtree(a)
                }) || filter_taints_subtree,
                is_in_drawable_canvas_subtree,
            );
            compositor.filter_output_bounds = filters.reference_output_bounds(filter_reference_box);
            // UpdateFilter follows UpdateEffect and has its own persistent
            // ObjectPaintProperties slot (paint_property_tree_builder.cc:2630).
            node.properties.nodes.effect = self.UpdateEffectProperty(
                EffectPaintPropertyNode::new(Default::default(), node.properties.effect_id, paint_artifact::paint_property_tree::EffectPaintPropertyNodeState {
                    compositor,
                    backdrop_filter_bounds: None,
                    self_or_ancestor_participates_in_view_transition: false,
                    parent: Some(node.properties.nodes.effect.clone()),
                    local_transform_space: node.properties.nodes.transform.clone(),
                    output_clip: Some(node.properties.nodes.clip.clone()),
                    filter_reference_box: Some(filter_reference_box),
                    filter_viewport,
                    filter_space_origin,
                    filter_reference_scale,
                    opacity: 1.0,
                    blend_mode: PaintBlendMode::kNormal,
                    filters,
                    backdrop_filters: Default::default(),
                    backdrop_filter_has_reference: false,
                    backdrop_filter_clip: None,
                    isolates_blending: false,
                    has_mask: false,
                    is_mask: false,
                    direct_compositing_reasons: filter_reasons,
                })
                .with_filter_presence()
                .with_inherited_view_transition(),
            );
            if authored_filters.iter().any(|filter| {
                matches!(
                    filter.r#type,
                    PaintFilterType::kBlur
                        | PaintFilterType::kDropShadow
                        | PaintFilterType::kBoxReflect
                )
            }) {
                node.properties.clip_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::PixelMovingFilterClipExpander);
                node.properties.nodes.clip = self.UpdateClipProperty(
                    ClipPaintPropertyNode::new(Default::default(), node.properties.clip_id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                        layout_clip_rects: Default::default(),
                        parent: Some(node.properties.nodes.clip.clone()),
                        local_transform_space: node.properties.nodes.transform.clone(),
                        rect: None,
                        radii: PaintCornerRadii::default(),
                        clip_path: None,
                        clip_path_error: None,
                        pixel_moving_filter: Some(node.properties.nodes.effect.clone()),
                    })
                    .with_layout_clips(),
                );
            }
        }
        // Chromium's composited background-attachment:fixed path records the
        // viewport-sized background in the LayoutView transform, then clips
        // it with a node whose local transform space is this element.  The
        // clip is deliberately not installed into the descendant context.
        if fragment.GetLayoutObject().is_some_and(LayoutObject::CanCompositeBackgroundAttachmentFixed) {
            let style = style.expect("composited fixed background requires style");
            let background_images = layout_style_paint::style_paint_values::Backgrounds(style);
            let layer = background_images
                .first()
                .expect("composited fixed background requires one image layer");
            let border = IncludedBorderEdges(fragment);
            let mut local = PaintRect {
                x: node.paint_offset.x,
                y: node.paint_offset.y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            };
            if matches!(
                layer.clip,
                BackgroundBox::kPaddingBox | BackgroundBox::kContentBox
            ) {
                local.x += border.left;
                local.y += border.top;
                local.width = (local.width - border.left - border.right).max(0.0);
                local.height = (local.height - border.top - border.bottom).max(0.0);
            }
            if layer.clip == BackgroundBox::kContentBox {
                local.x += fragment.Padding().left;
                local.y += fragment.Padding().top;
                local.width =
                    (local.width - fragment.Padding().left - fragment.Padding().right)
                        .max(0.0);
                local.height =
                    (local.height - fragment.Padding().top - fragment.Padding().bottom)
                        .max(0.0);
            }
            let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::BackgroundClip);
            let clip = self.UpdateClipProperty(
                ClipPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                    layout_clip_rects: Default::default(),
                    parent: Some(node.properties.nodes.clip.clone()),
                    local_transform_space: node.properties.nodes.transform.clone(),
                    rect: Some(PropertySpaceRect(
                        node.PixelSnappedRect(&local),
                        property_space_delta,
                    )),
                    radii: PaintCornerRadii::default(),
                    clip_path: None,
                    clip_path_error: None,
                    pixel_moving_filter: None,
                })
                .with_layout_clips(),
            );
            node.fixed_background_properties =
                Some(paint_artifact::paint_property_tree::PropertyTreeState {
                    transform: self.walk.viewport_properties.nodes.transform.clone(),
                    clip,
                    effect: node.properties.nodes.effect.clone(),
                });
        }
        // Source: paint_property_tree_builder.cc:2998-3062. This clip belongs
        // only to overflow controls and never enters the descendant context.
        if let Some(scrollbars) = view_scrollbars() {
            let mut controls_bounds: Option<PaintRect> = None;
            // Source: paint_layer_scrollable_area.cc:2304-2308 and
            // paint_property_tree_builder.cc:3004-3005. With no scroll corner,
            // a pointer-sized resizer is still part of the controls bounds.
            let corner_or_resizer =
                if scrollbars.corner_size.width > 0.0 && scrollbars.corner_size.height > 0.0 {
                    (scrollbars.corner_offset, scrollbars.corner_size)
                } else {
                    (
                        scrollbars.resizer_pointer_offset,
                        scrollbars.resizer_pointer_size,
                    )
                };
            for (offset, size) in [
                corner_or_resizer,
                (
                    scrollbars
                        .horizontal
                        .as_ref()
                        .map_or(Offset::default(), |axis| axis.track_offset),
                    scrollbars
                        .horizontal
                        .as_ref()
                        .map_or(Size::default(), |axis| axis.track_size),
                ),
                (
                    scrollbars
                        .vertical
                        .as_ref()
                        .map_or(Offset::default(), |axis| axis.track_offset),
                    scrollbars
                        .vertical
                        .as_ref()
                        .map_or(Size::default(), |axis| axis.track_size),
                ),
            ] {
                if size.width <= 0.0 || size.height <= 0.0 {
                    continue;
                }
                let rect = PaintRect {
                    x: offset.x,
                    y: offset.y,
                    width: size.width,
                    height: size.height,
                };
                controls_bounds = Some(controls_bounds.map_or(rect, |bounds| Union(bounds, &rect)));
            }
            let border_box = node.PixelSnappedRect(&PaintRect {
                x: node.paint_offset.x,
                y: node.paint_offset.y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            });
            let controls_outside_border = controls_bounds.is_some_and(|bounds| {
                let bounds = PaintRect {
                    x: node.paint_offset.x + bounds.x,
                    y: node.paint_offset.y + bounds.y,
                    ..bounds
                };
                bounds.x < border_box.x
                    || bounds.y < border_box.y
                    || bounds.x + bounds.width > border_box.x + border_box.width
                    || bounds.y + bounds.height > border_box.y + border_box.height
            });
            if controls_outside_border {
                let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::OverflowControlsClip);
                let clip = self.UpdateClipProperty(
                    ClipPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                        layout_clip_rects: Default::default(),
                        parent: Some(node.properties.nodes.clip.clone()),
                        local_transform_space: node.properties.nodes.transform.clone(),
                        rect: Some(PropertySpaceRect(border_box, property_space_delta)),
                        radii: PaintCornerRadii::default(),
                        clip_path: None,
                        clip_path_error: None,
                        pixel_moving_filter: None,
                    })
                    .with_layout_clips(),
                );
                node.overflow_controls_properties =
                    Some(paint_artifact::paint_property_tree::PropertyTreeState {
                        transform: node.properties.nodes.transform.clone(),
                        clip,
                        effect: node.properties.nodes.effect.clone(),
                    });
            }
        }
        // LocalBorderBoxProperties excludes this box's overflow clip and
        // scroll translation. ContentsProperties includes both (Blink
        // paint_property_tree_builder.cc UpdateForChildren).
        let border_box_properties = node.properties.clone();
        let mut scroll_node = None;
        if ClipsOverflow(fragment) || NeedsScrollAndScrollTranslation(fragment) {
            let mut clip_inset = IncludedBorderEdges(fragment);
            let replaced_always_clips = ReplacedElementAlwaysClipsToContentBox(fragment);
            if replaced_always_clips {
                clip_inset.top += fragment.Padding().top;
                clip_inset.right += fragment.Padding().right;
                clip_inset.bottom += fragment.Padding().bottom;
                clip_inset.left += fragment.Padding().left;
            } else if let Some(outsets) = fragment.ViewOverflowClipMarginOutsets() {
                clip_inset = Edges {
                    top: -outsets.top,
                    right: -outsets.right,
                    bottom: -outsets.bottom,
                    left: -outsets.left,
                };
            }
            let mut local = PaintRect {
                x: node.paint_offset.x + clip_inset.left,
                y: node.paint_offset.y + clip_inset.top,
                width: (fragment.ViewSize().width - clip_inset.left - clip_inset.right).max(0.0),
                height: (fragment.ViewSize().height - clip_inset.top - clip_inset.bottom).max(0.0),
            };
            if let Some(replaced) = fragment
                .ViewReplacedContent()
                .filter(|replaced| replaced_always_clips && replaced.is_layout_embedded_content)
            {
                // Source: paint_property_tree_builder.cc:3273-3279. Embedded
                // content may differ by one device pixel after persistent
                // sizing; match the source replaced-content size.
                local.width = replaced.size.width;
                local.height = replaced.size.height;
            }
            let inner_radius_clip = local;
            if let Some(scrollbars) = view_scrollbars() {
                if !scrollbars.uses_overlay_scrollbars {
                    if let Some(vertical) = scrollbars.vertical.as_ref() {
                        let thickness = vertical.track_size.width;
                        if vertical.track_offset.x <= clip_inset.left {
                            local.x += thickness;
                        }
                        local.width = (local.width - thickness).max(0.0);
                    }
                    if let Some(horizontal) = scrollbars.horizontal.as_ref() {
                        let thickness = horizontal.track_size.height;
                        if horizontal.track_offset.y <= clip_inset.top {
                            local.y += thickness;
                        }
                        local.height = (local.height - thickness).max(0.0);
                    }
                }
            }
            // Source: core/paint/paint_property_tree_builder.cc:3286-3307.
            // Layout mapping retains the unsnapped clip independently of the
            // painting clip. Scroll container output is the authoritative
            // physical clip geometry when present.
            let mut precise_layout_clip = local;
            local = node.PixelSnappedRect(&local);
            if let Some(scroll) = view_scroll_container() {
                precise_layout_clip = PaintRect {
                    x: node.paint_offset.x + scroll.container_rect.offset.x,
                    y: node.paint_offset.y + scroll.container_rect.offset.y,
                    width: scroll.container_rect.size.width,
                    height: scroll.container_rect.size.height,
                };
                local = node.PixelSnappedRect(&precise_layout_clip);
            }
            if let Some(viewport) = fragment.GetLayoutObject().and_then(LayoutObject::PaintSvgViewport) {
                if let Some(clip) = viewport.clip {
                    local = PaintRect {
                        x: clip.offset.x,
                        y: clip.offset.y,
                        width: clip.size.width,
                        height: clip.size.height,
                    };
                    precise_layout_clip = local;
                }
            }
            node.local_clip = Some(local);
            let mut resolved_clip_radii = PaintCornerRadii::default();
            if let Some(style) =
                style.filter(|_| fragment.paint.SourceKind() != NodeKind::kSvgViewportContainer)
            {
                if let Some(outsets) = fragment
                    .ViewOverflowClipMarginOutsets()
                    .filter(|_| !replaced_always_clips)
                {
                    resolved_clip_radii = ExpandCornerRadiiEdges(
                        ResolveCornerRadiiForStyle(
                            style,
                            &fragment.BorderSides(),
                            fragment.ViewSize(),
                            Edges::default(),
                        ),
                        outsets,
                        Size {
                            width: inner_radius_clip.width,
                            height: inner_radius_clip.height,
                        },
                    );
                } else {
                    resolved_clip_radii = ResolveCornerRadiiForStyle(
                        style,
                        &fragment.BorderSides(),
                        fragment.ViewSize(),
                        clip_inset,
                    );
                }
            }
            if NeedsInnerBorderRadiusClip(fragment) {
                let inner_clip = node.PixelSnappedRect(&inner_radius_clip);
                node.local_inner_border_radius_clip = Some(inner_clip);
                node.local_inner_border_radius_radii = resolved_clip_radii;
                let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::InnerBorderRadiusClip);
                node.properties.nodes.clip = self.UpdateClipProperty(
                    ClipPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                        layout_clip_rects: Default::default(),
                        parent: Some(node.properties.nodes.clip.clone()),
                        local_transform_space: node.properties.nodes.transform.clone(),
                        rect: Some(PropertySpaceRect(inner_clip, property_space_delta)),
                        radii: resolved_clip_radii,
                        clip_path: None,
                        clip_path_error: None,
                        pixel_moving_filter: None,
                    })
                    .with_layout_clips()
                    .with_layout_clip_values(
                        Some(PropertySpaceRect(inner_radius_clip, property_space_delta)),
                        None,
                        None,
                    ),
                );
            }
            node.local_clip_radii = if replaced_always_clips {
                resolved_clip_radii
            } else {
                PaintCornerRadii::default()
            };
            if let Some(mapped) = MapRectToRoot(local, &node.transforms) {
                node.clip = Some(node.clip.map_or(mapped, |clip| Intersect(clip, &mapped)));
            }
            node.properties.clip_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::OverflowClip);
            let mut excluding_overlay = precise_layout_clip;
            if let Some(scrollbars) = view_scrollbars()
                .filter(|bars| bars.uses_overlay_scrollbars)
            {
                if let Some(vertical) = &scrollbars.vertical {
                    if vertical.track_offset.x <= clip_inset.left {
                        excluding_overlay.x += vertical.track_size.width;
                    }
                    excluding_overlay.width =
                        (excluding_overlay.width - vertical.track_size.width).max(0.0);
                }
                if let Some(horizontal) = &scrollbars.horizontal {
                    if horizontal.track_offset.y <= clip_inset.top {
                        excluding_overlay.y += horizontal.track_size.height;
                    }
                    excluding_overlay.height =
                        (excluding_overlay.height - horizontal.track_size.height).max(0.0);
                }
            }
            node.properties.nodes.clip = self.UpdateClipProperty(
                ClipPaintPropertyNode::new(Default::default(), node.properties.clip_id, paint_artifact::paint_property_tree::ClipPaintPropertyNodeState {
                    layout_clip_rects: Default::default(),
                    parent: Some(node.properties.nodes.clip.clone()),
                    local_transform_space: node.properties.nodes.transform.clone(),
                    rect: Some(PropertySpaceRect(local, property_space_delta)),
                    radii: node.local_clip_radii,
                    clip_path: None,
                    clip_path_error: None,
                    pixel_moving_filter: None,
                })
                .with_layout_clips()
                .with_layout_clip_values(
                    Some(PropertySpaceRect(precise_layout_clip, property_space_delta)),
                    None,
                    (fragment.paint.SourceKind() != NodeKind::kSvgViewportContainer)
                        .then_some(PropertySpaceRect(excluding_overlay, property_space_delta)),
                ),
            );
            node.applies_overflow_clip = true;
            if fragment.paint.SourceKind() != NodeKind::kSvgViewportContainer
                && NeedsScrollAndScrollTranslation(fragment)
            {
                node.properties.scroll_id = self.walk.RegisterProperty(fragment, PaintPropertyRole::Scroll);
                // Blink's UpdateScrollNode passes
                // PaintLayerScrollableArea::PixelSnappedContentsSize() to
                // cc. Snap the contents with the same physical origin as the
                // overflow clip; enclosing the unsnapped LayoutUnit size at
                // the compositor boundary can grow the scroll range by one
                // pixel and make main/impl offsets alternate at the end.
                // Source: core/paint/paint_property_tree_builder.cc:3706-3726;
                //         core/paint/paint_layer_scrollable_area.cc.
                let scroll_container = view_scroll_container();
                let scroll_size = fragment.ViewScrollGeometry().0;
                let snapped_contents = node.PixelSnappedRect(&PaintRect {
                    x: precise_layout_clip.x,
                    y: precise_layout_clip.y,
                    width: scroll_size
                        .width
                        .max(precise_layout_clip.width),
                    height: scroll_size
                        .height
                        .max(precise_layout_clip.height),
                });
                scroll_node = Some(self.UpdateScrollProperty(ScrollPaintPropertyNode::new(
                    Default::default(),
                    node.properties.scroll_id,
                    paint_artifact::paint_property_tree::ScrollPaintPropertyNodeState {
                    // Source: core/paint/paint_property_tree_builder.cc:3570-3648,
                    // 4611-4628. A non-none source scroll-snap payload remains
                    // unsupported; PaintInput rejects it rather than inventing one.
                    compositor: {
                        let mut state =
                            paint_artifact::paint_property_tree::ScrollCompositorState::default();
                        let direct_reasons =
                            CompositingReasonFinder::DirectReasonsForPaintProperties(fragment);
                        state.composited_scrolling_preference =
                            if CompositingReasonFinder::ShouldForcePreferCompositingToLCDText(
                                fragment,
                                direct_reasons,
                            ) {
                                paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::Preferred
                            } else if scroll_container
                                .as_ref()
                                .and_then(|scroll| scroll.prefers_non_composited_scrolling)
                                == Some(true)
                            {
                                paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::NotPreferred
                            } else {
                                paint_artifact::paint_property_tree::PaintCompositedScrollingPreference::Default
                            };
                        state.prevent_scroll_axis_locking =
                            fragment.GetLayoutObject().is_some_and(|object| {
                                object.StyleRef().ScrollAxisLock()
                                    == style_values::EScrollAxisLock::kNone
                            });
                        // Source: core/paint/paint_property_tree_builder.cc:3436-3439.
                        if self
                            .walk
                            .requires_main_thread_for_background_attachment_fixed
                            == Some(true)
                        {
                            state.main_thread_repaint_reasons |= 1;
                        }
                        state.overscroll_behavior =
                            fragment.GetLayoutObject().map_or_else(Default::default, |object| {
                                let style = object.StyleRef();
                                [
                                    ToCcOverscrollBehaviorType(style.OverscrollBehaviorX()),
                                    ToCcOverscrollBehaviorType(style.OverscrollBehaviorY()),
                                ]
                            });
                        if let Some(scroll) = scroll_container.as_ref() {
                            state.compositor_element_id = scroll.compositor_element_id;
                            if let Some(scroll_snap_type) = scroll.scroll_snap_type {
                                if scroll_snap_type.is_none {
                                    state.snap_container_data_absent = true;
                                } else {
                                    use layout::result::{ScrollSnapAxisPaintData as Axis, ScrollSnapStrictnessPaintData as Strictness};
                                    use paint_artifact::paint_property_tree::{
                                        PaintScrollSnapAxis as PaintAxis,
                                        PaintScrollSnapStrictness as PaintStrictness,
                                        PaintScrollSnapType,
                                    };
                                    state.snap_container_data = Some(PaintScrollSnapType {
                                        axis: match scroll_snap_type.axis {
                                            Axis::Both => PaintAxis::Both,
                                            Axis::X => PaintAxis::X,
                                            Axis::Y => PaintAxis::Y,
                                            Axis::Block => PaintAxis::Block,
                                            Axis::Inline => PaintAxis::Inline,
                                            Axis::Pair => PaintAxis::Pair,
                                        },
                                        strictness: match scroll_snap_type.strictness {
                                            Strictness::Proximity => PaintStrictness::Proximity,
                                            Strictness::Mandatory => PaintStrictness::Mandatory,
                                        },
                                    });
                                }
                            }
                            // Source: core/paint/paint_property_tree_builder.cc:3440-3455;
                            // cc/input/main_thread_scrolling_reason.h:25-37.
                            if scroll.background_needs_repaint_on_scroll == Some(true) {
                                state.main_thread_repaint_reasons |= 1 << 3;
                            }
                            if !(scroll.user_scrollable_horizontal
                                || scroll.user_scrollable_vertical)
                            {
                                state.main_thread_repaint_reasons |= 1 << 2;
                            }
                            for (behavior, scrollable) in state
                                .overscroll_behavior
                                .iter_mut()
                                .zip(scroll.scrollable_axes)
                            {
                                if !scrollable {
                                    *behavior = Default::default();
                                }
                            }
                        }
                        state
                    },
                    owner_client_id: fragment.paint.DisplayItemClientId(),
                    owner_node_id: u64::try_from(fragment.paint.DisplayItemClientOwnerNodeId())
                        .unwrap_or_default(),
                    parent: parent_properties.nodes.nearest_scroll(),
                    overflow_clip: Some(node.properties.nodes.clip.clone()),
                    container_rect: PropertySpaceRect(local, property_space_delta),
                    contents_rect: PaintRect {
                        x: local.x + property_space_delta.x,
                        y: local.y + property_space_delta.y,
                        width: snapped_contents.width.max(local.width),
                        height: snapped_contents.height.max(local.height),
                    },
                    minimum_scroll_offset: scroll_container
                        .as_ref()
                        .map_or(Offset::default(), |scroll| scroll.minimum_scroll_offset),
                    maximum_scroll_offset: scroll_container.as_ref().map_or_else(
                        || Offset {
                            x: (scroll_size.width - local.width).max(0.0),
                            y: (scroll_size.height - local.height).max(0.0),
                        },
                        |scroll| scroll.maximum_scroll_offset,
                    ),
                    user_scrollable_horizontal: scroll_container
                        .as_ref()
                        .map_or_else(
                            || {
                                fragment.GetLayoutObject().is_some_and(|object| {
                                    object.StyleRef().ScrollsOverflowX()
                                })
                            },
                            |scroll| scroll.user_scrollable_horizontal,
                        ),
                    user_scrollable_vertical: scroll_container.as_ref().map_or_else(
                        || {
                            fragment.GetLayoutObject().is_some_and(|object| {
                                object.StyleRef().ScrollsOverflowY()
                            })
                        },
                        |scroll| scroll.user_scrollable_vertical,
                    ),
                })));
            }
        }

        // Source: core/paint/paint_property_tree_builder.cc:3666-3741.
        // Overlay scrollbar opacity is animated on the compositor. Each axis
        // therefore needs its own effect node; sharing the page effect would
        // make the scrollbar fade mutate the entire document's opacity.
        if let Some(scrollbars) = view_scrollbars()
            .filter(|scrollbars| scrollbars.uses_overlay_scrollbars)
        {
            for (axis, role, horizontal) in [
                (
                    scrollbars.horizontal.as_ref(),
                    PaintPropertyRole::HorizontalScrollbarEffect,
                    true,
                ),
                (
                    scrollbars.vertical.as_ref(),
                    PaintPropertyRole::VerticalScrollbarEffect,
                    false,
                ),
            ] {
                let Some(axis) = axis else { continue };
                let id = self.walk.RegisterProperty(fragment, role);
                let mut scrollbar_reasons = Default::default();
                // Source: paint_property_tree_builder.cc:3706-3721. Canvas
                // children render their overflow controls into the drawable
                // canvas subtree, so Blink deliberately omits the ordinary
                // compositor opacity-animation reason there.
                if !is_in_drawable_canvas_subtree {
                    scrollbar_reasons = CompositingReasonFinder::ActiveOpacityAnimation();
                }
                let effect = self.UpdateEffectProperty(
                    EffectPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::EffectPaintPropertyNodeState {
                        compositor: paint_artifact::paint_property_tree::EffectCompositorState {
                            compositor_element_id: axis.compositor_element_id,
                            is_in_tainted_subtree: paint_artifact::property_cell::with_access(
                                |a| node.properties.nodes.effect.IsInTaintedSubtree(a),
                            ),
                            is_in_drawable_canvas_subtree,
                            ..Default::default()
                        },
                        backdrop_filter_bounds: None,
                        self_or_ancestor_participates_in_view_transition: false,
                        parent: Some(node.properties.nodes.effect.clone()),
                        local_transform_space: border_box_properties.nodes.transform.clone(),
                        output_clip: Some(border_box_properties.nodes.clip.clone()),
                        filter_reference_box: None,
                        filter_viewport: None,
                        filter_space_origin: Offset::default(),
                        filter_reference_scale: 1.0,
                        opacity: 1.0,
                        blend_mode: PaintBlendMode::kNormal,
                        filters: Default::default(),
                        backdrop_filters: Default::default(),
                        backdrop_filter_has_reference: false,
                        backdrop_filter_clip: None,
                        isolates_blending: false,
                        has_mask: false,
                        is_mask: false,
                        direct_compositing_reasons: scrollbar_reasons,
                    })
                    .with_filter_presence()
                    .with_inherited_view_transition(),
                );
                let state = paint_artifact::paint_property_tree::PropertyTreeState {
                    transform: border_box_properties.nodes.transform.clone(),
                    clip: node.overflow_controls_properties.as_ref().map_or_else(
                        || border_box_properties.nodes.clip.clone(),
                        |properties| properties.clip.clone(),
                    ),
                    effect,
                };
                if horizontal {
                    node.horizontal_scrollbar_properties = Some(state);
                } else {
                    node.vertical_scrollbar_properties = Some(state);
                }
            }
        }

        // Source: core/paint/paint_property_tree_builder.cc
        // UpdateScrollTranslation. Descendant display items stay in the
        // scroller's local coordinate space; the ScrollTranslation property
        // alone moves them. Baking the offset into child geometry and also
        // publishing the property applies every committed scroll twice.
        let geometry_scroll = fragment
            .GetLayoutObject()
            .map_or(Offset::default(), LayoutObject::PaintScrollOffset);
        // Source: paint_property_tree_builder.cc:3516-3561,3769-3799.
        // ScrollTranslation uses ScrollPosition (ScrollOrigin + offset), then
        // the child paint offset gains ScrollOrigin. The two origin terms
        // cancel visually while the property tree retains Chromium's exact
        // scroll-coordinate basis.
        let (scroll_origin, scroll_position) = view_scroll_container()
            .map_or((Offset::default(), geometry_scroll), |scroll| {
                (scroll.scroll_origin, scroll.scroll_position)
            });
        // The children's flat origin, paint space, clip and transform list
        // are in this scroller's scroll contents space: the scroll offset
        // enters no flat value (no scroll anchor is accumulated either), so
        // a scroll leaves the child context, and the descendants' FragmentData,
        // unchanged (geometry_mapper::FlatScrollCorrection).
        let child_origin = node.absolute_offset;
        let children_are_flex_or_grid_items = fragment.paint.HasSource()
            && fragment.GetLayoutObject().is_some_and(|object| {
                matches!(
                    object.StyleRef().Display(),
                    style_values::EDisplay::kFlex
                        | style_values::EDisplay::kWebkitBox
                        | style_values::EDisplay::kInlineFlex
                        | style_values::EDisplay::kWebkitInlineBox
                        | style_values::EDisplay::kGrid
                        | style_values::EDisplay::kInlineGrid
                        | style_values::EDisplay::kGridLanes
                        | style_values::EDisplay::kInlineGridLanes
                )
            });
        // SVGRootPainter::TransformToPixelSnappedBorderBox(paint_offset) with
        // the LOCAL context_.current.paint_offset: the ReplacedContentTransform
        // node's matrix (paint_property_tree_builder.cc UpdateReplacedContentTransform).
        let svg_view_box_local = SvgTransformToPixelSnappedBorderBox(
            fragment,
            geometry.paint_offset,
            node.pixel_snap_scale,
        );
        // Not Chromium: the same matrix in the flat replay space, for the
        // flat transform list and the children's leading SVG matrix
        // (local = flat + paint_snap_offset).
        let svg_view_box = svg_view_box_local.map(|matrix| {
            if property_space_delta.x == 0.0 && property_space_delta.y == 0.0 {
                matrix
            } else {
                MultiplyTransforms(
                    &TranslationTransform(-property_space_delta.x, -property_space_delta.y),
                    &matrix,
                )
            }
        });
        let mut child_properties = node.properties.clone();
        let mut child_transforms: Vec<TransformMatrix> = node.transforms.to_vec();
        let preserves_3d = style.is_some_and(ComputedStyle::Preserves3D);
        let mut child_rendering_context_id = if preserves_3d {
            paint_artifact::property_cell::with_access(|a| {
                node.properties.nodes.transform.RenderingContextId(a)
            })
        } else {
            0
        };
        let pre_perspective_should_flatten = !preserves_3d;
        // This is captured before Perspective: perspective changes flattening
        // for descendant geometry, but not backface inheritance.
        let child_can_inherit_backface = pre_perspective_should_flatten;
        let mut child_should_flatten = pre_perspective_should_flatten;
        // UpdatePerspective: `style.UsedPerspective()` around
        // `style.PerspectiveOrigin()`, converted only while the node updates.
        if let Some((depth, origin)) = style.filter(|style| style.HasPerspective()).map(|style| {
            (
                f64::from(style.UsedPerspective()),
                layout_style_paint::style_paint_values::PerspectiveOrigin(style),
            )
        }) {
            if !depth.is_finite() || depth <= 0.0 {
                panic!("used perspective depth must be finite and positive");
            }
            let pivot = Offset {
                x: geometry.paint_offset.x
                    + origin.pixels.x
                    + fragment.ViewSize().width * origin.percentages.x / 100.0,
                y: geometry.paint_offset.y
                    + origin.pixels.y
                    + fragment.ViewSize().height * origin.percentages.y / 100.0,
            };
            let mut perspective = TransformMatrix::default();
            perspective.values[11] = -1.0 / depth;
            let matrix = MultiplyTransforms(
                &TranslationTransform(pivot.x, pivot.y),
                &MultiplyTransforms(&perspective, &TranslationTransform(-pivot.x, -pivot.y)),
            );
            let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::Perspective);
            child_properties.nodes.transform = self.UpdateTransformProperty(TransformPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::TransformPaintPropertyNodeState {
                compositor: TransformCompositorState(fragment, PaintPropertyRole::Perspective),
                scroll_parent_scroll_translation: None,
                parent: Some(child_properties.nodes.transform.clone()),
                matrix,
                origin: [0.0; 3],
                flattens_inherited_transform: pre_perspective_should_flatten,
                rendering_context_id: child_rendering_context_id,
                backface_visibility: PaintBackfaceVisibility::Inherited,
                scroll: None,
                sticky_constraint: None,
                direct_compositing_reasons: Default::default(),
            }));
            child_properties.transform_id = id;
            child_transforms.push(matrix);
            // Chromium's perspective node itself must not flatten, otherwise
            // its child 3D transforms never receive perspective.
            child_should_flatten = false;
        }
        // Chromium inserts ReplacedContentTransform after Perspective and
        // before ScrollTranslation, so the content transform scrolls with the
        // replaced element rather than wrapping its scroll node.
        if let Some(matrix) = svg_view_box_local {
            let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::ReplacedContentTransform);
            child_properties.nodes.transform = self.UpdateTransformProperty(TransformPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::TransformPaintPropertyNodeState {
                compositor: TransformCompositorState(
                    fragment,
                    PaintPropertyRole::ReplacedContentTransform,
                ),
                scroll_parent_scroll_translation: None,
                parent: Some(child_properties.nodes.transform.clone()),
                matrix,
                origin: [0.0; 3],
                flattens_inherited_transform: child_should_flatten,
                rendering_context_id: child_rendering_context_id,
                backface_visibility: PaintBackfaceVisibility::Inherited,
                scroll: None,
                sticky_constraint: None,
                direct_compositing_reasons: Default::default(),
            }));
            child_properties.transform_id = id;
            child_should_flatten = true;
            child_rendering_context_id = 0;
        }
        // UpdateScrollTranslation records negative ScrollPosition and
        // associates the Scroll node with that transform.
        let has_scroll_translation = scroll_node.is_some()
            || (establishes && (geometry_scroll.x != 0.0 || geometry_scroll.y != 0.0))
            || scroll_origin.x != 0.0
            || scroll_origin.y != 0.0;
        if has_scroll_translation {
            let id = self.walk.RegisterProperty(fragment, PaintPropertyRole::ScrollTranslation);
            child_properties.nodes.transform = self.UpdateTransformProperty(TransformPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::TransformPaintPropertyNodeState {
                compositor: TransformCompositorState(
                    fragment,
                    PaintPropertyRole::ScrollTranslation,
                ),
                scroll_parent_scroll_translation: None,
                parent: Some(child_properties.nodes.transform.clone()),
                matrix: TranslationTransform(-scroll_position.x, -scroll_position.y),
                origin: [0.0; 3],
                flattens_inherited_transform: child_should_flatten,
                rendering_context_id: child_rendering_context_id,
                backface_visibility: PaintBackfaceVisibility::Inherited,
                scroll: scroll_node,
                sticky_constraint: None,
                direct_compositing_reasons: CompositingReasonFinder::TransformReasons(
                    fragment,
                    PaintPropertyRole::ScrollTranslation,
                    false,
                ),
            }));
            child_properties.transform_id = id;
            // The flat replay space's scroll boundary: as PaintOffsetTranslation
            // resets the flat paint space, ScrollTranslation ends the flat
            // transform list's reach. The node is updated in place
            // (kChangedOnlySimpleValues) and the children's FragmentData stays
            // in the scroll contents space, so a scroll forces no subtree
            // update (paint_property_tree_builder.cc:3769-3827;
            // pre_paint_tree_walk.cc NeedsTreeBuilderContextUpdate). Readers
            // that need root coordinates compose the live node
            // (geometry_mapper::FlatScrollCorrection).
        }
        node.cull_decision_inputs = crate::cull_rect_updater::CullRectDecisionInputs {
            has_filter_that_moves_pixels,
            has_perspective,
            has_active_transform_animation,
            has_non_composited_transform,
        };
        let infinite_cull = crate::cull_rect_updater::ShouldUseInfiniteCullRect(
            fragment,
            inherited.subtree_should_use_infinite_cull_rect,
            has_filter_that_moves_pixels,
            has_perspective,
            has_active_transform_animation,
            has_non_composited_transform,
            self.previous_paint_result,
        );
        SyncPropertyIds(&mut child_properties);
        node.contents_properties = child_properties.clone();
        node.properties = border_box_properties;
        SyncPropertyIds(&mut node.properties);
        if infinite_cull.use_infinite {
            node.cull_rect = None;
            node.self_cull_rect = None;
        } else {
            let expansion_ratio = crate::cull_rect_updater::ExpansionRatio(document_resources.map(|resources| &**resources));
            let (self_cull_rect, self_expanded) = CullRectUpdater::ComputeFragmentCullRect(
                parent_cull_rect,
                old_self_cull_rect,
                &self.walk.viewport_properties.nodes,
                &parent_properties.nodes,
                &node.properties.nodes,
                expansion_ratio,
            );
            node.self_cull_rect = self_cull_rect;
            let (contents_cull_rect, contents_expanded) = CullRectUpdater::ComputeFragmentContentsCullRect(
                node.self_cull_rect,
                old_contents_cull_rect,
                &self.walk.viewport_properties.nodes,
                &node.properties.nodes,
                &node.contents_properties.nodes,
                expansion_ratio,
            );
            node.cull_rect = contents_cull_rect;
            node.cull_rect_expanded = (self_expanded, contents_expanded);
        }
        if let Some(svg) = svg_view_box {
            child_transforms.push(svg);
        }
        // Chromium's PaintOffset is LOCAL to the local border box transform
        // node: the builder's own accumulation (ResolveFragmentGeometry).
        let local_paint_offset = geometry.paint_offset;
        // cpp: FragmentPaintPropertyTreeBuilder::UpdateForObjectLocation
        // (paint_property_tree_builder.cc:4143-4168). An ancestor can move
        // this object without dirtying its local Layout geometry: a LOCAL
        // FragmentData::PaintOffset() change admits paint invalidation before
        // the invalidator decides whether to reuse its drawing.
        if old_paint_offset.is_some_and(|old| old != node.LocalPaintOffset()) {
            node.fragment
                .as_mut()
                .expect("property builder must retain its fragment")
                .pre_paint_invalidation
                .should_check_for_paint_invalidation = true;
        }
        self.WriteFragmentData(local_paint_offset, &node.properties.nodes);
        // The slots this object's build registered, and the maximum change
        // their in-place updates reported.
        let own_keys: Vec<_> = self.walk.own_key_log.drain(own_key_start..).collect();
        let own_change = self
            .walk
            .own_change_log
            .drain(own_change_start..)
            .max()
            .unwrap_or_default();
        node.cache = Some(NodeCache {
            inherited,
            children: ChildContext {
                inside_blocking_wheel_event_handler: fragment
                    .paint
                    .InsideBlockingWheelEventHandler(),
                blocking_wheel_event_handler_changed: false,
                paint_offset: ChildGeometryOrigin(
                    fragment,
                    local_paint_offset,
                    has_scroll_translation.then_some(scroll_origin),
                ),
                origin: child_origin,
                paint_space: if has_scroll_translation {
                    Offset {
                        x: paint_space_origin.x - scroll_origin.x,
                        y: paint_space_origin.y - scroll_origin.y,
                    }
                } else {
                    paint_space_origin
                },
                clip: node.clip,
                cull: node.cull_rect,
                transforms: if child_transforms.len() == node.transforms.len() {
                    node.transforms.clone()
                } else {
                    FlatTransforms::from(child_transforms)
                },
                opacity: node.opacity,
                fixed_background_acts_as_scroll: node.fixed_background_acts_as_scroll,
                canvas_contents: fragment
                    .paint
                    .CanvasLayoutObjectIdentity()
                    .map(|layout_object| CanvasContentsContext {
                        layout_object,
                        properties: child_properties.clone(),
                    })
                    .or(canvas_contents),
                properties: child_properties,
                rendering_context_id: child_rendering_context_id,
                should_flatten_inherited_transform: child_should_flatten,
                can_inherit_backface_visibility: child_can_inherit_backface,
                // UpdateReplacedContentTransform also resets the subpixel
                // delta below an SVG root (paint_property_tree_builder.cc:
                // 3420-3426).
                directly_composited_container_paint_offset_subpixel_delta: if fragment
                    .paint
                    .HasSource()
                    && fragment.paint.SourceKind() == NodeKind::kSvgRoot
                {
                    Offset::default()
                } else {
                    node.directly_composited_container_paint_offset_subpixel_delta
                },
                subtree_should_use_infinite_cull_rect: infinite_cull.subtree_should_use_infinite,
                flex_or_grid_items: children_are_flex_or_grid_items,
                svg: svg_view_box,
            },
            own_change,
            own_keys,
        });
        if let Some(shadow) = shadow {
            shadow.Finish();
        }
        node
    }
}

/// Snaps float noise out of the delta between two exact offsets of one
/// object (both are sums of LayoutUnit values; a nonzero delta is a real
/// space difference).
fn DerivedSpaceDelta(local: Offset, flat: Offset) -> Offset {
    let component = |value: f64| if value.abs() < 1e-9 { 0.0 } else { value };
    Offset {
        x: component(local.x - flat.x),
        y: component(local.y - flat.y),
    }
}

/// S7.D1 verification aid (S7 local-space design, section 4 S7.D1): under
/// `RECHROM_S7_BUILDER_SHADOW=1` each build also derives what the retired
/// flat builder produced from the same inherited context (its flat geometry
/// entered at the projected FlatToPropertySpaceOffset delta, the flat space
/// projected into the property space) and logs every difference from the
/// LOCAL accumulation as one `rechrom-s7-builder-shadow` line on stderr. The
/// comparison is per build step: a difference is reported at the object
/// whose own step diverges, and its descendants inherit the new context.
/// - `paint_offset`: FragmentData::PaintOffset (LayoutUnit) of the retired
///   flat + projection against the local accumulation;
/// - `flat_offset`: the retired flat offset against the FlatReplayData one,
///   which now enters each object at the derived delta (local - flat);
/// - `matrix`: each transform node's matrix, entry-wise within 1e-9; a
///   difference below 1/64 px in the translation entries only is reported
///   as `subpixel` (transform-origin resolved at a projected offset);
/// - `rect`: the filter reference boxes, which are scaled after the offset
///   and so not a plain translation of the paint offset. Every clip node
///   rect is still the flat rect moved by the derived delta, so it equals
///   the retired rect exactly when `paint_offset` does.
/// The retired projection was None (read as 0) where the flat space was no
/// translation of the property space (`no_projection`, e.g. perspective or
/// a 3D context) and left the element canvas transform out (`canvas`); a
/// difference there is the known flat-space defect, not a regression.
/// Not Chromium; deleted with the flat replay space (S7.D2).
struct BuilderShadow {
    client: u64,
    node: u64,
    kind: NodeKind,
    retired_delta: Option<Offset>,
    local_delta: Offset,
    mismatches: Vec<String>,
}

impl BuilderShadow {
    fn Enabled() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| {
            std::env::var_os("RECHROM_S7_BUILDER_SHADOW").is_some_and(|value| value != "0")
        })
    }

    fn Begin(fragment: &FragmentPaintData) -> Option<Self> {
        Self::Enabled().then(|| Self {
            client: fragment.paint.DisplayItemClientId(),
            node: fragment.ViewNodeId(),
            kind: fragment.paint.SourceKind(),
            retired_delta: None,
            local_delta: Offset::default(),
            mismatches: Vec::new(),
        })
    }

    fn CompareMatrix(
        &mut self,
        role: PaintPropertyRole,
        retired: &TransformMatrix,
        local: &TransformMatrix,
    ) {
        let differs = |index: usize| (retired.values[index] - local.values[index]).abs() > 1e-9;
        if !(0..16).any(differs) {
            return;
        }
        let subpixel = !(0..16).filter(|index| *index != 12 && *index != 13).any(differs)
            && (retired.values[12] - local.values[12]).abs() < 1.0 / 64.0
            && (retired.values[13] - local.values[13]).abs() < 1.0 / 64.0;
        self.mismatches.push(format!(
            "{{\"what\":\"matrix\",\"role\":\"{role:?}\",\"subpixel\":{subpixel},\"retired\":{:?},\"local\":{:?}}}",
            retired.values, local.values
        ));
    }

    /// `retired_flat` is the retired builder's flat offset and
    /// `retired_delta` the projection it added to it; `flat` is the flat
    /// offset FlatReplayData now keeps and `local` the local accumulation.
    fn ComparePaintOffset(
        &mut self,
        retired_flat: Offset,
        retired_delta: Offset,
        flat: Offset,
        local: Offset,
        no_projection: bool,
        canvas: bool,
    ) {
        self.retired_delta = Some(retired_delta);
        // The offset between the local and the retired flat paint space,
        // where the retired builder built its rects.
        self.local_delta = Offset {
            x: local.x - retired_flat.x,
            y: local.y - retired_flat.y,
        };
        if (flat.x - retired_flat.x).abs() > 1e-9 || (flat.y - retired_flat.y).abs() > 1e-9 {
            // The flat replay space itself moved (it now enters each object
            // at the derived delta): FlatReplayData differs, the local values
            // need not.
            self.mismatches.push(format!(
                "{{\"what\":\"flat_offset\",\"retired\":[{},{}],\"flat\":[{},{}]}}",
                retired_flat.x, retired_flat.y, flat.x, flat.y
            ));
        }
        let retired = Offset {
            x: retired_flat.x + retired_delta.x,
            y: retired_flat.y + retired_delta.y,
        };
        let retired_units = super::LayoutUnitPaintOffset(retired);
        let local_units = super::LayoutUnitPaintOffset(local);
        if retired_units != local_units {
            self.mismatches.push(format!(
                "{{\"what\":\"paint_offset\",\"no_projection\":{no_projection},\"canvas\":{canvas},\"retired\":[{},{}],\"local\":[{},{}]}}",
                retired.x, retired.y, local.x, local.y
            ));
        }
    }

    /// `rect` is LOCAL, built at the local paint offset and then scaled by
    /// `inverse_scale`; the retired builder scaled the same rect at the flat
    /// offset and then moved it by its projected delta.
    fn CompareScaledRect(&mut self, what: &str, rect: PaintRect, inverse_scale: f64) {
        let Some(retired_delta) = self.retired_delta else {
            return;
        };
        let local_delta = self.local_delta;
        let retired = PaintRect {
            x: rect.x - local_delta.x * inverse_scale + retired_delta.x,
            y: rect.y - local_delta.y * inverse_scale + retired_delta.y,
            ..rect
        };
        if (retired.x - rect.x).abs() > 1e-9 || (retired.y - rect.y).abs() > 1e-9 {
            self.mismatches.push(format!(
                "{{\"what\":\"rect\",\"rect\":\"{what}\",\"retired\":[{},{}],\"local\":[{},{}]}}",
                retired.x, retired.y, rect.x, rect.y
            ));
        }
    }

    fn Finish(self) {
        if self.mismatches.is_empty() {
            return;
        }
        eprintln!(
            "rechrom-s7-builder-shadow {{\"client\":{},\"node\":{},\"kind\":\"{:?}\",\"mismatches\":[{}]}}",
            self.client,
            self.node,
            self.kind,
            self.mismatches.join(",")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isolation_without_blending_descendants_does_not_create_effect() {
        assert!(!NeedsCssBlendEffect(
            PaintBlendMode::kNormal,
            true,
            true,
            false,
        ));
        assert!(NeedsCssBlendEffect(
            PaintBlendMode::kNormal,
            true,
            true,
            true,
        ));
        assert!(NeedsCssBlendEffect(
            PaintBlendMode::kMultiply,
            false,
            false,
            false,
        ));
    }
}
