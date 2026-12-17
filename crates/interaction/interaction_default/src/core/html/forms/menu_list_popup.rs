// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source select_type.cc:455-591,728-759,773-899,987-989;
// html_select_element.cc:1683-1730; internal_popup_menu.cc:625-704.
// The menu-list popup of a <select>: its picker policies, the
// MenuListSelectType popup lifecycle (ShowPopup / HidePopup / PopupDidHide)
// and the InternalPopupMenu (PagePopupClient) callbacks the embedder's popup
// Page answers with. ChromeClient::OpenPopupMenu opens the popup as an
// embedder-owned Page (the SelectControlHost's ChromeClient door); the
// popup's close returns as `InteractionMutation::PopupMenuDidClose`. The
// appearance:base-select popover picker is not opened here yet.

use super::html_select_element::{HTMLSelectElement, USER_SELECTION_FLAGS};
use super::select_type::SelectEvent;
use super::type_ahead::TypeAhead;
use crate::default_actions_unit::input_types::PageSelectOperations;
use interaction_output::core::page::popup_menu::{
    PopupMenuClose, PopupMenuRequest, PopupMenuShowEventType,
};
use layout_style::style::menu_list_inner_style::MenuListPopupTheme;

pub struct MenuListPopup;
impl MenuListPopup {
    // Source select_type.cc:728-741. A missing computed picker style uses
    // the scalar cache produced before display:none discarded that style.
    pub fn IsAppearanceBasePickerWithFacts(
        host_base: bool,
        computed_support: Option<bool>,
        cached_base: bool,
    ) -> bool {
        host_base && computed_support.unwrap_or(cached_base)
    }
    // Source select_type.cc:744-759. Share the source pure policy with the
    // borrowed TypeAhead transaction, without constructing a popup host.
    pub fn PickerIsPopoverWithFacts(base_picker: bool, multiple: bool, android: bool) -> bool {
        base_picker || multiple && !android
    }

    /// MenuListSelectType::ShouldOpenPopupForKeyDownEvent
    /// (select_type.cc:538-566).
    pub(crate) fn ShouldOpenPopupForKeyDownEvent(
        owner: &PageSelectOperations<'_, '_>,
        event: &SelectEvent,
    ) -> bool {
        if owner.SpatialNavigationEnabled() {
            return false;
        }
        // We shouldn't try to open the popup again if the popup is already
        // open (crbug.com/487577797).
        if owner.PopupIsVisible() {
            return false;
        }
        let key = event.key.as_str();
        let vertical = key == "ArrowDown" || key == "ArrowUp";
        if owner.IsAppearanceBase() && (vertical || key == "ArrowLeft" || key == "ArrowRight") {
            return true;
        }
        (MenuListPopupTheme::PopsMenuByArrowKeys() && vertical)
            || (vertical && event.alt)
            || (!event.alt && !event.ctrl && key == "F4")
    }

    /// MenuListSelectType::ShouldOpenPopupForKeyPressEvent
    /// (select_type.cc:568-574).
    pub(crate) fn ShouldOpenPopupForKeyPressEvent(type_ahead: &TypeAhead, event: &SelectEvent) -> bool {
        (event.key_code == i32::from(b' ') && !type_ahead.HasActiveSession(event))
            || (MenuListPopupTheme::PopsMenuByReturnKey() && event.key_code == i32::from(b'\r'))
    }

    /// MenuListSelectType::HandlePopupOpenKeyboardEvent
    /// (select_type.cc:576-591).
    pub(crate) fn HandlePopupOpenKeyboardEvent(owner: &PageSelectOperations<'_, '_>) -> bool {
        owner.FocusForPopup(false);
        // Calling focus() may cause us to lose our LayoutObject. Return true
        // so that our caller doesn't process the event further, but don't
        // set the event as handled.
        if !owner.HasLayoutObject() || owner.WillBeDestroyed() || owner.IsDisabledFormControl() {
            return false;
        }
        // Save the selection so it can be compared to the new selection when
        // dispatching change events during SelectOption, which gets called
        // from SelectOptionByPopup.
        Self::SaveLastSelection(owner);
        Self::ShowPopup(owner, PopupMenuShowEventType::kOther);
        true
    }

    /// The mousedown branch of MenuListSelectType::DefaultEventHandler
    /// (select_type.cc:454-528) for a primary-button mousedown.
    pub(crate) fn HandleMouseDown(owner: &PageSelectOperations<'_, '_>, from_touch: bool) -> bool {
        // RuntimeEnabledFeatures::LightDismissFromClickEnabled's branch tests
        // the event target against the base-appearance popover, which this
        // native popup path never targets; the other branch keeps an open
        // popover picker usable.
        if !foundation::RuntimeEnabledFeatures::LightDismissFromClickEnabled()
            && owner.PickerIsPopover()
            && owner.PopupIsVisible()
        {
            return false;
        }
        if !owner.PickerIsPopover() {
            // select_->Focus(FocusParams(kRestore, kMouse, ...,
            // FocusTrigger::kUserGesture)).
            owner.FocusForPopup(true);
        }
        if owner.HasLayoutObject() && !owner.WillBeDestroyed() && !owner.IsDisabledFormControl() {
            if owner.PopupIsVisible() {
                Self::HidePopup(owner);
            } else {
                // Save the selection so it can be compared to the new
                // selection when we call onChange during SelectOption, which
                // gets called from SelectOptionByPopup.
                Self::SaveLastSelection(owner);
                Self::ShowPopup(
                    owner,
                    if from_touch {
                        PopupMenuShowEventType::kTouch
                    } else {
                        PopupMenuShowEventType::kOther
                    },
                );
            }
        }
        true
    }

    /// MenuListSelectType::ShowPopup (select_type.cc:773-855).
    pub(crate) fn ShowPopup(owner: &PageSelectOperations<'_, '_>, show_type: PopupMenuShowEventType) {
        if owner.PopupIsVisible() {
            return;
        }
        if owner.PickerIsPopover() {
            // popover_->ShowPopoverInternal(select_): the base-appearance
            // picker is a popover in the owner Document, not a PagePopup.
            // Not connected yet.
            return;
        }
        let host = owner.PopupHost();
        if host.HasOpenedPopup() {
            return;
        }
        if !owner.HasLayoutObject() {
            return;
        }
        // VisibleBoundsInLocalRoot, then the outermost main frame's visual
        // viewport intersection (an empty one shows nothing).
        host.UpdateStyleAndLayoutForPopup();
        let Some(anchor) = owner.VisibleBoundsInLocalRoot() else {
            return;
        };
        if anchor.width <= 0.0 || anchor.height <= 0.0 {
            return;
        }
        // SetNativePopupIsVisible(true) starts matching :open; the style
        // update runs before the popup opens (select_type.cc:821-829).
        owner.SetNativePopupIsVisible(true);
        host.UpdateStyleAndLayoutForPopup();
        let (selected_index, items) = owner.PopupMenuItems();
        let (is_rtl, font_size) = owner.PopupMenuStyle();
        let request = PopupMenuRequest {
            document: owner.PopupDocumentIdentity(),
            select: owner.Id(),
            selected_index,
            items,
            anchor,
            is_rtl,
            font_size,
            show_type,
        };
        // popup_ = chrome_client.OpenPopupMenu(...); popup_->Show(type).
        if !host.OpenPopupMenu(request) {
            owner.SetNativePopupIsVisible(false);
        }
        // ObserveTreeMutation and AXObjectCache::DidShowMenuListPopup: no
        // option mutation observer or AXObjectCache is attached yet.
    }

    /// MenuListSelectType::HidePopup (select_type.cc:857-872) for the native
    /// popup: PopupMenu::Hide → InternalPopupMenu::CancelPopup
    /// (internal_popup_menu.cc:699-704,716-718): ClosePagePopup, whose
    /// DidClosePopup runs PopupDidHide, then PopupDidCancel.
    pub(crate) fn HidePopup(owner: &PageSelectOperations<'_, '_>) {
        if !owner.NativePopupIsVisible() {
            return;
        }
        owner
            .PopupHost()
            .ClosePopupMenu(owner.PopupDocumentIdentity(), owner.Id());
        Self::PopupDidHide(owner);
        Self::PopupDidCancel(owner);
    }

    /// MenuListSelectType::PopupDidHide (select_type.cc:874-880).
    pub(crate) fn PopupDidHide(owner: &PageSelectOperations<'_, '_>) {
        owner.SetNativePopupIsVisible(false);
    }

    /// HTMLSelectElement::PopupDidCancel (html_select_element.cc:1723-1726).
    pub(crate) fn PopupDidCancel(owner: &PageSelectOperations<'_, '_>) {
        let index = owner.IndexToSelectOnCancel();
        if index >= 0 {
            Self::SelectOptionByPopup(owner, index);
        }
    }

    /// MenuListSelectType::SaveLastSelection (select_type.cc:987-989).
    pub(crate) fn SaveLastSelection(owner: &PageSelectOperations<'_, '_>) {
        owner.SetLastOnChangeOption(owner.SelectedOption().as_ref());
    }

    /// HTMLSelectElement::SelectOptionByPopup (html_select_element.cc:
    /// 1697-1721).
    pub(crate) fn SelectOptionByPopup(owner: &PageSelectOperations<'_, '_>, list_index: i32) {
        // Check to ensure a page navigation has not occurred while the popup
        // was up.
        if !owner.DocumentIsActive() {
            return;
        }
        owner.SetIndexToSelectOnCancel(-1);
        let option = usize::try_from(list_index)
            .ok()
            .and_then(|index| owner.ListOption(index));
        // Bail out if this index is already the selected one.
        if owner.Same(option.as_ref(), owner.SelectedOption().as_ref()) {
            return;
        }
        HTMLSelectElement::SelectOptionWithOperations(owner, option, USER_SELECTION_FLAGS, 0);
    }

    /// The PagePopupClient side of the closed popup: InternalPopupMenu::
    /// SetValueAndClosePopup (internal_popup_menu.cc:625-670) or CancelPopup
    /// (cc:699-704), each with DidClosePopup's PopupDidHide (cc:680-685).
    pub(crate) fn PopupDidClose(owner: &PageSelectOperations<'_, '_>, close: PopupMenuClose) {
        if !owner.NativePopupIsVisible() {
            // A popup this select no longer shows (HidePopup already ran).
            return;
        }
        match close {
            PopupMenuClose::SetValue {
                list_index,
                is_keyboard_event,
            } => {
                Self::SelectOptionByPopup(owner, list_index);
                // chrome_client_->ClosePagePopup(popup_) → DidClosePopup.
                Self::PopupDidHide(owner);
                // We dispatch events on the owner element to match the
                // legacy behavior (cc:646-669): mouseup unless the pick came
                // from the keyboard (crbug.com/40698108), then click.
                if owner.DocumentIsActive() {
                    if !is_keyboard_event {
                        owner.DispatchPopupMouseEvent("mouseup");
                    }
                    owner.DispatchPopupMouseEvent("click");
                }
            }
            PopupMenuClose::Cancel => {
                Self::PopupDidHide(owner);
                Self::PopupDidCancel(owner);
            }
        }
    }
}
