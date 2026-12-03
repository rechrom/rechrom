//! WebAPI topic: Blink core/navigation_api (Navigation, NavigateEvent,
//! NavigationHistoryEntry, NavigationTransition, ...) and core/frame History
//! (crate `interaction_default`).

pub use interaction_default::core::frame::history::History;
pub use interaction_default::core::navigation_api::navigation_api::NavigationApiEnvironment;
pub use interaction_default::core::navigation_api::navigate_event::{
    NavigateEventConstructorInit, NavigateEventData, NavigateEventOwner,
    NavigateEventSourceElement, NavigationController, NavigationFocusReset, NavigationHandler,
    NavigationHistoryBehavior, NavigationInterceptOptions, NavigationNavigateOptions,
    NavigationScrollBehavior,
};
pub use interaction_default::core::navigation_api::navigation_activation::NavigationActivation;
pub use interaction_default::core::navigation_api::navigation_api::{
    NavigationApi, NavigationOptions, NavigationReloadOptions,
    NavigationRestoreCallback, NavigationType,
};
pub use interaction_default::core::navigation_api::navigation_api_method_tracker::NavigationResult;
pub use interaction_default::core::navigation_api::navigation_current_entry_change_event::NavigationCurrentEntryChangeEvent;
pub use interaction_default::core::navigation_api::navigation_destination::NavigationDestination;
pub use interaction_default::core::navigation_api::navigation_history_entry::NavigationHistoryEntryOwner;
pub use interaction_default::core::navigation_api::navigation_transition::NavigationTransitionOwner;
