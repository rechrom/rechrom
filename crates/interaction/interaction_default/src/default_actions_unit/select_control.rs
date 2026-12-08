//! Native select effects outside the DOM/default-action owner. The embedding
//! lends one current Document's original layout and host services per call.
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use std::rc::Rc;

/// The AXObjectCache notifications leave as OutputUnit effects
/// (`ChromeEffect::ControlAccessibility`).
pub use interaction_output::ControlAccessibilityNotification as SelectAccessibilityNotification;
/// What the select and form default actions still borrow from the frame for
/// the current turn (a locale string, the AXObjectCache gate), the
/// user-interaction task runner, and the two Layout requests. The
/// LayoutObject / LayoutBox facts are read from the frame's FrameView
/// (`DefaultActionState::SetSelectControlHost`). Their outputs (popup
/// update, accessibility notifications, selection-changed, form reset and
/// form-state notices) are OutputUnit effects.
// Kept: Blink-virtual facet below the facade (the frame's FrameScheduler,
// FrameHost Layout doors and ChromeClient as SelectType reaches them);
// implemented by the Interaction facade over those doors.
pub trait SelectControlHost {
    fn PostUserInteractionTask(&self, task: Box<dyn FnOnce()>);
    fn ScrollOptionIntoView(&self, select: u64, option: u64);
    fn SetInnerModifiedStyleOutsideStyleRecalc(&self, inner: u64, style: Persistent<ComputedStyle>);
    /// Document::ExistingAXObjectCache() is not null.
    fn HasExistingAXObjectCache(&self) -> bool;
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
}
