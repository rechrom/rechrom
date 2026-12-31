//! Ordered layer/effect-tree walk that appends render-pass quads.
//!
//! LayerTreeHostImpl::CalculateRenderPasses (cc/trees/layer_tree_host_impl.cc:
//! 1238-1420) over the resident layer tree; this module owns traversal,
//! branching, aggregation and performance
//! attribution for the hot quad-building loop.

use super::QuadContext;
use crate::cc::layers::append_quads_data::AppendQuadsData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuadEntry {
    Layer { layer: i32, target: i32 },
    TargetSurface { target: i32 },
    ContributingSurface { surface: i32, target: i32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrackedElementClass {
    #[default]
    None,
    Present,
    NeedsOcclusion,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct QuadOptions {
    pub output_frame_data: bool,
    pub throttling_enabled: bool,
    pub ui_tree: bool,
}

#[derive(Debug, Default)]
pub struct QuadResult {
    pub frame_data: AppendQuadsData<crate::runtime::types::SurfaceId>,
    pub tracked_element_class: TrackedElementClass,
    pub have_missing_animated_tiles: bool,
    pub checkerboarded_needs_record: bool,
    pub positions: usize,
    pub layers: usize,
    pub target_surfaces: usize,
    pub contributing_surfaces: usize,
    pub copy_request_surfaces: usize,
    pub appended_layers: usize,
    pub skipped_layers: usize,
    pub appended_surfaces: usize,
}

fn merge_frame_data<SurfaceId>(
    target: &mut AppendQuadsData<SurfaceId>,
    mut source: AppendQuadsData<SurfaceId>,
) {
    target
        .activation_dependencies
        .append(&mut source.activation_dependencies);
    if let Some(deadline) = source.deadline_in_frames {
        target.deadline_in_frames = Some(
            target
                .deadline_in_frames
                .map_or(deadline, |current| current.max(deadline)),
        );
    }
    target.use_default_lower_bound_deadline |= source.use_default_lower_bound_deadline;
    target.has_shared_element_resources |= source.has_shared_element_resources;
}

/// One call per pass list. Pair WillDraw with the frame's completion list,
/// including draws that only collect missing-tile information.
// Kept: cc::LayerTreeHostImpl::CalculateRenderPasses (cc/trees/layer_tree_host_impl.cc:1238-1420).
pub trait IQuadEngine {
    fn AppendRenderPassQuads(
        &self,
        context: &mut QuadContext<'_, '_>,
        options: QuadOptions,
    ) -> QuadResult;
}

pub struct QuadEngine;

impl IQuadEngine for QuadEngine {
    fn AppendRenderPassQuads(
        &self,
        context: &mut QuadContext<'_, '_>,
        options: QuadOptions,
    ) -> QuadResult {
        let mut trace =
            browser_tracing::span("compositor.draw", "Compositor.Draw.AppendRenderPassQuads");
        let mut result = QuadResult::default();
        while let Some(entry) = context.current_entry() {
            result.positions += 1;
            let mut append_data = AppendQuadsData::default();
            match entry {
                QuadEntry::TargetSurface { target } => {
                    result.target_surfaces += 1;
                    if options.output_frame_data && context.target_has_copy_request(target) {
                        context.take_target_copy_requests(target);
                        result.copy_request_surfaces += 1;
                    }
                    if options.throttling_enabled {
                        context.process_target_for_throttling(target);
                    }
                }
                QuadEntry::ContributingSurface { surface, target } => {
                    result.contributing_surfaces += 1;
                    if options.output_frame_data {
                        if context.contributing_surface_should_append(surface) {
                            append_data = context.append_contributing_surface(surface, target);
                            result.appended_surfaces += 1;
                        }
                    }
                }
                QuadEntry::Layer { layer, target } => {
                    result.layers += 1;
                    if result.tracked_element_class != TrackedElementClass::NeedsOcclusion {
                        result.tracked_element_class = result
                            .tracked_element_class
                            .max(context.classify_tracked_elements(layer));
                    }
                    let will_draw = context.prepare_layer(layer);
                    if will_draw {
                        result.appended_layers += 1;
                        if options.output_frame_data {
                            append_data = context.append_layer(layer, target);
                        }
                    } else {
                        result.skipped_layers += 1;
                    }

                    if !options.output_frame_data
                        && will_draw
                        && context.layer_has_missing_tiles(layer)
                        && context.layer_is_animating(layer)
                    {
                        result.have_missing_animated_tiles = true;
                    }
                    if context.layer_checkerboarded_needs_record(layer) {
                        result.checkerboarded_needs_record = true;
                    }
                    if !will_draw && options.throttling_enabled {
                        context.process_layer_not_to_draw(layer);
                    }
                    if options.output_frame_data {
                        context.record_visible_content(
                            append_data.visible_layer_area,
                            append_data.approximated_visible_content_area,
                        );
                        result.frame_data.num_missing_tiles += append_data.num_missing_tiles;
                        if append_data.num_missing_tiles > 0 && context.layer_is_animating(layer) {
                            result.have_missing_animated_tiles = true;
                        }
                    }
                    if options.ui_tree {
                        context.accumulate_invalidated_area(layer);
                    }
                }
            }
            if options.output_frame_data {
                merge_frame_data(&mut result.frame_data, append_data);
            }
            context.advance();
        }
        trace.set("positions", result.positions as f64);
        trace.set("layers", result.layers as f64);
        trace.set("target_surfaces", result.target_surfaces as f64);
        trace.set("contributing_surfaces", result.contributing_surfaces as f64);
        trace.set("copy_request_surfaces", result.copy_request_surfaces as f64);
        trace.set("appended_layers", result.appended_layers as f64);
        trace.set("skipped_layers", result.skipped_layers as f64);
        trace.set("appended_surfaces", result.appended_surfaces as f64);
        trace.set("missing_tiles", result.frame_data.num_missing_tiles as f64);
        result
    }
}
