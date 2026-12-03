//! View-transition request handling while compositor-frame metadata is built.

use super::FrameViewTransitionRequestAdapter;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewTransitionRequestResult {
    pub requests_visited: usize,
    pub directives_appended: usize,
    pub processed_notifications: usize,
    pub has_animate_renderer: bool,
    pub delay_layer_tree_view_deletion: bool,
    pub used_embedded_directives: bool,
}

pub fn ProcessViewTransitionRequests(
    context: &mut FrameViewTransitionRequestAdapter<'_, '_>,
) -> ViewTransitionRequestResult {
    let mut trace = browser_tracing::span(
        "compositor.frame",
        "Compositor.Frame.ProcessViewTransitionRequests",
    );
    let mut result = ViewTransitionRequestResult::default();
    result.used_embedded_directives = context.embeds_transition_directives();
    if result.used_embedded_directives {
        context.prepare_embedded_requests();
        let count = context.embedded_request_count();
        let resourceless = context.resourceless_draw();
        for index in 0..count {
            result.requests_visited += 1;
            if resourceless {
                context.notify_embedded_request_processed(index);
                result.processed_notifications += 1;
                continue;
            }
            context.append_embedded_directive(index);
            result.directives_appended += 1;
            if context.embedded_request_delays_deletion(index) {
                context.notify_embedded_request_processed(index);
                result.processed_notifications += 1;
                result.delay_layer_tree_view_deletion = true;
                result.has_animate_renderer |= context.embedded_request_animates_renderer(index);
            }
        }
    } else {
        let count = context.resident_request_count();
        if count > 0 {
            context.mark_draw_properties_dirty();
        }
        for index in 0..count {
            result.requests_visited += 1;
            if context.resident_request_delays_deletion(index) {
                let animate = context.resident_request_animates_renderer(index);
                context.notify_resident_request_processed(index);
                result.processed_notifications += 1;
                result.delay_layer_tree_view_deletion = true;
                result.has_animate_renderer |= animate;
            }
        }
    }
    trace.set("requests_visited", result.requests_visited as f64);
    trace.set("directives_appended", result.directives_appended as f64);
    trace.set(
        "processed_notifications",
        result.processed_notifications as f64,
    );
    trace.set(
        "has_animate_renderer",
        result.has_animate_renderer as u8 as f64,
    );
    trace.set(
        "delay_layer_tree_view_deletion",
        result.delay_layer_tree_view_deletion as u8 as f64,
    );
    result
}

