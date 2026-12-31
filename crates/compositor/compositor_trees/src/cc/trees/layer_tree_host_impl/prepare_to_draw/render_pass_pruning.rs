//! Render-pass reference validation and unreachable-pass pruning
//! (cc/trees/layer_tree_host_impl.cc:1637-1748
//! LayerTreeHostImpl::RemoveRenderPasses and its helpers).

use super::RenderPassPruningContext;

use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuadMaterial {
    SharedElement,
    RenderPass,
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderPassPruningStats {
    pub invalid_reference_quads_removed: usize,
    pub empty_passes_removed: usize,
    pub unreachable_passes_removed: usize,
    pub retained_copy_request_passes: usize,
    pub retained_view_transition_passes: usize,
}

/// Prune in place after background fill. Keep the root pass last, and
/// preserve copy request and live view-transition dependencies.
// Kept: cc::LayerTreeHostImpl::RemoveRenderPasses (cc/trees/layer_tree_host_impl.cc:1637-1748).
pub trait IRenderPassPruningEngine {
    fn RemoveUnreachableRenderPasses(
        &self,
        context: &mut RenderPassPruningContext<'_>,
    ) -> RenderPassPruningStats;
}

pub struct RenderPassPruningEngine;

impl IRenderPassPruningEngine for RenderPassPruningEngine {
    fn RemoveUnreachableRenderPasses(
        &self,
        context: &mut RenderPassPruningContext<'_>,
    ) -> RenderPassPruningStats {
        let mut trace = browser_tracing::span(
            "compositor.draw",
            "Compositor.Draw.RemoveUnreachableRenderPasses",
        );
        debug_assert!(context.pass_count() >= 1);
        let mut stats = RenderPassPruningStats::default();
        let mut pass_exists = BTreeSet::new();
        let mut pass_references: BTreeMap<crate::runtime::frame::RenderPassId, i32> =
            BTreeMap::new();
        let mut view_transition_quad_references = BTreeSet::new();

        let mut pass = 0;
        while pass < context.pass_count() {
            let mut quad = 0;
            while quad < context.quad_count(pass) {
                match context.quad_material(pass, quad) {
                    QuadMaterial::SharedElement => {
                        view_transition_quad_references
                            .insert(context.quad_shared_resource_id(pass, quad));
                        quad += 1;
                    }
                    QuadMaterial::Other => quad += 1,
                    QuadMaterial::RenderPass => {
                        let id = context
                            .quad_render_pass_id(pass, quad)
                            .expect("render-pass quad without pass id");
                        if pass_exists.contains(&id) {
                            *pass_references.entry(id).or_default() += 1;
                            quad += 1;
                        } else {
                            context.erase_quad(pass, quad);
                            stats.invalid_reference_quads_removed += 1;
                        }
                    }
                }
            }
            if pass == context.pass_count() - 1 {
                break;
            }
            let resource = context.pass_view_transition_resource_id(pass);
            let removable = context.quad_count(pass) == 0
                && !context.pass_has_copy_requests(pass)
                && !context.pass_has_subtree_capture(pass)
                && !context.pass_has_filters(pass)
                && !context.pass_has_backdrop_filters(pass)
                && !context.resource_id_is_valid(resource);
            if removable {
                context.remove_pass(pass);
                stats.empty_passes_removed += 1;
                continue;
            }
            pass_exists.insert(context.pass_id(pass));
            pass += 1;
        }

        pass = 0;
        while pass < context.pass_count() - 1 {
            let index = context.pass_count() - 2 - pass;
            if context.pass_has_copy_requests(index) {
                stats.retained_copy_request_passes += 1;
                pass += 1;
                continue;
            }
            let id = context.pass_id(index);
            if *pass_references.entry(id).or_default() != 0 {
                pass += 1;
                continue;
            }
            let resource = context.pass_view_transition_resource_id(index);
            if context.resource_id_is_valid(resource)
                && (context.has_view_transition_save_directive()
                    || view_transition_quad_references.contains(&resource))
            {
                stats.retained_view_transition_passes += 1;
                pass += 1;
                continue;
            }
            for quad in 0..context.quad_count(index) {
                if let Some(referenced) = context.quad_render_pass_id(index, quad) {
                    *pass_references.entry(referenced).or_default() -= 1;
                }
            }
            context.remove_pass(index);
            stats.unreachable_passes_removed += 1;
            // Source decrements the reverse-loop counter before its increment, so
            // the same offset is revisited after erasure.
        }

        trace.set(
            "invalid_reference_quads_removed",
            stats.invalid_reference_quads_removed as f64,
        );
        trace.set("empty_passes_removed", stats.empty_passes_removed as f64);
        trace.set(
            "unreachable_passes_removed",
            stats.unreachable_passes_removed as f64,
        );
        trace.set(
            "retained_copy_request_passes",
            stats.retained_copy_request_passes as f64,
        );
        trace.set(
            "retained_view_transition_passes",
            stats.retained_view_transition_passes as f64,
        );
        stats
    }
}
