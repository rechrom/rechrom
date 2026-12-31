//! Conversion of individual Blink properties into the main cc trees.
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc.
use super::*;
use crate::cc::trees::property_tree::{ScrollTree, TransformTree};
/// A transform may reference existing sticky ancestors and scroll nodes.
/// The manager has already inserted the node and resolved its parents.
pub struct TransformNodeContext<'a> {
    pub tree: &'a mut TransformTree<GfxTransform>,
    pub scrolls: &'a ScrollTree,
    pub anchor_containers: &'a mut HashSet<ElementId>,
}

// Kept: blink::PropertyTreeManager::EnsureCompositorTransformNode, property_tree_manager.cc:470-639.
pub trait ITransformNodeEngine {
    fn UpdateLocalMatrix(&self, target: &mut CcTransformNode, source: &TransformPaintPropertyNode);
    fn Populate(
        &self,
        source: &TransformPaintPropertyNode,
        id: i32,
        context: TransformNodeContext<'_>,
    );
}

pub struct TransformNodeEngine;
impl ITransformNodeEngine for TransformNodeEngine {
    // Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc:82-109.
    fn UpdateLocalMatrix(
        &self,
        compositor_node: &mut CcTransformNode,
        transform_node: &TransformPaintPropertyNode,
    ) {
        if transform_node.HasStickyConstraint() || transform_node.HasAnchorPositionScrollData() {
            debug_assert!(compositor_node.local == GfxTransform::default());
            debug_assert!(compositor_node.origin == Default::default());
        } else if transform_node.HasScrollNode() {
            debug_assert!(transform_node.IsIdentityOr2dTranslation());
            let translation = transform_node.Get2dTranslation();
            compositor_node.SetScrollOffset(
                &PointF::new(-translation.x(), -translation.y()),
                DamageReason::kUntracked,
            );
            debug_assert!(compositor_node.local == GfxTransform::default());
            debug_assert!(compositor_node.origin == Default::default());
        } else {
            compositor_node.local = transform_node.Matrix();
            compositor_node.origin = transform_node.Origin();
        }
        compositor_node.needs_local_transform_update = true;
    }

    // Source: property_tree_manager.cc:470-639.
    fn Populate(
        &self,
        transform_node: &TransformPaintPropertyNode,
        id: i32,
        context: TransformNodeContext<'_>,
    ) {
        let TransformNodeContext {
            tree: transform_tree,
            scrolls,
            anchor_containers,
        } = context;
        let compositor_node = transform_tree.MutableNode(id);
        compositor_node.should_undo_overscroll =
            transform_node.RequiresCompositingForFixedToViewport();
        if transform_node.NodeChanged() != PaintPropertyChange::Unchanged {
            compositor_node.SetTransformChanged(DamageReason::kUntracked);
        } else {
            compositor_node.ClearTransformChanged();
        }
        compositor_node.flattens_inherited_transform = transform_node.FlattensInheritedTransform();
        compositor_node.sorting_context_id = transform_node.RenderingContextId();
        compositor_node.delegates_to_parent_for_backface =
            transform_node.DelegatesToParentForBackface();

        if transform_node.IsAffectedByOuterViewportBoundsDelta() {
            transform_tree
                .MutableNode(id)
                .moved_by_outer_viewport_bounds_delta_y = true;
            transform_tree.AddNodeAffectedByOuterViewportBoundsDelta(id);
        }
        if transform_node.IsAffectedBySafeAreaBottom() {
            transform_tree.MutableNode(id).moved_by_safe_area_bottom = true;
            transform_tree.AddNodeAffectedBySafeAreaInsetBottom(id);
        }
        let compositor_node = transform_tree.MutableNode(id);
        compositor_node.in_subtree_of_page_scale_layer = transform_node.IsInSubtreeOfPageScale();
        compositor_node.will_change_transform = transform_node
            .RequiresCompositingForWillChangeTransform()
            && !transform_node.IsForSVGChild();

        if let Some(constraints) = transform_node.GetStickyConstraint() {
            let scroll_ancestor = |element_id| {
                scrolls
                    .FindNodeFromElementId(element_id)
                    .map_or(kInvalidPropertyNodeId, |node| node.id)
            };
            let x = scroll_ancestor(constraints.x_scroll_ancestor_element_id);
            let y = scroll_ancestor(constraints.y_scroll_ancestor_element_id);
            let sticky_translation_node_id = |element_id: ElementId| {
                if !element_id.IsValid() {
                    return kInvalidPropertyNodeId;
                }
                transform_tree
                    .FindNodeFromElementId(element_id)
                    .filter(|node| node.sticky_position_constraint_id != kInvalidPropertyNodeId)
                    .map_or(kInvalidPropertyNodeId, |node| node.id)
            };
            let sticky_box =
                sticky_translation_node_id(constraints.nearest_element_shifting_sticky_box);
            let containing_block =
                sticky_translation_node_id(constraints.nearest_element_shifting_containing_block);
            let sticky = transform_tree.EnsureStickyPositionData(id);
            sticky.constraints = constraints;
            sticky.x_scroll_ancestor = x;
            sticky.y_scroll_ancestor = y;
            sticky.nearest_node_shifting_sticky_box = sticky_box;
            sticky.nearest_node_shifting_containing_block = containing_block;
            let is_outer =
                |id| id != kInvalidPropertyNodeId && scrolls.Node(id).scrolls_outer_viewport;
            if is_outer(x) || is_outer(y) {
                transform_tree.AddNodeAffectedByOuterViewportBoundsDelta(id);
            }
        }

        if let Some(data) = transform_node.GetAnchorPositionScrollData() {
            anchor_containers.extend(data.adjustment_container_ids.iter().copied());
            *transform_tree.EnsureAnchorPositionScrollData(id) = data;
        }
    }
}
