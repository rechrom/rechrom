//! Actual Paint node projections into the canonical GeometryMapper algorithms.
use super::{read, ClipNode, EffectNode, PropertyTreeState, TransformNode};
use crate::{
    commit::{geometry::{Rect, RectF, Vector2dF}, property_tree_services::PropertyTreeTransform},
    commit::{skia_region::SkRegion, transform::Transform},
    third_party::blink::renderer::platform::graphics::paint::{
        float_clip_rect::{FloatClipRect, InfiniteLooseFloatClipRect},
        geometry_mapper::GeometryMapper,
        geometry_mapper_clip_cache::{OverlayScrollbarClipBehavior, WithClipCache},
    },
};
use paint_artifact::geometry_mapper_source::traits::FloatClipRectTransform;
use paint_artifact::geometry_mapper_source::traits::GeometryMapperContext as _;
use paint_artifact::geometry_mapper_source::traits::VisualRectFlags;
use paint_artifact::paint_property_tree;
use std::sync::Arc;
/// The context the translated GeometryMapper<C> runs over on the main
/// thread: Paint's live property nodes, the RuntimeEnabledFeatures switch
/// GeometryMapper reads (singular-transform fix) and the raster-invalidation
/// tracking services RasterInvalidator hands on. Chromium's GeometryMapper is
/// static and reads these as globals; Paint's NativeGeometryMapperContext is
/// the same context on the document side.
pub struct GeometryMapperContext {
    pub(super) tracking: Arc<dyn super::RasterInvalidationTrackingServices>,
    singular_transform_fix: bool,
}
impl GeometryMapperContext {
    pub fn IsTracingRasterInvalidations(&self) -> bool {
        self.tracking.IsTracingRasterInvalidations()
    }
    pub fn new(
        singular_transform_fix: bool,
        tracking: Arc<dyn super::RasterInvalidationTrackingServices>,
    ) -> Self {
        Self {
            tracking,
            singular_transform_fix,
        }
    }
    fn resolve_clip(
        &self,
        link: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> ClipNode {
        ClipNode::from_arc(link.clone())
    }
}
fn rect(r: paint_artifact::PaintRect) -> RectF {
    RectF::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
}
fn clip_rect(r: paint_property_tree::ClipLayoutRect) -> FloatClipRect {
    let mut value = r
        .rect
        .map(|r| FloatClipRect::FromRect(rect(r)))
        .unwrap_or_default();
    if r.has_radius {
        value.SetHasRadius();
    }
    value
}
impl paint_artifact::geometry_mapper_source::traits::GeometryMapperContext for GeometryMapperContext {
    type State = PropertyTreeState;
    fn SingularTransformFixEnabled(&self) -> bool {
        self.singular_transform_fix
    }
    fn RootState(&self) -> Self::State {
        Self::State::default()
    }
    fn MakeState(
        &self,
        transform: TransformNode,
        clip: Arc<paint_property_tree::ClipPaintPropertyNode>,
        effect: EffectNode,
    ) -> Self::State {
        let clip = ClipNode::from_arc(clip);
        PropertyTreeState {
            transform_: transform,
            clip_: clip,
            effect_: effect,
        }
    }
    fn ClipLocalTransform(
        &self,
        clip: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> TransformNode {
        // Read through the borrowed live node (Blink's `const ClipPaintPropertyNode&`);
        // only the returned link is retained.
        read(|a| super::TransformNode::from_arc(clip.LocalTransformSpace(a).clone()))
    }
    fn ClipParent(
        &self,
        clip: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> Option<Arc<paint_property_tree::ClipPaintPropertyNode>> {
        read(|a| clip.Parent(a).cloned())
    }
    fn ClipLowestCommonAncestor(
        &self,
        a: &Arc<paint_property_tree::ClipPaintPropertyNode>,
        b: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> Arc<paint_property_tree::ClipPaintPropertyNode> {
        self.resolve_clip(a)
            .lowest_common_ancestor(&self.resolve_clip(b))
            .as_arc()
            .clone()
    }
    fn LayoutClipRectExcludingOverlayScrollbars(
        &self,
        c: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> FloatClipRect {
        clip_rect(read(|a| c.LayoutClipRectExcludingOverlayScrollbars(a)))
    }
    fn PreciseLayoutClipRect(
        &self,
        c: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> FloatClipRect {
        clip_rect(read(|a| c.PreciseLayoutClipRect(a)))
    }
    fn LayoutClipRect(&self, c: &Arc<paint_property_tree::ClipPaintPropertyNode>) -> FloatClipRect {
        clip_rect(read(|a| c.LayoutClipRect(a)))
    }
    fn PaintClipRect(&self, c: &Arc<paint_property_tree::ClipPaintPropertyNode>) -> RectF {
        read(|a| c.PaintClipRect(a))
            .map(rect)
            .unwrap_or_else(|| *FloatClipRect::default().Rect())
    }
    fn ClipHasPath(&self, c: &Arc<paint_property_tree::ClipPaintPropertyNode>) -> bool {
        read(|a| c.ClipPath(a).is_some())
    }
    // Source: clip_paint_property_node.h:188-217; this is an exact field query,
    // not a geometric inference about whether a CSS animation is running.
    fn IsForCompositeClipPathAnimation(
        &self,
        c: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> bool {
        read(|a| c.IsForCompositeClipPathAnimation(a))
    }
    fn PixelMovingFilter(
        &self,
        c: &Arc<paint_property_tree::ClipPaintPropertyNode>,
    ) -> EffectNode {
        read(|a| super::EffectNode::from_arc(c.PixelMovingFilter(a).expect("source PixelMovingFilter").clone()))
    }
    fn FilterLocalTransform(&self, e: &EffectNode) -> TransformNode {
        read(|a| super::TransformNode::from_arc(e.node().LocalTransformSpace(a).clone()))
    }
    fn HasActiveFilterAnimation(&self, e: &EffectNode) -> bool {
        read(|a| e.node().HasActiveFilterAnimation(a))
    }
    fn FilterMapRect(&self, e: &EffectNode, r: Rect) -> Rect {
        let r = read(|a| {
            e.node()
                .state(a)
                .filters
                .canonical()
                .expect("validated PaintInput native filters")
                .MapRect(
                    foundation::gfx::Rect::new(
                        foundation::gfx::Point::new(r.x, r.y),
                        foundation::gfx::Size::new(r.width, r.height),
                    ),
                    None,
                )
        });
        Rect::new(r.x(), r.y(), r.width(), r.height())
    }
    fn SelfOrAncestorParticipatesInViewTransition(&self, e: &EffectNode) -> bool {
        read(|a| e.node().state(a).self_or_ancestor_participates_in_view_transition)
    }
}
// The GeometryMapper operations ChunkToLayerMapper uses
// (chunk_to_layer_mapper.cc:14-129), over this one Paint mapper context.
impl GeometryMapperContext {
    pub fn MakeTranslation(&self, v: Vector2dF) -> Transform<SkRegion> {
        let mut m = Transform::default();
        m.Translate(v.x(), v.y());
        m
    }
    pub fn MakeDefaultClipRect(&self) -> FloatClipRect {
        FloatClipRect::default()
    }
    pub fn MakeFloatClipRect(&self, r: RectF) -> FloatClipRect {
        FloatClipRect::FromRect(r)
    }
    pub fn InfiniteLooseFloatClipRect(&self) -> FloatClipRect {
        InfiniteLooseFloatClipRect()
    }
    pub fn SameTransformNode(&self, a: &PropertyTreeState, b: &PropertyTreeState) -> bool {
        a.transform_ == b.transform_
    }
    pub fn SameClipNode(&self, a: &PropertyTreeState, b: &PropertyTreeState) -> bool {
        a.clip_ == b.clip_
    }
    pub fn SameNearestPixelMovingFilterClip(
        &self,
        a: &PropertyTreeState,
        b: &PropertyTreeState,
    ) -> bool {
        let nearest = |clip: &ClipNode| {
            WithClipCache(clip.as_arc(), |c| c.NearestPixelMovingFilterClip(clip.as_arc()))
        };
        let a = nearest(&a.clip_);
        let b = nearest(&b.clip_);
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(&a, &b),
            _ => false,
        }
    }
    pub fn SourceToDestinationProjection(
        &self,
        a: &PropertyTreeState,
        b: &PropertyTreeState,
        out: &mut Transform<SkRegion>,
    ) -> bool {
        GeometryMapper::<Self>::SourceToDestinationProjectionTo(
            self,
            &a.transform_,
            &b.transform_,
            out,
        )
    }
    pub fn PostTranslate(&self, m: &mut Transform<SkRegion>, v: Vector2dF) {
        m.PostTranslate(v)
    }
    pub fn MakeIdentity(&self, m: &mut Transform<SkRegion>) {
        *m = Transform::default()
    }
    pub fn ScaleToZero(&self, m: &mut Transform<SkRegion>) {
        m.Scale(0., 0.)
    }
    pub fn MapRect(&self, m: &Transform<SkRegion>, r: RectF) -> RectF {
        FloatClipRectTransform::MapRect(m, r)
    }
    pub fn LocalToAncestorClipRect(
        &self,
        a: &PropertyTreeState,
        b: &PropertyTreeState,
    ) -> FloatClipRect {
        GeometryMapper::<Self>::LocalToAncestorClipRect(
            self,
            a,
            b,
            OverlayScrollbarClipBehavior::kIgnoreOverlayScrollbarSize,
        )
    }
    pub fn LocalToAncestorVisualRect(
        &self,
        a: &PropertyTreeState,
        b: &PropertyTreeState,
        r: &mut FloatClipRect,
    ) {
        GeometryMapper::<Self>::LocalToAncestorVisualRect(
            self,
            a,
            b,
            r,
            OverlayScrollbarClipBehavior::kIgnoreOverlayScrollbarSize,
            VisualRectFlags::default(),
        );
    }
    pub fn ClipIsInfinite(&self, r: &FloatClipRect) -> bool {
        r.IsInfinite()
    }
    pub fn ClipHasRadius(&self, r: &FloatClipRect) -> bool {
        r.HasRadius()
    }
    pub fn ClipRect(&self, r: &FloatClipRect) -> RectF {
        *r.Rect()
    }
    pub fn MoveClip(&self, r: &mut FloatClipRect, v: Vector2dF) {
        r.Move(v)
    }
}
