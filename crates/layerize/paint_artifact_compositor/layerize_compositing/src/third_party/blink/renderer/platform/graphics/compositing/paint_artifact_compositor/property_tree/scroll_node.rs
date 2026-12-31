//! Conversion of individual Blink properties into the main cc trees.
// Copyright 2015 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: third_party/blink/renderer/platform/graphics/compositing/property_tree_manager.cc.
use super::*;
use crate::cc::trees::property_tree::ScrollTree;
// Kept: blink::PropertyTreeManager::EnsureCompositorScrollNodeInternal, property_tree_manager.cc:689-733.
pub trait IScrollNodeEngine {
    fn Populate(&self, source: &ScrollPaintPropertyNode, target: &mut ScrollNode);
    fn UpdateCullRect(&self, tree: &mut ScrollTree, source: &ScrollPaintPropertyNode);
}

pub struct ScrollNodeEngine;
impl IScrollNodeEngine for ScrollNodeEngine {
    fn Populate(&self, scroll_node: &ScrollPaintPropertyNode, compositor_node: &mut ScrollNode) {
        let container_rect = scroll_node.ContainerRect();
        compositor_node.container_origin = container_rect.origin();
        compositor_node.container_bounds = container_rect.size();
        compositor_node.bounds = scroll_node.ContentsRect().size();
        compositor_node.user_scrollable_horizontal = scroll_node.UserScrollableHorizontal();
        compositor_node.user_scrollable_vertical = scroll_node.UserScrollableVertical();
        compositor_node.prevent_viewport_scrolling_from_inner =
            scroll_node.PreventViewportScrollingFromInner();
        compositor_node.max_scroll_offset_affected_by_page_scale =
            scroll_node.MaxScrollOffsetAffectedByPageScale();
        compositor_node.overscroll_behavior = scroll_node.OverscrollBehavior();
        compositor_node.snap_container_data = scroll_node.GetSnapContainerData();
        compositor_node.prevent_scroll_axis_locking = scroll_node.PreventScrollAxisLocking();
        compositor_node.main_thread_repaint_reasons = scroll_node.GetMainThreadRepaintReasons();
    }
    // Source: property_tree_manager.cc:230-244.
    fn UpdateCullRect(&self, scroll_tree: &mut ScrollTree, scroll_node: &ScrollPaintPropertyNode) {
        let cull_rect = scroll_node.ScrollingContentsCullRect();
        if cull_rect.Contains(scroll_node.ContentsRect()) {
            scroll_tree.ClearScrollingContentsCullRect(scroll_node.GetCompositorElementId());
        } else {
            scroll_tree
                .SetScrollingContentsCullRect(scroll_node.GetCompositorElementId(), &cull_rect);
        }
    }
}
