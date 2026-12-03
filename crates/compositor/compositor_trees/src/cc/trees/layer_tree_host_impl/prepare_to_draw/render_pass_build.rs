//! Render-surface to render-pass creation walk of
//! LayerTreeHostImpl::CalculateRenderPasses
//! (cc/trees/layer_tree_host_impl.cc:1203-1236).

use super::RenderSurfacePassBuildAdapter;
use layerize_commit::property_types::ViewTransitionElementResourceId;

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub struct RenderSurfacePassInfo<ResourceId> {
    pub should_draw: bool,
    pub unbounded: bool,
    pub has_capture_contributions: bool,
    pub resource_id: Option<ResourceId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderSurfacePassBuildResult<ResourceId: Ord> {
    pub known_resource_ids: BTreeSet<ResourceId>,
    pub surfaces_visited: usize,
    pub bounded_passes: usize,
    pub unbounded_passes: usize,
    pub capture_passes: usize,
    pub skipped_surfaces: usize,
}

pub fn BuildRenderSurfacePasses(
    context: &mut RenderSurfacePassBuildAdapter<'_, '_>,
) -> RenderSurfacePassBuildResult<ViewTransitionElementResourceId> {
    let mut trace = browser_tracing::span(
        "compositor.draw",
        "Compositor.Draw.BuildRenderSurfacePasses",
    );
    let count = context.render_surface_count();
    let mut result = RenderSurfacePassBuildResult {
        known_resource_ids: BTreeSet::new(),
        surfaces_visited: 0,
        bounded_passes: 0,
        unbounded_passes: 0,
        capture_passes: 0,
        skipped_surfaces: 0,
    };
    for reverse_offset in 0..count {
        let index = count - 1 - reverse_offset;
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

