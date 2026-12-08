//! The services one frame provides to Interaction, grouped as Blink's frame
//! code reaches them: LocalFrameView (geometry, scrolling areas, hit-test
//! lifecycle, coordinates), LocalFrame (focus, selection, forms, navigation,
//! frame tree) and ChromeClient (cursor, tooltips, autoscroll and widget
//! effects). The embedder implements the leaf traits once, on one
//! frame-scoped type; these supertraits name the groups.
#![allow(non_snake_case)]

/// Blink LocalFrameView as Interaction reaches it.
pub trait FrameViewServices:
    interaction_event_handling::event_handling_unit::mouse_frame_geometry::MouseFrameGeometry
    + crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControls
    + interaction_scrolling::core::frame::local_frame_scroll::LocalFrameScrollHost
{
}
impl<T> FrameViewServices for T where
    T: interaction_event_handling::event_handling_unit::mouse_frame_geometry::MouseFrameGeometry
        + crate::scrolling_unit::pointer_scroll_controls::PagePointerScrollControls
        + interaction_scrolling::core::frame::local_frame_scroll::LocalFrameScrollHost
{
}

/// Blink LocalFrame as Interaction reaches it.
pub trait FrameServices:
    interaction_focus::core::frame::local_frame_focus::LocalFrameFocusHost
    + interaction_editing::core::editing::local_frame_selection::PageFrameSelectionHost
    + interaction_default::default_actions_unit::FormNavigationPreparation
    + interaction_default::core::html::html_anchor_element::AnchorNavigationHost
    + interaction_default::core::loader::frame_load_request::FrameLoadRequestEnvironment
    + interaction_default::core::html::anchor_element_utils::AnchorNavigationApi
{
}
impl<T> FrameServices for T where
    T: interaction_focus::core::frame::local_frame_focus::LocalFrameFocusHost
        + interaction_editing::core::editing::local_frame_selection::PageFrameSelectionHost
        + interaction_default::default_actions_unit::FormNavigationPreparation
        + interaction_default::core::html::html_anchor_element::AnchorNavigationHost
        + interaction_default::core::loader::frame_load_request::FrameLoadRequestEnvironment
        + interaction_default::core::html::anchor_element_utils::AnchorNavigationApi
{
}

/// Blink ChromeClient as Interaction reaches it (through the local root's
/// widget for InteractionHost).
pub trait ChromeClient:
    crate::event_handling_unit::event_handler_frame::PageEventHandlerChromeClient
    + crate::native_interaction::InteractionHost
{
}
impl<T> ChromeClient for T where
    T: crate::event_handling_unit::event_handler_frame::PageEventHandlerChromeClient
        + crate::native_interaction::InteractionHost
{
}

/// Everything one frame provides to Interaction.
pub trait LocalFrameClient: FrameViewServices + FrameServices + ChromeClient {}
impl<T: FrameViewServices + FrameServices + ChromeClient> LocalFrameClient for T {}
