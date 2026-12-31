//! Blink's property tree conversion and direct property updates.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.h:63-227.
use super::super::*;
use super::{
    ClipNodeEngine, ClipSynthesisEngine, EffectNodeEngine, IClipNodeEngine, IClipSynthesisEngine,
    IEffectNodeEngine, IRenderSurfaceReasonEngine, IScrollNodeEngine, ITransformNodeEngine,
    PropertyTreeManager, RenderSurfaceReasonEngine, ScrollNodeEngine, TransformNodeEngine,
};
use crate::cc::{
    input::main_thread_scrolling_reason::MainThreadRepaintReasons,
    layers::layer::{MainLayerHostId, MainLayerHostRead},
    trees::viewport_property_ids::ViewportPropertyIds,
};
use crate::commit::geometry::PointF;

/// One full conversion borrows the host's resident trees and PAC's clip
/// client and layer list. Synthetic masks and ordinary layers share the list.
pub struct PropertyTreeInit<'a, 'context, 'client> {
    pub client: &'a mut PropertyTreeManagerClientFacade<'client>,
    pub host: MainLayerHostId,
    pub root: &'a LayerRef,
    pub layers: &'a mut LayerListBuilder,
    pub layer: &'a mut LayerContext<'context>,
    pub sequence: i32,
}

/// Eligibility and fallback belong to PAC. These writes target the tree
/// published by the most recent full conversion.
pub enum PropertyTreeMutation<'a> {
    Opacity(&'a EffectPaintPropertyNode),
    ScrollOffsetTransform(&'a TransformPaintPropertyNode),
    Transform(&'a TransformPaintPropertyNode),
    PageScale(&'a TransformPaintPropertyNode),
    ScrollingContentsCullRect(&'a ScrollPaintPropertyNode),
    ScrollOffset(ElementId, &'a PointF),
    DropScrollDelta(ElementId),
}

// Kept: blink::PropertyTreeManager, property_tree_manager.h:63-227.
pub trait IPropertyTreeEngine {
    fn BeginUpdate<'a, 'context, 'client>(
        &'a self,
        init: PropertyTreeInit<'a, 'context, 'client>,
    ) -> Box<dyn IPropertyTreeBuilder<'context, 'client> + 'a>;

    fn Apply(
        &self,
        host: MainLayerHostId,
        layer: &mut LayerContext<'_>,
        mutation: PropertyTreeMutation<'_>,
    ) -> bool;

    fn GetMainThreadRepaintReasons(
        &self,
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> MainThreadRepaintReasons;
    fn UsesCompositedScrolling(
        &self,
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> bool;
    fn UsesRasterInducingScroll(
        &self,
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> bool;
}

pub struct LayerNodeIds {
    pub transform: i32,
    pub effect: i32,
    pub clip: i32,
}

/// PAC drives these operations in paint order. Finalize closes the effect
/// stack before surface selection and the two late anchor passes.
// Kept: blink::PropertyTreeManager, paint_artifact_compositor.cc:1191-1367.
pub trait IPropertyTreeBuilder<'context, 'client> {
    fn ClientAndLayerContext(
        &mut self,
    ) -> (
        &mut PropertyTreeManagerClientFacade<'client>,
        &mut LayerContext<'context>,
    );
    fn LayerContextMutable(&mut self) -> &mut LayerContext<'context>;
    fn LayerListBuilderMutable(&mut self) -> &mut LayerListBuilder;
    fn EnsureViewportNodes(&mut self, properties: &ViewportProperties) -> ViewportPropertyIds;
    fn EnsureCompositorScrollNode(&mut self, node: &TransformPaintPropertyNode) -> i32;
    fn EnsureLayerNodes(
        &mut self,
        transform: &TransformPaintPropertyNode,
        effect: &EffectPaintPropertyNode,
        clip: &ClipPaintPropertyNode,
        layer: &LayerRef,
    ) -> LayerNodeIds;
    fn EnsureCompositorScrollAndTransformNode(&mut self, node: &TransformPaintPropertyNode) -> i32;
    fn Finalize(&mut self);
    fn UpdateConditionalRenderSurfaceReasons(
        &mut self,
        layers: &[LayerRef],
        text: &HashSet<i32>,
        video: &HashSet<i32>,
    );
    fn EnsureCompositorNodesForAnchorPositionAdjustmentContainers(
        &mut self,
        transforms: &[TransformPaintPropertyNode],
    );
}

/// One selection per document sequence. Builders borrow these instances for
/// full conversions. Direct writes reuse the same matrix, opacity and cull rules.
pub struct PropertyTreeEngine {
    pub(super) transforms: Box<dyn ITransformNodeEngine>,
    pub(super) clips: Box<dyn IClipNodeEngine>,
    pub(super) effects: Box<dyn IEffectNodeEngine>,
    pub(super) scrolls: Box<dyn IScrollNodeEngine>,
    pub(super) surfaces: Box<dyn IRenderSurfaceReasonEngine>,
    pub(super) synthesis: Box<dyn IClipSynthesisEngine>,
}
impl PropertyTreeEngine {
    pub fn new(
        transforms: Box<dyn ITransformNodeEngine>,
        clips: Box<dyn IClipNodeEngine>,
        effects: Box<dyn IEffectNodeEngine>,
        scrolls: Box<dyn IScrollNodeEngine>,
        surfaces: Box<dyn IRenderSurfaceReasonEngine>,
        synthesis: Box<dyn IClipSynthesisEngine>,
    ) -> Self {
        Self {
            transforms,
            clips,
            effects,
            scrolls,
            surfaces,
            synthesis,
        }
    }
}
impl Default for PropertyTreeEngine {
    fn default() -> Self {
        Self::new(
            Box::new(TransformNodeEngine),
            Box::new(ClipNodeEngine),
            Box::new(EffectNodeEngine),
            Box::new(ScrollNodeEngine),
            Box::new(RenderSurfaceReasonEngine),
            Box::new(ClipSynthesisEngine::default()),
        )
    }
}

impl IPropertyTreeEngine for PropertyTreeEngine {
    fn BeginUpdate<'a, 'context, 'client>(
        &'a self,
        init: PropertyTreeInit<'a, 'context, 'client>,
    ) -> Box<dyn IPropertyTreeBuilder<'context, 'client> + 'a> {
        let host = init.layer.Host(init.host);
        let scale = host.device_scale_factor();
        let viewport = host.device_viewport_rect();
        Box::new(PropertyTreeManager::new(
            self,
            init.client,
            init.host,
            init.root,
            init.layers,
            init.layer,
            init.sequence,
            scale,
            viewport,
            RootEffectElementId(),
        ))
    }

    fn Apply(
        &self,
        host: MainLayerHostId,
        layer: &mut LayerContext<'_>,
        mutation: PropertyTreeMutation<'_>,
    ) -> bool {
        use PropertyTreeMutation::*;
        match mutation {
            Opacity(effect) => {
                return PropertyTreeManager::DirectlyUpdateCompositedOpacityValue(
                    self.effects.as_ref(),
                    layer.HostMut(host),
                    effect,
                )
            }
            ScrollOffsetTransform(node) => {
                return PropertyTreeManager::DirectlyUpdateScrollOffsetTransform(
                    self.transforms.as_ref(),
                    host,
                    node,
                    layer,
                )
            }
            Transform(node) => {
                return PropertyTreeManager::DirectlyUpdateTransform(
                    self.transforms.as_ref(),
                    layer.HostMut(host),
                    node,
                )
            }
            PageScale(node) => {
                return PropertyTreeManager::DirectlyUpdatePageScaleTransform(
                    self.transforms.as_ref(),
                    layer.HostMut(host),
                    node,
                )
            }
            ScrollingContentsCullRect(scroll) => {
                let enabled = layer
                    .Services()
                    .ScrollingContentsCullRectOnScrollNodeEnabled();
                PropertyTreeManager::DirectlyUpdateScrollingContentsCullRect(
                    self.scrolls.as_ref(),
                    layer.HostMut(host),
                    scroll,
                    enabled,
                );
            }
            ScrollOffset(id, offset) => {
                PropertyTreeManager::DirectlySetScrollOffset(host, id, offset, layer)
            }
            DropScrollDelta(id) => {
                PropertyTreeManager::DropCompositorScrollDeltaNextCommit(layer.HostMut(host), id)
            }
        }
        true
    }

    fn GetMainThreadRepaintReasons(
        &self,
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> MainThreadRepaintReasons {
        PropertyTreeManager::GetMainThreadRepaintReasons(host, scroll)
    }
    fn UsesCompositedScrolling(
        &self,
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> bool {
        PropertyTreeManager::UsesCompositedScrolling(host, scroll)
    }
    fn UsesRasterInducingScroll(
        &self,
        host: &dyn MainLayerHostRead,
        scroll: &ScrollPaintPropertyNode,
    ) -> bool {
        PropertyTreeManager::UsesRasterInducingScroll(host, scroll)
    }
}

impl<'context, 'client> IPropertyTreeBuilder<'context, 'client>
    for PropertyTreeManager<'_, 'context, 'client>
{
    fn ClientAndLayerContext(
        &mut self,
    ) -> (
        &mut PropertyTreeManagerClientFacade<'client>,
        &mut LayerContext<'context>,
    ) {
        PropertyTreeManager::ClientAndLayerContext(self)
    }
    fn LayerContextMutable(&mut self) -> &mut LayerContext<'context> {
        PropertyTreeManager::LayerContextMutable(self)
    }
    fn LayerListBuilderMutable(&mut self) -> &mut LayerListBuilder {
        PropertyTreeManager::LayerListBuilderMutable(self)
    }

    // Source: paint_artifact_compositor.cc:1105-1152.
    fn EnsureViewportNodes(&mut self, properties: &ViewportProperties) -> ViewportPropertyIds {
        let mut ids = ViewportPropertyIds::default();
        if let Some(node) = &properties.overscroll_elasticity_transform {
            ids.overscroll_elasticity_transform = self.EnsureCompositorTransformNode(node);
        }
        if let Some(node) = &properties.page_scale {
            ids.page_scale_transform = self.EnsureCompositorPageScaleTransformNode(node);
        }
        if let Some(inner) = &properties.inner_scroll_translation {
            ids.inner_scroll = self.EnsureCompositorInnerScrollAndTransformNode(inner);
            if let Some(clip) = &properties.outer_clip {
                ids.outer_clip = self.EnsureCompositorClipNode(clip);
            }
            let outer = properties
                .outer_scroll_translation
                .as_ref()
                .expect("outer viewport");
            ids.outer_scroll = self.EnsureCompositorOuterScrollAndTransformNode(outer);
        }
        ids
    }

    fn EnsureCompositorScrollNode(&mut self, node: &TransformPaintPropertyNode) -> i32 {
        PropertyTreeManager::EnsureCompositorScrollNode(self, node)
    }

    fn EnsureLayerNodes(
        &mut self,
        transform: &TransformPaintPropertyNode,
        effect: &EffectPaintPropertyNode,
        clip: &ClipPaintPropertyNode,
        layer: &LayerRef,
    ) -> LayerNodeIds {
        let transform = self.EnsureCompositorTransformNode(transform);
        let draws_content = layer.draws_content(self.LayerContextMutable());
        let effect = self.SwitchToEffectNodeWithSynthesizedClip(effect, clip, draws_content);
        let clip = self.EnsureCompositorClipNode(clip);
        LayerNodeIds {
            transform,
            effect,
            clip,
        }
    }

    fn EnsureCompositorScrollAndTransformNode(&mut self, node: &TransformPaintPropertyNode) -> i32 {
        PropertyTreeManager::EnsureCompositorScrollAndTransformNode(self, node)
    }
    fn Finalize(&mut self) {
        PropertyTreeManager::Finalize(self)
    }
    fn UpdateConditionalRenderSurfaceReasons(
        &mut self,
        layers: &[LayerRef],
        text: &HashSet<i32>,
        video: &HashSet<i32>,
    ) {
        PropertyTreeManager::UpdateConditionalRenderSurfaceReasons(self, layers, text, video)
    }
    fn EnsureCompositorNodesForAnchorPositionAdjustmentContainers(
        &mut self,
        transforms: &[TransformPaintPropertyNode],
    ) {
        PropertyTreeManager::EnsureCompositorNodesForAnchorPositionAdjustmentContainers(
            self, transforms,
        )
    }
}
