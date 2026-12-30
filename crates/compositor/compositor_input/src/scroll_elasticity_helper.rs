// Translation status: complete
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/input/scroll_elasticity_helper.h:1-89; cc/input/scroll_elasticity_helper.cc:1-20.
// ScrollElasticityHelper is based on WebKit's ScrollElasticityController.
// Source: cc/input/scroll_elasticity_helper.h:21-44.
/* Copyright (C) 2011 Apple Inc. All rights reserved.
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are met:
 * 1. Redistributions of source code must retain the above copyright notice,
 *    this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright notice,
 *    this list of conditions and the following disclaimer in the documentation
 *    and/or other materials provided with the distribution.
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
 * WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
 * DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS BE LIABLE FOR
 * ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
 * (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
 * LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
 * ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
 * SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
use crate::{elasticity_context::*, input_types::ElementId};
use compositor_tree::{
    damage_reason::DamageReason,
    geometry::{PointF, Size, Vector2dF},
    property_ids::kInvalidPropertyNodeId,
};
use layerize_commit::{
    property_tree::{ScrollTree, TransformTree, TransformTreeContext},
    property_tree_services::PropertyTreeTransform,
    scroll_elasticity::LayerTreeHostImpl,
    scroll_elasticity_utils::ShouldAllowOverscrollEffect,
    scroll_node::ScrollNode,
};
// Source: cc/input/scroll_elasticity_helper.h:46-85. The virtual
// cc::ScrollElasticityHelper has one implementation, ScrollElasticityHelperImpl;
// its methods are inherent below.
// Source: cc/input/scroll_elasticity_helper.cc:21-63.
fn ApplyDrawnStretchAmount<T: PropertyTreeTransform>(
    helper: &ScrollElasticityHelperImpl,
    tree: &mut TransformTree<T>,
    context: &mut TransformTreeContext<'_, T>,
    node: &ScrollNode,
    amount: &Vector2dF,
    is_active: bool,
    tree_effects: &mut dyn ElasticityTreeEffects,
    host: Option<&mut dyn ElasticityHostEffects>,
) {
    let drawn = helper.DrawnStretchAmount(*amount, context.state.stretch_overscroll);
    if !tree.SetDrawnElasticOverscroll(node.element_id, &drawn) {
        return;
    }
    let is_root = node.scrolls_inner_viewport || node.scrolls_outer_viewport;
    if node.transform_id != kInvalidPropertyNodeId {
        let transform = tree.MutableNode(node.transform_id);
        if context.state.stretch_overscroll {
            let has_stretch = !amount.IsZero();
            transform.has_potential_animation = has_stretch;
        }
        transform.needs_local_transform_update = true;
        transform.SetTransformChanged(DamageReason::kCompositorScroll);
        tree.set_needs_update(true, context);
    }
    tree_effects.set_needs_update_draw_properties();
    if let Some(host) = host {
        host.SetNeedsRedraw(false, false);
        if is_active && is_root {
            host.SetFullViewportDamage();
        }
    }
}
// Source: cc/input/scroll_elasticity_helper.cc:67-95.
pub struct ScrollElasticityHelperImpl {
    // Rust identity mapping of source non-owning raw_ptr. The current call
    // supplies its live host; no Page/HostImpl reference is retained.
    host_impl_: compositor_tree::LayerTreeHostId,
    touchscreen_scroll_: bool,
    snap_translation_to_pixels_: bool,
}
impl ScrollElasticityHelperImpl {
    // Source: cc/input/scroll_elasticity_helper.cc:97-101.
    // The defaulted C++ destructor has the same empty-body Rust drop behavior.
    pub fn new(owner: compositor_tree::LayerTreeHostId) -> Self {
        Self {
            host_impl_: owner,
            touchscreen_scroll_: false,
            snap_translation_to_pixels_: false,
        }
    }
    pub(super) fn SetTouchscreenScroll(&mut self, direct: bool) {
        self.touchscreen_scroll_ = direct;
    }
    pub(super) fn SetSnapTranslationToPixels(&mut self, enabled: bool) {
        self.snap_translation_to_pixels_ = enabled;
    }
    // The ScrollTree keeps the continuous distance for reversals and
    // re-grabs. Only a host pan's translation uses the display pixel grid.
    // A stretch transform needs the full distance to compute its scale.
    pub(super) fn DrawnStretchAmount(&self, amount: Vector2dF, stretch: bool) -> Vector2dF {
        if self.snap_translation_to_pixels_ && !stretch {
            crate::touch_overscroll::drawn_translation(amount)
        } else {
            amount
        }
    }
    pub fn owner_id(&self) -> compositor_tree::LayerTreeHostId {
        self.host_impl_
    }
    fn ValidateHost<C: ElasticityQueries>(&self, host: &C) {
        assert_eq!(self.host_impl_, host.identity());
    }
    // Source: cc/input/scroll_elasticity_helper.cc:103-108.
    pub fn IsRoot<C: ElasticityQueries>(&self, host: &C, id: ElementId) -> bool {
        self.ValidateHost(host);
        let inner = host
            .InnerViewportScrollNodeId()
            .map(|i| host.GetScrollTree().Node(i));
        let outer = host
            .OuterViewportScrollNodeId()
            .map(|i| host.GetScrollTree().Node(i));
        inner.is_some_and(|n| id == n.element_id) || outer.is_some_and(|n| id == n.element_id)
    }
    // Source: cc/input/scroll_elasticity_helper.cc:110-117.
    // Both const and mutable overloads identify this same live canonical node.
    // The only mutable use (ScrollBy) passes its stable id to the canonical borrow
    // bridge rather than forming a second mutable borrow of the resident tree.
    pub fn GetNode<'a, C: ElasticityQueries>(
        &self,
        host: &'a C,
        id: ElementId,
    ) -> Option<&'a ScrollNode> {
        self.ValidateHost(host);
        host.GetScrollTree().FindNodeFromElementId(id)
    }
    // Source: cc/input/scroll_elasticity_helper.cc:200-253.
    fn ApplyStretchAmountsTo<T: PropertyTreeTransform>(
        &self,
        active: &ScrollTree,
        target: &ScrollTree,
        transform: &mut TransformTree<T>,
        context: &mut TransformTreeContext<'_, T>,
        is_active: bool,
        tree_effects: &mut dyn ElasticityTreeEffects,
        host_policy: &dyn LayerTreeHostImpl,
        mut host: Option<&mut dyn ElasticityHostEffects>,
    ) {
        let active_map = active.elastic_overscroll();
        let mut to_remove = Vec::new();
        for (&id, _) in transform.drawn_elastic_overscroll().iter() {
            if !active_map.contains_key(&id) {
                to_remove.push(id);
            }
        }
        for id in to_remove {
            let Some(node) = target.FindNodeFromElementId(id) else {
                continue;
            };
            let effect = host
                .as_mut()
                .map(|h| &mut **h as &mut dyn ElasticityHostEffects);
            ApplyDrawnStretchAmount(
                self,
                transform,
                context,
                node,
                &Vector2dF::default(),
                is_active,
                tree_effects,
                effect,
            );
        }
        for (&id, amount) in active_map.iter() {
            let Some(node) = target.FindNodeFromElementId(id) else {
                continue;
            };
            if !ShouldAllowOverscrollEffect(node, target, Some(host_policy)) {
                continue;
            }
            if is_active && !target.CanRealizeScrollsOnActiveTree(node) {
                continue;
            }
            let effect = host
                .as_mut()
                .map(|h| &mut **h as &mut dyn ElasticityHostEffects);
            ApplyDrawnStretchAmount(
                self,
                transform,
                context,
                node,
                amount,
                is_active,
                tree_effects,
                effect,
            );
        }
    }
}
impl ScrollElasticityHelperImpl {
    // Source: cc/input/scroll_elasticity_helper.cc:119-137.
    pub fn ConstrainOverscrollDelta<C: ElasticityQueries>(
        &self,
        host: &C,
        id: ElementId,
        delta: &Vector2dF,
    ) -> Vector2dF {
        self.ValidateHost(host);
        let node = if self.IsRoot(host, id) {
            host.OuterViewportScrollNodeId()
                .map(|i| host.GetScrollTree().Node(i))
        } else {
            self.GetNode(host, id)
        };
        let Some(node) = node else {
            return Vector2dF::default();
        };
        let mut constrained = *delta;
        if !node.user_scrollable_horizontal {
            constrained.set_x(0.0);
        }
        if !node.user_scrollable_vertical {
            constrained.set_y(0.0);
        }
        constrained
    }
    // Source: cc/input/scroll_elasticity_helper.cc:139-146.
    pub fn IsUserOverscrollable<C: ElasticityQueries>(&self, host: &C, id: ElementId) -> bool {
        self.ValidateHost(host);
        if self.IsRoot(host, id) {
            return self.touchscreen_scroll_ || host.enable_elastic_overscroll_on_root();
        }
        (self.touchscreen_scroll_ || host.enable_elastic_overscroll_for_subscroll())
            && self.GetNode(host, id).is_some_and(|node| {
                ShouldAllowOverscrollEffect(node, host.GetScrollTree(), Some(host))
            })
    }
    // Source: cc/input/scroll_elasticity_helper.cc:148-165.
    pub fn StretchAmount<C: ElasticityQueries>(&self, host: &C, id: ElementId) -> Vector2dF {
        self.ValidateHost(host);
        let node = if self.IsRoot(host, id) {
            host.InnerViewportScrollNodeId()
                .map(|i| host.GetScrollTree().Node(i))
        } else {
            self.GetNode(host, id)
        };
        let Some(node) = node else {
            return Vector2dF::default();
        };
        let stretch = host.active_scroll_tree().GetElasticOverscroll(node);
        assert!(
            ShouldAllowOverscrollEffect(node, host.GetScrollTree(), Some(host)) || stretch.IsZero()
        );
        stretch
    }
    // Source: cc/input/scroll_elasticity_helper.cc:167-172.
    pub fn ScrollBounds<C: ElasticityQueries>(&self, host: &C, id: ElementId) -> Size {
        self.ValidateHost(host);
        let node = if self.IsRoot(host, id) {
            host.OuterViewportScrollNodeId()
                .map(|i| host.GetScrollTree().Node(i))
        } else {
            self.GetNode(host, id)
        };
        node.map_or(Size::default(), |n| n.container_bounds)
    }
    // Source: cc/input/scroll_elasticity_helper.cc:174-186.
    pub fn ResetStretchAmounts<C: ElasticityContext>(&mut self, host: &mut C) {
        self.ValidateHost(host);
        let to_remove: Vec<_> = host
            .active_scroll_tree()
            .elastic_overscroll()
            .iter()
            .map(|(&id, &v)| (id, v))
            .collect();
        for (id, _) in to_remove {
            self.SetStretchAmount(host, id, &Vector2dF::default());
        }
        host.WithActiveTreeMutation(|tree| tree.scroll_tree.elastic_overscroll_mut().clear());
    }
    // Source: cc/input/scroll_elasticity_helper.cc:188-194.
    pub fn ApplyStretchAmountsToPending<C: ElasticityContext>(&mut self, host: &mut C) {
        self.ValidateHost(host);
        if host.CommitsToActiveTree() {
            return;
        }
        host.WithActiveAndPendingMutation(|active, mut target| {
            let context = &mut target.context;
            let mut transforms = TransformTreeContext {
                owner: context.owner,
                scroll_tree: target.scroll_tree,
                clip_tree: context.clip_tree,
                state: context.state,
                cached_data: context.cached_data,
            };
            self.ApplyStretchAmountsTo(
                active,
                target.scroll_tree,
                context.transform_tree,
                &mut transforms,
                target.is_active_tree,
                target.tree_effects,
                target.host_policy,
                target.host_effects,
            );
        });
    }
    // Source: cc/input/scroll_elasticity_helper.cc:196-198.
    pub fn ApplyStretchAmountsToActive<C: ElasticityContext>(&mut self, host: &mut C) {
        self.ValidateHost(host);
        host.WithActiveTreeMutation(|mut target| {
            let context = &mut target.context;
            let mut transforms = TransformTreeContext {
                owner: context.owner,
                scroll_tree: target.scroll_tree,
                clip_tree: context.clip_tree,
                state: context.state,
                cached_data: context.cached_data,
            };
            self.ApplyStretchAmountsTo(
                target.scroll_tree,
                target.scroll_tree,
                context.transform_tree,
                &mut transforms,
                target.is_active_tree,
                target.tree_effects,
                target.host_policy,
                target.host_effects,
            );
        });
    }
    // Source: cc/input/scroll_elasticity_helper.cc:255-290.
    pub fn SetStretchAmount<C: ElasticityContext>(
        &mut self,
        host: &mut C,
        id: ElementId,
        amount: &Vector2dF,
    ) {
        self.ValidateHost(host);
        let node = if self.IsRoot(host, id) {
            host.InnerViewportScrollNodeId()
                .map(|i| host.GetScrollTree().Node(i))
        } else {
            self.GetNode(host, id)
        };
        let Some(node) = node else {
            return;
        };
        let node_id = node.id;
        let effective = if ShouldAllowOverscrollEffect(node, host.GetScrollTree(), Some(host)) {
            *amount
        } else {
            Vector2dF::default()
        };
        host.WithActiveTreeMutation(|mut tree| {
            if !tree
                .scroll_tree
                .SetElasticOverscrollById(node_id, &effective)
            {
                return;
            }
            let node = tree.scroll_tree.Node(node_id);
            if tree.scroll_tree.CanRealizeScrollsOnActiveTree(node) {
                let context = &mut tree.context;
                let mut transforms = TransformTreeContext {
                    owner: context.owner,
                    scroll_tree: tree.scroll_tree,
                    clip_tree: context.clip_tree,
                    state: context.state,
                    cached_data: context.cached_data,
                };
                ApplyDrawnStretchAmount(
                    self,
                    context.transform_tree,
                    &mut transforms,
                    node,
                    &effective,
                    tree.is_active_tree,
                    tree.tree_effects,
                    tree.host_effects,
                );
            } else if tree.scroll_tree.CanRealizeScrollsOnPendingTree(node) {
                tree.host_effects
                    .expect("helper host")
                    .RequestImplSideInvalidationForRasterInducingScroll(id);
            }
        });
    }
    // Source: cc/input/scroll_elasticity_helper.cc:291-297.
    pub fn ScrollOffset<C: ElasticityQueries>(&self, host: &C, id: ElementId) -> PointF {
        self.ValidateHost(host);
        if self.IsRoot(host, id) {
            return host.TotalScrollOffset(None);
        }
        host.TotalScrollOffset(Some(id))
    }
    // Source: cc/input/scroll_elasticity_helper.cc:298-304.
    pub fn MaxScrollOffset<C: ElasticityQueries>(&self, host: &C, id: ElementId) -> PointF {
        self.ValidateHost(host);
        if self.IsRoot(host, id) {
            return host.TotalMaxScrollOffset(None);
        }
        host.TotalMaxScrollOffset(Some(id))
    }
    // Source: cc/input/scroll_elasticity_helper.cc:306-322.
    pub fn ScrollBy<C: ElasticityContext>(&mut self, host: &mut C, id: ElementId, delta: &Vector2dF) {
        self.ValidateHost(host);
        let node_id = if self.IsRoot(host, id) {
            host.OuterViewportScrollNodeId()
                .or_else(|| host.InnerViewportScrollNodeId())
        } else {
            self.GetNode(host, id).map(|n| n.id)
        };
        if let Some(node_id) = node_id {
            host.ScrollByNodeId(node_id, delta);
        }
    }
    // Source: cc/input/scroll_elasticity_helper.cc:324-326.
    pub fn RequestOneBeginFrame<C: ElasticityContext>(&mut self, host: &mut C) {
        self.ValidateHost(host);
        host.SetNeedsOneBeginImplFrame();
    }
    // Source: cc/input/scroll_elasticity_helper.cc:328-330.
    // The callback reaches the InputHandler that owns this helper.
    pub fn AnimationFinished<D: crate::compositor_input_interfaces::CompositorDelegateForInput>(
        &mut self,
        input_handler: &mut crate::input_handler::InputHandler,
        host: &mut D,
        id: ElementId,
    ) {
        input_handler.ElasticOverscrollAnimationFinished(host, id);
    }
}
// Source: cc/input/scroll_elasticity_helper.h:52-53; cc/input/scroll_elasticity_helper.cc:333-336.
pub fn CreateForLayerTreeHostImpl<C: ElasticityQueries>(host: &C) -> Box<ScrollElasticityHelperImpl> {
    Box::new(ScrollElasticityHelperImpl::new(host.identity()))
}
