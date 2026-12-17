//! The values of a `<select>` menu-list popup the Page's ChromeClient opens
//! (ChromeClient::OpenPopupMenu → InternalPopupMenu, then
//! ChromeClient::OpenPagePopup with the InternalPopupMenu as its
//! PagePopupClient).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/html/forms/internal_popup_menu.cc:322-458 (WriteDocument: the
//! `window.dialogArguments` the popup document is built from) and 550-594
//! (AddOption / AddOptGroup / AddSeparator), core/page/popup_menu.h
//! (ShowEventType). The embedder builds the popup Page's document from
//! these values; it never reads the owner Document.

/// PopupMenu::ShowEventType (popup_menu.h): how the popup was requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupMenuShowEventType {
    kTouch,
    kOther,
}

/// The kind of one `children` entry of InternalPopupMenu::WriteDocument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupMenuItemType {
    /// InternalPopupMenu::AddOption (internal_popup_menu.cc:550-566).
    Option,
    /// InternalPopupMenu::AddOptGroup (internal_popup_menu.cc:568-581).
    OptGroup,
    /// InternalPopupMenu::AddSeparator (internal_popup_menu.cc:583-594).
    Separator,
}

/// One entry of HTMLSelectElement::GetListItems as InternalPopupMenu
/// serializes it. `list_index` is the entry's list index (AddOption's
/// `value`), which the popup hands back to
/// HTMLSelectElement::SelectOptionByPopup.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupMenuItem {
    pub item_type: PopupMenuItemType,
    pub list_index: i32,
    /// HTMLOptionElement::DisplayLabel / HTMLOptGroupElement::GroupLabelText.
    pub label: String,
    pub title: String,
    pub aria_label: String,
    /// Element::IsDisabledFormControl.
    pub disabled: bool,
    /// The entry is a child of the preceding optgroup
    /// (ItemIterationContext::StartGroupChildren / FinishGroupIfNecessary).
    pub in_group: bool,
}

/// HTMLSelectElement::VisibleBoundsInLocalRoot in CSS pixels of the local
/// root's viewport (WriteDocument's anchorRectInScreen before
/// ChromeClient::LocalRootToScreenDIPs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PopupMenuAnchor {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// ChromeClient::OpenPopupMenu for the menu-list `select` of `document`,
/// with what InternalPopupMenu::WriteDocument hands the popup document.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupMenuRequest {
    /// The DOM owner identity of the select's Document.
    pub document: u128,
    /// The select's node id in that Document.
    pub select: u64,
    /// HTMLSelectElement::SelectedListIndex (internal_popup_menu.cc:414).
    pub selected_index: i32,
    pub items: Vec<PopupMenuItem>,
    pub anchor: PopupMenuAnchor,
    /// !ComputedStyle::IsLeftToRightDirection (internal_popup_menu.cc:447).
    pub is_rtl: bool,
    /// The owner's computed font size, in CSS pixels (ItemIterationContext's
    /// base font, internal_popup_menu.cc:224-252).
    pub font_size: f64,
    pub show_type: PopupMenuShowEventType,
}

/// How a PagePopup the embedder owns closed, as its PagePopupClient hears
/// it: PagePopupController::setValueAndClosePopup
/// (InternalPopupMenu::SetValueAndClosePopup, internal_popup_menu.cc:
/// 625-670) or closePopup / WebPagePopupImpl::Cancel
/// (InternalPopupMenu::CancelPopup, internal_popup_menu.cc:699-704).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupMenuClose {
    /// The user picked the entry at `list_index`; `is_keyboard_event` when
    /// the pick came from the keyboard (no `mouseup` is dispatched then).
    SetValue {
        list_index: i32,
        is_keyboard_event: bool,
    },
    /// The popup closed without a pick.
    Cancel,
}
