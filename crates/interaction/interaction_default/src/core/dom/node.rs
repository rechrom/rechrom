// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/node.cc:3407-3469
// (Node::DefaultEventHandler's click and middle-click branches).
//
// The node itself is the one `dom::Node`; DefaultActionsUnit dispatches
// Node::DefaultEventHandler over the live DOM owner
// (src/default_actions_unit.rs). Only the two decisions it shares with the
// element classes live here.

use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;

// Source: node.cc:3439-3446: a primary-button-1 mousedown starts middle-click
// autoscroll when the feature is enabled.
pub fn IsMiddleClickAutoscrollMouseDown(
    enabled: bool,
    kind: &str,
    mouse: bool,
    button: Option<i16>,
) -> bool {
    enabled && kind == "mousedown" && mouse && button == Some(1)
}

// Source: node.cc:3420-3426. The synchronous DOMActivate dispatch reports
// whether it was canceled; a canceled activation marks the click handled.
pub fn HandleClickDefaultAction(dispatch: impl FnOnce() -> DispatchEventResult) -> bool {
    dispatch() != DispatchEventResult::kNotCanceled
}
