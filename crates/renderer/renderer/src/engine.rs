use crate::{IDirectRendererEngine, IOcclusionEngine, IRendererEngine, RenderUpdate};
use std::io;
use viz::adapter::VizOutput;

/// One display owns the same two services across frame submissions.
/// Source: components/viz/service/display/display.cc:376-382,515-542.
pub struct RendererEngine<T> {
    occlusion: Box<dyn IOcclusionEngine>,
    direct: Box<dyn IDirectRendererEngine<T>>,
}

impl<T> RendererEngine<T> {
    pub fn with_backend(
        settings: crate::RendererSettings,
        backend: impl crate::RendererBackend<Target = T> + 'static,
    ) -> Self {
        let occlusion = crate::OcclusionEngine::new(settings.occlusion_culler_settings.clone());
        let direct = crate::DirectRendererEngine::with_backend(settings, backend);
        Self::new(Box::new(occlusion), Box::new(direct))
    }

    pub fn new(
        occlusion: Box<dyn IOcclusionEngine>,
        direct: Box<dyn IDirectRendererEngine<T>>,
    ) -> Self {
        Self { occlusion, direct }
    }
}

impl<T> IRendererEngine<T> for RendererEngine<T> {
    // Source: components/viz/service/display/display.cc:938-969.
    // A rejected host target must leave the aggregate untouched.
    fn Render(&mut self, input: &mut VizOutput, target: T) -> io::Result<(RenderUpdate, T)> {
        let started = browser_tracing::profile_input().then(std::time::Instant::now);
        let viewport = self.direct.ValidateTarget(input, &target)?;
        let validated_at = started.map(|_| std::time::Instant::now());
        let cull = self.occlusion.RemoveOverdrawQuads(input.FrameMut());
        let culled_at = started.map(|_| std::time::Instant::now());
        if browser_tracing::profile_input() {
            eprintln!(
                "occlusion-profile quads_before={} quads_after={} fully_culled={} reduced={} split={} opaque_groups={}",
                cull.quads_before,
                cull.quads_after,
                cull.fully_culled,
                cull.reduced,
                cull.split,
                cull.opaque_groups,
            );
        }
        let output = {
            let _draw = browser_tracing::span("renderer", "Renderer.DrawFrame");
            self.direct.DrawFrame(input, viewport, target)?
        };
        if let Some(started) = started {
            let update = output.0;
            eprintln!(
                "renderer-profile total_ms={:.3} validate_ms={:.3} cull_ms={:.3} draw_ms={:.3} direct_root={} passes={} quads={} damage_pixels={} tiles={} tile_ms={:.3} tile_image_ms={:.3} tile_draw_ms={:.3} tile_source_pixels={} tile_target_pixels={} tile_linear={} tile_fractional_source={} tile_scaled={} tile_blended={} tile_integer_translation={} pictures={} picture_ms={:.3} solids={} solid_ms={:.3} render_passes={} render_pass_ms={:.3} render_pass_setup_ms={:.3} render_pass_blit_ms={:.3} render_pass_restore_ms={:.3} backdrop_readback_ms={:.3} backdrop_filter_ms={:.3} backdrop_filter_alloc_ms={:.3} backdrop_filter_build_ms={:.3} backdrop_filter_snapshot_ms={:.3} backdrop_filter_draw_ms={:.3} backdrop_filter_restore_ms={:.3} backdrop_filter_finish_ms={:.3} backdrop_clip_ms={:.3} backdrop_composite_ms={:.3} render_pass_blit={} render_pass_pixels={} transparent_render_passes={} target_create_ms={:.3} target_clear_ms={:.3} target_finish_ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.,
                (validated_at.unwrap() - started).as_secs_f64() * 1000.,
                (culled_at.unwrap() - validated_at.unwrap()).as_secs_f64() * 1000.,
                culled_at.unwrap().elapsed().as_secs_f64() * 1000.,
                update.direct_root_target,
                update.passes,
                update.quads,
                update.damage_pixels,
                update.tile_quads,
                update.tile_ns as f64 / 1_000_000.,
                update.tile_image_ns as f64 / 1_000_000.,
                update.tile_draw_ns as f64 / 1_000_000.,
                update.tile_source_pixels,
                update.tile_target_pixels,
                update.tile_linear_quads,
                update.tile_fractional_source_quads,
                update.tile_scaled_quads,
                update.tile_blended_quads,
                update.tile_integer_translation_quads,
                update.picture_quads,
                update.picture_ns as f64 / 1_000_000.,
                update.solid_quads,
                update.solid_ns as f64 / 1_000_000.,
                update.render_pass_quads,
                update.render_pass_ns as f64 / 1_000_000.,
                update.render_pass_setup_ns as f64 / 1_000_000.,
                update.render_pass_blit_ns as f64 / 1_000_000.,
                update.render_pass_restore_ns as f64 / 1_000_000.,
                update.backdrop_readback_ns as f64 / 1_000_000.,
                update.backdrop_filter_ns as f64 / 1_000_000.,
                update.backdrop_filter_alloc_ns as f64 / 1_000_000.,
                update.backdrop_filter_build_ns as f64 / 1_000_000.,
                update.backdrop_filter_snapshot_ns as f64 / 1_000_000.,
                update.backdrop_filter_draw_ns as f64 / 1_000_000.,
                update.backdrop_filter_restore_ns as f64 / 1_000_000.,
                update.backdrop_filter_finish_ns as f64 / 1_000_000.,
                update.backdrop_clip_ns as f64 / 1_000_000.,
                update.backdrop_composite_ns as f64 / 1_000_000.,
                update.render_pass_blit_quads,
                update.render_pass_pixels,
                update.transparent_render_pass_quads,
                update.target_create_ns as f64 / 1_000_000.,
                update.target_clear_ns as f64 / 1_000_000.,
                update.target_finish_ns as f64 / 1_000_000.,
            );
        }
        Ok(output)
    }
}
