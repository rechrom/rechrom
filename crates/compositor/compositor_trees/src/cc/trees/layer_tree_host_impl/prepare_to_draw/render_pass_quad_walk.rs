//! Ordered layer/effect-tree walk that appends render-pass quads.
//!
//! LayerTreeHostImpl::CalculateRenderPasses (cc/trees/layer_tree_host_impl.cc:
//! 1238-1420) over the resident layer tree; this module owns traversal,
//! branching, aggregation and performance
//! attribution for the hot quad-building loop.

use super::RenderPassQuadWalkAdapter;
use crate::cc::layers::append_quads_data::AppendQuadsData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderPassQuadWalkState {
    Layer,
    TargetSurface,
    ContributingSurface,
}

#[derive(Clone, Copy, Debug)]
pub struct RenderPassQuadWalkEntry<Surface, Layer> {
    pub state: RenderPassQuadWalkState,
    pub target_surface: Surface,
    pub current_surface: Option<Surface>,
    pub current_layer: Option<Layer>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrackedElementClass {
    #[default]
    None,
    Present,
    NeedsOcclusion,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderPassQuadWalkOptions {
    pub output_frame_data: bool,
    pub throttling_enabled: bool,
    pub ui_tree: bool,
}

#[derive(Clone, Debug)]
pub struct RenderPassQuadWalkResult<SurfaceId> {
    pub frame_data: AppendQuadsData<SurfaceId>,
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

impl<SurfaceId> Default for RenderPassQuadWalkResult<SurfaceId> {
    fn default() -> Self {
        Self {
            frame_data: AppendQuadsData::default(),
            tracked_element_class: TrackedElementClass::None,
            have_missing_animated_tiles: false,
            checkerboarded_needs_record: false,
            positions: 0,
            layers: 0,
            target_surfaces: 0,
            contributing_surfaces: 0,
            copy_request_surfaces: 0,
            appended_layers: 0,
            skipped_layers: 0,
            appended_surfaces: 0,
        }
    }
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

pub fn AppendRenderPassQuads(
    context: &mut RenderPassQuadWalkAdapter<'_, '_>,
    options: RenderPassQuadWalkOptions,
) -> RenderPassQuadWalkResult<crate::runtime::owner_types::SurfaceId> {
    let mut trace =
        browser_tracing::span("compositor.draw", "Compositor.Draw.AppendRenderPassQuads");
    let mut result = RenderPassQuadWalkResult::default();
    while let Some(entry) = context.current_entry() {
        result.positions += 1;
        let mut append_data = AppendQuadsData::default();
        match entry.state {
            RenderPassQuadWalkState::TargetSurface => {
                result.target_surfaces += 1;
                if options.output_frame_data
                    && context.target_has_copy_request(entry.target_surface)
                {
                    context.take_target_copy_requests(entry.target_surface);
                    result.copy_request_surfaces += 1;
                }
                if options.throttling_enabled {
                    context.process_target_for_throttling(entry.target_surface);
                }
            }
            RenderPassQuadWalkState::ContributingSurface => {
                result.contributing_surfaces += 1;
                if options.output_frame_data {
                    let surface = entry
                        .current_surface
                        .expect("contributing-surface walk entry");
                    if context.contributing_surface_should_append(surface) {
                        append_data =
                            context.append_contributing_surface(surface, entry.target_surface);
                        result.appended_surfaces += 1;
                    }
                }
            }
            RenderPassQuadWalkState::Layer => {
                result.layers += 1;
                let layer = entry.current_layer.expect("layer walk entry");
                if result.tracked_element_class != TrackedElementClass::NeedsOcclusion {
                    result.tracked_element_class = result
                        .tracked_element_class
                        .max(context.classify_tracked_elements(layer));
                }
                let will_draw = context.layer_will_draw(layer);
                if will_draw {
                    result.appended_layers += 1;
                    context.record_will_draw_layer(layer);
                    context.notify_layer_known_resources(layer);
                    if options.output_frame_data {
                        append_data = context.append_layer(layer, entry.target_surface);
                    }
                } else {
                    result.skipped_layers += 1;
                }

                let layer_animating = context.layer_is_animating(layer);
                if !options.output_frame_data
                    && will_draw
                    && context.layer_has_missing_tiles(layer)
                    && layer_animating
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

