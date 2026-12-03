//! The paint property node accessors PaintChunksToCcLayer reads
//! (transform_paint_property_node.h:81-486, clip_paint_property_node.h:78-259,
//! effect_paint_property_node.h:79-448, scroll_paint_property_node.h:46-234),
//! on the live node handles. No converted property graph is retained here;
//! each call reads the actual Paint owner under the document-sequence proof.
use super::*;
use crate::{
    commit::{geometry::{RRectF, Rect, RectF, Vector2dF}, input_types::ElementId},
    commit::skia_region::SkRegion,
};
use crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper_transform_cache::WithTransformCache;
fn rect(p: paint_artifact::PaintRect) -> Rect {
    crate::commit::geometry::ToEnclosingRect(RectF::new(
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
// Source: transform_paint_property_node.h:81-486 (ScrollNode, Unalias,
// NearestScrollTranslationNode, ParentScrollTranslationNode, IsIdentity) and
// paint_property_node.h:159-168 (IsAncestorOf).
impl TransformNode {
    pub fn ScrollNode(&self) -> Option<ScrollNode> {
        read(|a| {
            self.node()
                .state(a)
                .scroll
                .as_ref()
                .map(|s| ScrollNode::from_arc(s.clone()))
        })
    }
    pub fn NearestScrollTranslationNode(&self) -> Self {
        WithTransformCache(self, |c| c.nearest_scroll_translation())
    }
    pub fn ParentScrollTranslationNode(&self) -> Option<Self> {
        self.parent_handle()
            .map(|parent| WithTransformCache(&parent, |c| c.nearest_scroll_translation()))
    }
    pub fn IsAncestorOf(&self, other: &Self) -> bool {
        self.is_ancestor_of(other)
    }
    pub fn IsIdentity(&self) -> bool {
        ::paint_artifact::geometry_mapper_source::traits::TransformCacheNode::IsIdentity(self)
    }
    /// Exact Parent() pointer equality before unaliasing, as used by CombineClip.
    pub fn ParentIs(&self, other: &Self) -> bool {
        self.parent_handle().is_some_and(|p| p == *other)
    }
}
// Source: clip_paint_property_node.h:78-259 (UnaliasedParent, PaintClipRect, ClipPath).
impl ClipNode {
    pub fn UnaliasedParent(&self) -> Option<Self> {
        self.parent_handle()
    }
    pub fn PaintClipRect(&self) -> RRectF {
        let r = read(|a| self.node().PaintClipRadii(a));
        RRectF {
            rect: self.PaintClipRectRect(),
            corner_radii: [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                .map(|p| Vector2dF::new(p.x as f32, p.y as f32)),
        }
    }
    pub fn ClipPath(&self) -> Option<Arc<paint_artifact::paint_clip_path::PaintClipPath>> {
        read(|a| self.node().ClipPath(a).cloned())
    }
}
// Source: effect_paint_property_node.h:79-448 and effect_paint_property_node.cc:1-285.
impl EffectNode {
    pub fn UnaliasedParent(&self) -> Option<Self> {
        self.parent_handle()
    }
    pub fn HasDirectCompositingReasons(&self) -> bool {
        read(|a| self.node().HasDirectCompositingReasons(a))
    }
    pub fn RequiresCompositingForCanvasChild(&self) -> bool {
        read(|a| self.node().RequiresCompositingForCanvasChild(a))
    }
    pub fn HasRealEffects(&self) -> bool {
        read(|a| self.node().HasRealEffects(a))
    }
    pub fn Filter(&self) -> Option<paint_artifact::cc::paint::filter_operations::FilterOperations> {
        read(|a| self.node().Filter(a).cloned())
    }
    pub fn BackdropFilter(
        &self,
    ) -> Option<paint_artifact::cc::paint::filter_operations::FilterOperations> {
        read(|a| self.node().BackdropFilter(a).cloned())
    }
    pub fn BackdropFilterBounds(&self) -> Arc<paint_artifact::paint_clip_path::PaintClipPath> {
        read(|a| {
            Arc::new(paint_artifact::paint_clip_path::PaintClipPath::from_path(
                self.node()
                    .state(a)
                    .backdrop_filter_bounds
                    .as_ref()
                    .expect("validated backdrop bounds")
                    .clone(),
            ))
        })
    }
    pub fn HasReferenceFilter(&self) -> bool {
        read(|a| self.node().HasReferenceFilter(a))
    }
    pub fn FilterOutputBounds(&self) -> Rect {
        read(|a| {
            rect(
                self.node()
                    .state(a)
                    .compositor
                    .filter_output_bounds
                    .expect("PaintInput validates reference-filter output bounds"),
            )
        })
    }
    // Source: effect_paint_property_node.cc:229-237. Preserve reference-filter
    // output bounds rather than assuming a local maximum outset.
    pub fn MapRect(&self, input: Rect) -> Rect {
        read(|a| {
            if !self.node().state(a).compositor.has_filter_info {
                return input;
            }
            let ops = self
                .node()
                .state(a)
                .filters
                .canonical()
                .expect("validated filter");
            if ops.HasReferenceFilter() {
                return self.FilterOutputBounds();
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
// Source: scroll_paint_property_node.h:46-234.
impl ScrollNode {
    pub fn Parent(&self) -> Option<Self> {
        self.parent_handle()
    }
    pub fn ContentsRect(&self) -> Rect {
        rect(read(|a| self.node().ContentsRect(a)))
    }
    pub fn ContainerRect(&self) -> Rect {
        rect(read(|a| self.node().ContainerRect(a)))
    }
    pub fn UserScrollableHorizontal(&self) -> bool {
        read(|a| self.node().UserScrollableHorizontal(a))
    }
    pub fn PropagatesXScroll(&self) -> bool {
        read(|a| self.node().OverscrollBehavior(a))[0].AllowsScrollChaining()
    }
    pub fn CompositedScrollingNotPreferred(&self) -> bool {
        read(|a| self.node().GetCompositedScrollingPreference(a))
            == paint_property_tree::PaintCompositedScrollingPreference::NotPreferred
    }
    pub fn GetCompositorElementId(&self) -> ElementId {
        element(read(|a| self.node().GetCompositorElementId(a)))
    }
    pub fn OverflowClipNode(&self) -> Option<ClipNode> {
        read(|a| {
            self.node()
                .OverflowClipNode(a)
                .map(|p| ClipNode::from_arc(p.clone()))
        })
    }
}
