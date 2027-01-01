// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/node.cc:3407-3469
// Node::DefaultEventHandler's input-specific middle-click branch.
// Document-owned click activation lives in dom::default_actions.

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
