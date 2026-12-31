//! Initial render-surface list construction
//! (cc/trees/draw_property_utils.cc:909-1009,1141-1262): traversal,
//! inclusion, capture propagation and layer contribution decisions over the
//! resident RenderSurfaceImpls and LayerImpls. `RenderSurfaceContext`
//! is the borrow split of the draw context and the live property trees.

use super::RenderSurfaceContext;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use base_containers::FlatMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceDescriptor {
    pub effect_id: i32,
    pub target_id: i32,
    pub view_transition_target_id: Option<i32>,
    pub has_valid_view_transition_resource: bool,
    pub capture_token_matches: bool,
    pub filter_moves_pixels: bool,
    pub contributes_to_drawn_surface: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceIdentity {
    pub effect_id: i32,
    pub is_list_member: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerEligibility {
    pub is_root: bool,
    pub skip_draw: bool,
    pub skip_invertibility: bool,
    pub will_change_transform: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerDrawCandidate<R> {
    pub target_id: i32,
    pub view_transition_resource: Option<R>,
    pub needs_update: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureSurfaceDescriptor {
    pub target_id: i32,
    pub has_valid_resource: bool,
    pub has_capture_contributions: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureChainSurface {
    pub effect_id: i32,
    pub target_id: i32,
    pub has_capture_contributions: bool,
}


#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InitialRenderSurfaceStats {
    pub effect_nodes: usize,
    pub surfaces_added: usize,
    pub input_layers: usize,
    pub skipped_layers: usize,
    pub contributing_layers: usize,
    pub deferred_view_transition_layers: usize,
    pub capture_surfaces: usize,
    pub capture_links_marked: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitialRenderSurfaces {
    pub(super) surface_list: Vec<i32>,
    pub(super) content_layers: FlatMap<ViewTransitionElementResourceId, i32>,
    pub stats: InitialRenderSurfaceStats,
}

impl InitialRenderSurfaces {
    /// Target-first order. Content bounds propagate in reverse order.
    pub fn surfaces(&self) -> &[i32] {
        &self.surface_list
    }
}

fn AddSurface(
    context: &mut RenderSurfaceContext<'_, '_>,
    id: i32,
    list: &mut Vec<i32>,
    captures: &mut Vec<i32>,
    stats: &mut InitialRenderSurfaceStats,
) {
    let descriptor = context.surface_descriptor(id);
    let is_root = descriptor.effect_id == context.root_surface_id();
    if let Some(view_transition_target_id) = descriptor.view_transition_target_id {
        assert!(!is_root);
        assert!(descriptor.has_valid_view_transition_resource);
        let target = context.surface_identity(view_transition_target_id);
        if !target.is_list_member {
            AddSurface(context, target.effect_id, list, captures, stats);
        }
    }
    if !is_root {
        let target = context.surface_identity(descriptor.target_id);
        if !target.is_list_member {
            AddSurface(context, target.effect_id, list, captures, stats);
        }
    }

    context.initialize_surface(id, is_root, descriptor);
    list.push(descriptor.effect_id);
    stats.surfaces_added += 1;
    if descriptor.capture_token_matches {
        captures.push(id);
    }
    context.compute_surface_draw_properties(id);

    let is_occlusion_immune = context.surface_copy_output_required(id)
        || descriptor.filter_moves_pixels
        || context.allow_undamaged_nonroot_render_pass_to_skip()
        || context.surface_is_unbounded(id);
    let nearest = if is_occlusion_immune {
        Some(id)
    } else if is_root {
        None
    } else {
        context.nearest_occlusion_immune_ancestor(descriptor.target_id)
    };
    context.set_nearest_occlusion_immune_ancestor(id, nearest);
}

fn PropagateCaptureContributions(
    context: &mut RenderSurfaceContext<'_, '_>,
    captures: &[i32],
    root_id: i32,
    stats: &mut InitialRenderSurfaceStats,
) {
    for &id in captures {
        let capture = context.capture_surface_descriptor(id);
        assert!(capture.has_valid_resource);
        assert!(capture.has_capture_contributions);
        let surface_target = capture.target_id;
        let mut target_id = surface_target;
        loop {
            let target = context.capture_chain_surface(target_id);
            if target.effect_id == root_id || target.has_capture_contributions {
                break;
            }
            target_id = target.target_id;
        }
        let target = context.capture_chain_surface(target_id);
        if !target.has_capture_contributions {
            continue;
        }
        let mut intermediate_id = surface_target;
        loop {
            let intermediate = context.capture_chain_surface(intermediate_id);
            if intermediate.effect_id == target.effect_id {
                break;
            }
            context.mark_surface_has_capture_contributions(intermediate_id);
            stats.capture_links_marked += 1;
            intermediate_id = intermediate.target_id;
        }
    }
}

/// Builds the initial render-surface list and the deferred view-transition
/// content-layer map in one Draw-owned traversal.
pub(super) fn ComputeInitialRenderSurfaceList(
    context: &mut RenderSurfaceContext<'_, '_>,
    mut include: impl FnMut(i32, LayerEligibility) -> bool,
) -> InitialRenderSurfaces {
    let mut trace = browser_tracing::span(
        "compositor.draw",
        "Compositor.Draw.ComputeInitialRenderSurfaceList",
    );
    let mut stats = InitialRenderSurfaceStats {
        effect_nodes: context.effect_node_count() as usize,
        input_layers: context.layer_count(),
        ..Default::default()
    };
    let root_id = context.root_surface_id();
    for id in root_id..context.effect_node_count() {
        context.reset_surface_state(id);
    }

    let mut surface_list = Vec::new();
    let mut captures = Vec::new();
    let mut content_layers = Vec::new();
    AddSurface(
        context,
        root_id,
        &mut surface_list,
        &mut captures,
        &mut stats,
    );

    for index in 0..context.layer_count() {
        let layer = context.layer_at(index);
        context.prepare_layer(layer);
        let eligibility = context.layer_eligibility(layer);
        let included = include(layer, eligibility);
        context.set_layer_raster_even_if_not_drawn(
            layer,
            (eligibility.skip_invertibility && !eligibility.skip_draw)
                || eligibility.will_change_transform,
        );
        if !included {
            stats.skipped_layers += 1;
            continue;
        }

        let candidate = context.layer_draw_candidate(layer);
        if !candidate.needs_update {
            continue;
        }
        let target = context.surface_identity(candidate.target_id);
        if !target.is_list_member {
            AddSurface(
                context,
                target.effect_id,
                &mut surface_list,
                &mut captures,
                &mut stats,
            );
        }
        context.adjust_layer_for_pixel_alignment(layer);
        context.set_layer_contributes_to_drawn_surface(layer, true);
        context.accumulate_layer_into_surface(candidate.target_id, layer);
        context.increment_surface_contributors(candidate.target_id);
        stats.contributing_layers += 1;

        let Some(resource) = candidate.view_transition_resource else {
            continue;
        };
        if context.resource_matches_capture_token(resource) {
            continue;
        }
        context.clear_originating_surface_content_rect(layer);
        content_layers.push((resource, layer));
        stats.deferred_view_transition_layers += 1;
    }

    stats.capture_surfaces = captures.len();
    PropagateCaptureContributions(context, &captures, root_id, &mut stats);
    trace.set("effect_nodes", stats.effect_nodes as f64);
    trace.set("surfaces_added", stats.surfaces_added as f64);
    trace.set("input_layers", stats.input_layers as f64);
    trace.set("skipped_layers", stats.skipped_layers as f64);
    trace.set("contributing_layers", stats.contributing_layers as f64);
    trace.set(
        "deferred_view_transition_layers",
        stats.deferred_view_transition_layers as f64,
    );
    trace.set("capture_surfaces", stats.capture_surfaces as f64);
    trace.set("capture_links_marked", stats.capture_links_marked as f64);

    InitialRenderSurfaces {
        surface_list,
        content_layers: content_layers.into_iter().collect(),
        stats,
    }
}

