//! Project a resolved hit into the target frame's injected cursor engine.
//! Native window cursor creation stays with the host.

pub use interaction_hit_testing::core::dom::node::ResidentCursorImageFailure;
pub use interaction_hit_testing::prepared::{
    PointerHitResult as ResidentCursorHitResult, ResidentCursorError,
};

/// ChromeClient::GetScreenInfo/GetScreenInfos values and the preferred color
/// scheme cursor selection reads (event_handler.cc:668-687;
/// render_widget_host_view_base.cc:526-530,948): Page facts every frame's
/// view lends (`PageViewState::cursor_screen_info`), defined in the output
/// leaf.
pub use interaction_output::core::input::cursor_values::{
    CursorScreenInfo, ResidentCursorHostMetrics,
};

/// Reuse the canonical hit. Release the frame's scroll slot before the
/// injected implementation can reenter the widget.
pub fn SelectEventHandlerCursor(
    interaction: &crate::frame::Interaction<'_>,
    location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
    result: &ResidentCursorHitResult,
    screen: CursorScreenInfo,
    image_failures: &mut Vec<ResidentCursorImageFailure>,
) -> Result<Option<crate::cursor::Cursor>, ResidentCursorError> {
    let Some(handling) = interaction.units.components.handling.as_deref() else {
        return Ok(None);
    };
    let manager = interaction
        .units
        .scrolling
        .native_scroll
        .borrow()
        .as_ref()
        .map(|scroll| scroll.ScrollManager());
    let owners = interaction.SourceInputOwners();
    handling.SelectCursor(interaction_event_handling::CursorInput {
        location,
        result,
        screen,
        scroll_manager: manager.as_deref(),
        has_mouse_capture: owners.event_handler.HasCapturingMouseEventsElement(),
        mouse_pressed: owners.mouse.MousePressed(),
        mouse_down_may_start_select: owners.MouseDownMayStartSelect(),
        mouse_down_may_start_drag: owners.mouse.MouseDownMayStartDrag(),
        accessibility_scale_factor: owners.event_handler.CursorAccessibilityScaleFactor(),
        image_failures,
    })
}
