//! Frame-level damage decision over the active draw tree
//! (LayerTreeHostImpl::HasDamage, cc/trees/layer_tree_host_impl.cc:1054-1122).

use super::FrameDamageAdapter;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameDamageReason {
    #[default]
    None,
    VisibilityChanged,
    ViewportDamage,
    ReferencedSurfacesChanged,
    LocalSurfaceChanged,
    UnsubmittedUnboundedSurface,
    MetadataSequenceChanged,
    UnboundedSurfaceDamage,
    RootSurfaceDamage,
    CopyRequest,
    AnimatedHud,
    ViewTransitionRequest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameDamageDecision {
    pub has_damage: bool,
    pub reason: FrameDamageReason,
    pub surfaces_checked: usize,
}

pub fn HasFrameDamage(context: &mut FrameDamageAdapter<'_, '_>) -> FrameDamageDecision {
    let mut trace = browser_tracing::span("compositor.draw", "Compositor.Draw.HasFrameDamage");
    let mut decision = FrameDamageDecision::default();
    macro_rules! damaged {
        ($reason:expr) => {{
            decision.has_damage = true;
            decision.reason = $reason;
            trace.set("has_damage", 1.0);
            trace.set("reason", decision.reason as u8 as f64);
            trace.set("surfaces_checked", decision.surfaces_checked as f64);
            return decision;
        }};
    }
    if context.visibility_changed() {
        damaged!(FrameDamageReason::VisibilityChanged);
    }
    if context.viewport_has_damage() {
        damaged!(FrameDamageReason::ViewportDamage);
    }
    if context.referenced_surfaces_changed() {
        damaged!(FrameDamageReason::ReferencedSurfacesChanged);
    }
    if context.local_surface_changed() {
        damaged!(FrameDamageReason::LocalSurfaceChanged);
    }
    if context.has_unsubmitted_unbounded_surface() {
        damaged!(FrameDamageReason::UnsubmittedUnboundedSurface);
    }
    if context.metadata_sequence_changed() {
        damaged!(FrameDamageReason::MetadataSequenceChanged);
    }
    if context.unbounded_elements_enabled() {
        let count = context.render_surface_count();
        for index in 0..count {
            decision.surfaces_checked += 1;
            if context.render_surface_has_visible_unbounded_damage(index) {
                damaged!(FrameDamageReason::UnboundedSurfaceDamage);
            }
        }
    }
    if context.root_surface_has_visible_damage() {
        damaged!(FrameDamageReason::RootSurfaceDamage);
    }
    if context.has_copy_requests() {
        damaged!(FrameDamageReason::CopyRequest);
    }
    if context.hud_wants_to_draw() {
        damaged!(FrameDamageReason::AnimatedHud);
    }
    if context.has_view_transition_requests() {
        damaged!(FrameDamageReason::ViewTransitionRequest);
    }
    trace.set("has_damage", 0.0);
    trace.set("reason", FrameDamageReason::None as u8 as f64);
    trace.set("surfaces_checked", decision.surfaces_checked as f64);
    decision
}

