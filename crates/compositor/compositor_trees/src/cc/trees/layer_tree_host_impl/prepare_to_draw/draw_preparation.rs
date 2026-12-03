//! Per-frame draw preparation ordering of LayerTreeHostImpl::PrepareToDraw
//! (cc/trees/layer_tree_host_impl.cc:1809-1960).

use super::PrepareToDrawAdapter;
use crate::cc::scheduler::draw_result::DrawResult;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrepareToDrawStats {
    pub resident_tile_preparation: bool,
    pub checkerboarded_needs_raster: bool,
    pub added_viewport_damage: bool,
    pub coerced_expected_failure_to_success: bool,
}

pub fn PrepareToDraw(
    context: &mut PrepareToDrawAdapter<'_, '_>,
    expects_to_draw: bool,
) -> (DrawResult, PrepareToDrawStats) {
    let mut trace = browser_tracing::span("compositor.draw", "Compositor.Draw.PrepareToDraw");
    context.trace_source_prepare();
    context.input_will_draw();
    context.tick_worklet_animations();
    let draw_properties_ok = context.update_draw_properties();
    debug_assert!(
        draw_properties_ok,
        "UpdateDrawProperties failed during draw"
    );

    let resident_tile_preparation = !context.uses_external_tree_raster();
    let mut checkerboarded_needs_raster = false;
    if resident_tile_preparation {
        checkerboarded_needs_raster = !context.prepare_resident_tiles_to_draw();
        context.set_checkerboarded_needs_raster(checkerboarded_needs_raster);
    }

    context.reset_frame_for_draw();
    let added_viewport_damage = context.root_render_surface_exists();
    if added_viewport_damage {
        context.add_viewport_damage();
    }

    let draw_result = context.calculate_render_passes(expects_to_draw);
    context.verbose_log_frame();
    let mut coerced_expected_failure_to_success = false;
    let result = if context.draw_succeeded(draw_result) {
        draw_result
    } else {
        context.assert_not_resourceless_draw();
        if expects_to_draw {
            context.report_expected_draw_failure();
            coerced_expected_failure_to_success = true;
            context.success_result()
        } else {
            draw_result
        }
    };

    trace.set(
        "resident_tile_preparation",
        resident_tile_preparation as u8 as f64,
    );
    trace.set(
        "checkerboarded_needs_raster",
        checkerboarded_needs_raster as u8 as f64,
    );
    trace.set("added_viewport_damage", added_viewport_damage as u8 as f64);
    trace.set(
        "coerced_expected_failure_to_success",
        coerced_expected_failure_to_success as u8 as f64,
    );
    (
        result,
        PrepareToDrawStats {
            resident_tile_preparation,
            checkerboarded_needs_raster,
            added_viewport_damage,
            coerced_expected_failure_to_success,
        },
    )
}

