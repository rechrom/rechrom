//! View-transition resource to render-pass metadata mapping.

use super::ViewTransitionSurfaceListAdapter;
use layerize_commit::property_types::ViewTransitionElementResourceId;
use crate::runtime::frame::RenderPassId;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewTransitionMetadataStats {
    pub surfaces: usize,
    pub mapped_resources: usize,
    pub capture_passes: usize,
    pub normal_passes: usize,
}

pub fn BuildViewTransitionElementMap(
    surfaces: &ViewTransitionSurfaceListAdapter<'_>,
) -> (
    BTreeMap<ViewTransitionElementResourceId, RenderPassId>,
    ViewTransitionMetadataStats,
) {
    let mut trace = browser_tracing::span(
        "compositor.frame",
        "Compositor.Frame.MapViewTransitionRenderPasses",
    );
    let mut result = BTreeMap::new();
    let mut stats = ViewTransitionMetadataStats {
        surfaces: surfaces.surface_count(),
        ..Default::default()
    };
    for index in 0..surfaces.surface_count() {
        let Some(resource) = surfaces.surface_resource(index) else {
            continue;
        };
        let (pass, capture) = if surfaces.resource_matches_capture_token(resource) {
            (surfaces.capture_render_pass_id(index), true)
        } else {
            (surfaces.render_pass_id(index), false)
        };
        assert!(
            result.insert(resource, pass).is_none(),
            "cannot map a view-transition resource to two render passes"
        );
        stats.capture_passes += usize::from(capture);
        stats.normal_passes += usize::from(!capture);
    }
    stats.mapped_resources = result.len();
    trace.set("surfaces", stats.surfaces as f64);
    trace.set("mapped_resources", stats.mapped_resources as f64);
    trace.set("capture_passes", stats.capture_passes as f64);
    trace.set("normal_passes", stats.normal_passes as f64);
    (result, stats)
}

