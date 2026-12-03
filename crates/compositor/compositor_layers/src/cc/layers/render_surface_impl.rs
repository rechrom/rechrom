pub mod services;
// Translation status: complete
// Copyright 2011 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/render_surface_impl.h:1-40,412-413;
//         cc/layers/render_surface_impl.cc:1-37,670.
use paint_artifact::cc::paint::filter_operations::FilterOperations;
use super::{
    append_quads_context::AppendQuadsContext, append_quads_data::AppendQuadsData,
    draw_mode::DrawMode, layer_impl::LayerImpl,
};
use compositor_tile::occlusion::SkMatrix;
use crate::cc::trees::draw_property_utils::draw_property::ViewTransitionToken;
use layerize_commit::geometry::PointF;
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::RectF;
use layerize_commit::geometry::Size;
use layerize_commit::geometry::SizeF;
use layerize_commit::geometry::ToEnclosedRect;
use layerize_commit::geometry::ToEnclosingRect;
use layerize_commit::geometry::ToEnclosingRectIgnoringError;
use layerize_commit::geometry::Vector2dF;
use compositor_input::input_types::ElementId;
use compositor_input::input_types::RemapElementIdToCcNamespace;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeId;
use crate::cc::layers::layer_impl::layer_tree_impl::ResourceId;
use compositor_tree::property_types::BlendMode as SkBlendMode;
use layerize_commit::property_tree_services::PropertyTreeTransform;
use layerize_commit::property_types::MaskFilterInfo;
use layerize_commit::property_types::SubtreeCaptureId;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use crate::cc::base::math_util::MathUtil;
use crate::cc::debug::debug_colors::DebugColors;
use crate::cc::debug::layer_tree_debug_state::DebugBorderType;
use crate::cc::trees::damage_tracker::DamageTracker;
use crate::cc::trees::effect_node::EffectNode;
use crate::cc::trees::effect_node::RenderSurfaceReason;
use crate::cc::trees::occlusion::Occlusion;
use crate::cc::trees::property_ids::kInvalidPropertyNodeId;
use crate::cc::trees::property_ids::kRootPropertyNodeId;
use crate::cc::trees::property_tree::EffectTreeSurfaceQueries;
use crate::runtime::frame::QuadMaterial;
use crate::runtime::frame::RenderPassId;
use crate::runtime::frame::SharedQuadStateSetAll;
use crate::runtime::surface::RenderPassContext;
use crate::runtime::types::SurfaceId;
// The concrete cc value types render_surface_impl.h names: gfx::Transform,
// cc::FilterOperations, SkPath, viz::CompositorRenderPass and cc::PropertyTrees.
pub type Transform = layerize_commit::transform::Transform<layerize_commit::skia_region::SkRegion>;
pub type Path = layerize_commit::skia_region::SkPath;
pub type RenderPass = crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>;
pub type PropertyTrees = crate::cc::layers::layer_impl::layer_tree_impl::PropertyTreesFor;
pub use compositor_draw::render_surface_policy::RenderSurfacePropertyChangedFlags;
use std::{cell::Cell, collections::BTreeSet};
// Source: cc/layers/render_surface_impl.h:337-372; cc/layers/render_surface_impl.cc:75,77.
struct DrawProperties<T> {
    draw_opacity: f32,
    draw_transform: T,
    pixel_alignment_offset: Vector2dF,
    screen_space_transform: T,
    content_rect: Rect,
    clip_rect: Rect,
    is_clipped: bool,
    mask_filter_info: MaskFilterInfo,
    is_fast_rounded_corner: bool,
}
impl<T: Default> Default for DrawProperties<T> {
    fn default() -> Self {
        Self {
            draw_opacity: 1.,
            draw_transform: T::default(),
            pixel_alignment_offset: Default::default(),
            screen_space_transform: T::default(),
            content_rect: Default::default(),
            clip_rect: Default::default(),
            is_clipped: false,
            mask_filter_info: Default::default(),
            is_fast_rounded_corner: false,
        }
    }
}
// Source: cc/layers/render_surface_impl.h:55-410. Native resident surface owner.
// Native raw tree pointer is an identity only; every access borrows the actual
// tree/context for the duration of the source operation.
pub struct RenderSurfaceImpl {
    layer_tree_impl_: Option<LayerTreeId>,
    id_: ElementId,
    effect_tree_index_: i32,
    stable_id_for_shared_quad_state_: i32,
    draw_properties_: DrawProperties<Transform>,
    accumulated_content_rect_: Rect,
    num_contributors_: i32,
    common_ancestor_clip_id_: i32,
    surface_property_changed_: bool,
    ancestor_property_changed_: bool,
    contributes_to_drawn_surface_: bool,
    is_render_surface_list_member_: bool,
    // DamageTracker walks an immutable view of the resident tree while this
    // one source scalar is updated through contributing-surface aliases. Cell
    // preserves that live owner field without a copied surface/tree snapshot.
    intersects_damage_under_: Cell<bool>,
    occlusion_in_content_space_: Occlusion<Transform>,
    nearest_occlusion_immune_ancestor_: Option<i32>,
    damage_tracker_: Box<DamageTracker>,
    deferred_contributing_layers_: Vec<i32>,
    view_transition_capture_content_rect_: Rect,
    has_view_transition_capture_contributions_: bool,
}
impl RenderSurfaceImpl {
    // Source: cc/layers/render_surface_impl.h:57; cc/layers/render_surface_impl.cc:39-49.
    pub fn new(
        tree: Option<LayerTreeId>,
        id: ElementId,
        c: &RenderPassContext<'_, '_>,
    ) -> Self {
        Self::new_with_stable_id_sequence_value(tree, id, c.NextStableIdSequenceValue())
    }
    // Same source constructor body; native creation only needs the external
    // stable-id sequence value, not a borrowed tree/context owner.
    pub fn new_with_stable_id_sequence_value(
        tree: Option<LayerTreeId>,
        id: ElementId,
        sequence: i32,
    ) -> Self {
        let stable = LayerImpl::GetNextStableIdForSharedQuadStateFromSequence(sequence);
        debug_assert!(id.IsValid());
        debug_assert_ne!(stable, 0);
        Self {
            layer_tree_impl_: tree,
            id_: id,
            effect_tree_index_: kInvalidPropertyNodeId,
            stable_id_for_shared_quad_state_: stable,
            draw_properties_: Default::default(),
            accumulated_content_rect_: Default::default(),
            num_contributors_: 0,
            common_ancestor_clip_id_: kInvalidPropertyNodeId,
            surface_property_changed_: false,
            ancestor_property_changed_: false,
            contributes_to_drawn_surface_: false,
            is_render_surface_list_member_: false,
            intersects_damage_under_: Cell::new(true),
            occlusion_in_content_space_: Default::default(),
            nearest_occlusion_immune_ancestor_: None,
            damage_tracker_: DamageTracker::Create(),
            deferred_contributing_layers_: Vec::new(),
            view_transition_capture_content_rect_: Default::default(),
            has_view_transition_capture_contributions_: false,
        }
    }
    pub fn tree_id(&self) -> Option<LayerTreeId> {
        self.layer_tree_impl_
    }
    // Source: cc/layers/render_surface_impl.h:65-66; cc/layers/render_surface_impl.cc:53-73.
    // Both const/mutable raw surface pointers are the same canonical effect-tree
    // identity. The caller resolves this id through the current live tree; no
    // surface is copied and the root result is this same resident owner.
    pub fn render_target(&self, c: &RenderPassContext<'_, '_>) -> Option<i32> {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.render_targetForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn render_targetForPropertyTrees(&self, p: &PropertyTrees) -> Option<i32> {
        self.render_targetForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn render_targetForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> Option<i32> {
        let node = q.EffectNode(self.EffectTreeIndex());
        if node.target_id != kRootPropertyNodeId {
            q.HasRenderSurface(node.target_id).then_some(node.target_id)
        } else {
            Some(self.EffectTreeIndex())
        }
    }
    // Source: cc/layers/render_surface_impl.h:70; cc/layers/render_surface_impl.cc:79-105.
    pub fn DrawableContentRect(&self, c: &RenderPassContext<'_, '_>) -> RectF {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.DrawableContentRectForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn DrawableContentRectForPropertyTrees(&self, p: &PropertyTrees) -> RectF {
        self.DrawableContentRectForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn DrawableContentRectForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> RectF {
        if self.content_rect().IsEmpty() {
            return RectF::default();
        }
        let mut rect = self.content_rect();
        let filters = self.FiltersForQueries(q);
        if !filters.IsEmpty() {
            rect = crate::runtime::skia::FilterOperationsMapRect(
                filters,
                rect,
                &SkMatrix {
                    values: self.SurfaceScaleForQueries(q).FlattenedSkMatrix(),
                },
            );
        }
        let mut drawable = MathUtil::MapClippedRect(self.draw_transform(), RectF::from(rect));
        if self.is_clipped() {
            drawable.Intersect(RectF::from(self.clip_rect()));
        }
        if drawable.x().is_nan()
            || drawable.y().is_nan()
            || drawable.right().is_nan()
            || drawable.bottom().is_nan()
        {
            return RectF::default();
        }
        drawable
    }
    // Source: cc/layers/render_surface_impl.h:89; cc/layers/render_surface_impl.cc:107-109.
    pub fn BlendMode(&self, c: &RenderPassContext<'_, '_>) -> SkBlendMode {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.BlendModeForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn BlendModeForPropertyTrees(&self, p: &PropertyTrees) -> SkBlendMode {
        self.OwningEffectNodeForPropertyTrees(p).unwrap().blend_mode
    }
    // Source: cc/layers/render_surface_impl.h:98; cc/layers/render_surface_impl.cc:111-113.
    pub fn GetDebugBorderColor(&self) -> Color4f {
        DebugColors::SurfaceBorderColor()
    }
    // Source: cc/layers/render_surface_impl.h:99; cc/layers/render_surface_impl.cc:115-118.
    pub fn GetDebugBorderWidth(&self, c: &RenderPassContext<'_, '_>) -> f32 {
        DebugColors::SurfaceBorderWidth(if self.layer_tree_impl_.is_some() {
            c.device_scale_factor()
        } else {
            1.
        }) as f32
    }
    // Source: cc/layers/render_surface_impl.h:230; cc/layers/render_surface_impl.cc:120-125.
    pub fn BackdropMaskLayer(&self, c: &RenderPassContext<'_, '_>) -> Option<i32> {
        let id = self.OwningEffectNode(c).unwrap().backdrop_mask_element_id;
        if !id.IsValid() {
            return None;
        }
        c.LayerByElementId(id)
    }
    // Source: cc/layers/render_surface_impl.h:225; cc/layers/render_surface_impl.cc:127-129.
    pub fn HasMaskingContributingSurface(
        &self,
        c: &RenderPassContext<'_, '_>,
    ) -> bool {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.HasMaskingContributingSurfaceForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn HasMaskingContributingSurfaceForPropertyTrees(&self, p: &PropertyTrees) -> bool {
        self.OwningEffectNodeForPropertyTrees(p)
            .unwrap()
            .has_masking_child
    }
    // Source: cc/layers/render_surface_impl.h:227; cc/layers/render_surface_impl.cc:131-133.
    pub fn Filters<'a>(&self, c: &'a RenderPassContext<'_, '_>) -> &'a FilterOperations {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.FiltersForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn FiltersForPropertyTrees<'a>(&self, p: &'a PropertyTrees) -> &'a FilterOperations {
        self.FiltersForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn FiltersForQueries<'a>(
        &self,
        q: &SurfaceQueries<'a>,
    ) -> &'a FilterOperations {
        &self.OwningEffectNodeForQueries(q).unwrap().filters
    }
    // Source: cc/layers/render_surface_impl.h:231; cc/layers/render_surface_impl.cc:135-140.
    pub fn SurfaceScale(&self, c: &RenderPassContext<'_, '_>) -> Transform {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.SurfaceScaleForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn SurfaceScaleForPropertyTrees(&self, p: &PropertyTrees) -> Transform {
        self.SurfaceScaleForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn SurfaceScaleForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> Transform {
        let mut transform = Transform::default();
        let scale = self
            .OwningEffectNodeForQueries(q)
            .unwrap()
            .surface_contents_scale;
        transform.Scale(scale.x(), scale.y());
        transform
    }
    // Source: cc/layers/render_surface_impl.h:228; cc/layers/render_surface_impl.cc:142-144.
    pub fn BackdropFilters<'a>(
        &self,
        c: &'a RenderPassContext<'_, '_>,
    ) -> &'a FilterOperations {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.BackdropFiltersForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn BackdropFiltersForPropertyTrees<'a>(
        &self,
        p: &'a PropertyTrees,
    ) -> &'a FilterOperations {
        &self
            .OwningEffectNodeForPropertyTrees(p)
            .unwrap()
            .backdrop_filters
    }
    // Source: cc/layers/render_surface_impl.h:229; cc/layers/render_surface_impl.cc:146-148.
    pub fn BackdropFilterBounds(
        &self,
        c: &RenderPassContext<'_, '_>,
    ) -> Option<Path> {
        self.OwningEffectNode(c)
            .unwrap()
            .backdrop_filter_bounds
            .clone()
    }
    // Source: cc/layers/render_surface_impl.h:233; cc/layers/render_surface_impl.cc:150-152.
    pub fn TrilinearFiltering(&self, c: &RenderPassContext<'_, '_>) -> bool {
        self.OwningEffectNode(c).unwrap().trilinear_filtering
    }
    // Source: cc/layers/render_surface_impl.h:235; cc/layers/render_surface_impl.cc:154-156.
    pub fn HasCopyRequest(&self, c: &RenderPassContext<'_, '_>) -> bool {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.HasCopyRequestForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn HasCopyRequestForPropertyTrees(&self, p: &PropertyTrees) -> bool {
        self.HasCopyRequestForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn HasCopyRequestForQueries(&self, q: &SurfaceQueries<'_>) -> bool {
        self.OwningEffectNodeForQueries(q).unwrap().has_copy_request
    }
    // Source: cc/layers/render_surface_impl.h:240; cc/layers/render_surface_impl.cc:158-160.
    pub fn SubtreeCaptureId(&self, c: &RenderPassContext<'_, '_>) -> SubtreeCaptureId {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.SubtreeCaptureIdForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn SubtreeCaptureIdForPropertyTrees(&self, p: &PropertyTrees) -> SubtreeCaptureId {
        self.SubtreeCaptureIdForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn SubtreeCaptureIdForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> SubtreeCaptureId {
        self.OwningEffectNodeForQueries(q)
            .unwrap()
            .subtree_capture_id
    }
    // Source: cc/layers/render_surface_impl.h:244; cc/layers/render_surface_impl.cc:162-164.
    pub fn SubtreeSize(&self, c: &RenderPassContext<'_, '_>) -> Size {
        self.OwningEffectNode(c).unwrap().subtree_size
    }
    // Source: cc/layers/render_surface_impl.h:246; cc/layers/render_surface_impl.cc:166-168.
    pub fn ShouldCacheRenderSurface(&self, c: &RenderPassContext<'_, '_>) -> bool {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.ShouldCacheRenderSurfaceForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn ShouldCacheRenderSurfaceForPropertyTrees(&self, p: &PropertyTrees) -> bool {
        self.ShouldCacheRenderSurfaceForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn ShouldCacheRenderSurfaceForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> bool {
        self.OwningEffectNodeForQueries(q)
            .unwrap()
            .cache_render_surface
    }
    // Source: cc/layers/render_surface_impl.h:251; cc/layers/render_surface_impl.cc:170-173.
    pub fn CopyOfOutputRequired(&self, c: &RenderPassContext<'_, '_>) -> bool {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.CopyOfOutputRequiredForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn CopyOfOutputRequiredForPropertyTrees(&self, p: &PropertyTrees) -> bool {
        self.CopyOfOutputRequiredForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn CopyOfOutputRequiredForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> bool {
        self.HasCopyRequestForQueries(q)
            || self.ShouldCacheRenderSurfaceForQueries(q)
            || self.SubtreeCaptureIdForQueries(q).is_valid()
            || self.IsViewTransitionElementForQueries(q)
    }
    // Source: cc/layers/render_surface_impl.h:290; cc/layers/render_surface_impl.cc:175-177.
    pub fn IsViewTransitionElement(&self, c: &RenderPassContext<'_, '_>) -> bool {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.IsViewTransitionElementForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn IsViewTransitionElementForPropertyTrees(&self, p: &PropertyTrees) -> bool {
        self.IsViewTransitionElementForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn IsViewTransitionElementForQueries(
        &self,
        q: &SurfaceQueries<'_>,
    ) -> bool {
        self.ViewTransitionElementResourceIdForQueries(q).IsValid()
    }
    // Source: cc/layers/render_surface_impl.h:293; cc/layers/render_surface_impl.cc:180-185.
    pub fn IsUnbounded(&self, c: &RenderPassContext<'_, '_>) -> bool {
        self.IsUnboundedForPropertyTrees(c.property_trees(), c.settings().enable_unbounded_element)
    }
    pub fn IsUnboundedForPropertyTrees(&self, p: &PropertyTrees, enabled: bool) -> bool {
        self.IsUnboundedForQueries(&SurfaceQueries::Trees(p), enabled)
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn IsUnboundedForQueries(
        &self,
        q: &SurfaceQueries<'_>,
        enabled: bool,
    ) -> bool {
        enabled
            && self.OwningEffectNodeForQueries(q).is_some_and(|node| {
                node.render_surface_reason == RenderSurfaceReason::kUnboundedElement
            })
    }
    // Source: cc/layers/render_surface_impl.h:298-299; cc/layers/render_surface_impl.cc:187-190.
    pub fn ViewTransitionElementResourceId<'a>(
        &self,
        c: &'a RenderPassContext<'_, '_>,
    ) -> &'a ViewTransitionElementResourceId {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.ViewTransitionElementResourceIdForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn ViewTransitionElementResourceIdForPropertyTrees<'a>(
        &self,
        p: &'a PropertyTrees,
    ) -> &'a ViewTransitionElementResourceId {
        self.ViewTransitionElementResourceIdForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn ViewTransitionElementResourceIdForQueries<'a>(
        &self,
        q: &SurfaceQueries<'a>,
    ) -> &'a ViewTransitionElementResourceId {
        &self
            .OwningEffectNodeForQueries(q)
            .unwrap()
            .view_transition_element_resource_id
    }
    // Source: cc/layers/render_surface_impl.h:280; cc/layers/render_surface_impl.cc:192-194.
    pub fn TransformTreeIndex(&self, c: &RenderPassContext<'_, '_>) -> i32 {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.TransformTreeIndexForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn TransformTreeIndexForPropertyTrees(&self, p: &PropertyTrees) -> i32 {
        self.OwningEffectNodeForPropertyTrees(p)
            .unwrap()
            .transform_id
    }
    // Source: cc/layers/render_surface_impl.h:281; cc/layers/render_surface_impl.cc:196-198.
    pub fn ClipTreeIndex(&self, c: &RenderPassContext<'_, '_>) -> i32 {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.ClipTreeIndexForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn ClipTreeIndexForPropertyTrees(&self, p: &PropertyTrees) -> i32 {
        self.OwningEffectNodeForPropertyTrees(p).unwrap().clip_id
    }
    // Source: cc/layers/render_surface_impl.h:284; cc/layers/render_surface_impl.cc:200-202.
    pub fn EffectTreeIndex(&self) -> i32 {
        self.effect_tree_index_
    }
    // Source: cc/layers/render_surface_impl.h:286; cc/layers/render_surface_impl.cc:204-210.
    pub fn OwningEffectNode<'a>(
        &self,
        c: &'a RenderPassContext<'_, '_>,
    ) -> Option<&'a EffectNode<FilterOperations, Path>> {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.OwningEffectNodeForPropertyTrees(c.property_trees())
    }
    pub fn OwningEffectNodeForPropertyTrees<'a>(
        &self,
        p: &'a PropertyTrees,
    ) -> Option<&'a EffectNode<FilterOperations, Path>> {
        self.OwningEffectNodeForQueries(&SurfaceQueries::Trees(p))
    }
    // Same source body, narrowed to resident effect-node/membership queries.
    pub fn OwningEffectNodeForQueries<'a>(
        &self,
        q: &SurfaceQueries<'a>,
    ) -> Option<&'a EffectNode<FilterOperations, Path>> {
        if self.EffectTreeIndex() == kInvalidPropertyNodeId {
            return None;
        }
        Some(q.EffectNode(self.EffectTreeIndex()))
    }
    // Source: cc/layers/render_surface_impl.h:287; cc/layers/render_surface_impl.cc:212-215.
    pub fn OwningEffectNodeMutableForTest<'a>(
        &self,
        p: &'a mut PropertyTrees,
    ) -> &'a mut EffectNode<FilterOperations, Path> {
        p.effect_tree_mutable()
            .MutableNode(self.EffectTreeIndex())
    }
    // Source: cc/layers/render_surface_impl.h:125; cc/layers/render_surface_impl.cc:217-223.
    pub fn SetClipRect(&mut self, rect: Rect) {
        if rect == self.draw_properties_.clip_rect {
            return;
        }
        self.surface_property_changed_ = true;
        self.draw_properties_.clip_rect = rect;
    }
    // Source: cc/layers/render_surface_impl.h:311; cc/layers/render_surface_impl.cc:225-231.
    fn SetContentRect(&mut self, rect: Rect) {
        if rect == self.draw_properties_.content_rect {
            return;
        }
        self.surface_property_changed_ = true;
        self.draw_properties_.content_rect = rect;
    }
    // Source: cc/layers/render_surface_impl.h:173; cc/layers/render_surface_impl.cc:233-235.
    pub fn SetContentRectForTesting(&mut self, rect: Rect) {
        self.SetContentRect(rect);
    }
    // Source: cc/layers/render_surface_impl.h:313-314; cc/layers/render_surface_impl.cc:237-246.
    fn CalculateExpandedClipForFilters(
        &self,
        target_to_surface: &Transform,
        c: &SurfaceContentContext<'_, '_>,
    ) -> Rect {
        let clip = MathUtil::ProjectEnclosingClippedRect(target_to_surface, self.clip_rect());
        let expanded = crate::runtime::skia::FilterOperationsExpandRect(
            self.FiltersForQueries(&c.queries),
            clip,
            &SkMatrix {
                values: self.SurfaceScaleForQueries(&c.queries).FlattenedSkMatrix(),
            },
        );
        MathUtil::MapEnclosingClippedRect(self.draw_transform(), expanded)
    }
    // Source: cc/layers/render_surface_impl.h:312; cc/layers/render_surface_impl.cc:248-294.
    fn CalculateClippedAccumulatedContentRect(&self, c: &SurfaceContentContext<'_, '_>) -> Rect {
        if !self.ShouldClip(c) || !self.is_clipped() {
            return self.accumulated_content_rect();
        }
        if self.accumulated_content_rect().IsEmpty() {
            return Rect::default();
        }
        let mut inverse = Transform::default();
        if !PropertyTreeTransform::GetInverse(self.draw_transform(), &mut inverse) {
            return self.accumulated_content_rect();
        }
        let target = MathUtil::MapEnclosingClippedRect(
            self.draw_transform(),
            self.accumulated_content_rect(),
        );
        if self.clip_rect().Contains(target) {
            return self.accumulated_content_rect();
        }
        let mut clipped = if self.FiltersForQueries(&c.queries).HasFilterThatMovesPixels() {
            self.CalculateExpandedClipForFilters(&inverse, c)
        } else {
            self.clip_rect()
        };
        clipped.Intersect(target);
        if clipped.IsEmpty() {
            return Rect::default();
        }
        let mut local =
            MathUtil::ProjectEnclosingClippedRectIgnoringError(&inverse, clipped, f32::EPSILON);
        local.Intersect(self.accumulated_content_rect());
        local
    }
}
impl RenderSurfaceImpl {
    // Source: cc/layers/render_surface_impl.h:171; cc/layers/render_surface_impl.cc:296-344.
    // The context lends the live effect tree split around this surface plus the
    // draw-property walk's resident layers (Rust borrow split of the source's
    // layer_tree_impl_ backpointer).
    pub fn CalculateContentRectFromAccumulatedContentRect(
        &mut self,
        max_texture_size: i32,
        c: &SurfaceContentContext<'_, '_>,
    ) {
        debug_assert_ne!(
            self.render_targetForQueries(&c.queries),
            Some(self.EffectTreeIndex())
        );
        for &layer in &self.deferred_contributing_layers_ {
            debug_assert!(c.LayerDrawsContent(layer));
            self.accumulated_content_rect_
                .Union(c.LayerVisibleDrawableContentRect(layer));
            self.view_transition_capture_content_rect_
                .Union(c.LayerVisibleDrawableContentRect(layer));
        }
        self.deferred_contributing_layers_.clear();
        let rect = self.CalculateClippedAccumulatedContentRect(c);
        #[cfg(debug_assertions)]
        if self.IsViewTransitionElementForQueries(&c.queries) {
            debug_assert!(rect.width <= max_texture_size);
            debug_assert!(rect.height <= max_texture_size);
        }
        let unclamped_width = rect.width;
        let unclamped_height = rect.height;
        let (rect, capture_rect, exceeded) =
            compositor_draw::render_surface_policy::ClampSurfaceContentRects(
                rect,
                self.view_transition_capture_content_rect_,
                max_texture_size,
            );
        if exceeded {
            c.LogMaxTextureExceeded(max_texture_size, unclamped_width, unclamped_height);
        }
        self.SetContentRect(rect);
        self.view_transition_capture_content_rect_ = capture_rect;
    }
    // Source: cc/layers/render_surface_impl.h:172; cc/layers/render_surface_impl.cc:346-353.
    pub fn SetContentRectToViewport(&mut self, c: &RenderPassContext<'_, '_>) {
        debug_assert_eq!(self.render_target(c), Some(self.EffectTreeIndex()));
        self.SetContentRectToViewportForClip(c.property_trees().clip_tree().ViewportClip());
    }
    pub fn SetContentRectToViewportForClip(&mut self, viewport_clip: RectF) {
        debug_assert!(self.deferred_contributing_layers_.is_empty());
        let viewport = ToEnclosingRect(viewport_clip);
        self.SetContentRect(viewport);
    }
    // Source: cc/layers/render_surface_impl.h:179; cc/layers/render_surface_impl.cc:355-358.
    pub fn ClearAccumulatedContentRect(&mut self) {
        self.accumulated_content_rect_ = Rect::default();
        self.view_transition_capture_content_rect_ = Rect::default();
    }
    // Source: cc/layers/render_surface_impl.h:182-185; cc/layers/render_surface_impl.cc:360-394.
    pub fn AccumulateContentRectFromContributingLayer(
        &mut self,
        layer: i32,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &SurfaceContentContext<'_, '_>,
    ) {
        debug_assert!(c.LayerDrawsContent(layer));
        debug_assert_eq!(self.EffectTreeIndex(), c.LayerRenderTarget(layer));
        let target_is_self =
            self.render_targetForQueries(&c.queries) == Some(self.EffectTreeIndex());
        let (resource_is_valid, resource_matches_token) = if target_is_self {
            (false, true)
        } else {
            let resource = c.LayerViewTransitionResourceId(layer);
            let valid = resource.IsValid();
            (valid, !valid || resource.MatchesToken(tokens))
        };
        match compositor_draw::render_surface_policy::ClassifyContributingLayer(
            target_is_self,
            resource_is_valid,
            resource_matches_token,
        ) {
            compositor_draw::render_surface_policy::ContributingLayerDisposition::Ignore => {}
            compositor_draw::render_surface_policy::ContributingLayerDisposition::Defer => {
                self.deferred_contributing_layers_.push(layer);
            }
            compositor_draw::render_surface_policy::ContributingLayerDisposition::Accumulate => {
                self.accumulated_content_rect_
                    .Union(c.LayerVisibleDrawableContentRect(layer));
                self.view_transition_capture_content_rect_
                    .Union(c.LayerVisibleDrawableContentRect(layer));
            }
        }
    }
    // Source: cc/layers/render_surface_impl.h:186-189; cc/layers/render_surface_impl.cc:396-434.
    pub fn AccumulateContentRectFromContributingRenderSurface(
        &mut self,
        surface: &Self,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &SurfaceContentContext<'_, '_>,
    ) {
        let q = &c.queries;
        debug_assert_ne!(self.EffectTreeIndex(), surface.EffectTreeIndex());
        debug_assert_eq!(
            Some(self.EffectTreeIndex()),
            surface.render_targetForQueries(q)
        );
        let target_is_self = self.render_targetForQueries(q) == Some(self.EffectTreeIndex());
        let is_view_transition = !target_is_self && surface.IsViewTransitionElementForQueries(q);
        let resource_matches_token = !is_view_transition
            || surface
                .ViewTransitionElementResourceIdForQueries(q)
                .MatchesToken(tokens);
        let disposition = compositor_draw::render_surface_policy::ClassifyContributingSurface(
            target_is_self,
            is_view_transition,
            resource_matches_token,
        );
        if disposition
            == compositor_draw::render_surface_policy::ContributingSurfaceDisposition::Ignore
        {
            return;
        }
        let drawable = surface.DrawableContentRectForQueries(q);
        self.accumulated_content_rect_
            .Union(ToEnclosingRectIgnoringError(drawable, f32::EPSILON));
        if disposition
            == compositor_draw::render_surface_policy::ContributingSurfaceDisposition::AccumulateNormalAndCapture
        {
            self.view_transition_capture_content_rect_
                .Union(ToEnclosedRect(drawable));
        }
    }
    // Source: cc/layers/render_surface_impl.h:259; cc/layers/render_surface_impl.cc:436-441.
    pub fn SurfacePropertyChanged(&self) -> bool {
        self.surface_property_changed_
    }
    // Source: cc/layers/render_surface_impl.h:260; cc/layers/render_surface_impl.cc:443-453.
    pub fn AncestorPropertyChanged(&self, c: &RenderPassContext<'_, '_>) -> bool {
        debug_assert_eq!(self.layer_tree_impl_, Some(c.tree_id()));
        self.AncestorPropertyChangedForPropertyTrees(c.property_trees())
    }
    // Rust borrow split of the source body above; reads only this resident tree.
    pub fn AncestorPropertyChangedForPropertyTrees(&self, p: &PropertyTrees) -> bool {
        self.ancestor_property_changed_
            || p.full_tree_damaged()
            || p.transform_tree()
                .Node(self.TransformTreeIndexForPropertyTrees(p))
                .transform_changed()
            || p.effect_tree().Node(self.EffectTreeIndex()).effect_changed
    }
    // Source: cc/layers/render_surface_impl.h:261; cc/layers/render_surface_impl.cc:455-457.
    pub fn NoteAncestorPropertyChanged(&mut self) {
        self.ancestor_property_changed_ = true;
    }
    // Source: cc/layers/render_surface_impl.h:262; cc/layers/render_surface_impl.cc:459-461.
    pub fn HasDamageFromeContributingContent(&self) -> bool {
        self.damage_tracker_.has_damage_from_contributing_content()
    }
    // Source: cc/layers/render_surface_impl.h:265; cc/layers/render_surface_impl.cc:463-470.
    pub fn GetDamageRect(&self) -> Rect {
        let mut damage = Rect::default();
        let valid = self.damage_tracker_.GetDamageRectIfValid(&mut damage);
        if !valid {
            return self.content_rect();
        }
        damage
    }
    // Source: cc/layers/render_surface_impl.h:255; cc/layers/render_surface_impl.cc:472-475.
    pub fn GetPropertyChangeFlags(&self) -> RenderSurfacePropertyChangedFlags {
        RenderSurfacePropertyChangedFlags::new(
            self.surface_property_changed_,
            self.ancestor_property_changed_,
        )
    }
    // Source: cc/layers/render_surface_impl.h:256; cc/layers/render_surface_impl.cc:477-481.
    pub fn ApplyPropertyChangeFlags(&mut self, flags: &RenderSurfacePropertyChangedFlags) {
        self.surface_property_changed_ = flags.self_changed();
        self.ancestor_property_changed_ = flags.ancestor_changed();
    }
    // Source: cc/layers/render_surface_impl.h:258; cc/layers/render_surface_impl.cc:483-486.
    pub fn ResetPropertyChangedFlags(&mut self) {
        self.surface_property_changed_ = false;
        self.ancestor_property_changed_ = false;
    }
    // Source: cc/layers/render_surface_impl.h:269-271; cc/layers/render_surface_impl.cc:488-507.
    pub fn CreateRenderPass(
        &self,
        tokens: &BTreeSet<ViewTransitionToken>,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        let mut pass = self.CreateRenderPassCommon(self.render_pass_id(), self.content_rect(), c);
        pass.subtree_capture_id = self.SubtreeCaptureId(c);
        pass.cache_render_pass = self.ShouldCacheRenderSurface(c);
        if !self.ViewTransitionElementResourceId(c).MatchesToken(tokens) {
            pass.view_transition_element_resource_id = *self.ViewTransitionElementResourceId(c);
        }
        pass
    }
    // Source: cc/layers/render_surface_impl.h:272-275; cc/layers/render_surface_impl.cc:509-520.
    pub fn CreateViewTransitionCaptureRenderPass(
        &self,
        _tokens: &BTreeSet<ViewTransitionToken>,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        let mut pass = self.CreateRenderPassCommon(
            self.view_transition_capture_render_pass_id(),
            self.view_transition_capture_content_rect_,
            c,
        );
        debug_assert!(
            self.IsViewTransitionElement(c) || self.has_view_transition_capture_contributions()
        );
        pass.view_transition_element_resource_id = *self.ViewTransitionElementResourceId(c);
        pass
    }
    // Source: cc/layers/render_surface_impl.h:318-320; cc/layers/render_surface_impl.cc:522-542.
    fn CreateRenderPassCommon(
        &self,
        id: RenderPassId,
        output: Rect,
        c: &mut RenderPassContext<'_, '_>,
    ) -> Box<RenderPass> {
        let mut pass = c.CreateRenderPass(self.num_contributors_);
        let mut damage = self.GetDamageRect();
        damage.Intersect(output);
        pass.SetNew(
            id,
            output,
            damage,
            &self.draw_properties_.screen_space_transform,
        );
        pass.filters = self.Filters(c).clone();
        pass.backdrop_filters = self.BackdropFilters(c).clone();
        pass.backdrop_filter_bounds = self.BackdropFilterBounds(c);
        pass.generate_mipmap = self.TrilinearFiltering(c);
        pass.subtree_size = self.SubtreeSize(c);
        let size = &mut pass.subtree_size;
        *size = Size::new(
            size.width().min(output.width),
            size.height().min(output.height),
        );
        pass.has_damage_from_contributing_content = self.HasDamageFromeContributingContent();
        pass
    }
    // Source: cc/layers/render_surface_impl.h:276-278; cc/layers/render_surface_impl.cc:544-663.
    pub fn AppendQuads(
        &self,
        context: &AppendQuadsContext,
        pass: &mut RenderPass,
        _data: &mut AppendQuadsData<SurfaceId>,
        c: &RenderPassContext<'_, '_>,
    ) {
        // Source 548-566 enumerates capture combinations; this is the original
        // exact predicate, retaining non-view-transition surface contributions.
        if self.IsViewTransitionElement(c)
            && (context.for_view_transition_capture
                || !self
                    .ViewTransitionElementResourceId(c)
                    .MatchesToken(&context.capture_view_transition_tokens))
        {
            return;
        }
        let output = if context.for_view_transition_capture
            && self.has_view_transition_capture_contributions()
        {
            self.view_transition_capture_content_rect_
        } else {
            self.content_rect()
        };
        let unoccluded = self
            .occlusion_in_content_space()
            .GetUnoccludedContentRect(output);
        if unoccluded.IsEmpty() && !self.Filters(c).HasReferenceFilter() {
            return;
        }
        let sorting = c
            .property_trees()
            .transform_tree()
            .Node(self.TransformTreeIndex(c))
            .sorting_context_id;
        let contents_opaque = false;
        let state = pass.AppendSharedQuadState();
        let clip = if self.draw_properties_.is_clipped {
            Some(self.draw_properties_.clip_rect)
        } else {
            None
        };
        SharedQuadStateSetAll(
            pass.SharedQuadStateMutable(state),
            self.draw_transform(),
            output,
            output,
            self.mask_filter_info(),
            clip,
            contents_opaque,
            self.draw_properties_.draw_opacity,
            self.BlendMode(c),
            sorting,
            self.stable_id_for_shared_quad_state_ as u32,
            self.is_fast_rounded_corner(),
        );
        if c.debug_state()
            .show_debug_borders
            .test(DebugBorderType::RENDERPASS as usize)
        {
            // Source: cc/layers/render_surface_impl.cc:597-603 (DebugBorderDrawQuad::SetNew).
            let color = self.GetDebugBorderColor();
            let width = self.GetDebugBorderWidth(c) as i32;
            let quad = pass.AppendMaterial(QuadMaterial::DebugBorder { color, width });
            pass.SetQuad(
                quad,
                state,
                output,
                unoccluded,
                color.alpha < 1.,
                QuadMaterial::DebugBorder { color, width },
            );
        }
        let mask = self.BackdropMaskLayer(c);
        let mut resource = ResourceId::default();
        let mut texture = Size::default();
        let mut uv_rect = RectF::default();
        let scale = self.OwningEffectNode(c).unwrap().surface_contents_scale;
        if context.draw_mode != DrawMode::DRAW_MODE_RESOURCELESS_SOFTWARE
            && mask
                .is_some_and(|layer| c.LayerDrawsContent(layer) && !c.LayerBounds(layer).IsEmpty())
        {
            let layer = mask.unwrap();
            debug_assert_ne!(
                self.BlendMode(c),
                SkBlendMode::kDstIn,
                "kDstIn blend mode with mask layer is unsupported."
            );
            c.TraceMaskLayerGpuMemoryUsage(c.LayerGpuMemoryUsageInBytes(layer));
            let mut uv_size = SizeF::default();
            c.LayerGetContentsResourceId(layer, &mut resource, &mut texture, &mut uv_size);
            let bounds = c.LayerBounds(layer);
            let unclipped = SizeF::new(
                bounds.width() as f32 * scale.x(),
                bounds.height() as f32 * scale.y(),
            );
            let offset = c.LayerOffsetToTransformParent(layer);
            let offset = Vector2dF::new(offset.x() * scale.x(), offset.y() * scale.y());
            // Native gfx::ScaleRect(RectF(output)-offset, uv/unclipped) external
            // value arithmetic; the decisions remain above in canonical cc.
            let x = uv_size.width() / unclipped.width();
            let y = uv_size.height() / unclipped.height();
            uv_rect = RectF::new(
                (output.x as f32 - offset.x()) * x,
                (output.y as f32 - offset.y()) * y,
                output.width as f32 * x,
                output.height as f32 * y,
            );
        }
        // Source: cc/layers/render_surface_impl.cc:640-662
        // (CreateAndAppendDrawQuad<CompositorRenderPassDrawQuad>, SetAll).
        let quad = pass.AppendMaterial(QuadMaterial::CompositorRenderPass {
            render_pass_id: RenderPassId::default(),
            mask_resource_id: ResourceId::default(),
            mask_uv_rect: RectF::default(),
            mask_texture_size: Size::default(),
            filters_scale: Vector2dF::new(1., 1.),
            filters_origin: PointF::default(),
            force_anti_aliasing_off: false,
            backdrop_filter_quality: 1.,
            intersects_damage_under: true,
        });
        let id = if context.for_view_transition_capture
            && self.has_view_transition_capture_contributions()
        {
            self.view_transition_capture_render_pass_id()
        } else {
            self.render_pass_id()
        };
        pass.SetQuad(
            quad,
            state,
            output,
            unoccluded,
            true,
            QuadMaterial::CompositorRenderPass {
                render_pass_id: id,
                mask_resource_id: resource,
                mask_uv_rect: uv_rect,
                mask_texture_size: texture,
                filters_scale: scale,
                filters_origin: PointF::default(),
                force_anti_aliasing_off: !c.settings().enable_edge_anti_aliasing,
                backdrop_filter_quality: self.OwningEffectNode(c).unwrap().backdrop_filter_quality,
                intersects_damage_under: self.intersects_damage_under_.get(),
            },
        );
    }
    // Source: cc/layers/render_surface_impl.h:324; cc/layers/render_surface_impl.cc:665-668.
    fn ShouldClip(&self, c: &SurfaceContentContext<'_, '_>) -> bool {
        let q = &c.queries;
        !self.HasCopyRequestForQueries(q)
            && !self.ShouldCacheRenderSurfaceForQueries(q)
            && !self.IsViewTransitionElementForQueries(q)
            && !self.IsUnboundedForQueries(q, c.enable_unbounded_element())
    }
}
// Source: cc/layers/render_surface_impl.h:59; cc/layers/render_surface_impl.cc:51.
// Default destructor owns no external callback. Its resident unique DamageTracker
// and deferred native identity vector are destroyed with this unique owner.
// Source: cc/layers/render_surface_impl.h:315-317. TileMaskLayer is a declaration
// with no definition/call in this Chromium stem; no implementation is invented.

impl RenderSurfaceImpl {
    // Source: cc/layers/render_surface_impl.h:72-74.
    pub fn SetDrawOpacity(&mut self, opacity: f32) {
        self.draw_properties_.draw_opacity = opacity;
    }
    // Source: cc/layers/render_surface_impl.h:75.
    pub fn draw_opacity(&self) -> f32 {
        self.draw_properties_.draw_opacity
    }
    // Source: cc/layers/render_surface_impl.h:77-81.
    pub fn SetMaskFilterInfo(&mut self, mask: &MaskFilterInfo, fast: bool) {
        self.draw_properties_.mask_filter_info = mask.clone();
        self.draw_properties_.is_fast_rounded_corner = fast;
    }
    // Source: cc/layers/render_surface_impl.h:82-84.
    pub fn mask_filter_info(&self) -> &MaskFilterInfo {
        &self.draw_properties_.mask_filter_info
    }
    // Source: cc/layers/render_surface_impl.h:85-87.
    pub fn is_fast_rounded_corner(&self) -> bool {
        self.draw_properties_.is_fast_rounded_corner
    }
    // Source: cc/layers/render_surface_impl.h:91-93.
    pub fn SetNearestOcclusionImmuneAncestor(&mut self, surface: Option<i32>) {
        self.nearest_occlusion_immune_ancestor_ = surface;
    }
    // Source: cc/layers/render_surface_impl.h:94-96.
    pub fn nearest_occlusion_immune_ancestor(&self) -> Option<i32> {
        self.nearest_occlusion_immune_ancestor_
    }
    // Source: cc/layers/render_surface_impl.h:101-105.
    pub fn SetDrawTransform(&mut self, transform: &Transform, offset: Vector2dF) {
        self.draw_properties_.draw_transform = transform.clone();
        self.draw_properties_.pixel_alignment_offset = offset;
    }
    // Source: cc/layers/render_surface_impl.h:106-108.
    pub fn draw_transform(&self) -> &Transform {
        &self.draw_properties_.draw_transform
    }
    // Source: cc/layers/render_surface_impl.h:109-111.
    pub fn pixel_alignment_offset(&self) -> &Vector2dF {
        &self.draw_properties_.pixel_alignment_offset
    }
    // Source: cc/layers/render_surface_impl.h:113-115.
    pub fn SetScreenSpaceTransform(&mut self, transform: &Transform) {
        self.draw_properties_.screen_space_transform = transform.clone();
    }
    // Source: cc/layers/render_surface_impl.h:116-118.
    pub fn screen_space_transform(&self) -> &Transform {
        &self.draw_properties_.screen_space_transform
    }
    // Source: cc/layers/render_surface_impl.h:120-122.
    pub fn SetIsClipped(&mut self, clipped: bool) {
        self.draw_properties_.is_clipped = clipped;
    }
    // Source: cc/layers/render_surface_impl.h:123.
    pub fn is_clipped(&self) -> bool {
        self.draw_properties_.is_clipped
    }
    // Source: cc/layers/render_surface_impl.h:126.
    pub fn clip_rect(&self) -> Rect {
        self.draw_properties_.clip_rect
    }
    // Source: cc/layers/render_surface_impl.h:132-134.
    pub fn contributes_to_drawn_surface(&self) -> bool {
        self.contributes_to_drawn_surface_
    }
    // Source: cc/layers/render_surface_impl.h:135-137.
    pub fn set_contributes_to_drawn_surface(&mut self, flag: bool) {
        self.contributes_to_drawn_surface_ = flag;
    }
    // Source: cc/layers/render_surface_impl.h:145-149.
    pub fn set_common_ancestor_clip_id(
        &mut self,
        id: i32,
        c: &RenderPassContext<'_, '_>,
    ) {
        self.SetCommonAncestorClipIdForClip(id, self.ClipTreeIndex(c));
    }
    pub fn SetCommonAncestorClipIdForClip(&mut self, id: i32, own_clip_id: i32) {
        debug_assert_ne!(id, own_clip_id);
        debug_assert!(id < own_clip_id || id == kInvalidPropertyNodeId);
        self.common_ancestor_clip_id_ = id;
    }
    // Source: cc/layers/render_surface_impl.h:150-154.
    pub fn common_ancestor_clip_id(&self, c: &RenderPassContext<'_, '_>) -> i32 {
        self.CommonAncestorClipIdForPropertyTrees(c.property_trees())
    }
    pub fn CommonAncestorClipIdForPropertyTrees(&self, p: &PropertyTrees) -> i32 {
        if self.common_ancestor_clip_id_ == kInvalidPropertyNodeId {
            self.ClipTreeIndexForPropertyTrees(p)
        } else {
            self.common_ancestor_clip_id_
        }
    }
    // Source: cc/layers/render_surface_impl.h:155-157.
    pub fn has_contributing_layer_that_escapes_clip(&self) -> bool {
        self.common_ancestor_clip_id_ != kInvalidPropertyNodeId
    }
    // Source: cc/layers/render_surface_impl.h:159-161.
    pub fn set_is_render_surface_list_member(&mut self, flag: bool) {
        self.is_render_surface_list_member_ = flag;
    }
    // Source: cc/layers/render_surface_impl.h:162-164.
    pub fn is_render_surface_list_member(&self) -> bool {
        self.is_render_surface_list_member_
    }
    // Source: cc/layers/render_surface_impl.h:166-168.
    pub fn set_intersects_damage_under(&self, flag: bool) {
        self.intersects_damage_under_.set(flag);
    }
    // Source: cc/layers/render_surface_impl.h:169.
    pub fn intersects_damage_under(&self) -> bool {
        self.intersects_damage_under_.get()
    }
    // Source: cc/layers/render_surface_impl.h:174.
    pub fn content_rect(&self) -> Rect {
        self.draw_properties_.content_rect
    }
    // Source: cc/layers/render_surface_impl.h:175-177.
    pub fn view_transition_capture_content_rect(&self) -> Rect {
        self.view_transition_capture_content_rect_
    }
    // Source: cc/layers/render_surface_impl.h:191-193.
    pub fn accumulated_content_rect(&self) -> Rect {
        self.accumulated_content_rect_
    }
    // Source: cc/layers/render_surface_impl.h:195.
    pub fn increment_num_contributors(&mut self) {
        self.num_contributors_ += 1;
    }
    // Source: cc/layers/render_surface_impl.h:196-199.
    pub fn decrement_num_contributors(&mut self) {
        self.num_contributors_ -= 1;
        debug_assert!(self.num_contributors_ >= 0);
    }
    // Source: cc/layers/render_surface_impl.h:200.
    pub fn reset_num_contributors(&mut self) {
        self.num_contributors_ = 0;
    }
    // Source: cc/layers/render_surface_impl.h:201.
    pub fn num_contributors(&self) -> i32 {
        self.num_contributors_
    }
    // Source: cc/layers/render_surface_impl.h:203-205.
    pub fn occlusion_in_content_space(&self) -> &Occlusion<Transform> {
        &self.occlusion_in_content_space_
    }
    // Source: cc/layers/render_surface_impl.h:206-208.
    pub fn set_occlusion_in_content_space(&mut self, occlusion: &Occlusion<Transform>) {
        self.occlusion_in_content_space_ = occlusion.clone();
    }
    // Source: cc/layers/render_surface_impl.h:210.
    pub fn id(&self) -> ElementId {
        self.id_
    }
    // Source: cc/layers/render_surface_impl.h:211-213.
    pub fn render_pass_id(&self) -> RenderPassId {
        self.id().GetInternalValue().into()
    }
    // Source: cc/layers/render_surface_impl.h:220-223.
    pub fn view_transition_capture_render_pass_id(&self) -> RenderPassId {
        RemapElementIdToCcNamespace(self.id())
            .GetInternalValue()
            .into()
    }
    // Source: cc/layers/render_surface_impl.h:264.
    pub fn damage_tracker(&self) -> &DamageTracker {
        &self.damage_tracker_
    }
    // Source: cc/layers/render_surface_impl.h:283.
    pub fn set_effect_tree_index(&mut self, index: i32) {
        self.effect_tree_index_ = index;
    }
    // Source: cc/layers/render_surface_impl.h:303-305.
    pub fn has_view_transition_capture_contributions(&self) -> bool {
        self.has_view_transition_capture_contributions_
    }
    // Source: cc/layers/render_surface_impl.h:306-308.
    pub fn set_has_view_transition_capture_contributions(&mut self, flag: bool) {
        self.has_view_transition_capture_contributions_ = flag;
    }
}

// Pure resident PropertyTree surface-value interface. Tree-dependent methods
// remain explicitly call-scoped above, never a saved host/tree backpointer.
impl layerize_commit::property_tree_services::PropertyTreeRenderSurface for RenderSurfaceImpl {
    fn id(&self) -> ElementId {
        self.id()
    }
    fn set_effect_tree_index(&mut self, id: i32) {
        self.set_effect_tree_index(id);
    }
    fn GetPropertyChangeFlags(&self) -> RenderSurfacePropertyChangedFlags {
        self.GetPropertyChangeFlags()
    }
    fn ApplyPropertyChangeFlags(&mut self, flags: RenderSurfacePropertyChangedFlags) {
        self.ApplyPropertyChangeFlags(&flags);
    }
    fn ResetPropertyChangedFlags(&mut self) {
        self.ResetPropertyChangedFlags();
    }
}
impl crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeSurfaceTransform for RenderSurfaceImpl {
    type Transform = Transform;
}

/// The resident effect nodes and surface membership the source reads through
/// `layer_tree_impl_->property_trees()->effect_tree()`: either the whole live
/// PropertyTrees, or the same EffectTree split around the surface(s) a
/// content-rect step borrows uniquely (Rust borrow split; no copy).
#[derive(Clone, Copy)]
pub enum SurfaceQueries<'a> {
    Trees(&'a PropertyTrees),
    Split(&'a EffectTreeSurfaceQueries<'a, FilterOperations, Path, RenderSurfaceImpl>),
}
impl<'a> SurfaceQueries<'a> {
    // Source: cc/trees/property_tree.h EffectTree::Node.
    pub fn EffectNode(&self, id: i32) -> &'a EffectNode<FilterOperations, Path> {
        match *self {
            Self::Trees(p) => p.effect_tree().Node(id),
            Self::Split(q) => q.Node(id),
        }
    }
    // Source: cc/trees/property_tree.h EffectTree::GetRenderSurface(id) != nullptr.
    pub fn HasRenderSurface(&self, id: i32) -> bool {
        match *self {
            Self::Trees(p) => p.effect_tree().GetRenderSurface(id).is_some(),
            Self::Split(q) => q.HasRenderSurface(id),
        }
    }
}

/// Live input of the content-rect steps (render_surface_impl.cc:296-434): the
/// split effect tree plus the draw-property walk's resident layers, settings
/// and logger. It resolves the actual layers; no layer state is copied.
pub struct SurfaceContentContext<'a, 'd> {
    pub queries: SurfaceQueries<'a>,
    pub draw: &'a (dyn SurfaceContentDraw + 'd),
}
/// The draw-property walk's reads of the contributing layers while a surface's
/// content rect accumulates (cc/layers/render_surface_impl.cc:296-434 reads
/// them through layer_tree_impl()).
// Kept: RenderSurfaceImpl::layer_tree_impl() upward call (implemented by the
// draw-property walk's DrawContext in compositor_trees).
pub trait SurfaceContentDraw {
    fn LayerDrawsContent(&self, layer: i32) -> bool;
    fn LayerRenderTarget(&self, layer: i32, queries: &SurfaceQueries<'_>) -> i32;
    fn LayerVisibleDrawableContentRect(&self, layer: i32) -> Rect;
    fn LayerViewTransitionResourceId(&self, layer: i32) -> ViewTransitionElementResourceId;
    fn enable_unbounded_element(&self) -> bool;
    fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32);
}
impl SurfaceContentContext<'_, '_> {
    fn LayerDrawsContent(&self, layer: i32) -> bool {
        self.draw.LayerDrawsContent(layer)
    }
    fn LayerRenderTarget(&self, layer: i32) -> i32 {
        self.draw.LayerRenderTarget(layer, &self.queries)
    }
    fn LayerVisibleDrawableContentRect(&self, layer: i32) -> Rect {
        self.draw.LayerVisibleDrawableContentRect(layer)
    }
    fn LayerViewTransitionResourceId(&self, layer: i32) -> ViewTransitionElementResourceId {
        self.draw.LayerViewTransitionResourceId(layer)
    }
    fn enable_unbounded_element(&self) -> bool {
        self.draw.enable_unbounded_element()
    }
    fn LogMaxTextureExceeded(&self, maximum: i32, width: i32, height: i32) {
        self.draw.LogMaxTextureExceeded(maximum, width, height);
    }
}
