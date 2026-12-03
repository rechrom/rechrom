//! The frame-output facets of the viz frame values (viz_common): trace
//! serialization (cc/trees/frame_data.cc).
use crate::frame_data_boundary::FrameDataTraceValue;
use std::collections::HashMap;
use viz_common::compositor_render_pass::{CompositorRenderPass, FrameValueTypes};
use viz_common::ResourceId;

// Source: components/viz/common/quads/compositor_render_pass.cc AsValueInto,
// called by cc/trees/frame_data.cc:21-50.
pub fn RenderPassAsValueInto<V: FrameValueTypes, T: FrameDataTraceValue>(
    pass: &CompositorRenderPass<V>,
    value: &mut T,
    resources: &mut HashMap<ResourceId, usize>,
) {
    {
        value.BeginDictionary();
        value.SetBoolean(
            "has_transparent_background",
            pass.has_transparent_background,
        );
        value.SetBoolean(
            "has_damage_from_contributing_content",
            pass.has_damage_from_contributing_content,
        );
        value.BeginArray("quad_list");
        for quad in &pass.quad_list {
            value.BeginDictionary();
            let id = quad.resource_id();
            if id != ResourceId::default() {
                let next = resources.len();
                resources.entry(id).or_insert(next);
            }
            value.SetBoolean("needs_blending", quad.geometry.needs_blending);
            value.EndDictionary();
        }
        value.EndArray();
    }
}

