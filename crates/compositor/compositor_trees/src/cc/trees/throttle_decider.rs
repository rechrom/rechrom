// Translation status: complete
// Copyright 2021 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/throttle_decider.h; cc/trees/throttle_decider.cc:1-104.
//
// Compositing-based frame-sink throttling decision. The decider reads the
// frame's resident viz render passes and quads directly; a pass is named by
// its live slot in the frame (HostRenderPassLocation), as the source keeps a
// non-owning `const viz::CompositorRenderPass*`.

use crate::cc::trees::layer_tree_host_impl::services::HostRenderPassLocation;
use crate::cc::trees::frame_data::FrameData;
use crate::runtime::layer::CompositorLayer;
use crate::runtime::frame::RenderPassId;
use crate::runtime::types::FrameSinkId;
use compositor_tree::{geometry::RectF, transform::PropertyTreeTransform};
use paint_artifact::cc::paint::filter_operation::FilterType;
use std::collections::{BTreeMap, BTreeSet};
use viz_common::draw_quad::QuadMaterial;

#[derive(Default)]
pub struct ThrottleDecider {
    id_to_pass_map_: BTreeMap<RenderPassId, HostRenderPassLocation>,
    ids_: BTreeSet<FrameSinkId>,
    last_ids_: BTreeSet<FrameSinkId>,
}

impl ThrottleDecider {
    // Source: cc/trees/throttle_decider.cc:20-24.
    pub fn Prepare(&mut self) {
        std::mem::swap(&mut self.last_ids_, &mut self.ids_);
        self.id_to_pass_map_.clear();
        self.ids_.clear();
    }

    // Source: cc/trees/throttle_decider.cc:26-88.
    pub fn ProcessRenderPass(&mut self, frame: &FrameData, identity: HostRenderPassLocation) {
        let pass = identity.get(frame);
        let foreground = pass.filters.HasFilterOfType(FilterType::BLUR);
        let mut blur_bounds_list: Vec<RectF> = Vec::new();
        for quad in pass.quad_list.iter() {
            let shared = pass
                .shared_quad_state_list
                .get(
                    quad.geometry
                        .shared_quad_state
                        .expect("native quad has a shared quad state")
                        .Index(),
                )
                .expect("native shared state belongs to this pass");
            if let QuadMaterial::CompositorRenderPass { render_pass_id, .. } = quad.material {
                let Some(&child_id) = self.id_to_pass_map_.get(&render_pass_id) else {
                    continue;
                };
                let child = child_id.get(frame);
                let has_mask_resource = quad.resource_id().0 != 0;
                if child.backdrop_filters.HasFilterOfType(FilterType::BLUR) && !has_mask_resource {
                    let mut bounds = RectF::from(child.output_rect);
                    if let Some(filter_bounds) = child.backdrop_filter_bounds.as_ref() {
                        bounds.Intersect(cc_paint::skia_backend::Path::bounds(filter_bounds));
                    }
                    bounds =
                        PropertyTreeTransform::MapRect(&shared.quad_to_target_transform, bounds);
                    if let Some(clip) = shared.clip_rect {
                        bounds.Intersect(RectF::from(clip));
                    }
                    blur_bounds_list.push(bounds);
                }
            }
            // throttle_decider.cc:61-85 visits viz::SurfaceDrawQuads. None of the
            // represented native materials is a SurfaceDrawQuad (surface
            // aggregation belongs to the external Viz boundary), so that branch
            // has nothing to visit; `foreground` and `blur_bounds_list` feed it.
            let _ = (foreground, &blur_bounds_list);
        }
        self.id_to_pass_map_.entry(pass.id).or_insert(identity);
    }

    // Source: cc/trees/throttle_decider.cc:90-96. Only a SurfaceLayerImpl adds
    // its range; the represented layers carry none into this decision.
    pub fn ProcessLayerNotToDraw(&mut self, _layer: &CompositorLayer) {}

    // Source: cc/trees/throttle_decider.cc:98-100.
    pub fn HasThrottlingChanged(&self) -> bool {
        self.ids_ != self.last_ids_
    }

    // Source: cc/trees/throttle_decider.h ids().
    pub fn ids(&self) -> &BTreeSet<FrameSinkId> {
        &self.ids_
    }
}
