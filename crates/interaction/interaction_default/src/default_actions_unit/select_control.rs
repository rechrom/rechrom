//! Native select effects outside the DOM/default-action owner. The embedding
//! lends one current Document's original layout and host services per call.
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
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
// Kept: Blink FrameScheduler / LocalFrameView / ChromeClient SelectType reaches (select_type.cc), impl in interaction (default_actions_unit/select_controls).
pub trait SelectControlHost {
    fn PostUserInteractionTask(&self, task: Box<dyn FnOnce()>);
    fn ScrollOptionIntoView(&self, select: u64, option: u64);
    fn SetInnerModifiedStyleOutsideStyleRecalc(&self, inner: u64, style: Persistent<ComputedStyle>);
    /// Document::ExistingAXObjectCache() is not null.
    fn HasExistingAXObjectCache(&self) -> bool;
    fn TextSettings(&self) -> Option<InteractionTextSettings>;
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
    /// Document::UpdateStyleAndLayoutForNode(select_, kPagePopup)
    /// (select_type.cc:828-829), through the frame's lifecycle door.
    fn UpdateStyleAndLayoutForPopup(&self);
    /// document.GetPage()->GetChromeClient().HasOpenedPopup()
    /// (select_type.cc:797-798).
    fn HasOpenedPopup(&self) -> bool;
    /// chrome_client.OpenPopupMenu(*document.GetFrame(), *select_) and
    /// popup_->Show(type) (select_type.cc:831-852): false for a null popup.
    fn OpenPopupMenu(&self, request: interaction_output::core::page::popup_menu::PopupMenuRequest) -> bool;
    /// popup_->Hide() (select_type.cc:870-871) → InternalPopupMenu::
    /// CancelPopup's ChromeClient::ClosePagePopup.
    fn ClosePopupMenu(&self, document: u128, select: u64);
}
