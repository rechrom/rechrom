//! Draw-time geometry collection for frame metadata.
//!
//! LayerTreeHostImpl's tracked-element and region-capture collection
//! (cc/trees/layer_tree_host_impl.cc) over the resident layers: traversal
//! order, metadata filtering, occluder accumulation and region capture
//! collection, attributed to draw rather than frame submission.

use super::{RegionCaptureGeometryAdapter, TrackedElementGeometryAdapter};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrackedElementGeometryStats {
    pub layers: usize,
    pub candidates: usize,
    pub metadata_filtered: usize,
    pub appended: usize,
    pub occluders: usize,
}

pub fn CollectTrackedElementGeometry(
    context: &mut TrackedElementGeometryAdapter<'_>,
    is_for_compositor_frame_metadata: bool,
    need_occlusion: bool,
) -> (layerize_commit::viz_metadata::TrackedElementRects, TrackedElementGeometryStats) {
    let mut trace = browser_tracing::span(
        "compositor.draw",
        "Compositor.Draw.CollectTrackedElementGeometry",
    );
    let mut output = layerize_commit::viz_metadata::TrackedElementRects::default();
    let mut front_occluders = Vec::new();
    let mut stats = TrackedElementGeometryStats {
        layers: context.layer_count(),
        ..Default::default()
    };

    for layer_index in 0..context.layer_count() {
        let selected = {
            let candidates = context.tracked_rects(layer_index);
            stats.candidates += candidates.len();
            let mut selected = Vec::new();
            for (feature, rect) in candidates {
                if context.should_add_to_compositor_frame_metadata(rect)
                    != is_for_compositor_frame_metadata
                {
                    stats.metadata_filtered += 1;
                    continue;
                }
                assert!(
                    !context.should_exclude_fixed_and_sticky_occlusions(rect) || need_occlusion
                );
                selected.push((feature, rect.clone()));
            }
            selected
        };
        for (feature, mut rect) in selected {
            context.calculate_visible_bounds(layer_index, &mut rect, &front_occluders);
            context.append_tracked_rect(&mut output, feature, rect);
            stats.appended += 1;
        }
        if need_occlusion {
            if let Some(occluder) = context.layer_occluder(layer_index) {
                front_occluders.push(occluder);
                stats.occluders += 1;
            }
        }
    }

    trace.set("layers", stats.layers as f64);
    trace.set("candidates", stats.candidates as f64);
    trace.set("metadata_filtered", stats.metadata_filtered as f64);
    trace.set("appended", stats.appended as f64);
    trace.set("occluders", stats.occluders as f64);
    (output, stats)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionCaptureGeometryStats {
    pub layers: usize,
    pub capture_bounds: usize,
}

pub fn CollectRegionCaptureGeometry(
    context: &mut RegionCaptureGeometryAdapter<'_>,
) -> (layerize_commit::viz_metadata::RegionCaptureBounds, RegionCaptureGeometryStats) {
    let mut trace = browser_tracing::span(
        "compositor.draw",
        "Compositor.Draw.CollectRegionCaptureGeometry",
    );
    let mut output = layerize_commit::viz_metadata::RegionCaptureBounds::default();
    let mut stats = RegionCaptureGeometryStats {
        layers: context.layer_count(),
        ..Default::default()
    };
    for layer_index in 0..context.layer_count() {
        for (id, rect) in context.capture_bounds(layer_index) {
            let screen = context.project_and_clip(layer_index, rect);
            context.set_capture_bound(&mut output, id, screen);
            stats.capture_bounds += 1;
        }
    }
    trace.set("layers", stats.layers as f64);
    trace.set("capture_bounds", stats.capture_bounds as f64);
    (output, stats)
}

