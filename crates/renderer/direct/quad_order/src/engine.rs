use crate::{polygon::DrawPolygon, walk::FlushPolygons, IQuadOrderEngine, QuadSink};
use cc_base::math_util::MathUtil;
use gfx::geometry::{Rect, RectF};
use render_contracts::{expanded_rect, shared};
use std::{collections::VecDeque, io};
use viz::{
    adapter::{AggregatedRenderPass, VizOutput},
    common::quads::aggregated_render_pass::DrawQuad,
};

#[derive(Default)]
pub struct QuadOrderEngine;

impl IQuadOrderEngine for QuadOrderEngine {
    // Source: components/viz/service/display/direct_renderer.cc:805-849.
    fn DrawQuads(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        scissor: Rect,
        draw: &mut QuadSink<'_>,
    ) -> io::Result<()> {
        let mut polygons = VecDeque::new();
        let mut next_polygon_id = 0;
        let mut last_sorting_context_id = 0;
        for index in (0..pass.quad_list.len()).rev() {
            let quad = &pass.quad_list[index];
            if ShouldSkipQuad(input, pass, quad, scissor) {
                continue;
            }
            let shared = shared(pass, quad);
            if last_sorting_context_id != shared.sorting_context_id {
                last_sorting_context_id = shared.sorting_context_id;
                FlushPolygons(pass, &mut polygons, draw)?
            }
            if shared.sorting_context_id != 0 {
                let poly = DrawPolygon::new(
                    index,
                    RectF::from(quad.geometry.visible_rect),
                    &shared.quad_to_target_transform,
                    next_polygon_id,
                );
                next_polygon_id += 1;
                let normal = poly.normal;
                let length_squared = (normal.x as f64) * (normal.x as f64)
                    + (normal.y as f64) * (normal.y as f64)
                    + (normal.z as f64) * (normal.z as f64);
                if length_squared > 0. {
                    polygons.push_back(poly)
                }
                continue;
            }
            draw(index, None)?
        }
        FlushPolygons(pass, &mut polygons, draw)
    }
}

// Source: components/viz/service/display/direct_renderer.cc:517-539.
fn ShouldSkipQuad(
    input: &VizOutput,
    pass: &AggregatedRenderPass,
    quad: &DrawQuad,
    scissor: Rect,
) -> bool {
    if scissor.IsEmpty() {
        return true;
    }
    let shared = shared(pass, quad);
    let mut target = expanded_rect(input, quad);
    target = MathUtil::MapEnclosingClippedRect(&shared.quad_to_target_transform, target);
    if let Some(clip) = shared.clip_rect {
        target.Intersect(clip)
    }
    target.Intersect(scissor);
    target.IsEmpty()
}
