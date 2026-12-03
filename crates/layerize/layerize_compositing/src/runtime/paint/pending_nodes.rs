//! Call-scoped property-node reads. Algorithmic mapping/merging stays in the
//! canonical translated Paint stems; these handles retain actual node Arcs.
//! Inherent reads of the live node handles (Blink's `const XPaintPropertyNode*`
//! member calls); PendingLayer, PropertyTreeManager and PaintArtifactCompositor
//! call them directly.
use crate::commit::skia_region::SkRegion;
use super::*;
use crate::commit::{input_types::ElementId, property_types::{BlendMode, SubtreeCaptureId, ViewTransitionElementResourceId}};
use crate::{
    commit::geometry::{RRectF, RectF, Vector2dF},
    commit::skia_value_backend::PaintSkiaBackend,
};
fn element(id: foundation::CompositorElementId) -> ElementId {
    let id = id.GetInternalValue();
    if id == 0 {
        ElementId::default()
    } else {
        ElementId::new(id)
    }
}
fn blend(n: &paint_property_tree::EffectPaintPropertyNodeState) -> BlendMode {
    if n.is_mask {
        return BlendMode::kDstIn;
    }
    use paint_property_tree::PaintBlendMode::*;
    match n.blend_mode {
        kNormal => BlendMode::kSrcOver,
        kMultiply => BlendMode::kMultiply,
        kScreen => BlendMode::kScreen,
        kOverlay => BlendMode::kOverlay,
        kDarken => BlendMode::kDarken,
        kLighten => BlendMode::kLighten,
        kColorDodge => BlendMode::kColorDodge,
        kColorBurn => BlendMode::kColorBurn,
        kHardLight => BlendMode::kHardLight,
        kSoftLight => BlendMode::kSoftLight,
        kDifference => BlendMode::kDifference,
        kExclusion => BlendMode::kExclusion,
        kHue => BlendMode::kHue,
        kSaturation => BlendMode::kSaturation,
        kColor => BlendMode::kColor,
        kLuminosity => BlendMode::kLuminosity,
        kPlusLighter => BlendMode::kPlus,
    }
}
// Source: third_party/blink/renderer/platform/graphics/paint/transform_paint_property_node.h:185-435.
// Every field is projected from its actual Paint owner. Transform-cache queries
// enter the canonical cache rather than materializing an ancestry snapshot.
impl TransformNode {
    pub fn CcNodeId(&self, s: i32) -> i32 {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.cc_node_id(a, s))
    }
    pub fn SetCcNodeId(&self, s: i32, id: i32) {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.set_cc_node_id(a, s, id))
    }
    pub fn IsRoot(&self) -> bool {
        read(|a| {
            self.node().state(a).parent.is_none()
        })
    }
    pub fn UnaliasedParent(&self) -> Option<Self> {
        self.parent_handle()
    }
    pub fn ParentUnalias(&self) -> Self {
        self.UnaliasedParent().expect("source parent")
    }
    pub fn IsIdentityOr2dTranslation(&self) -> bool {
        read(|a| {
            self.node().IsIdentityOr2dTranslation(a)
        })
    }
    pub fn HasScrollNode(&self) -> bool {
        read(|a| {
            self.node().ScrollNode(a).is_some()
        })
    }
    pub fn HasDirectCompositingReasonsOtherThan3dTransform(&self) -> bool {
        read(|a| {
            self.node()
                .HasDirectCompositingReasonsOtherThan3dTransform(a)
        })
    }
    pub fn FlattensInheritedTransformSameAsParent(&self) -> bool {
        read(|a| {
            let node = self.node();
            node.Parent(a).is_none_or(|p| {
                p.FlattensInheritedTransform(a) == node.FlattensInheritedTransform(a)
            })
        })
    }
    pub fn BackfaceVisibilitySameAsParent(&self) -> bool {
        // The fields are read under one proof; only the GeometryMapper cache
        // fallback needs the retained parent handle.
        let parent = read(|a| {
            let node = self.node();
            let Some(parent) = node.Parent(a) else {
                return Ok(());
            };
            if node.DelegatesToParentForBackface(a)
                || node.state(a).backface_visibility == parent.state(a).backface_visibility
            {
                return Ok(());
            }
            Err(Self::from_arc(parent.clone()))
        });
        match parent {
            Ok(()) => true,
            Err(parent) => self.IsBackfaceHidden() == parent.IsBackfaceHidden(),
        }
    }
    pub fn HasStickyConstraint(&self) -> bool {
        read(|a| {
            self.node().GetStickyConstraint(a).is_some()
        })
    }
    pub fn HasAnchorPositionScrollData(&self) -> bool {
        read(|a| {
            self.node().GetAnchorPositionScrollData(a).is_some()
        })
    }
    pub fn IsAffectedByOuterViewportBoundsDelta(&self) -> bool {
        read(|a| {
            self.node().IsAffectedByOuterViewportBoundsDelta(a)
        })
    }
    pub fn IsAffectedBySafeAreaBottom(&self) -> bool {
        read(|a| {
            self.node().IsAffectedBySafeAreaBottom(a)
        })
    }
    pub fn IsInSubtreeOfPageScale(&self) -> bool {
        read(|a| {
            self.node().IsInSubtreeOfPageScale(a)
        })
    }
    pub fn RequiresCompositingForFixedToViewport(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForFixedToViewport(a)
        })
    }
    pub fn FlattensInheritedTransform(&self) -> bool {
        read(|a| {
            self.node().FlattensInheritedTransform(a)
        })
    }
    pub fn RenderingContextId(&self) -> i32 {
        read(|a| {
            self.node().RenderingContextId(a) as i32
        })
    }
    pub fn DelegatesToParentForBackface(&self) -> bool {
        read(|a| {
            self.node().DelegatesToParentForBackface(a)
        })
    }
    pub fn RequiresCompositingForWillChangeTransform(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForWillChangeTransform(a)
        })
    }
    pub fn IsForSVGChild(&self) -> bool {
        read(|a| {
            self.node().IsForSVGChild(a)
        })
    }
    pub fn ScrollParentScrollTranslation(&self) -> Option<Self> {
        read(|a| {
            self.node()
                .ScrollParentScrollTranslation(a)
                .map(|n| Self::from_arc(n.clone()))
        })
    }
    pub fn PropertyTreeNearestScrollTranslationNode(&self) -> Self {
        crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper_transform_cache::WithTransformCache(self,|c|c.nearest_scroll_translation())
    }
    pub fn GetStickyConstraint(
        &self,
    ) -> Option<crate::cc::trees::sticky_position_constraint::StickyPositionConstraint> {
        read(|a| {
            self.node().GetStickyConstraint(a).map(|v| {
                let r = |p: paint_artifact::PaintRect| {
                    RectF::new(p.x as f32, p.y as f32, p.width as f32, p.height as f32)
                };
                crate::cc::trees::sticky_position_constraint::StickyPositionConstraint {
                    is_anchored_left: v.anchored[0],
                    is_anchored_right: v.anchored[1],
                    is_anchored_top: v.anchored[2],
                    is_anchored_bottom: v.anchored[3],
                    left_offset: v.offsets[0],
                    right_offset: v.offsets[1],
                    top_offset: v.offsets[2],
                    bottom_offset: v.offsets[3],
                    constraint_box_rect: r(v.constraint_box_rect),
                    scroll_container_relative_sticky_box_rect: r(v.sticky_box_rect),
                    scroll_container_relative_containing_block_rect: r(v.containing_block_rect),
                    pixel_snap_offset: Vector2dF::new(v.pixel_snap_offset[0], v.pixel_snap_offset[1]),
                    x_scroll_ancestor_element_id: element(v.x_scroll_ancestor),
                    y_scroll_ancestor_element_id: element(v.y_scroll_ancestor),
                    nearest_element_shifting_sticky_box: element(v.nearest_shifting_sticky_box),
                    nearest_element_shifting_containing_block: element(
                        v.nearest_shifting_containing_block,
                    ),
                }
            })
        })
    }
    pub fn GetAnchorPositionScrollData(
        &self,
    ) -> Option<crate::cc::trees::property_tree::AnchorPositionScrollData> {
        read(|a| {
            self.node().GetAnchorPositionScrollData(a).map(|v| {
                crate::cc::trees::property_tree::AnchorPositionScrollData {
                    adjustment_container_ids: v
                        .adjustment_container_ids
                        .iter()
                        .copied()
                        .map(element)
                        .collect(),
                    accumulated_scroll_origin: crate::commit::geometry::Vector2d::new(
                        v.accumulated_scroll_origin[0],
                        v.accumulated_scroll_origin[1],
                    ),
                    needs_scroll_adjustment_in_x: v.needs_scroll_adjustment_in_x,
                    needs_scroll_adjustment_in_y: v.needs_scroll_adjustment_in_y,
                }
            })
        })
    }
    pub fn GetCompositorElementId(&self) -> ElementId {
        read(|a| {
            element(self.node().GetCompositorElementId(a))
        })
    }
    pub fn GetVisibleFrameElementId(&self) -> ElementId {
        read(|a| {
            element(self.node().GetVisibleFrameElementId(a))
        })
    }
    pub fn IsFramePaintOffsetTranslation(&self) -> bool {
        read(|a| {
            self.node().IsFramePaintOffsetTranslation(a)
        })
    }
    pub fn IsBackfaceHidden(&self) -> bool {
        crate::third_party::blink::renderer::platform::graphics::paint::geometry_mapper_transform_cache::WithTransformCache(self,|c|c.is_backface_hidden())
    }
    pub fn HasActiveTransformAnimation(&self) -> bool {
        read(|a| {
            self.node().HasActiveTransformAnimation(a)
        })
    }
    pub fn TransformAnimationIsAxisAligned(&self) -> bool {
        read(|a| {
            self.node().TransformAnimationIsAxisAligned(a)
        })
    }
    pub fn PropertyTreeLowestCommonAncestor(&self, other: &Self) -> Self {
        self.lowest_common_ancestor(other)
    }
    pub fn Get2dTranslation(&self) -> Vector2dF {
        read(|a| {
            let translation = self.node().Get2dTranslation(a);
            Vector2dF::new(translation[0], translation[1])
        })
    }
    pub fn Matrix(&self) -> crate::commit::transform::Transform<SkRegion> {
        ::paint_artifact::geometry_mapper_source::traits::GeometryMapperNode::Matrix(self)
    }
    pub fn Origin(&self) -> crate::commit::geometry::Point3F {
        read(|a| {
            let o = self.node().Origin(a);
            crate::commit::geometry::Point3F::new(o[0] as f32, o[1] as f32, o[2] as f32)
        })
    }
    pub fn NodeChanged(&self) -> PaintPropertyChange {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.node_changed(a))
    }
    pub fn ScrollCompositorElementId(&self) -> ElementId {
        element(read(|a| {
            self.node().ScrollNode(a).expect("source ScrollNode").GetCompositorElementId(a)
        }))
    }
    pub fn ScrollContainerRect(&self) -> crate::commit::geometry::Rect {
        ::paint_artifact::geometry_mapper_source::traits::GeometryMapperNode::ScrollContainerRect(self)
    }
}
impl EffectNode {
    pub fn CcNodeId(&self, s: i32) -> i32 {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.cc_node_id(a, s))
    }
    pub fn SetCcNodeId(&self, s: i32, id: i32) {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.set_cc_node_id(a, s, id))
    }
    pub fn IsRoot(&self) -> bool {
        read(|a| {
            self.node().state(a).parent.is_none()
        })
    }
    pub fn Identity(&self) -> usize {
        Arc::as_ptr(&self.node().lifecycle.identity) as usize
    }
    pub fn ParentUnalias(&self) -> Self {
        self.parent_handle().expect("source effect parent")
    }
    pub fn LocalTransformSpaceUnalias(&self) -> TransformNode {
        read(|a| {
            super::TransformNode::from_arc(self.node().LocalTransformSpace(a).clone())
        })
    }
    pub fn BlendMode(&self) -> BlendMode {
        read(|a| blend(self.node().state(a)))
    }
    pub fn Opacity(&self) -> f32 {
        read(|a| {
            self.node().state(a).opacity
        })
    }
    pub fn HasActiveOpacityAnimation(&self) -> bool {
        read(|a| {
            self.node().HasActiveOpacityAnimation(a)
        })
    }
    pub fn HasFilter(&self) -> bool {
        read(|a| {
            self.node().Filter(a).is_some()
        })
    }
    pub fn RequiresCompositingForWillChangeFilter(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForWillChangeFilter(a)
        })
    }
    pub fn HasActiveFilterAnimation(&self) -> bool {
        read(|a| {
            self.node().HasActiveFilterAnimation(a)
        })
    }
    pub fn HasBackdropFilter(&self) -> bool {
        read(|a| {
            self.node().BackdropFilter(a).is_some()
        })
    }
    pub fn RequiresCompositingForWillChangeBackdropFilter(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForWillChangeBackdropFilter(a)
        })
    }
    pub fn HasActiveBackdropFilterAnimation(&self) -> bool {
        read(|a| {
            self.node().HasActiveBackdropFilterAnimation(a)
        })
    }
    pub fn HasValidViewTransitionElementResourceId(&self) -> bool {
        read(|a| {
            self.node().HasValidViewTransitionElementResourceId(a)
        })
    }
    pub fn RequiresCompositingForUnboundedElement(&self) -> bool {
        read(|a| {
            self.node().RequiresCompositingForUnboundedElement(a)
        })
    }
    pub fn FlattensAtLeafOf3DScene(&self) -> bool {
        read(|a| {
            self.node().FlattensAtLeafOf3DScene(a)
        })
    }
    pub fn HasElementCaptureId(&self) -> bool {
        read(|a| {
            self.node().HasElementCaptureId(a)
        })
    }
    pub fn LowestCommonAncestor(&self, other: &Self) -> Self {
        self.lowest_common_ancestor(other)
    }
    // Source: effect_paint_property_node.h:355-385.
    pub fn MayHaveBackdropEffect(&self) -> bool {
        read(|a| {
            self.node().MayHaveBackdropEffect(a)
        })
    }
    pub fn OutputClip(&self) -> Option<ClipNode> {
        read(|a| {
            self.node().state(a)
                .output_clip
                .as_ref()
                .map(|c| super::ClipNode::from_arc(c.clone()))
        })
    }
    pub fn GetCompositorElementId(&self) -> ElementId {
        read(|a| {
            element(self.node().state(a).compositor.compositor_element_id)
        })
    }
    pub fn NeedsEffectFor2DScaleTransform(&self) -> bool {
        read(|a| {
            self.node().NeedsEffectFor2DScaleTransform(a)
        })
    }
    pub fn FilterOperations(&self) -> Option<paint_artifact::cc::paint::filter_operations::FilterOperations> {
        read(|a| {
            self.node().Filter(a).is_some().then(|| {
                self.node().state(a)
                    .filters
                    .canonical()
                    .expect("validated PaintInput native filter")
                    .clone()
            })
        })
    }
    pub fn BackdropFilterOperations(&self) -> Option<paint_artifact::cc::paint::filter_operations::FilterOperations> {
        read(|a| {
            self.node().BackdropFilter(a).is_some().then(|| {
                self.node().state(a)
                    .backdrop_filters
                    .canonical()
                    .expect("validated PaintInput native backdrop filter")
                    .clone()
            })
        })
    }
    pub fn PropertyTreeBackdropFilterBounds(&self) -> Option<<SkRegion as cc_paint::skia_backend::RecordSkiaBackend>::Path> {
        read(|a| {
            self.node().state(a)
                .backdrop_filter_bounds
                .as_ref()
                .map(|path| <SkRegion as cc_paint::skia_backend::RecordSkiaBackend>::FromPaintPath(path.as_ref()))
        })
    }
    pub fn BackdropMaskElementId(&self) -> ElementId {
        read(|a| {
            element(self.node().state(a).compositor.backdrop_mask_element_id)
        })
    }
    pub fn NodeChanged(&self) -> PaintPropertyChange {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.node_changed(a))
    }
    pub fn ViewTransitionElementResourceId(&self) -> ViewTransitionElementResourceId {
        read(|a| {
            match self.node().state(a).compositor.view_transition_element_resource_id {
                Some((token, local_id, for_scope_snapshot)) => ViewTransitionElementResourceId {
                    transition_token: Some(token),
                    local_id,
                    for_scope_snapshot,
                },
                None => ViewTransitionElementResourceId::default(),
            }
        })
    }
    pub fn SubtreeCaptureId(&self) -> SubtreeCaptureId {
        read(|a| {
            SubtreeCaptureId {
                token: self.node().state(a).compositor.restriction_target_id,
            }
        })
    }
}
impl ClipNode {
    pub fn CcNodeId(&self, sequence: i32) -> i32 {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.cc_node_id(a, sequence))
    }
    pub fn SetCcNodeId(&self, sequence: i32, id: i32) {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.set_cc_node_id(a, sequence, id))
    }
    pub fn IsRoot(&self) -> bool {
        read(|a| self.node().Parent(a).is_none())
    }
    pub fn Identity(&self) -> usize {
        Arc::as_ptr(&self.node().lifecycle.identity) as usize
    }
    pub fn ParentUnalias(&self) -> Self {
        self.parent_handle().expect("source clip parent")
    }
    pub fn LocalTransformSpaceUnalias(&self) -> TransformNode {
        read(|a| super::TransformNode::from_arc(self.node().LocalTransformSpace(a).clone()))
    }
    pub fn PaintClipRectRect(&self) -> RectF {
        read(|a| self.node().PaintClipRect(a)).map(|r|RectF::new(r.x as f32,r.y as f32,r.width as f32,r.height as f32)).unwrap_or_else(||*crate::third_party::blink::renderer::platform::graphics::paint::float_clip_rect::FloatClipRect::default().Rect())
    }
    pub fn LowestCommonAncestor(&self, other: &Self) -> Self {
        self.lowest_common_ancestor(other)
    }
    // Source: paint_property_node.h:159-168. Walk actual parent identities.
    pub fn IsAncestorOf(&self, other: &Self) -> bool {
        self.is_ancestor_of(other)
    }
    pub fn PaintClipRectIsRounded(&self) -> bool {
        read(|a| self.node().PaintClipRadii(a)).HasRadius()
    }
    pub fn PaintClipRRect(&self) -> Option<RRectF> {
        let (rect, radii) = read(|a| {
            let node = self.node();
            (node.PaintClipRect(a), node.PaintClipRadii(a))
        });
        rect.map(|r| RRectF {
            rect: RectF::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32),
            corner_radii: [
                radii.top_left,
                radii.top_right,
                radii.bottom_right,
                radii.bottom_left,
            ]
            .map(|r| Vector2dF::new(r.x as f32, r.y as f32)),
        })
    }
    pub fn HasClipPath(&self) -> bool {
        read(|a| self.node().ClipPath(a).is_some())
    }
    pub fn PixelMovingFilter(&self) -> Option<EffectNode> {
        read(|a| self.node().PixelMovingFilter(a).map(|e| super::EffectNode::from_arc(e.clone())))
    }
}
