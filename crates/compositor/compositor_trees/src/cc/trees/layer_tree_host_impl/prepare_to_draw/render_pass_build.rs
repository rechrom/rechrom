//! Render-surface to render-pass creation walk of
//! LayerTreeHostImpl::CalculateRenderPasses
//! (cc/trees/layer_tree_host_impl.cc:1203-1236).

use super::SurfacePassContext;
use layerize_commit::property_types::ViewTransitionElementResourceId;

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub struct SurfacePassInfo {
    pub should_draw: bool,
    pub unbounded: bool,
    pub has_capture_contributions: bool,
    pub resource_id: Option<ViewTransitionElementResourceId>,
}

#[derive(Debug, Default)]
pub struct SurfacePassResult {
    pub known_resource_ids: BTreeSet<ViewTransitionElementResourceId>,
    pub surfaces_visited: usize,
    pub bounded_passes: usize,
    pub unbounded_passes: usize,
    pub capture_passes: usize,
    pub skipped_surfaces: usize,
}

/// Emit targets after their contributors. Report transition resources even
/// for surfaces that do not need their own pass.
// Kept: cc::LayerTreeHostImpl::CalculateRenderPasses (cc/trees/layer_tree_host_impl.cc:1203-1236).
pub trait ISurfacePassEngine {
    fn BuildRenderSurfacePasses(
        &self,
        context: &mut SurfacePassContext<'_, '_>,
    ) -> SurfacePassResult;
}

pub struct SurfacePassEngine;

impl ISurfacePassEngine for SurfacePassEngine {
    fn BuildRenderSurfacePasses(
        &self,
        context: &mut SurfacePassContext<'_, '_>,
    ) -> SurfacePassResult {
        let mut trace = browser_tracing::span(
            "compositor.draw",
            "Compositor.Draw.BuildRenderSurfacePasses",
        );
        let mut result = SurfacePassResult::default();
        for index in (0..context.render_surface_count()).rev() {
            let info = context.surface_info(index);
            result.surfaces_visited += 1;
            if info.should_draw {
                if info.has_capture_contributions {
                    context.create_capture_render_pass(index, info.unbounded);
                    result.capture_passes += 1;
                }
                context.create_render_pass(index, info.unbounded);
                if info.unbounded {
                    result.unbounded_passes += 1;
                } else {
                    result.bounded_passes += 1;
                }
            } else {
                result.skipped_surfaces += 1;
            }
            if let Some(resource_id) = info.resource_id {
                result.known_resource_ids.insert(resource_id);
            }
        }
        trace.set("surfaces_visited", result.surfaces_visited as f64);
        trace.set("bounded_passes", result.bounded_passes as f64);
        trace.set("unbounded_passes", result.unbounded_passes as f64);
        trace.set("capture_passes", result.capture_passes as f64);
        trace.set("skipped_surfaces", result.skipped_surfaces as f64);
        trace.set("known_resources", result.known_resource_ids.len() as f64);
        result
    }
}
