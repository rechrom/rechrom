// Copyright 2012 The Chromium Authors. BSD-style license.
use crate::{IRenderPassPlanningEngine, PassDamage};
use cc_base::math_util::MathUtil;
use gfx::geometry::{Rect, Size};
use render_contracts::{
    expanded_rect, shared, RenderPassAlphaType, RenderPassRequirements, RendererSettings,
};
use viz::adapter::{AggregatedRenderPass, VizOutput};
use viz_common::draw_quad::QuadMaterial;

/// Software output has no GPU texture size limit or per-pass buffer queue.
/// Look up filters directly on the aggregated child (optimized RPDQ path).
#[derive(Default)]
pub struct RenderPassPlanningEngine;

impl IRenderPassPlanningEngine for RenderPassPlanningEngine {
    // Source: components/viz/service/display/direct_renderer.cc:899-958,975-990.
    fn CalculateRenderPassRequirements(
        &mut self,
        pass: &AggregatedRenderPass,
        root: bool,
        settings: &RendererSettings,
    ) -> RenderPassRequirements {
        if root {
            assert!(!pass.generate_mipmap);
        }
        RenderPassRequirements {
            size: if root {
                Size::new(pass.output_rect.width(), pass.output_rect.height())
            } else {
                Self::CalculateTextureSizeForRenderPass(pass, settings)
            },
            generate_mipmap: !root && pass.generate_mipmap,
            alpha_type: if root && !pass.has_transparent_background {
                RenderPassAlphaType::kOpaque
            } else {
                RenderPassAlphaType::kPremul
            },
            is_scanout: root,
        }
    }

    // Source: components/viz/service/display/direct_renderer.cc:1076-1174.
    fn ComputeScissorRectForRenderPass(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        damage: PassDamage,
    ) -> Rect {
        match damage {
            PassDamage::Root {
                mut damage,
                framebuffer_damage,
            } => {
                damage.Union(framebuffer_damage);
                Self::ExpandDamageForPixelMovingFilters(input, pass, &mut damage);
                damage
            }
            PassDamage::Child { drawn_rect } if drawn_rect == pass.output_rect => pass.damage_rect,
            PassDamage::Child { .. } => pass.output_rect,
        }
    }
}

impl RenderPassPlanningEngine {
    // Source: components/viz/service/display/direct_renderer.cc:992-1074.
    // The aggregate owns child filters; RPDQ child IDs resolve that canonical
    // value rather than duplicating filter state onto the renderer's quads.
    fn ExpandDamageForPixelMovingFilters(
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        damage: &mut Rect,
    ) {
        if damage.IsEmpty() {
            return;
        }
        for quad in &pass.quad_list {
            let QuadMaterial::CompositorRenderPass { render_pass_id, .. } = &quad.material else {
                continue;
            };
            let Some(child) = input
                .Frame()
                .RenderPasses()
                .iter()
                .find(|p| p.RenderPassId() == *render_pass_id)
            else {
                continue;
            };
            let shared = shared(pass, quad);
            if !child.backdrop_filters.IsEmpty()
                && child.backdrop_filters.HasFilterThatMovesPixels()
            {
                let r = MathUtil::MapEnclosingClippedRect(
                    &shared.quad_to_target_transform,
                    quad.geometry.rect,
                );
                if damage.Intersects(r) {
                    damage.Union(r)
                }
            }
            if child.filters.HasFilterThatMovesPixels() {
                let mut r = MathUtil::MapEnclosingClippedRect(
                    &shared.quad_to_target_transform,
                    expanded_rect(input, quad),
                );
                if let Some(clip) = shared.clip_rect {
                    r.Intersect(clip)
                }
                if damage.Intersects(r) {
                    damage.Union(r)
                }
            }
        }
    }
    // Source: components/viz/service/display/direct_renderer.cc:1176-1202.
    fn CalculateTextureSizeForRenderPass(
        pass: &AggregatedRenderPass,
        settings: &RendererSettings,
    ) -> Size {
        let mut width = pass.output_rect.width();
        let mut height = pass.output_rect.height();
        if !settings.dont_round_texture_sizes_for_pixel_tests {
            width = round_up(width, 64);
            height = round_up(height, 64);
        }
        Size::new(width, height)
    }
}

fn round_up(value: i32, multiple: i32) -> i32 {
    // CheckedRoundUp's source checked arithmetic rejects overflow.
    value
        .checked_add(multiple - 1)
        .and_then(|v| (v / multiple).checked_mul(multiple))
        .expect("render pass dimension overflow")
}
