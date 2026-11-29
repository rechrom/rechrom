//! Native select effects outside the DOM/default-action owner. The embedding
//! lends one current Document's original layout and host services per call.
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use std::rc::Rc;

/// The AXObjectCache notifications leave as OutputUnit effects
/// (`ChromeEffect::ControlAccessibility`).
pub use interaction_output::ControlAccessibilityNotification as SelectAccessibilityNotification;
/// ExistingAXObjectCache is genuinely optional in Chromium. An absent client
/// is represented at the source gate, rather than a successful notification.
pub trait SelectAccessibilityClient {
    fn Notify(&self, document: u128, notification: SelectAccessibilityNotification);
}
pub trait NativeSelectPopupClient {
    fn UpdateFromElement(&self, document: u128, select: u64);
}
pub trait FormToolClient {
    fn CancelActiveScriptTool(&self, document: u128, form: u64);
}
/// What the select and form default actions still borrow from the frame for
/// the current turn (layout facts, a locale string, the AXObjectCache gate),
/// the user-interaction task runner, and the two Layout requests. Their
/// outputs (popup update, accessibility notifications, selection-changed,
/// form reset and form-state notices) are OutputUnit effects.
pub trait SelectControlHost: dom::attribute_lifecycle::SelectControlLifecycle {
    fn PostUserInteractionTask(&self, task: Box<dyn FnOnce()>);
    fn ScrollOptionIntoView(&self, select: u64, option: u64);
    fn HasLayoutObject(&self, node: u64) -> bool;
    fn HasLayoutBox(&self, node: u64) -> bool;
    fn SetInnerModifiedStyleOutsideStyleRecalc(&self, inner: u64, style: Persistent<ComputedStyle>);
    /// Document::ExistingAXObjectCache() is not null.
    fn HasExistingAXObjectCache(&self) -> bool;
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
}
