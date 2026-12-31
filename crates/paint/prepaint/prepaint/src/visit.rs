//! Prepare the visit and publish its property and cull results on FragmentData.
use crate::walk::{PaintFragmentSource, PrePaintDocument, PrePaintTreeWalk};
use culling::ICullRectUpdater;
use layout::result::{FragmentPaintData, PaintFragmentCursor, PrePaintSlot};
use layout::values::NodeKind;
use layout_style::style::computed_style::ComputedStyle;
use paint_artifact::PaintRect;
use paint_input_types::layout_input::Offset;
use paint_properties::engine::{
    ChildrenAreFlexOrGridItems, EstablishesFixedBackgroundContainingBlock,
};
use paint_properties::{
    CanvasContentsContext, ChildContext, ChildGeometryOrigin, ChildTransformContext,
    HasSupportedDirectCompositingReasons, IPaintPropertyTreeBuilder, InheritedContext,
    LayoutUnitPaintOffset, NodeCache, PaintPropertyUpdate, PaintTreeNode, PropertyTreeState,
    ResolveFragmentGeometry, SourceStyle,
};
use prepaint_data::fragment::PrePaintFragmentData;
use prepaint_data::slots::{ObjectPaintPropertySlot, PaintPropertySlotNodeRef};

pub(super) struct FragmentPaintPropertyTreeBuilder<'a> {
    builder: &'a dyn IPaintPropertyTreeBuilder,
    updater: &'a dyn ICullRectUpdater,
    /// The walk owns the ObjectPaintProperties slots this builder updates in
    /// place. The builder holds no property proof across a build: each read
    /// takes the shared proof for its expression and each slot `Update` the
    /// exclusive one (`PropertyWriter::Update*Property`).
    walk: &'a mut PrePaintDocument,
    previous_paint_result: paint_artifact::PaintResult,
    // The node's offset in its paint-tree parent from its source cursor;
    // fixtures without a cursor use their recorded offset.
    link_offset: Option<Offset>,
    // The context_.current.paint_offset the paint parent handed this object
    // (LOCAL to the inherited transform); fixtures without one start at
    // zero.
    parent_paint_offset: Option<Offset>,
    // The node's source cursor, through which it reads its document's paint
    // resources while it is built; fixtures without a cursor keep theirs.
    source_cursor: Option<PaintFragmentCursor<'static>>,
    // Borrowed only for this build, never retained on the node.
    source_slot: Option<&'a PrePaintSlot>,
    // The live node each registered fragment slot holds
    // after its `Update*Property`, in update order. BuildNode adopts these
    // same `Arc`s into the occurrence's ObjectPaintProperties.
    own_slot_nodes: Vec<(ObjectPaintPropertySlot, PaintPropertySlotNodeRef)>,
    // The mask-image opacity suppression this build stored in its Effect
    // node, written to the occurrence's FragmentData with the slots.
    mask_suppresses_opacity: bool,
}

impl<'a> FragmentPaintPropertyTreeBuilder<'a> {
    pub(super) fn new(walk: &'a mut PrePaintTreeWalk) -> Self {
        Self {
            builder: walk.property_builder.as_ref(),
            updater: walk.cull_rect_updater.as_ref(),
            walk: &mut walk.document,
            previous_paint_result: paint_artifact::PaintResult::kMayBeClippedByCullRect,
            link_offset: None,
            parent_paint_offset: None,
            source_cursor: None,
            source_slot: None,
            own_slot_nodes: Vec::new(),
            mask_suppresses_opacity: false,
        }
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
        let Some(slot) = self.source_slot else {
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

    pub(super) fn with_source(mut self, source: PaintFragmentSource<'a>) -> Self {
        self.source_slot = source.PrePaintSlot();
        let cursor = source.Cursor();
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
        parent_cull_rect: Option<PaintRect>,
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
        let can_have_properties = self.builder.ObjectTypeMightNeedPaintProperties(fragment);
        if can_have_properties {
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
        }
        self.mask_suppresses_opacity = false;
        let own_key_start = self.walk.own_key_log.len();
        let own_change_start = self.walk.own_change_log.len();
        self.own_slot_nodes.clear();
        let link_offset = self.link_offset.unwrap_or(fragment.offset);
        // The context_.current.paint_offset the paint parent handed this
        // object; a fixture without one starts at zero.
        let parent_paint_offset = self.parent_paint_offset.unwrap_or_default();
        let inherited = InheritedContext {
            inside_blocking_wheel_event_handler: false,
            blocking_wheel_event_handler_changed: false,
            paint_offset: parent_paint_offset,
            cull: parent_cull_rect,
            fixed_background_acts_as_scroll: inherited_fixed_background_acts_as_scroll,
            properties: parent_properties,
            canvas_contents,
            rendering_context_id: inherited_rendering_context_id,
            should_flatten_inherited_transform: inherited_should_flatten_transform,
            can_inherit_backface_visibility: inherited_can_inherit_backface,
            directly_composited_container_paint_offset_subpixel_delta:
                inherited_directly_composited_subpixel_delta,
            subtree_should_use_infinite_cull_rect: inherited_subtree_should_use_infinite_cull_rect,
            root: is_root,
            flex_or_grid_item: is_flex_or_grid_item,
        };
        let mut node = PaintTreeNode::WithProperties(inherited.properties.clone());
        node.SetFragment(fragment);
        node.BindSource(self.source_cursor, None);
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
        node.fixed_background_acts_as_scroll = inherited_fixed_background_acts_as_scroll
            || EstablishesFixedBackgroundContainingBlock(fragment, is_root);
        // UpdateForObjectLocation and the transform steps, accumulating the
        // LOCAL context_.current.paint_offset (paint_property_tree_builder.cc
        // 4143-4168).
        let mut geometry = ResolveFragmentGeometry(
            fragment,
            link_offset,
            parent_paint_offset,
            inherited.directly_composited_container_paint_offset_subpixel_delta,
        );
        if can_have_properties && style.is_some() && HasSupportedDirectCompositingReasons(fragment)
        {
            // paint_property_tree_builder.cc UpdateForPaintOffsetTranslation:
            // `context_.current.paint_offset - context_.old_paint_offset`,
            // both LOCAL below the PaintOffsetTranslation.
            geometry.directly_composited_container_paint_offset_subpixel_delta =
                if geometry.applies_paint_offset_translation && old_had_paint_offset_translation {
                    let current = LayoutUnitPaintOffset(geometry.paint_offset);
                    old_paint_offset.map_or_else(Offset::default, |old| Offset {
                        x: current.x - old.x,
                        y: current.y - old.y,
                    })
                } else {
                    Offset::default()
                };
        }
        node.paint_offset = geometry.paint_offset;
        node.directly_composited_container_paint_offset_subpixel_delta =
            geometry.directly_composited_container_paint_offset_subpixel_delta;
        node.pixel_snap_scale = document_resources
            .map_or(1.0, |resources| resources.ArtifactToDeviceScale())
            .max(f64::MIN_POSITIVE);
        node.cull_rect = parent_cull_rect;
        node.self_cull_rect = parent_cull_rect;
        // cpp: InitPaintProperties and FragmentPaintPropertyTreeBuilder::
        // UpdateForSelf (4220-4310). Text still updates paint offset and
        // participates in invalidation, but inherits the parent's nodes.
        let child_transform = if can_have_properties {
            let writer = self.walk.PropertyWriter(
                fragment,
                own_key_start,
                &mut self.own_slot_nodes,
                &mut self.mask_suppresses_opacity,
            );
            self.builder.UpdatePaintProperties(PaintPropertyUpdate::new(
                writer,
                fragment,
                &inherited,
                &geometry,
                document_resources,
                &mut node,
            ))
        } else {
            self.walk.stats.inherited_properties += 1;
            ChildTransformContext::default()
        };
        let infinite_cull = self.updater.ShouldUseInfiniteCullRect(
            fragment,
            inherited.subtree_should_use_infinite_cull_rect,
            node.cull_decision_inputs,
            self.previous_paint_result,
        );
        if infinite_cull.use_infinite || self.walk.IsUnclippedLayoutView(fragment) {
            node.cull_rect = None;
            node.self_cull_rect = None;
        } else {
            let expansion_ratio = crate::cull_rect_updater::ExpansionRatio(
                document_resources.map(|resources| &**resources),
            );
            let (self_cull_rect, self_expanded) = self.updater.MapCullRect(
                parent_cull_rect,
                old_self_cull_rect,
                &self.walk.viewport_properties.nodes,
                &inherited.properties.nodes,
                &node.properties.nodes,
                expansion_ratio,
            );
            node.self_cull_rect = self_cull_rect;
            let (contents_cull_rect, contents_expanded) = self.updater.MapCullRect(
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
            inherited_cull: parent_cull_rect,
            children: ChildContext {
                inside_blocking_wheel_event_handler: fragment
                    .paint
                    .InsideBlockingWheelEventHandler(),
                blocking_wheel_event_handler_changed: false,
                paint_offset: ChildGeometryOrigin(
                    fragment,
                    local_paint_offset,
                    child_transform.scroll_origin,
                ),
                cull: node.cull_rect,
                fixed_background_acts_as_scroll: node.fixed_background_acts_as_scroll,
                canvas_contents: fragment
                    .paint
                    .CanvasLayoutObjectIdentity()
                    .map(|layout_object| CanvasContentsContext {
                        layout_object,
                        properties: node.contents_properties.clone(),
                    })
                    .or(inherited.canvas_contents),
                properties: node.contents_properties.clone(),
                rendering_context_id: child_transform.rendering_context_id,
                should_flatten_inherited_transform: child_transform.should_flatten,
                can_inherit_backface_visibility: child_transform.can_inherit_backface,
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
                flex_or_grid_items: ChildrenAreFlexOrGridItems(fragment),
            },
            own_change,
            own_keys,
        });
        node
    }
}
