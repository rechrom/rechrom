#[allow(unused_imports)]
use crate::traits::*;
// Translation status: partial (resident range/quad path complete; submission
// visibility callback and debug rainbow border require their host services).
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/layers/surface_layer_impl.h:1-20,26-83,94-106;
//         cc/layers/surface_layer_impl.cc:64-164,193-262.
use super::{
    append_quads_context::AppendQuadsContext,
    append_quads_data::AppendQuadsData,
    layer_impl::{LayerImpl, LayerImplVirtual},
};
use layerize_commit::geometry::Rect;
use layerize_commit::geometry::ScaleToEnclosingRect;
use crate::cc::layers::layer_impl::context::LayerImplContext;
use crate::cc::layers::layer_impl::context::LayerType;
use crate::cc::layers::layer_impl::layer_tree_impl::Color4f;
use crate::cc::layers::layer_impl::layer_tree_impl::LayerTreeId;
use crate::cc::layers::solid_color_layer_impl::render_pass::SolidColorRenderPass;

/// Resident implementation-side SurfaceLayer owner. Surface frames and
/// resources are deliberately not retained here; Viz resolves `surface_range_`.
pub struct SurfaceLayerImpl {
    base_: LayerImpl,
    surface_range_: compositor_values::surface_id::SurfaceRange,
    deadline_in_frames_: Option<u32>,
    stretch_content_to_fill_bounds_: bool,
    surface_hit_testable_: bool,
    has_pointer_events_none_: bool,
    is_reflection_: bool,
    override_child_paint_flags_: bool,
}

impl SurfaceLayerImpl {
    pub fn base(&self) -> &LayerImpl {
        &self.base_
    }
    pub fn base_mut(&mut self) -> &mut LayerImpl {
        &mut self.base_
    }
    pub fn range(&self) -> &compositor_values::surface_id::SurfaceRange {
        &self.surface_range_
    }
    pub fn GetLayerType(&self) -> LayerType {
        LayerType::kSurface
    }
}

impl SurfaceLayerImpl {
    pub fn Create(tree: LayerTreeId, id: i32, c: &mut LayerImplContext<'_>) -> Box<crate::runtime::layer::CompositorLayer> {
        Box::new(crate::runtime::layer::CompositorLayer::Surface(Self::new(tree, id, c)))
    }

    pub fn new(tree: LayerTreeId, id: i32, c: &mut LayerImplContext<'_>) -> Self {
        Self {
            base_: LayerImpl::new(tree, id, c),
            surface_range_: compositor_values::surface_id::SurfaceRange::default(),
            deadline_in_frames_: Some(0),
            stretch_content_to_fill_bounds_: false,
            surface_hit_testable_: false,
            has_pointer_events_none_: false,
            is_reflection_: false,
            override_child_paint_flags_: false,
        }
    }

    pub fn SetRange(
        &mut self,
        range: compositor_values::surface_id::SurfaceRange,
        deadline: Option<u32>,
        c: &mut LayerImplContext<'_>,
    ) {
        if std::cmp::PartialEq::eq(&self.surface_range_, &range)
            && self.deadline_in_frames_ == deadline
        {
            return;
        }
        self.surface_range_ = range;
        self.deadline_in_frames_ = deadline;
        self.base_.NoteLayerPropertyChanged(c);
    }

    pub fn SetStretchContentToFillBounds(&mut self, value: bool, c: &mut LayerImplContext<'_>) {
        if self.stretch_content_to_fill_bounds_ != value {
            self.stretch_content_to_fill_bounds_ = value;
            self.base_.NoteLayerPropertyChanged(c);
        }
    }

    pub fn SetIsReflection(&mut self, value: bool, c: &mut LayerImplContext<'_>) {
        if self.is_reflection_ != value {
            self.is_reflection_ = value;
            self.base_.NoteLayerPropertyChanged(c);
        }
    }

    pub fn CreateLayerImpl(
        &self,
        tree: LayerTreeId,
        c: &mut LayerImplContext<'_>,
    ) -> Box<crate::runtime::layer::CompositorLayer> {
        Self::Create(tree, self.base_.id(), c)
    }

    pub fn CopyPropertiesTo(
        &self,
        target: &mut Self,
        source: &crate::cc::layers::layer_impl::context::LayerImplReadContext<'_>,
        c: &mut LayerImplContext<'_>,
    ) {
        self.base_.CopyPropertiesTo(&mut target.base_, source, c);
        target.surface_range_ = self.surface_range_.clone();
        target.deadline_in_frames_ = self.deadline_in_frames_;
        target.stretch_content_to_fill_bounds_ = self.stretch_content_to_fill_bounds_;
        target.surface_hit_testable_ = self.surface_hit_testable_;
        target.has_pointer_events_none_ = self.has_pointer_events_none_;
        target.is_reflection_ = self.is_reflection_;
        target.override_child_paint_flags_ = self.override_child_paint_flags_;
    }

    pub fn AppendQuads(
        &mut self,
        _context: &AppendQuadsContext,
        pass: &mut crate::runtime::frame::CompositorRenderPass<viz_common::SoftwareFrameValues>,
        data: &mut AppendQuadsData<compositor_draw::surface_id::SurfaceId>,
        c: &mut LayerImplContext<'_>,
    ) {
        let scale = c.tree.device_scale_factor();
        let bounds = self.base_.bounds(c);
        let quad_rect =
            ScaleToEnclosingRect(Rect::FromXYWH(0, 0, bounds.width(), bounds.height()), scale);
        let mut visible = self
            .base_
            .draw_properties()
            .occlusion_in_content_space
            .GetUnoccludedContentRect(Rect::FromXYWH(0, 0, bounds.width(), bounds.height()));
        visible = ScaleToEnclosingRect(visible, scale);
        visible.Intersect(quad_rect);
        if visible.IsEmpty() {
            return;
        }

        let state = pass.CreateAndAppendSharedQuadState();
        self.base_.PopulateScaledSharedQuadState(
            pass.SharedQuadStateMutable(state),
            scale,
            self.base_.contents_opaque(),
            c,
        );
        if (&self.surface_range_).IsValid() {
            // Source: cc/layers/surface_layer_impl.cc CreateSurfaceDrawQuad
            // (SurfaceDrawQuad::SetNew with needs_blending = true).
            pass.AppendSurfaceQuad(
                state,
                quad_rect,
                visible,
                true,
                self.surface_range_,
                self.base_.background_color(),
                self.stretch_content_to_fill_bounds_,
                self.is_reflection_,
                true,
            );
            data.activation_dependencies
                .push((self.surface_range_).end);
            if let Some(deadline) = self.deadline_in_frames_ {
                data.deadline_in_frames = Some(data.deadline_in_frames.unwrap_or(0).max(deadline));
            } else {
                data.use_default_lower_bound_deadline = true;
            }
        } else {
            let quad = pass.CreateAndAppendSolidColorDrawQuad();
            pass.SolidColorDrawQuadSetNew(
                quad,
                state,
                quad_rect,
                visible,
                self.base_.background_color(),
                false,
            );
        }
        self.deadline_in_frames_ = Some(0);
    }
}

pub struct SurfaceLayerImplVirtual;
impl LayerImplVirtual for SurfaceLayerImplVirtual {
    fn GetLayerType(&self, _base: &LayerImpl) -> LayerType {
        LayerType::kSurface
    }
    fn CreateLayerImpl(
        &self,
        base: &LayerImpl,
        tree: LayerTreeId,
        c: &mut LayerImplContext<'_>,
    ) -> Box<crate::runtime::layer::CompositorLayer> {
        SurfaceLayerImpl::Create(tree, base.id(), c)
    }
}

#[allow(dead_code)]
fn _source_field_shape(
    layer: &SurfaceLayerImpl,
) -> (bool, bool, bool) {
    (
        layer.surface_hit_testable_,
        layer.has_pointer_events_none_,
        layer.override_child_paint_flags_,
    )
}
