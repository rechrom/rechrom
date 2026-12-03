//! Borrowed native node projections for PaintChunksToCcLayer. No converted
//! property graph is retained here; each handle reads its actual Paint owner.
use super::*;
use crate::{adapter::{paint_chunks_to_cc_layer::*,pending_layer::PendingClipNode,geometry::{Rect,RectF,RRectF,Vector2dF},input_types::ElementId},commit::skia_value_backend::PaintSkiaBackend};
use crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper_transform_cache::WithTransformCache;
fn rect(p: paint_artifact::PaintRect) -> Rect {
    crate::adapter::geometry::ToEnclosingRect(RectF::new(
        p.x as f32,
        p.y as f32,
        p.width as f32,
        p.height as f32,
    ))
}
fn element(id: foundation::CompositorElementId) -> ElementId {
    if id.GetInternalValue() == 0 {
        ElementId::default()
    } else {
        ElementId::new(id.GetInternalValue())
    }
}
impl<R, B> ConversionTransformNode<B> for TransformNode<R>
where
    R: PaintSkiaBackend,
    B: PaintChunksTypes<TransformNode = Self, ScrollNode = ScrollNode<R>>,
{
    fn ScrollNode(&self) -> Option<ScrollNode<R>> {
        read(|a| {
            self.node().state(a)
                .scroll
                .as_ref()
                .map(|s| super::ScrollNode::from_arc(s.clone()))
        })
    }
    fn NearestScrollTranslationNode(&self) -> Self {
        WithTransformCache(self, |c| c.nearest_scroll_translation())
    }
    fn ParentScrollTranslationNode(&self) -> Option<Self> {
        self.parent_handle().map(|parent| {
            WithTransformCache(&parent, |c| c.nearest_scroll_translation())
        })
    }
    fn IsAncestorOf(&self, other: &Self) -> bool {
        self.is_ancestor_of(other)
    }
    fn IsIdentity(&self) -> bool {
        crate::adapter::paint_geometry::TransformCacheNode::IsIdentity(self)
    }
    fn ParentIs(&self, other: &Self) -> bool {
        self.parent_handle().is_some_and(|p| p == *other)
    }
}
impl<R, B> ConversionClipNode<B> for ClipNode<R>
where
    R: PaintSkiaBackend,
    B: PaintChunksTypes<
        ClipNode = Self,
        RoundedRect = RRectF,
        PaintPath = Arc<paint_artifact::paint_clip_path::PaintClipPath>,
    >,
{
    fn UnaliasedParent(&self) -> Option<Self> {
        self.parent_handle()
    }
    fn PaintClipRect(&self) -> RRectF {
        let r = read(|a| self.node().PaintClipRadii(a));
        RRectF {
            rect: PendingClipNode::<TransformNode<R>, usize>::PaintClipRectRect(self),
            corner_radii: [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                .map(|p| Vector2dF::new(p.x as f32, p.y as f32)),
        }
    }
    fn ClipPath(&self) -> Option<Arc<paint_artifact::paint_clip_path::PaintClipPath>> {
        read(|a| self.node().ClipPath(a).cloned())
    }
}
impl<R, B> ConversionEffectNode<B> for EffectNode<R>
where
    R: PaintSkiaBackend,
    B: PaintChunksTypes<
        EffectNode = Self,
        FilterOperations = paint_artifact::cc::paint::filter_operations::FilterOperations,
        PaintPath = Arc<paint_artifact::paint_clip_path::PaintClipPath>,
    >,
{
    fn UnaliasedParent(&self) -> Option<Self> {
        self.parent_handle()
    }
    fn HasDirectCompositingReasons(&self) -> bool {
        read(|a| {
            self.node().HasDirectCompositingReasons(a)
        })
    }
    fn RequiresCompositingForCanvasChild(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForCanvasChild(a)
        })
    }
    fn HasRealEffects(&self) -> bool {
        read(|a| {
            self.node().HasRealEffects(a)
        })
    }
    fn Filter(&self) -> Option<B::FilterOperations> {
        read(|a| {
            self.node().Filter(a).cloned()
        })
    }
    fn BackdropFilter(&self) -> Option<B::FilterOperations> {
        read(|a| {
            self.node().BackdropFilter(a).cloned()
        })
    }
    fn BackdropFilterBounds(&self) -> Arc<paint_artifact::paint_clip_path::PaintClipPath> {
        read(|a| {
            Arc::new(paint_artifact::paint_clip_path::PaintClipPath::from_path(
                self.node().state(a)
                    .backdrop_filter_bounds
                    .as_ref()
                    .expect("validated backdrop bounds")
                    .clone(),
            ))
        })
    }
    fn HasReferenceFilter(&self) -> bool {
        read(|a| {
            self.node().HasReferenceFilter(a)
        })
    }
    fn FilterOutputBounds(&self) -> Rect {
        read(|a| {
            rect(
                self.node().state(a)
                    .compositor
                    .filter_output_bounds
                    .expect("PaintInput validates reference-filter output bounds"),
            )
        })
    }
    // Source: effect_paint_property_node.cc:229-237. Preserve reference-filter
    // output bounds rather than assuming a local maximum outset.
    fn MapRect(&self, input: Rect) -> Rect {
        read(|a| {
            if !self.node().state(a).compositor.has_filter_info {
                return input;
            }
            let ops = self.node().state(a).filters.canonical().expect("validated filter");
            if ops.HasReferenceFilter() {
                return <Self as ConversionEffectNode<B>>::FilterOutputBounds(self);
            }
            let r = ops.MapRect(
                foundation::gfx::Rect::new(
                    foundation::gfx::Point::new(input.x, input.y),
                    foundation::gfx::Size::new(input.width, input.height),
                ),
                None,
            );
            Rect::new(r.x(), r.y(), r.width(), r.height())
        })
    }
}
impl<R, B> ConversionScrollNode<B> for ScrollNode<R>
where
    R: PaintSkiaBackend,
    B: PaintChunksTypes<ScrollNode = Self, ClipNode = ClipNode<R>>,
{
    fn Parent(&self) -> Option<Self> {
        self.parent_handle()
    }
    fn ContentsRect(&self) -> Rect {
        rect(read(|a| self.node().ContentsRect(a)))
    }
    fn ContainerRect(&self) -> Rect {
        rect(read(|a| self.node().ContainerRect(a)))
    }
    fn UserScrollableHorizontal(&self) -> bool {
        read(|a| self.node().UserScrollableHorizontal(a))
    }
    fn PropagatesXScroll(&self) -> bool {
        read(|a| self.node().OverscrollBehavior(a))[0].AllowsScrollChaining()
    }
    fn CompositedScrollingNotPreferred(&self) -> bool {
        read(|a| self.node().GetCompositedScrollingPreference(a))
            == paint_property_tree::PaintCompositedScrollingPreference::NotPreferred
    }
    fn GetCompositorElementId(&self) -> ElementId {
        element(read(|a| self.node().GetCompositorElementId(a)))
    }
    fn OverflowClipNode(&self) -> Option<ClipNode<R>> {
        read(|a| self.node().OverflowClipNode(a).map(|p| super::ClipNode::from_arc(p.clone())))
    }
}
