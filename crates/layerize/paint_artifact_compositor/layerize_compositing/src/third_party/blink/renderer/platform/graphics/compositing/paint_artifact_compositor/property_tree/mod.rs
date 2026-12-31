// Translation status: complete
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:1-37.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:59-62.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:38-58.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:63-227.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:364-422.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:423.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1-27.
// Rust modules replace include guards, includes, exports and namespaces.

mod clip_synthesis;
pub use clip_synthesis::*;
mod engine;
pub use engine::*;
mod transform_node;
pub use transform_node::*;
mod clip_node;
pub use clip_node::*;
mod effect_node;
pub use effect_node::*;
mod scroll_node;
pub use scroll_node::*;
mod render_surface_reason;
pub use render_surface_reason::*;

pub type CcTransformNode = TransformNode<GfxTransform>;
pub type CcEffectNode = EffectNode<
    paint_artifact::cc::paint::filter_operations::FilterOperations,
    crate::commit::skia_region::SkPath,
>;

use crate::cc::layers::layer::{LayerContext, MainLayerHostId, MainLayerHostRead};
use super::{
    ClipPaintPropertyNode, EffectPaintPropertyNode, GeometryMapperContext, GfxTransform,
    LayerListBuilder, PaintPropertyChange, PropertyTreeManagerClientFacade,
    ScrollPaintPropertyNode, TransformPaintPropertyNode,
};
use crate::commit::{geometry::{PointF, RRectF, Rect, RectF, Transform as _}, input_types::ElementId, property_types::{BlendMode, MaskFilterInfo}};
use crate::cc::{
    input::main_thread_scrolling_reason::{MainThreadRepaintReason, MainThreadRepaintReasons},
    layers::layer::LayerRef,
    trees::{
        clip_node::ClipNode,
        damage_reason::DamageReason,
        effect_node::{EffectNode, RenderSurfaceReason},
        property_ids::{kInvalidPropertyNodeId, kRootPropertyNodeId, kSecondaryRootPropertyNodeId},
        scroll_node::ScrollNode,
        transform_node::TransformNode,
    },
};
use crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper::GeometryMapper;
use std::collections::HashSet;

// TransformPaintPropertyNode::Root() and its clip, effect and scroll
// equivalents return the sequence's static sentinel by reference
// (transform_paint_property_node.cc:117-122); retain only that node.
pub fn RootTransformNode() -> TransformPaintPropertyNode {
    ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        TransformPaintPropertyNode::from_arc(root.transform.clone())
    })
}
pub fn RootClipNode() -> ClipPaintPropertyNode {
    ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        ClipPaintPropertyNode::from_arc(root.clip.clone())
    })
}
pub fn RootEffectNode() -> EffectPaintPropertyNode {
    ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        EffectPaintPropertyNode::from_arc(root.effect.clone())
    })
}
pub fn RootScrollNode() -> ScrollPaintPropertyNode {
    ::paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        ScrollPaintPropertyNode::from_arc(paint_artifact::property_cell::with_access(|a| {
            root.transform
                .ScrollNode(a)
                .expect("native ScrollRoot")
                .clone()
        }))
    })
}
// TransformPaintPropertyNode::ScrollNode() (transform_paint_property_node.h:216-219).
pub fn ScrollNodeForTransform(
    t: &TransformPaintPropertyNode,
) -> Option<ScrollPaintPropertyNode> {
    paint_artifact::property_cell::with_access(|a| {
        t.node()
            .ScrollNode(a)
            .map(|s| ScrollPaintPropertyNode::from_arc(s.clone()))
    })
}
// gfx::Transform::MakeScale (property_tree_manager.cc:333-336).
fn UniformScaleTransform(scale: f32) -> GfxTransform {
    let mut t = GfxTransform::default();
    t.transform_mut().Scale(scale, scale);
    t
}
// GeometryMapper::SourceToDestinationProjection.
fn SourceToDestinationProjection(
    s: &TransformPaintPropertyNode,
    d: &TransformPaintPropertyNode,
) -> GfxTransform {
    GeometryMapper::<GeometryMapperContext>::SourceToDestinationProjection(s, d)
}
// Source: platform/graphics/compositor_element_id.cc:41-49. Replace only
// namespace bits, preserving the original unique object identity.
fn EffectMaskElementId(effect: ElementId) -> ElementId {
    let n = foundation::CompositorElementIdNamespace::kEffectMask as u64;
    let bits = foundation::compositor_element_id::kCompositorNamespaceBitCount
        + foundation::compositor_element_id::kCompositorReservedBitCount;
    ElementId::new(
        (effect.GetInternalValue() & !((1u64 << bits) - 1))
            | (n << foundation::compositor_element_id::kCompositorReservedBitCount),
    )
}
// CompositorElementIdFromUniqueObjectId(NewUniqueObjectId()).
pub fn NewUniqueElementId() -> ElementId {
    ElementId::new(
        foundation::CompositorElementIdFromUniqueObjectId(
            foundation::NewUniqueObjectId(),
            foundation::CompositorElementIdNamespace::kUniqueObjectId,
        )
        .GetInternalValue(),
    )
}
// Source: property_tree_manager.cc:372-376. The source static is one immutable
// native identity, not a mutable owner registry or a Page-specific cache.
pub fn RootEffectElementId() -> ElementId {
    static ID: std::sync::OnceLock<ElementId> = std::sync::OnceLock::new();
    *ID.get_or_init(NewUniqueElementId)
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:38-40.
pub type StackTransformPaintPropertyNodeVector = Vec<TransformPaintPropertyNode>;

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:272-318.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CcEffectType(u8);

impl CcEffectType {
    pub const kEffect: Self = Self(0);
    pub const kSyntheticForNonTrivialClip: Self = Self(1 << 0);
    pub const kSyntheticFor2dAxisAlignment: Self = Self(1 << 1);

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl std::ops::BitOr for CcEffectType {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl std::ops::BitOrAssign for CcEffectType {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    kAligned,
    kMisaligned,
    kUnknown,
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:42-57.
// PropertyTreeManagerClient is PaintArtifactCompositor's call-scoped
// PropertyTreeManagerClientFacade, its one implementation.

pub struct EffectState {
    pub effect: Option<EffectPaintPropertyNode>,
    pub clip: Option<ClipPaintPropertyNode>,
    pub transform: Option<TransformPaintPropertyNode>,
    pub effect_id: i32,
    pub effect_type: CcEffectType,
    pub may_be_2d_axis_misaligned_to_render_surface: Alignment,
    pub contained_by_non_render_surface_synthetic_rounded_clip: bool,
}
impl Clone for EffectState {
    fn clone(&self) -> Self {
        Self {
            effect: self.effect.clone(),
            clip: self.clip.clone(),
            transform: self.transform.clone(),
            effect_id: self.effect_id,
            effect_type: self.effect_type,
            may_be_2d_axis_misaligned_to_render_surface: self
                .may_be_2d_axis_misaligned_to_render_surface,
            contained_by_non_render_surface_synthetic_rounded_clip: self
                .contained_by_non_render_surface_synthetic_rounded_clip,
        }
    }
}
impl Default for EffectState {
    fn default() -> Self {
        Self {
            effect: None,
            clip: None,
            transform: None,
            effect_id: 0,
            effect_type: CcEffectType::kEffect,
            may_be_2d_axis_misaligned_to_render_surface: Alignment::kAligned,
            contained_by_non_render_surface_synthetic_rounded_clip: false,
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:320-338.
pub struct CurrentEffectState {
    pub effect: Option<EffectPaintPropertyNode>,
    pub clip: Option<ClipPaintPropertyNode>,
    pub transform: Option<TransformPaintPropertyNode>,
    pub effect_id: i32,
    pub effect_type: CcEffectType,
    pub may_be_2d_axis_misaligned_to_render_surface: Alignment,
    pub contained_by_non_render_surface_synthetic_rounded_clip: bool,
}
impl Default for CurrentEffectState {
    fn default() -> Self {
        Self {
            effect: None,
            clip: None,
            transform: None,
            effect_id: 0,
            effect_type: CcEffectType::kEffect,
            may_be_2d_axis_misaligned_to_render_surface: Alignment::kAligned,
            contained_by_non_render_surface_synthetic_rounded_clip: false,
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:28-36.
impl From<&CurrentEffectState> for EffectState {
    fn from(current: &CurrentEffectState) -> Self {
        Self {
            effect: current.effect.clone(),
            clip: current.clip.clone(),
            transform: current.transform.clone(),
            effect_id: current.effect_id,
            effect_type: CcEffectType::kEffect,
            may_be_2d_axis_misaligned_to_render_surface: current
                .may_be_2d_axis_misaligned_to_render_surface,
            contained_by_non_render_surface_synthetic_rounded_clip: current
                .contained_by_non_render_surface_synthetic_rounded_clip,
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:38-47.
impl From<&EffectState> for CurrentEffectState {
    fn from(state: &EffectState) -> Self {
        Self {
            effect: state.effect.clone(),
            clip: state.clip.clone(),
            transform: state.transform.clone(),
            effect_id: state.effect_id,
            effect_type: CcEffectType::kEffect,
            may_be_2d_axis_misaligned_to_render_surface: state
                .may_be_2d_axis_misaligned_to_render_surface,
            contained_by_non_render_surface_synthetic_rounded_clip: state
                .contained_by_non_render_surface_synthetic_rounded_clip,
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:63-71.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:340-422.
// Like the source STACK_ALLOCATED owner, this value only borrows the live Paint
// nodes, cc trees, root layer, builder, and call-scoped Layer context. It owns
// no snapshot and leaves no backpointer in any resident object.
pub struct PropertyTreeManager<'manager, 'context, 'client> {
    engines: &'manager PropertyTreeEngine,
    current_: EffectState,
    client_: &'manager mut PropertyTreeManagerClientFacade<'client>,
    // Source raw property_trees_ points at this host's one resident tree. The
    // identity plus current LayerContext permits short field borrows without
    // aliasing that tree through a second mutable host/context reference.
    host_id_: MainLayerHostId,
    root_layer_: &'manager LayerRef,
    layer_list_builder_: &'manager mut LayerListBuilder,
    layer_context_: &'manager mut LayerContext<'context>,
    effect_stack_: Vec<EffectState>,
    pending_clips_: Vec<(ClipPaintPropertyNode, SyntheticClip)>,
    pending_synthetic_mask_layers_: HashSet<i32>,
    pixel_moving_filter_clip_expanders_: Vec<(i32, EffectPaintPropertyNode)>,
    anchor_position_adjustment_container_ids_: HashSet<ElementId>,
    new_sequence_number_: i32,
}

impl<'manager, 'context, 'client> PropertyTreeManager<'manager, 'context, 'client> {
    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:49-66.
    pub fn new(
        engines: &'manager PropertyTreeEngine,
        client: &'manager mut PropertyTreeManagerClientFacade<'client>,
        host_id: MainLayerHostId,
        root_layer: &'manager LayerRef,
        layer_list_builder: &'manager mut LayerListBuilder,
        layer_context: &'manager mut LayerContext<'context>,
        new_sequence_number: i32,
        device_scale_factor: f32,
        device_viewport_rect: Rect,
        root_effect_element_id: ElementId,
    ) -> Self {
        let mut result = Self {
            engines,
            current_: EffectState::default(),
            client_: client,
            host_id_: host_id,
            root_layer_: root_layer,
            layer_list_builder_: layer_list_builder,
            layer_context_: layer_context,
            effect_stack_: Vec::new(),
            pending_clips_: Vec::new(),
            pending_synthetic_mask_layers_: HashSet::new(),
            pixel_moving_filter_clip_expanders_: Vec::new(),
            anchor_position_adjustment_container_ids_: HashSet::new(),
            new_sequence_number_: new_sequence_number,
        };
        result.SetupRootTransformNode(device_scale_factor);
        result.SetupRootClipNode(device_viewport_rect);
        result.SetupRootEffectNode(root_effect_element_id);
        result.SetupRootScrollNode();
        result
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:120-136.
    // Rust borrow split of the source stack object's already-borrowed fields.
    // No context, builder, tree or owner is copied or allowed to outlive self.
    pub fn LayerContextMutable(&mut self) -> &mut LayerContext<'context> {
        self.layer_context_
    }
    pub fn ClientAndLayerContext(
        &mut self,
    ) -> (&mut PropertyTreeManagerClientFacade<'client>, &mut LayerContext<'context>) {
        (self.client_, self.layer_context_)
    }
    pub fn ClientMutable(&mut self) -> &mut PropertyTreeManagerClientFacade<'client> {
        self.client_
    }
    pub fn LayerListBuilderMutable(&mut self) -> &mut LayerListBuilder {
        self.layer_list_builder_
    }
    pub fn DirectlyUpdateCompositedOpacityValue(
        effects: &dyn IEffectNodeEngine,
        host: &mut crate::runtime::main_host::LayerTreeHost,
        effect: &EffectPaintPropertyNode,
    ) -> bool {
        let cc_id = effect.CcNodeId(host.property_trees().sequence_number());
        if cc_id == kInvalidPropertyNodeId {
            return false;
        }
        let effect_tree = host.property_trees_mut().effect_tree_mutable();
        let cc_effect = effect_tree.MutableNode(cc_id);
        effects.UpdateOpacity(effect, cc_effect);
        cc_effect.effect_changed = true;
        effect_tree.set_needs_update(true);
        host.SetNeedsCommit();
        true
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:138-177.
    pub fn DirectlyUpdateScrollOffsetTransform(
        transforms: &dyn ITransformNodeEngine,
        host_id: MainLayerHostId,
        transform: &TransformPaintPropertyNode,
        layer_context: &mut LayerContext<'_>,
    ) -> bool {
        let Some(scroll_node) = ScrollNodeForTransform(transform) else {
            return false;
        };
        let cc_scroll_node_id = scroll_node.CcNodeId(
            layer_context
                .Host(host_id)
                .property_trees()
                .sequence_number(),
        );
        if cc_scroll_node_id == kInvalidPropertyNodeId
            || layer_context
                .Host(host_id)
                .property_trees()
                .scroll_tree()
                .ShouldRealizeScrollsOnMain(
                    layer_context
                        .Host(host_id)
                        .property_trees()
                        .scroll_tree()
                        .Node(cc_scroll_node_id),
                )
        {
            return false;
        }
        let cc_transform_id = transform.CcNodeId(
            layer_context
                .Host(host_id)
                .property_trees()
                .sequence_number(),
        );
        if cc_transform_id == kInvalidPropertyNodeId {
            return false;
        }
        debug_assert!(
            !layer_context
                .Host(host_id)
                .property_trees()
                .transform_tree()
                .Node(cc_transform_id)
                .is_currently_animating
        );
        let translation = transform.Get2dTranslation();
        let scroll_offset = PointF::new(-translation.x(), -translation.y());
        Self::DirectlySetScrollOffset(
            host_id,
            scroll_node.GetCompositorElementId(),
            &scroll_offset,
            layer_context,
        );
        if layer_context
            .Host(host_id)
            .property_trees()
            .transform_tree()
            .Node(cc_transform_id)
            .scroll_offset()
            != &scroll_offset
        {
            let (transform_tree, mut context) = layer_context
                .HostMut(host_id)
                .property_trees_mut()
                .transform_tree_with_context();
            let cc_transform = transform_tree.MutableNode(cc_transform_id);
            transforms.UpdateLocalMatrix(cc_transform, transform);
            cc_transform.SetTransformChanged(DamageReason::kUntracked);
            transform_tree.set_needs_update(true, &mut context);
            layer_context.HostMut(host_id).SetNeedsCommit();
        }
        true
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:253-266.
    pub fn DirectlySetScrollOffset(
        host_id: MainLayerHostId,
        element_id: ElementId,
        scroll_offset: &PointF,
        layer_context: &mut LayerContext<'_>,
    ) {
        // Rust borrow split of the same resident host. End each host borrow
        // before the layer callback; preserve source push-properties→commit.
        layer_context
            .Host(host_id)
            .WaitForProtectedSequenceCompletion();
        let changed = {
            let host = layer_context.HostMut(host_id);
            let (scroll_tree, _, state) = host.property_trees_mut().scroll_tree_with_context();
            scroll_tree.SetScrollOffset(element_id, scroll_offset, state)
        };
        if changed {
            let layer = layer_context.Host(host_id).LayerByElementId(element_id);
            if let Some(layer) = layer {
                layer.WithSource(layer_context, |object, context| {
                    object.base().SetNeedsPushProperties(
                        crate::cc::layers::layer::Layer::kChangedGeneralProperty,
                        context,
                    );
                });
            }
            layer_context.HostMut(host_id).SetNeedsCommit();
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:267-273.
    pub fn DropCompositorScrollDeltaNextCommit(
        host: &mut crate::runtime::main_host::LayerTreeHost,
        element_id: ElementId,
    ) {
        host.DropActiveScrollDeltaNextCommit(element_id);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:179-206.
    pub fn DirectlyUpdateTransform(
        transforms: &dyn ITransformNodeEngine,
        host: &mut crate::runtime::main_host::LayerTreeHost,
        transform: &TransformPaintPropertyNode,
    ) -> bool {
        debug_assert!(!transform.HasScrollNode());
        let cc_transform_id = transform.CcNodeId(host.property_trees().sequence_number());
        if cc_transform_id == kInvalidPropertyNodeId {
            return false;
        }
        {
            let (transform_tree, mut context) =
                host.property_trees_mut().transform_tree_with_context();
            let cc_transform = transform_tree.MutableNode(cc_transform_id);
            transforms.UpdateLocalMatrix(cc_transform, transform);
            cc_transform.is_currently_animating = false;
            cc_transform.SetTransformChanged(DamageReason::kUntracked);
            transform_tree.set_needs_update(true, &mut context);
        }
        host.SetNeedsCommit();
        true
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:111-118.
    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:208-228.
    pub fn DirectlyUpdatePageScaleTransform(
        transforms: &dyn ITransformNodeEngine,
        host: &mut crate::runtime::main_host::LayerTreeHost,
        transform: &TransformPaintPropertyNode,
    ) -> bool {
        debug_assert!(!transform.HasScrollNode());
        let cc_transform_id = transform.CcNodeId(host.property_trees().sequence_number());
        if cc_transform_id == kInvalidPropertyNodeId {
            return false;
        }
        let (transform_tree, mut context) = host.property_trees_mut().transform_tree_with_context();
        let page_scale = {
            let cc_transform = transform_tree.MutableNode(cc_transform_id);
            transforms.UpdateLocalMatrix(cc_transform, transform);
            debug_assert!(cc_transform.local.IsScale2d());
            let page_scale = cc_transform.local.To2dScale();
            debug_assert_eq!(page_scale.x(), page_scale.y());
            cc_transform.SetTransformChanged(DamageReason::kUntracked);
            page_scale.x()
        };
        transform_tree.set_page_scale_factor(page_scale);
        transform_tree.set_needs_update(true, &mut context);
        true
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:288-299.
    pub fn GetMainThreadRepaintReasons(
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> MainThreadRepaintReasons {
        let property_trees = host.property_trees();
        let cc_node_id = scroll.CcNodeId(property_trees.sequence_number());
        if cc_node_id != kInvalidPropertyNodeId {
            return property_trees
                .scroll_tree()
                .Node(cc_node_id)
                .main_thread_repaint_reasons;
        }
        let mut reasons = MainThreadRepaintReasons::default();
        reasons.Put(MainThreadRepaintReason::kPreferNonCompositedScrolling);
        reasons
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:301-309.
    pub fn UsesCompositedScrolling(
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> bool {
        let property_trees = host.property_trees();
        let cc_node_id = scroll.CcNodeId(property_trees.sequence_number());
        cc_node_id != kInvalidPropertyNodeId
            && property_trees.scroll_tree().Node(cc_node_id).is_composited
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:311-319.
    pub fn UsesRasterInducingScroll(
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> bool {
        let property_trees = host.property_trees();
        let cc_node_id = scroll.CcNodeId(property_trees.sequence_number());
        cc_node_id != kInvalidPropertyNodeId
            && property_trees
                .scroll_tree()
                .CanRealizeScrollsOnPendingTree(property_trees.scroll_tree().Node(cc_node_id))
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:246-251.
    pub fn DirectlyUpdateScrollingContentsCullRect(
        scrolls: &dyn IScrollNodeEngine,
        host: &mut crate::runtime::main_host::LayerTreeHost,
        scroll: &ScrollPaintPropertyNode,
        scrolling_contents_cull_rect_enabled: bool,
    ) {
        assert!(scrolling_contents_cull_rect_enabled);
        scrolls.UpdateCullRect(host.property_trees_mut().scroll_tree_mutable(), scroll);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:274-286.
    fn NonCompositedMainThreadRepaintReasons(
        &self,
        scroll_translation: &TransformPaintPropertyNode,
    ) -> MainThreadRepaintReasons {
        let scroll = ScrollNodeForTransform(scroll_translation)
            .expect("scroll translation must retain its Paint scroll node");
        let mut reasons = MainThreadRepaintReasons::default();
        if scroll.CompositedScrollingNotPreferred() {
            reasons.Put(MainThreadRepaintReason::kPreferNonCompositedScrolling);
            return reasons;
        }
        if self.layer_context_.Services().RasterInducingScrollEnabled()
            && !self
                .client_
                .ShouldForceMainThreadRepaint(scroll_translation)
        {
            return reasons;
        }
        reasons.Put(MainThreadRepaintReason::kNotOpaqueForTextAndLCDText);
        reasons
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:321-345.
    fn SetupRootTransformNode(&mut self, device_scale_factor: f32) {
        let id = {
            let (transform_tree, mut context) = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .transform_tree_with_context();
            transform_tree.clear();
            let id = transform_tree.Insert(
                &TransformNode::<GfxTransform>::default(),
                kRootPropertyNodeId,
            );
            debug_assert_eq!(id, kSecondaryRootPropertyNodeId);

            transform_tree.set_device_scale_factor(device_scale_factor);
            let to_screen = UniformScaleTransform(device_scale_factor);
            transform_tree.SetToScreen(kRootPropertyNodeId, &to_screen);
            let from_screen = to_screen.GetCheckedInverse();
            transform_tree.SetFromScreen(kRootPropertyNodeId, &from_screen);
            transform_tree.set_needs_update(true, &mut context);
            id
        };
        RootTransformNode().SetCcNodeId(self.new_sequence_number_, id);
        self.root_layer_
            .SetTransformTreeIndex(id, self.layer_context_);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:347-364.
    fn SetupRootClipNode(&mut self, device_viewport_rect: Rect) {
        let id = {
            let clip_tree = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .clip_tree_mutable();
            clip_tree.clear();
            let id = clip_tree.Insert(&ClipNode::default(), kRootPropertyNodeId);
            debug_assert_eq!(id, kSecondaryRootPropertyNodeId);
            let clip_node = clip_tree.MutableNode(id);
            clip_node.clip = RectF::from(device_viewport_rect);
            clip_node.transform_id = kRootPropertyNodeId;
            id
        };
        RootClipNode().SetCcNodeId(self.new_sequence_number_, id);
        self.root_layer_.SetClipTreeIndex(id, self.layer_context_);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:366-386.
    fn SetupRootEffectNode(&mut self, root_effect_element_id: ElementId) {
        let id = {
            let effect_tree = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable();
            effect_tree.clear();
            let id = effect_tree.Insert(
                &EffectNode::default(),
                kInvalidPropertyNodeId,
            );
            debug_assert_eq!(id, kSecondaryRootPropertyNodeId);
            let effect_node = effect_tree.MutableNode(id);
            effect_node.element_id = root_effect_element_id;
            effect_node.transform_id = kRootPropertyNodeId;
            effect_node.clip_id = kSecondaryRootPropertyNodeId;
            effect_node.render_surface_reason = RenderSurfaceReason::kRoot;
            id
        };
        self.root_layer_.SetEffectTreeIndex(id, self.layer_context_);
        let effect = RootEffectNode();
        let clip = RootClipNode();
        let transform = RootTransformNode();
        effect.SetCcNodeId(self.new_sequence_number_, id);
        self.SetCurrentEffectState(
            id,
            RenderSurfaceReason::kRoot,
            CcEffectType::kEffect,
            effect,
            clip,
            transform,
        );
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:388-398.
    fn SetupRootScrollNode(&mut self) {
        let id = {
            let (scroll_tree, context) = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .scroll_tree_mutation_context();
            scroll_tree.clear(context.state);
            let id = scroll_tree.Insert(&ScrollNode::default(), kRootPropertyNodeId);
            debug_assert_eq!(id, kSecondaryRootPropertyNodeId);
            scroll_tree.MutableNode(id).transform_id = kSecondaryRootPropertyNodeId;
            id
        };
        RootScrollNode().SetCcNodeId(self.new_sequence_number_, id);
        self.root_layer_.SetScrollTreeIndex(id, self.layer_context_);
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:470-639.
    pub fn EnsureCompositorTransformNode(&mut self, transform_node: &TransformPaintPropertyNode) -> i32 {
        let id = transform_node.CcNodeId(self.new_sequence_number_);
        if id != kInvalidPropertyNodeId {
            return id;
        }

        // Chromium runs every PaintArtifactCompositor on one Blink main
        // thread, so the process-wide Paint root's single (sequence, id)
        // cache slot cannot be changed during this call. Rechrom has one Page
        // executor per tab: another tab may rebuild its property trees and
        // replace that shared root cache entry between SetupRootTransformNode
        // and this lookup. The root's cc id is structural and invariant, so
        // recognize the source root directly instead of treating a displaced
        // cache entry as a non-root node.
        if transform_node.IsRoot() {
            return kSecondaryRootPropertyNodeId;
        }

        let parent = transform_node
            .UnaliasedParent()
            .expect("non-root Paint transform node must retain its parent");
        let parent_id = self.EnsureCompositorTransformNode(&parent);
        let id = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .transform_tree_mutable()
            .Insert(&TransformNode::default(), parent_id);

        if let Some(scroll_parent) = transform_node.ScrollParentScrollTranslation() {
            self.EnsureCompositorTransformNode(&scroll_parent);
        }

        {
            let (tree, context) = self.layer_context_.HostMut(self.host_id_)
                .property_trees_mut().transform_tree_with_context();
            self.engines.transforms.UpdateLocalMatrix(tree.MutableNode(id), transform_node);
            self.engines.transforms.Populate(transform_node, id, TransformNodeContext {
                tree,
                scrolls: context.scroll_tree,
                anchor_containers: &mut self.anchor_position_adjustment_container_ids_,
            });
        }

        let compositor_element_id = transform_node.GetCompositorElementId();
        if compositor_element_id.IsValid() {
            let transform_tree = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .transform_tree_mutable();
            transform_tree.SetElementIdForNodeId(id, compositor_element_id);
            transform_tree.MutableNode(id).element_id = compositor_element_id;
        }
        transform_node.SetCcNodeId(self.new_sequence_number_, id);

        if transform_node.HasScrollNode() {
            {
                let compositor_node = self
                    .layer_context_
                    .HostMut(self.host_id_)
                    .property_trees_mut()
                    .transform_tree_mutable()
                    .MutableNode(id);
                compositor_node.scrolls = true;
                compositor_node.should_be_snapped = true;
            }
            let scroll_id = self.EnsureCompositorScrollNode(transform_node);
            let is_composited = self.client_.NeedsCompositedScrolling(transform_node);
            let repaint_reasons = if is_composited {
                None
            } else {
                Some(self.NonCompositedMainThreadRepaintReasons(transform_node))
            };
            let compositor_scroll_node = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .scroll_tree_mutable()
                .MutableNode(scroll_id);
            compositor_scroll_node.transform_id = id;
            compositor_scroll_node.is_composited = is_composited;
            if let Some(reasons) = repaint_reasons {
                compositor_scroll_node
                    .main_thread_repaint_reasons
                    .PutAll(&reasons);
            }
            if self
                .layer_context_
                .Services()
                .ScrollingContentsCullRectOnScrollNodeEnabled()
            {
                let scroll_node = ScrollNodeForTransform(transform_node)
                    .expect("scroll translation must retain its Paint scroll node");
                self.engines.scrolls.UpdateCullRect(
                    self.layer_context_.HostMut(self.host_id_).property_trees_mut().scroll_tree_mutable(),
                    &scroll_node,
                );
            }
        }

        let parent_frame_id = if parent.IsFramePaintOffsetTranslation() {
            parent_id
        } else {
            self.layer_context_
                .Host(self.host_id_)
                .property_trees()
                .transform_tree()
                .Node(parent_id)
                .parent_frame_id
        };
        self.layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .transform_tree_mutable()
            .MutableNode(id)
            .visible_frame_element_id = transform_node.GetVisibleFrameElementId();
        self.layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .transform_tree_mutable()
            .MutableNode(id)
            .parent_frame_id = parent_frame_id;
        let (transform_tree, mut context) = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .transform_tree_with_context();
        transform_tree.set_needs_update(true, &mut context);
        id
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:641-649.
    pub fn EnsureCompositorPageScaleTransformNode(&mut self, node: &TransformPaintPropertyNode) -> i32 {
        debug_assert!(!node.IsInSubtreeOfPageScale());
        let id = self.EnsureCompositorTransformNode(node);
        let page_scale = self
            .layer_context_
            .Host(self.host_id_)
            .property_trees()
            .transform_tree()
            .Node(id)
            .local
            .To2dScale()
            .x();
        let (transform_tree, mut context) = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .transform_tree_with_context();
        transform_tree.set_page_scale_factor(page_scale);
        transform_tree.set_needs_update(true, &mut context);
        id
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:651-676.
    pub fn EnsureCompositorClipNode(&mut self, clip_node: &ClipPaintPropertyNode) -> i32 {
        let id = clip_node.CcNodeId(self.new_sequence_number_);
        if id != kInvalidPropertyNodeId {
            return id;
        }

        // See EnsureCompositorTransformNode: the native root cache assumes
        // serialized Blink main-thread conversion, while tabs convert on
        // independent Page executors here.
        if clip_node.IsRoot() {
            return kSecondaryRootPropertyNodeId;
        }

        debug_assert!(!clip_node.IsRoot());
        let parent = clip_node.ParentUnalias();
        let parent_id = self.EnsureCompositorClipNode(&parent);
        let id = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .clip_tree_mutable()
            .Insert(&ClipNode::default(), parent_id);
        let transform = clip_node.LocalTransformSpaceUnalias();
        let transform_id = self.EnsureCompositorTransformNode(&transform);
        let data = self.engines.clips.Convert(clip_node);
        {
            let compositor_node = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .clip_tree_mutable()
                .MutableNode(id);
            compositor_node.clip = data.clip;
            compositor_node.transform_id = transform_id;
        }
        if let Some(filter) = data.pixel_moving_filter {
            self.pixel_moving_filter_clip_expanders_.push((id, filter));
        }
        clip_node.SetCcNodeId(self.new_sequence_number_, id);
        self.layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .clip_tree_mutable()
            .set_needs_update(true);
        id
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:678-687.
    pub fn EnsureCompositorScrollNode(&mut self, scroll_translation: &TransformPaintPropertyNode) -> i32 {
        let scroll_node = ScrollNodeForTransform(scroll_translation)
            .expect("scroll translation must retain its Paint scroll node");
        let scroll_id = self.EnsureCompositorScrollNodeInternal(&scroll_node);
        let translation = scroll_translation.Get2dTranslation();
        let scroll_offset = PointF::new(-translation.x(), -translation.y());
        let (scroll_tree, _, state) = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .scroll_tree_with_context();
        scroll_tree.SetScrollOffset(scroll_node.GetCompositorElementId(), &scroll_offset, state);
        scroll_id
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:689-733.
    fn EnsureCompositorScrollNodeInternal(&mut self, scroll_node: &ScrollPaintPropertyNode) -> i32 {
        let id = scroll_node.CcNodeId(self.new_sequence_number_);
        if id != kInvalidPropertyNodeId {
            return id;
        }
        if scroll_node.IsRoot() {
            return kSecondaryRootPropertyNodeId;
        }

        let parent = scroll_node
            .Parent()
            .expect("non-root Paint scroll node must retain its parent");
        let parent_id = self.EnsureCompositorScrollNodeInternal(&parent);
        let (scroll_tree, _) = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .scroll_tree_mutation_context();
        let id = scroll_tree.Insert(&ScrollNode::default(), parent_id);

        let compositor_node = scroll_tree.MutableNode(id);
        self.engines.scrolls.Populate(scroll_node, compositor_node);

        let compositor_element_id = scroll_node.GetCompositorElementId();
        if compositor_element_id.IsValid() {
            compositor_node.element_id = compositor_element_id;
            scroll_tree.SetElementIdForNodeId(id, compositor_element_id);
        }

        let compositor_node = scroll_tree.MutableNode(id);
        compositor_node.transform_id = kInvalidPropertyNodeId;
        compositor_node.is_composited = false;

        scroll_node.SetCcNodeId(self.new_sequence_number_, id);
        id
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:735-754.
    pub fn EnsureCompositorScrollAndTransformNode(
        &mut self,
        scroll_translation: &TransformPaintPropertyNode,
    ) -> i32 {
        self.EnsureCompositorTransformNode(scroll_translation);

        // Chromium updates every PaintArtifactCompositor on one Blink main
        // thread, so another document cannot replace the process-wide Paint
        // root's single (sequence, id) cache slot during this call. Rechrom
        // runs Pages independently. As with the root transform above, use the
        // root scroll node's structural id when another Page displaced its
        // cached sequence after SetupRootScrollNode.
        if scroll_translation.IsRoot() {
            return kSecondaryRootPropertyNodeId;
        }

        let id = ScrollNodeForTransform(scroll_translation)
            .expect("scroll translation must retain its Paint scroll node")
            .CcNodeId(self.new_sequence_number_);
        id
    }

    pub fn EnsureCompositorInnerScrollAndTransformNode(
        &mut self,
        scroll_translation: &TransformPaintPropertyNode,
    ) -> i32 {
        let node_id = self.EnsureCompositorScrollAndTransformNode(scroll_translation);
        self.layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .scroll_tree_mutable()
            .MutableNode(node_id)
            .scrolls_inner_viewport = true;
        node_id
    }

    pub fn EnsureCompositorOuterScrollAndTransformNode(
        &mut self,
        scroll_translation: &TransformPaintPropertyNode,
    ) -> i32 {
        let node_id = self.EnsureCompositorScrollAndTransformNode(scroll_translation);
        self.layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .scroll_tree_mutable()
            .MutableNode(node_id)
            .scrolls_outer_viewport = true;
        node_id
    }

    fn IsCurrentCcEffectSynthetic(&self) -> bool {
        self.current_.effect_type != CcEffectType::kEffect
    }

    fn IsCurrentCcEffectSyntheticForNonTrivialClip(&self) -> bool {
        self.current_
            .effect_type
            .contains(CcEffectType::kSyntheticForNonTrivialClip)
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:756-806.
    fn EmitClipMaskLayer(&mut self) {
        let current_effect_id = self.current_.effect_id;
        let transform = self.current_.transform.as_ref().expect("synthetic transform");
        let Some(ClipMaskLayer {
            layer: mask_layer,
            clip_id: mask_clip_id,
            effect_id: mask_effect_node_id,
            element_id: mask_effect_id,
        }) = self.engines.synthesis.EmitMask(ClipMaskContext {
            clip: self.current_.clip.as_ref().expect("synthetic clip"),
            transform,
            isolation_id: current_effect_id,
            draws_content: !self.pending_synthetic_mask_layers_.contains(&current_effect_id),
            client: self.client_,
            host: self.host_id_,
            layer: self.layer_context_,
        }) else {
            return;
        };
        // Keep the transform handle only when the picture needs node IDs.
        let transform = transform.clone();
        self.layer_list_builder_.Add(mask_layer.clone());
        mask_layer.set_property_tree_sequence_number(
            self.root_layer_
                .property_tree_sequence_number(self.layer_context_),
            self.layer_context_,
        );
        let transform_id = self.EnsureCompositorTransformNode(&transform);
        mask_layer.SetTransformTreeIndex(transform_id, self.layer_context_);
        let scroll_translation = transform.PropertyTreeNearestScrollTranslationNode();
        let scroll_id = self.EnsureCompositorScrollAndTransformNode(&scroll_translation);
        mask_layer.SetScrollTreeIndex(scroll_id, self.layer_context_);
        mask_layer.SetClipTreeIndex(mask_clip_id, self.layer_context_);
        mask_layer.SetEffectTreeIndex(mask_effect_node_id, self.layer_context_);

        let has_backdrop_filters = !self
            .layer_context_
            .Host(self.host_id_)
            .property_trees()
            .effect_tree()
            .Node(current_effect_id)
            .backdrop_filters
            .IsEmpty();
        if has_backdrop_filters {
            match mask_layer.clone().IntoPicture() {
                Ok(picture) => picture.WithPictureLayer(self.layer_context_, |layer, context| {
                    layer.SetIsBackdropFilterMask(true, context)
                }),
                Err(_) => panic!("synthesized clip layer must be a PictureLayer"),
            }
            let element_id = EffectMaskElementId(mask_effect_id);
            mask_layer.SetElementId(element_id, self.layer_context_);
            self.layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .MutableNode(current_effect_id)
                .backdrop_mask_element_id = element_id;
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:808-843.
    fn CloseCcEffect(&mut self) {
        debug_assert!(!self.effect_stack_.is_empty());
        let clear_synthetic_effects = !self.IsCurrentCcEffectSynthetic()
            && self
                .current_
                .effect
                .as_ref()
                .expect("current state must retain its Paint effect")
                .MayHaveBackdropEffect();

        if self.IsCurrentCcEffectSyntheticForNonTrivialClip() {
            self.EmitClipMaskLayer();
        }
        if self.IsCurrentCcEffectSynthetic() {
            self.pending_synthetic_mask_layers_
                .remove(&self.current_.effect_id);
        }

        self.current_ = self
            .effect_stack_
            .pop()
            .expect("closing effect requires a previous effect state");
        if clear_synthetic_effects {
            while self.IsCurrentCcEffectSynthetic() {
                self.CloseCcEffect();
            }
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:922-964.
    fn EffectStateMayBe2dAxisMisalignedToRenderSurface(&mut self, state_index: usize) -> bool {
        fn resolve(
            states: &mut [EffectState],
            index: usize,
            current_transform: &TransformPaintPropertyNode,
        ) -> bool {
            if states[index].may_be_2d_axis_misaligned_to_render_surface == Alignment::kUnknown {
                debug_assert_ne!(0, index);
                let (before, state_and_after) = states.split_at_mut(index);
                let previous_misaligned = resolve(before, index - 1, current_transform);
                let state = &mut state_and_after[0];
                state.may_be_2d_axis_misaligned_to_render_surface = if previous_misaligned
                    || TransformsMayBe2dAxisMisaligned(
                        before[index - 1]
                            .transform
                            .as_ref()
                            .expect("effect state must retain its transform"),
                        current_transform,
                    ) {
                    Alignment::kMisaligned
                } else {
                    Alignment::kAligned
                };
            }
            states[index].may_be_2d_axis_misaligned_to_render_surface == Alignment::kMisaligned
        }

        let current_transform = self.current_.transform.as_ref().expect("current effect transform");
        if state_index < self.effect_stack_.len() {
            resolve(&mut self.effect_stack_, state_index, current_transform)
        } else {
            debug_assert_eq!(state_index, self.effect_stack_.len());
            if self.current_.may_be_2d_axis_misaligned_to_render_surface == Alignment::kUnknown {
                debug_assert!(!self.effect_stack_.is_empty());
                let previous_index = self.effect_stack_.len() - 1;
                let previous_misaligned =
                    resolve(&mut self.effect_stack_, previous_index, current_transform);
                self.current_.may_be_2d_axis_misaligned_to_render_surface = if previous_misaligned
                    || TransformsMayBe2dAxisMisaligned(
                        self.effect_stack_[previous_index]
                            .transform
                            .as_ref()
                            .expect("effect state must retain its transform"),
                        current_transform,
                    ) {
                    Alignment::kMisaligned
                } else {
                    Alignment::kAligned
                };
            }
            self.current_.may_be_2d_axis_misaligned_to_render_surface == Alignment::kMisaligned
        }
    }

    fn CurrentEffectMayBe2dAxisMisalignedToRenderSurface(&mut self) -> bool {
        self.EffectStateMayBe2dAxisMisalignedToRenderSurface(self.effect_stack_.len())
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1038-1213.
    fn SynthesizeCcEffectsForClipsIfNeeded(
        &mut self,
        target_clip: &ClipPaintPropertyNode,
        next_effect: Option<&EffectPaintPropertyNode>,
    ) -> i32 {
        let mut backdrop_effect_clip_id = kInvalidPropertyNodeId;
        let mut should_realize_backdrop_effect = false;
        if next_effect.is_some_and(|effect| effect.MayHaveBackdropEffect()) {
            while self.IsCurrentCcEffectSynthetic() {
                self.CloseCcEffect();
            }
            self.layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .MutableNode(self.current_.effect_id)
                .render_surface_reason = RenderSurfaceReason::kBackdropScope;
            should_realize_backdrop_effect = true;
            backdrop_effect_clip_id = self.EnsureCompositorClipNode(target_clip);
        } else {
            let current_clip = self.current_.clip.as_ref().expect("current effect clip");
            let lca = current_clip.LowestCommonAncestor(target_clip);
            while self.current_.clip.as_ref() != Some(&lca) {
                if !self.IsCurrentCcEffectSynthetic() {
                    return kInvalidPropertyNodeId;
                }
                let pre_exit_clip = self
                    .current_
                    .clip
                    .clone()
                    .expect("synthetic effect must retain its clip");
                self.CloseCcEffect();
                let enclosing_clip = self
                    .current_
                    .clip
                    .as_ref()
                    .expect("enclosing effect must retain its clip");
                if IsNodeOnAncestorChain(&lca, &pre_exit_clip, enclosing_clip) {
                    break;
                }
            }
        }

        if self.current_.clip.as_ref() == Some(target_clip) {
            return kInvalidPropertyNodeId;
        }
        // Source: property_tree_manager.cc:974-982,1076-1100. Classify the
        // entire chain relative to the enclosing effect before pushing any
        // synthetic state. Reuse the scratch list throughout this build.
        debug_assert!(self.pending_clips_.is_empty());
        let surface_misaligned = self.CurrentEffectMayBe2dAxisMisalignedToRenderSurface();
        let effect_transform = self.current_.transform.as_ref().expect("effect transform");
        let current_clip = self.current_.clip.as_ref().expect("effect clip");
        let uniform_corner_radii_only = self.layer_context_.Host(self.host_id_)
            .GetSettings().uniform_corner_radii_only;
        let mut clip_node = target_clip.clone();
        while &clip_node != current_clip {
            if clip_node.IsRoot() {
                self.pending_clips_.clear();
                return kInvalidPropertyNodeId;
            }
            let parent = clip_node.ParentUnalias();
            if let Some(plan) = self.engines.synthesis.Synthesize(ClipSynthesisInput {
                clip: &clip_node,
                effect_transform,
                surface_misaligned,
                uniform_corner_radii_only,
            }) {
                self.pending_clips_.push((clip_node, plan));
            }
            clip_node = parent;
        }

        let mut cc_effect_id_for_backdrop_effect = kInvalidPropertyNodeId;
        while let Some((pending_clip, plan)) = self.pending_clips_.pop() {
            let (effect_type, mask) = plan.Resolve(should_realize_backdrop_effect);
            let mut clip_id = backdrop_effect_clip_id;
            let synthetic_effect_id = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .Insert(&EffectNode::default(), self.current_.effect_id);
            let transform = if should_realize_backdrop_effect {
                next_effect
                    .expect("backdrop realization requires its Paint effect")
                    .LocalTransformSpaceUnalias()
            } else {
                pending_clip.LocalTransformSpaceUnalias()
            };

            if effect_type.contains(CcEffectType::kSyntheticFor2dAxisAlignment)
                && !should_realize_backdrop_effect
            {
                clip_id = self.EnsureCompositorClipNode(&pending_clip.ParentUnalias());
                let synthetic_effect = self.layer_context_
                    .HostMut(self.host_id_)
                    .property_trees_mut()
                    .effect_tree_mutable()
                    .MutableNode(synthetic_effect_id);
                synthetic_effect.element_id = NewUniqueElementId();
                synthetic_effect.render_surface_reason = RenderSurfaceReason::kClipAxisAlignment;
            }

            if let Some(mask) = mask {
                if clip_id == kInvalidPropertyNodeId {
                    let current_effect = self.current_.effect.as_ref().expect("enclosing effect");
                    clip_id = if current_effect.ViewTransitionElementResourceId().IsValid() {
                        self.EnsureCompositorClipNode(&pending_clip)
                    } else {
                        self.EnsureCompositorClipNode(&pending_clip.ParentUnalias())
                    };
                }

                if let ClipMask::Rounded(rrect) = mask {
                    let mask_clip_id = self.EnsureCompositorClipNode(&pending_clip);
                    let synthetic_effect = self
                        .layer_context_
                        .HostMut(self.host_id_)
                        .property_trees_mut()
                        .effect_tree_mutable()
                        .MutableNode(synthetic_effect_id);
                    synthetic_effect.mask_filter_info = MaskFilterInfo {
                        rounded_corner_bounds: rrect,
                        clip_id: Some(mask_clip_id),
                        ..Default::default()
                    };
                    synthetic_effect.is_fast_rounded_corner = true;

                    if self
                        .current_
                        .contained_by_non_render_surface_synthetic_rounded_clip
                    {
                        self.ForceRenderSurfaceIfSyntheticRoundedCornerClip(
                            self.current_.effect_id,
                            self.current_.effect_type,
                        );
                        for index in (0..self.effect_stack_.len()).rev() {
                            let effect_id = self.effect_stack_[index].effect_id;
                            let effect_type = self.effect_stack_[index].effect_type;
                            let node = self
                                .layer_context_
                                .Host(self.host_id_)
                                .property_trees()
                                .effect_tree()
                                .Node(effect_id);
                            if node.HasRenderSurface()
                                && !self.engines.surfaces.IsConditional(node.render_surface_reason)
                            {
                                break;
                            }
                            self.ForceRenderSurfaceIfSyntheticRoundedCornerClip(
                                effect_id,
                                effect_type,
                            );
                        }
                    }
                } else {
                    self.layer_context_
                        .HostMut(self.host_id_)
                        .property_trees_mut()
                        .effect_tree_mutable()
                        .MutableNode(synthetic_effect_id)
                        .render_surface_reason = if pending_clip.PaintClipRectIsRounded() {
                        RenderSurfaceReason::kRoundedCorner
                    } else {
                        RenderSurfaceReason::kClipPath
                    };
                }
                self.pending_synthetic_mask_layers_
                    .insert(synthetic_effect_id);
            }

            if should_realize_backdrop_effect {
                debug_assert_eq!(cc_effect_id_for_backdrop_effect, kInvalidPropertyNodeId);
                self.PopulateCcEffectNode(
                    synthetic_effect_id,
                    next_effect.expect("backdrop realization requires its Paint effect"),
                    clip_id,
                );
                cc_effect_id_for_backdrop_effect = synthetic_effect_id;
                should_realize_backdrop_effect = false;
            } else {
                self.layer_context_
                    .HostMut(self.host_id_)
                    .property_trees_mut()
                    .effect_tree_mutable()
                    .MutableNode(synthetic_effect_id)
                    .clip_id = clip_id;
            }

            let transform_id = self.EnsureCompositorTransformNode(&transform);
            {
                let synthetic_effect = self
                    .layer_context_
                    .HostMut(self.host_id_)
                    .property_trees_mut()
                    .effect_tree_mutable()
                    .MutableNode(synthetic_effect_id);
                synthetic_effect.transform_id = transform_id;
                synthetic_effect.double_sided = !transform.IsBackfaceHidden();
            }
            self.effect_stack_.push(self.current_.clone());
            let effect = self
                .current_
                .effect
                .clone()
                .expect("current state must retain its Paint effect");
            self.SetCurrentEffectState(
                synthetic_effect_id,
                self.layer_context_
                    .Host(self.host_id_)
                    .property_trees()
                    .effect_tree()
                    .Node(synthetic_effect_id)
                    .render_surface_reason,
                effect_type,
                effect,
                pending_clip,
                transform,
            );
        }
        cc_effect_id_for_backdrop_effect
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1215-1310.
    fn BuildEffectNodesRecursively(&mut self, next_effect: &EffectPaintPropertyNode) {
        if self.current_.effect.as_ref() == Some(next_effect) {
            return;
        }
        let parent = next_effect.ParentUnalias();
        self.BuildEffectNodesRecursively(&parent);
        debug_assert!(self.current_.effect.as_ref() == Some(&parent));

        let has_multiple_groups =
            next_effect.CcNodeId(self.new_sequence_number_) != kInvalidPropertyNodeId;
        let (mut real_effect_node_id, output_clip, output_clip_id) = if let Some(output_clip) =
            next_effect.OutputClip()
        {
            let real_id = self.SynthesizeCcEffectsForClipsIfNeeded(&output_clip, Some(next_effect));
            let clip_id = self.EnsureCompositorClipNode(&output_clip);
            (real_id, output_clip, clip_id)
        } else {
            while self.IsCurrentCcEffectSynthetic() {
                self.CloseCcEffect();
            }
            let output_clip = self
                .current_
                .clip
                .clone()
                .expect("non-synthetic effect must retain its output clip");
            let clip_id = self
                .layer_context_
                .Host(self.host_id_)
                .property_trees()
                .effect_tree()
                .Node(self.current_.effect_id)
                .clip_id;
            debug_assert_eq!(clip_id, self.EnsureCompositorClipNode(&output_clip));
            (kInvalidPropertyNodeId, output_clip, clip_id)
        };

        let transform = next_effect.LocalTransformSpaceUnalias();
        let effect_node_id = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .effect_tree_mutable()
            .Insert(&EffectNode::default(), self.current_.effect_id);
        if real_effect_node_id == kInvalidPropertyNodeId {
            real_effect_node_id = effect_node_id;
            debug_assert!(
                (!next_effect.ViewTransitionElementResourceId().IsValid()
                    && !next_effect.SubtreeCaptureId().is_valid())
                    || !has_multiple_groups
            );
            self.PopulateCcEffectNode(effect_node_id, next_effect, output_clip_id);
        } else {
            let transform_id = self.EnsureCompositorTransformNode(&transform);
            let effect_node = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .MutableNode(effect_node_id);
            effect_node.clip_id = output_clip_id;
            effect_node.transform_id = transform_id;
            effect_node.element_id = next_effect.GetCompositorElementId();
        }

        if has_multiple_groups {
            let effect_node = self
                .layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .MutableNode(effect_node_id);
            if effect_node.element_id.IsValid() {
                effect_node.element_id = NewUniqueElementId();
            }
        } else {
            next_effect.SetCcNodeId(self.new_sequence_number_, real_effect_node_id);
        }

        let compositor_element_id = next_effect.GetCompositorElementId();
        if compositor_element_id.IsValid() && !has_multiple_groups {
            debug_assert!(self
                .layer_context_
                .Host(self.host_id_)
                .property_trees()
                .effect_tree()
                .FindNodeFromElementId(compositor_element_id)
                .is_none());
            self.layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .SetElementIdForNodeId(real_effect_node_id, compositor_element_id);
        }

        let render_surface_reason = self
            .layer_context_
            .Host(self.host_id_)
            .property_trees()
            .effect_tree()
            .Node(effect_node_id)
            .render_surface_reason;
        self.effect_stack_.push(self.current_.clone());
        self.SetCurrentEffectState(
            effect_node_id,
            render_surface_reason,
            CcEffectType::kEffect,
            next_effect.clone(),
            output_clip,
            transform,
        );
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:845-903.
    pub fn SwitchToEffectNodeWithSynthesizedClip(
        &mut self,
        next_effect: &EffectPaintPropertyNode,
        next_clip: &ClipPaintPropertyNode,
        layer_draws_content: bool,
    ) -> i32 {
        let current_effect = self
            .current_
            .effect
            .clone()
            .expect("current state must retain its Paint effect");
        let ancestor = current_effect.LowestCommonAncestor(next_effect);
        while self.current_.effect.as_ref() != Some(&ancestor) {
            self.CloseCcEffect();
        }
        self.BuildEffectNodesRecursively(next_effect);
        self.SynthesizeCcEffectsForClipsIfNeeded(next_clip, None);
        if layer_draws_content {
            self.pending_synthetic_mask_layers_.clear();
        }
        self.current_.effect_id
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:145-149.
    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:73-80.
    pub fn Finalize(&mut self) {
        while !self.effect_stack_.is_empty() {
            self.CloseCcEffect();
        }
        self.UpdatePixelMovingFilterClipExpanders();
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:429-468.
    fn SetCurrentEffectState(
        &mut self,
        effect_id: i32,
        render_surface_reason: RenderSurfaceReason,
        effect_type: CcEffectType,
        effect: EffectPaintPropertyNode,
        clip: ClipPaintPropertyNode,
        transform: TransformPaintPropertyNode,
    ) {
        let transform_changed = effect.IsRoot() || self.current_.transform.as_ref() != Some(&transform);
        self.current_.effect_id = effect_id;
        self.current_.effect_type = effect_type;
        self.current_.effect = Some(effect);
        self.current_.clip = Some(clip);
        self.current_.transform = Some(transform);

        if render_surface_reason != RenderSurfaceReason::kNone
            && !self.engines.surfaces.IsConditional(render_surface_reason)
        {
            self.current_.may_be_2d_axis_misaligned_to_render_surface = Alignment::kAligned;
            self.current_
                .contained_by_non_render_surface_synthetic_rounded_clip = false;
        } else {
            if self.current_.may_be_2d_axis_misaligned_to_render_surface == Alignment::kAligned
                && transform_changed
            {
                self.current_.may_be_2d_axis_misaligned_to_render_surface = Alignment::kUnknown;
            }
            self.current_
                .contained_by_non_render_surface_synthetic_rounded_clip |=
                effect_type.contains(CcEffectType::kSyntheticForNonTrivialClip);
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:966-972.
    fn ForceRenderSurfaceIfSyntheticRoundedCornerClip(
        &mut self,
        effect_id: i32,
        effect_type: CcEffectType,
    ) {
        if effect_type.contains(CcEffectType::kSyntheticForNonTrivialClip) {
            self.layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .effect_tree_mutable()
                .MutableNode(effect_id)
                .render_surface_reason = RenderSurfaceReason::kRoundedCorner;
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1403-1471.
    pub fn UpdateConditionalRenderSurfaceReasons(
        &mut self,
        layers: &[LayerRef],
        layers_having_text: &HashSet<i32>,
        layers_having_video: &HashSet<i32>,
    ) {
        let tree_size = self
            .layer_context_
            .Host(self.host_id_)
            .property_trees()
            .effect_tree()
            .size();
        let mut contributions = vec![EffectContributions::default(); tree_size];

        for layer in layers {
            if layer.draws_content(self.layer_context_) {
                let effect_id = layer.effect_tree_index(self.layer_context_) as usize;
                let counts = &mut contributions[effect_id];
                counts.layers += 1;
                counts.has_text |= layers_having_text.contains(&layer.id());
                counts.has_video |= layers_having_video.contains(&layer.id());
            }
        }

        let effect_tree = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .effect_tree_mutable();
        ResolveConditionalRenderSurfaceReasons(
            self.engines.surfaces.as_ref(), effect_tree.nodes_mut(), &mut contributions,
        );
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1490-1508.
    pub fn EnsureCompositorNodesForAnchorPositionAdjustmentContainers(
        &mut self,
        transforms: &[TransformPaintPropertyNode],
    ) {
        if self.anchor_position_adjustment_container_ids_.is_empty() {
            return;
        }
        for transform in transforms {
            if let Some(scroll) = ScrollNodeForTransform(transform) {
                if self
                    .anchor_position_adjustment_container_ids_
                    .contains(&scroll.GetCompositorElementId())
                {
                    self.EnsureCompositorScrollAndTransformNode(transform);
                }
            } else if self
                .anchor_position_adjustment_container_ids_
                .contains(&transform.GetCompositorElementId())
            {
                self.EnsureCompositorTransformNode(transform);
            }
        }
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1367-1401.
    fn PopulateCcEffectNode(
        &mut self,
        effect_node_id: i32,
        effect: &EffectPaintPropertyNode,
        output_clip_id: i32,
    ) {
        let transform = effect.LocalTransformSpaceUnalias();
        let transform_id = self.EnsureCompositorTransformNode(&transform);
        let effect_node = self
            .layer_context_
            .HostMut(self.host_id_)
            .property_trees_mut()
            .effect_tree_mutable()
            .MutableNode(effect_node_id);
        effect_node.element_id = effect.GetCompositorElementId();
        effect_node.clip_id = output_clip_id;
        effect_node.render_surface_reason = self.engines.surfaces.ForEffect(effect);
        self.engines.effects.UpdateOpacity(effect, effect_node);
        effect_node.transform_id = transform_id;
        self.engines.effects.Populate(effect, effect_node);
        effect_node.double_sided = !transform.IsBackfaceHidden();
    }

    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1473-1489.
    fn UpdatePixelMovingFilterClipExpanders(&mut self) {
        // The clip ID was assigned by this same build. Only the effect ID
        // can be a forward reference, resolved after closing the effect stack.
        for (clip_id, pixel_moving_filter) in self.pixel_moving_filter_clip_expanders_.drain(..) {
            self.layer_context_
                .HostMut(self.host_id_)
                .property_trees_mut()
                .clip_tree_mutable()
                .MutableNode(clip_id)
                .pixel_moving_filter_id = pixel_moving_filter.CcNodeId(self.new_sequence_number_);
        }
    }
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:900-920.
fn IsNodeOnAncestorChain(
    find: &ClipPaintPropertyNode,
    current: &ClipPaintPropertyNode,
    ancestor: &ClipPaintPropertyNode,
) -> bool {
    debug_assert!(ancestor.IsAncestorOf(current));
    let mut node = current.clone();
    while &node != ancestor {
        if &node == find {
            return true;
        }
        node = node.ParentUnalias();
    }
    false
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:404-427.
fn TransformsToAncestorHaveNonAxisAlignedActiveAnimation(
    descendant: &TransformPaintPropertyNode,
    ancestor: &TransformPaintPropertyNode,
) -> bool {
    if descendant == ancestor {
        return false;
    }
    let mut node = descendant.clone();
    while &node != ancestor {
        if node.HasActiveTransformAnimation() && !node.TransformAnimationIsAxisAligned() {
            return true;
        }
        node = node
            .UnaliasedParent()
            .expect("ancestor must be on the unaliased transform chain");
    }
    false
}

fn TransformsMayBe2dAxisMisaligned(
    a: &TransformPaintPropertyNode,
    b: &TransformPaintPropertyNode,
) -> bool {
    if a == b {
        return false;
    }
    if !SourceToDestinationProjection(a, b).Preserves2dAxisAlignment() {
        return true;
    }
    let lca = a.PropertyTreeLowestCommonAncestor(b);
    TransformsToAncestorHaveNonAxisAlignedActiveAnimation(a, &lca)
        || TransformsToAncestorHaveNonAxisAlignedActiveAnimation(b, &lca)
}

// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:1403-1471.
// Resolves conditional render surfaces bottom-up after layer membership is
// known; promotion/removal and ancestor propagation in source order.
fn ResolveConditionalRenderSurfaceReasons(
    policy: &dyn IRenderSurfaceReasonEngine,
    effects: &mut [CcEffectNode],
    counts: &mut [EffectContributions],
) {
    let mut trace = browser_tracing::span(
        "compositor.layerize",
        "Compositor.Layerize.ResolveRenderSurfaces",
    );
    assert_eq!(effects.len(), counts.len());
    let (mut visited, mut promoted, mut removed, mut propagated) = (0usize, 0usize, 0usize, 0usize);
    for id in ((kSecondaryRootPropertyNodeId + 1) as usize..effects.len()).rev() {
        visited += 1;
        let effect = &mut effects[id];
        let child = counts[id];
        let before = effect.render_surface_reason;
        let reason = policy.Resolve(effect, &child);
        if before != reason {
            promoted += usize::from(reason == RenderSurfaceReason::k2DScaleTransformWithCompositedDescendants);
            removed += usize::from(reason == RenderSurfaceReason::kNone);
            effect.render_surface_reason = reason;
        }

        let parent_id = effect.parent_id as usize;
        debug_assert!(parent_id < id);
        let parent = &mut counts[parent_id];
        if effect.HasRenderSurface() {
            parent.layers += 1;
            parent.has_child_surface = true;
            propagated += 1;
        } else {
            parent.layers += child.layers;
            parent.has_child_surface |= child.has_child_surface;
        }
        // Blink propagates text but checks video on the owning effect only.
        parent.has_text |= child.has_text;
    }
    trace.set("effect_nodes", visited as f64);
    trace.set("scale_promotions", promoted as f64);
    trace.set("conditional_removals", removed as f64);
    trace.set("child_surfaces_propagated", propagated as f64);
}
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:68-71.
impl Drop for PropertyTreeManager<'_, '_, '_>
{
    fn drop(&mut self) {
        // A second panic from Drop aborts the process and prevents the page
        // failure boundary from reporting the original conversion error.
        // Preserve Chromium's DCHECK during ordinary destruction, but do not
        // turn an already-unwinding tab failure into a browser-wide abort.
        if !std::thread::panicking() {
            debug_assert!(
                self.effect_stack_.is_empty(),
                "PropertyTreeManager::Finalize() must be called at the end of tree conversion"
            );
        }
    }
}
