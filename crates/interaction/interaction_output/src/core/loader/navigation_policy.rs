// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/loader/navigation_policy.h:38-47
// Source: core/loader/navigation_policy.cc:51-92,136-163
//
// The navigation values the upward LocalFrameClient and the FrameLoadRequest
// it carries name, defined in the output leaf so every Interaction package
// can name them; `interaction_default::core::loader::navigation_policy`
// re-exports them.
#![allow(non_camel_case_types)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationPolicy {
    kNavigationPolicyDownload,
    kNavigationPolicyCurrentTab,
    kNavigationPolicyNewBackgroundTab,
    kNavigationPolicyNewForegroundTab,
    kNavigationPolicyNewWindow,
    kNavigationPolicyNewPopup,
    kNavigationPolicyPictureInPicture,
    kNavigationPolicySplitView,
}

/// Source DynamicTo<MouseEvent>/KeyboardEvent/GestureEvent scalar projection.
/// Keyboard/gesture simulated clicks supply button 0. None is a failed cast.
#[derive(Clone, Copy, Default)]
pub struct NavigationEventModifiers {
    pub button: i16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}
