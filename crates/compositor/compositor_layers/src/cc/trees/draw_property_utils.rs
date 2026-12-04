// Translation status: complete
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/draw_property_utils.h:1-124; cc/trees/draw_property_utils.cc:1-51.
//! The per-layer queries of cc/trees/draw_property_utils that LayerImpl calls
//! (layer_impl.cc includes draw_property_utils.h): the draw and screen-space
//! transforms, the visible rect and the raster-scale helpers, with the clip
//! accumulation they run on. The draw-property walk itself stays with
//! LayerTreeImpl in compositor_trees, which re-exports these.
pub mod draw_property;
use compositor_tree::transform::PropertyTreeTransform as _;
use super::{
    clip_node::ConditionalClip,
    effect_node::RenderSurfaceReason,
    property_ids::*,
};
use crate::cc::trees::draw_property_utils::draw_property::DrawPropertyTrees;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Transform;
use layerize_commit::geometry::Vector2dF;
use crate::cc::base::math_util::MathUtil;
/// gfx::Transform, the concrete transform value of the impl property trees.
type GfxTransform = layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>;
use layerize_commit::draw_property_utils::{
    ApplyClipNodeToAccumulatedClip, ComputeCurrentClip, ToEnclosingClipRect,
};
pub use layerize_commit::draw_property_utils::ScreenSpaceTransformForLayer;

// Source: cc/trees/draw_property_utils.cc:106-125.
pub fn ComputeTargetRectInLocalSpace(
    rect: RectF,
    p: &DrawPropertyTrees,
    target_transform_id: i32,
    local_transform_id: i32,
    target_effect_id: i32,
) -> ConditionalClip {
    let mut transform = GfxTransform::default();
    if !p.GetFromTarget(local_transform_id, target_effect_id, &mut transform) {
        return ConditionalClip::default();
    }
    ConditionalClip {
        is_clipped: true,
        clip_rect: if target_transform_id > local_transform_id {
            MathUtil::MapClippedRect(&transform, rect)
        } else {
            MathUtil::ProjectClippedRect(&transform, rect)
        },
    }
}
// Source: cc/trees/draw_property_utils.cc:233-350.
pub fn ComputeAccumulatedClip(
    p: &DrawPropertyTrees,
    include_expanding_clips: bool,
    local_clip_id: i32,
    target_id: i32,
) -> ConditionalClip {
    let mut cached_data = p.FetchClipRectFromCache(local_clip_id, target_id);
    if cached_data.target_id != kInvalidPropertyNodeId {
        return cached_data.clip;
    }
    cached_data.target_id = target_id;
    let clips = p.clip_tree();
    let mut node = clips.Node(local_clip_id);
    let effects = p.effect_tree();
    let mut target = effects.Node(target_id);
    let target_transform_id = target.transform_id;
    let mut cache_hit = false;
    let mut cached_clip = ConditionalClip::default();
    let unclipped = ConditionalClip::default();
    let mut parent_chain = Vec::new();
    while target.clip_id > node.id
        || effects
            .GetRenderSurface(target.id)
            .expect("render surface")
            .has_contributing_layer_that_escapes_clip()
    {
        target = effects.Node(target.target_id);
    }
    while target.clip_id < node.id {
        if !parent_chain.is_empty() {
            for data in node.cached_clip_rects.borrow().iter() {
                if data.target_id == target_id {
                    cache_hit = true;
                    cached_clip = data.clip;
                }
            }
        }
        parent_chain.push(node.id);
        node = if clips.HasParent(node) {
            clips.parent(node)
        } else {
            panic!("source null clip ancestor");
        };
    }
    if parent_chain.is_empty() {
        cached_data.clip = unclipped;
        return unclipped;
    }
    node = clips.Node(parent_chain.pop().unwrap());
    let mut accumulated;
    if cache_hit && cached_clip.is_clipped {
        accumulated = cached_clip.clip_rect;
        if !ApplyClipNodeToAccumulatedClip(
            p,
            include_expanding_clips,
            target_id,
            target_transform_id,
            node,
            &mut accumulated,
        ) {
            cached_data.clip = unclipped;
            return unclipped;
        }
    } else {
        while !node.AppliesLocalClip() && !parent_chain.is_empty() {
            node = clips.Node(parent_chain.pop().unwrap());
        }
        if !node.AppliesLocalClip() {
            cached_data.clip = unclipped;
            return unclipped;
        }
        let current = ComputeCurrentClip(node, p, target_transform_id, target_id);
        if !current.is_clipped {
            cached_data.clip = unclipped;
            return unclipped;
        }
        accumulated = current.clip_rect;
    }
    while let Some(id) = parent_chain.pop() {
        node = clips.Node(id);
        if !ApplyClipNodeToAccumulatedClip(
            p,
            include_expanding_clips,
            target_id,
            target_transform_id,
            node,
            &mut accumulated,
        ) {
            cached_data.clip = unclipped;
            return unclipped;
        }
    }
    let clip = ConditionalClip {
        is_clipped: true,
        clip_rect: if accumulated.IsEmpty() {
            RectF::default()
        } else {
            accumulated
        },
    };
    cached_data.clip = clip;
    clip
}
// Scoped native Layer/LayerImpl getter results enter the unique source body.
// Source: cc/trees/draw_property_utils.cc:1623-1636.
pub fn DrawTransformForLayer(
    offset: Vector2dF,
    transform_tree_index: i32,
    render_target_effect_tree_index: i32,
    p: &DrawPropertyTrees,
) -> GfxTransform {
    let mut transform = GfxTransform::default();
    p.GetToTarget(
        transform_tree_index,
        render_target_effect_tree_index,
        &mut transform,
    );
    transform.Translate(offset.x(), offset.y());
    transform
}
// Source: cc/trees/draw_property_utils.h:70-71; cc/trees/draw_property_utils.cc:1648-1725.
pub fn LayerVisibleRect(
    layer: &(impl crate::cc::trees::draw_property_utils::draw_property::LayerVisibleRectLayer
          + ?Sized),
    content_bounds: layerize_commit::geometry::Size,
    p: Option<&DrawPropertyTrees>,
) -> Rect {
    let content = Rect::FromXYWH(0, 0, content_bounds.width(), content_bounds.height());
    let Some(p) = p else {
        return content;
    };
    if layer.effect_tree_index() == kInvalidPropertyNodeId
        || layer.clip_tree_index() == kInvalidPropertyNodeId
        || layer.transform_tree_index() == kInvalidPropertyNodeId
    {
        return content;
    }
    let effects = p.effect_tree();
    let mut unbounded = kInvalidPropertyNodeId;
    let mut i = layer.effect_tree_index();
    while i != kInvalidPropertyNodeId {
        let node = effects.Node(i);
        if node.id == kContentsRootPropertyNodeId {
            break;
        }
        if node.render_surface_reason == RenderSurfaceReason::kUnboundedElement {
            unbounded = node.id;
            break;
        }
        i = node.parent_id;
    }
    let effect = effects.Node(layer.effect_tree_index());
    let mut lower = effect.closest_ancestor_with_cached_render_surface_id;
    lower = lower.max(effect.closest_ancestor_with_copy_request_id);
    lower = lower.max(effect.closest_ancestor_being_captured_id);
    lower = lower.max(effect.closest_ancestor_with_shared_element_id);
    if unbounded != kInvalidPropertyNodeId {
        lower = lower.max(unbounded);
    }
    let non_root = lower > kContentsRootPropertyNodeId;
    let clip_root;
    if non_root {
        let clip = ComputeAccumulatedClip(p, true, layer.clip_tree_index(), lower);
        if !clip.is_clipped {
            return content;
        }
        clip_root = clip.clip_rect;
    } else {
        clip_root = p
            .clip_tree()
            .Node(layer.clip_tree_index())
            .cached_accumulated_rect_in_screen_space;
    }
    let root = if non_root {
        effects.Node(lower)
    } else {
        effects.Node(kContentsRootPropertyNodeId)
    };
    let clip_layer = ComputeTargetRectInLocalSpace(
        clip_root,
        p,
        root.transform_id,
        layer.transform_tree_index(),
        root.id,
    );
    if !clip_layer.is_clipped {
        return content;
    }
    let mut clip = clip_layer.clip_rect;
    let offset = layer.offset_to_transform_parent();
    clip.Offset(-offset.x(), -offset.y());
    let mut visible = ToEnclosingClipRect(clip);
    visible.Intersect(content);
    visible
}
// Source: cc/trees/draw_property_utils.h:92-93; cc/trees/draw_property_utils.cc:1811-1820.
pub fn RasterScalesApproximatelyEqual(a: Vector2dF, b: Vector2dF) -> bool {
    compositor_draw::draw_property_policy::RasterScalesApproximatelyEqual(a, b)
}
// Source: cc/trees/draw_property_utils.cc:1822-1855.
pub fn PixelAlignmentOffset<T: Transform>(screen: &T, target: &T) -> Option<Vector2dF> {
    compositor_draw::draw_property_policy::PixelAlignmentOffset(screen, target)
}
