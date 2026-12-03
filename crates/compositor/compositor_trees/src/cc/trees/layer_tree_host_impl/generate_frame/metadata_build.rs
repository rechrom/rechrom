//! Compositor and browser render-frame metadata build pipelines.

use super::{CompositorMetadataAdapter, RenderMetadataAdapter};
use crate::cc::trees::render_frame_metadata::RenderFrameMetadata;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompositorMetadataStats {
    pub client_frame_token: bool,
    pub client_tracked_rects: bool,
    pub included_screenshot_destination: bool,
    pub consumed_screenshot_destination: bool,
}

pub fn BuildCompositorMetadata(
    context: &mut CompositorMetadataAdapter<'_, '_>,
) -> (viz_common::compositor_frame_metadata::CompositorFrameMetadata<viz_common::SoftwareMetadataValues>, CompositorMetadataStats) {
    let mut trace = browser_tracing::span(
        "compositor.frame",
        "Compositor.Frame.BuildCompositorMetadata",
    );
    let mut metadata = context.new_metadata();
    let trees_in_viz = context.trees_in_viz_process();
    if trees_in_viz {
        context.set_client_frame_token(&mut metadata);
    } else {
        context.increment_and_set_frame_token(&mut metadata);
    }
    context.populate_viewport_fields(&mut metadata);
    context.register_presentation_callbacks(&mut metadata);
    context.populate_activity_fields(&mut metadata);
    context.copy_referenced_surfaces(&mut metadata);
    context.populate_page_scale_and_browser_controls(&mut metadata);
    context.populate_root_scroll_display_and_mobile(&mut metadata);
    context.populate_delegated_ink(&mut metadata);
    context.populate_capture_bounds(&mut metadata);
    if trees_in_viz {
        context.copy_client_tracked_element_rects(&mut metadata);
    } else {
        context.collect_tracked_element_rects(&mut metadata);
    }
    let screenshot = context.has_screenshot_destination();
    let mut consumed_screenshot = false;
    if screenshot {
        context.set_screenshot_destination(&mut metadata);
        if !context.trees_in_viz_client_process() {
            context.clear_screenshot_destination();
            consumed_screenshot = true;
        }
    }
    context.populate_draw_mode(&mut metadata);
    let stats = CompositorMetadataStats {
        client_frame_token: trees_in_viz,
        client_tracked_rects: trees_in_viz,
        included_screenshot_destination: screenshot,
        consumed_screenshot_destination: consumed_screenshot,
    };
    trace.set("client_frame_token", trees_in_viz as u8 as f64);
    trace.set("client_tracked_rects", trees_in_viz as u8 as f64);
    trace.set("screenshot_destination", screenshot as u8 as f64);
    trace.set(
        "consumed_screenshot_destination",
        consumed_screenshot as u8 as f64,
    );
    (metadata, stats)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackedElementStatus {
    #[default]
    None,
    Present,
    NeedsOcclusion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderMetadataStats {
    pub collected_tracked_elements: bool,
    pub tracked_elements_need_occlusion: bool,
    pub vertical_scroll_direction_changed: bool,
    pub requested_new_local_surface_id: bool,
    pub allocated_local_surface_id: bool,
    pub attached_local_surface_id: bool,
}

pub fn BuildRenderMetadata(
    context: &mut RenderMetadataAdapter<'_, '_>,
) -> (RenderFrameMetadata<crate::CompositorHostTypes>, RenderMetadataStats) {
    let mut trace =
        browser_tracing::span("compositor.frame", "Compositor.Frame.BuildRenderMetadata");
    let mut metadata = context.new_metadata();
    context.populate_base_fields(&mut metadata);
    let tracked_status = context.tracked_element_status();
    let collected_tracked_elements = tracked_status != TrackedElementStatus::None;
    let tracked_elements_need_occlusion = tracked_status == TrackedElementStatus::NeedsOcclusion;
    if collected_tracked_elements {
        context.collect_tracked_element_rects(&mut metadata, tracked_elements_need_occlusion);
    }

    let mut vertical_scroll_direction_changed = false;
    let mut requested_new_local_surface_id = false;
    if context.has_previous_metadata() {
        vertical_scroll_direction_changed = context.update_vertical_scroll_direction(&mut metadata);
        requested_new_local_surface_id =
            context.previous_metadata_requires_new_local_surface_id(&metadata);
    }

    let mut allocated_local_surface_id = false;
    let current_surface_is_valid = context.current_local_surface_id_is_valid();
    if current_surface_is_valid {
        if requested_new_local_surface_id && !context.trees_in_viz_process() {
            context.allocate_local_surface_id();
            allocated_local_surface_id = true;
        }
        context.set_current_local_surface_id(&mut metadata);
    }
    context.set_primary_main_frame_item_sequence_number(&mut metadata);

    let stats = RenderMetadataStats {
        collected_tracked_elements,
        tracked_elements_need_occlusion,
        vertical_scroll_direction_changed,
        requested_new_local_surface_id,
        allocated_local_surface_id,
        attached_local_surface_id: current_surface_is_valid,
    };
    trace.set(
        "tracked_elements",
        stats.collected_tracked_elements as u8 as f64,
    );
    trace.set(
        "vertical_scroll_direction_changed",
        stats.vertical_scroll_direction_changed as u8 as f64,
    );
    trace.set(
        "allocated_local_surface_id",
        stats.allocated_local_surface_id as u8 as f64,
    );
    (metadata, stats)
}

