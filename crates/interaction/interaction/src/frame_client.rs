//! The services one frame provides to Interaction, grouped as Blink's frame
//! code reaches them: LocalFrameView (geometry, scrolling areas, hit-test
//! lifecycle, coordinates), LocalFrame (focus, selection, forms, navigation,
//! frame tree) and ChromeClient (cursor, tooltips, autoscroll and widget
//! effects). The embedder implements the leaf traits once, on one
//! frame-scoped type; these supertraits name the groups.
#![allow(non_snake_case)]

/// Blink LocalFrameView as Interaction reaches it.
pub trait FrameViewServices:
    crate::hit_testing_unit::pointer_hit_test::PagePointerGeometry
    + interaction_event_handling::event_handling_unit::mouse_frame_geometry::MouseFrameGeometry
    + interaction_hit_testing::resident::query_services::ResidentQueryViewport
    + interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries
    + crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControls
    + interaction_scrolling::core::frame::local_frame_scroll::LocalFrameScrollHost
    + interaction_scrolling::core::frame::local_frame_scroll::ProgrammaticScrollFrameHost
    + interaction_event_handling::core::frame::local_frame_view::LocalFrameViewScrollableAreas
    + crate::event_handling_unit::event_handler_frame::PageEventHandlerHitTestLifecycle
    + crate::event_handling_unit::event_handler_frame::PageEventHandlerCoordinates
{
}
impl<T> FrameViewServices for T where
    T: crate::hit_testing_unit::pointer_hit_test::PagePointerGeometry
        + interaction_event_handling::event_handling_unit::mouse_frame_geometry::MouseFrameGeometry
        + interaction_hit_testing::resident::query_services::ResidentQueryViewport
        + interaction_hit_testing::resident::editing_positions::ResidentEditingPositionQueries
        + crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControls
        + interaction_scrolling::core::frame::local_frame_scroll::LocalFrameScrollHost
        + interaction_scrolling::core::frame::local_frame_scroll::ProgrammaticScrollFrameHost
        + interaction_event_handling::core::frame::local_frame_view::LocalFrameViewScrollableAreas
        + crate::event_handling_unit::event_handler_frame::PageEventHandlerHitTestLifecycle
        + crate::event_handling_unit::event_handler_frame::PageEventHandlerCoordinates
{
}

/// Blink LocalFrame as Interaction reaches it.
pub trait FrameServices:
    interaction_focus::core::frame::local_frame_focus::LocalFrameFocusHost
    + crate::focus_unit::FrameFocusEmbedder
    + interaction_editing::core::editing::local_frame_selection::PageFrameSelectionHost
    + interaction_default::default_actions_unit::select_control::SelectControlHost
    + crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameDomain
    + crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameInputClient
    + interaction_event_dispatch::core::input::event_handling_util::FrameStability
    + interaction_default::default_actions_unit::FormNavigationPreparation
    + interaction_default::core::html::html_anchor_element::AnchorNavigationHost
    + interaction_default::core::loader::frame_load_request::FrameLoadRequestEnvironment
    + interaction_default::core::html::anchor_element_utils::AnchorNavigationApi
    + interaction_default::default_actions_unit::popup_lifecycle::PopupLifecycleServices
{
}
impl<T> FrameServices for T where
    T: interaction_focus::core::frame::local_frame_focus::LocalFrameFocusHost
        + crate::focus_unit::FrameFocusEmbedder
        + interaction_editing::core::editing::local_frame_selection::PageFrameSelectionHost
        + interaction_default::default_actions_unit::select_control::SelectControlHost
        + crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameDomain
        + crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameInputClient
        + interaction_event_dispatch::core::input::event_handling_util::FrameStability
        + interaction_default::default_actions_unit::FormNavigationPreparation
        + interaction_default::core::html::html_anchor_element::AnchorNavigationHost
        + interaction_default::core::loader::frame_load_request::FrameLoadRequestEnvironment
        + interaction_default::core::html::anchor_element_utils::AnchorNavigationApi
        + interaction_default::default_actions_unit::popup_lifecycle::PopupLifecycleServices
{
}

/// Blink ChromeClient as Interaction reaches it (through the local root's
/// widget for InteractionHost).
pub trait ChromeClient:
    crate::event_handling_unit::event_handler_frame::PageEventHandlerChromeClient
    + crate::event_handling_unit::event_handler_frame::PageEventHandlerCursorClient
    + interaction_default::core::page::autoscroll_controller::AutoscrollFrame
    + crate::native_interaction::InteractionHost
{
}
impl<T> ChromeClient for T where
    T: crate::event_handling_unit::event_handler_frame::PageEventHandlerChromeClient
        + crate::event_handling_unit::event_handler_frame::PageEventHandlerCursorClient
        + interaction_default::core::page::autoscroll_controller::AutoscrollFrame
        + crate::native_interaction::InteractionHost
{
}

/// Everything one frame provides to Interaction.
pub trait LocalFrameClient: FrameViewServices + FrameServices + ChromeClient {}
impl<T: FrameViewServices + FrameServices + ChromeClient> LocalFrameClient for T {}
