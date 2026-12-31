// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source select_type.cc:455-591,728-759,773-899,987-989;
// html_select_element.cc:1683-1730; internal_popup_menu.cc:625-704.
// The menu-list popup of a <select>: its picker policies, the
// MenuListSelectType popup lifecycle (ShowPopup / HidePopup / PopupDidHide)
// and the InternalPopupMenu (PagePopupClient) callbacks the embedder's popup
// Page answers with. ChromeClient::OpenPopupMenu opens the popup as an
// embedder-owned Page (the ISelectPopupHost's ChromeClient door); the
// popup's close returns as `InteractionMutation::PopupMenuDidClose`. The
// document picker uses the current turn's injected popover engine.

#![allow(non_snake_case)]

mod request;

pub use interaction_output::core::page::popup_menu::{
    PopupMenuAnchor, PopupMenuClose, PopupMenuRequest, PopupMenuShowEventType,
};
use std::{cell::RefCell, rc::Rc};

// Kept: ChromeClient and Document::UpdateStyleAndLayoutForNode (select_type.cc:797-871).
pub trait ISelectPopupHost {
    /// Document::UpdateStyleAndLayoutForNode(select_, kPagePopup)
    /// (select_type.cc:828-829), through the frame's lifecycle door.
    fn UpdateStyleAndLayoutForPopup(&self);
    /// document.GetPage()->GetChromeClient().HasOpenedPopup()
    /// (select_type.cc:797-798).
    fn HasOpenedPopup(&self) -> bool;
    /// chrome_client.OpenPopupMenu(*document.GetFrame(), *select_) and
    /// popup_->Show(type) (select_type.cc:831-852): false for a null popup.
    fn OpenPopupMenu(
        &self,
        request: interaction_output::core::page::popup_menu::PopupMenuRequest,
    ) -> bool;
    /// popup_->Hide() (select_type.cc:870-871) → InternalPopupMenu::
    /// CancelPopup's ChromeClient::ClosePagePopup.
    fn ClosePopupMenu(&self, document: u128, select: u64);
}

// Kept: MenuListSelectType's synchronous calls into HTMLSelectElement (select_type.cc:454-591).
pub trait ISelectPopupOwner {
    fn PopupHost(&self) -> Rc<dyn ISelectPopupHost>;
    fn VisibleBoundsInLocalRoot(&self) -> Option<PopupMenuAnchor>;
    fn PickerIsPopover(&self) -> bool;
    fn FocusForPopup(&self, mouse: bool);
    fn CanOpenPopup(&self) -> bool;
    fn SaveLastSelection(&self);
    fn SelectOptionByPopup(&self, list_index: i32);
    fn DispatchPopupMouseEvent(&self, kind: &str);
}

// Kept: MenuListSelectType calls into the current Document and the
// shadow picker's HTMLElement popover lifecycle (select_type.cc:480-485,773-797,857-873).
pub trait ISelectPickerHost {
    fn SetMouseFocusType(&self);
    fn ShowPickerPopover(&self, picker: u64, select: u64);
    fn HidePickerPopover(&self, picker: u64, normal: bool);
}

pub struct SelectPopupInput<'a> {
    pub picker: &'a dyn ISelectPickerHost,
    pub node: u64,
    pub document: &'a RefCell<dom::DOM>,
    pub owner: &'a dyn ISelectPopupOwner,
}

pub enum SelectPopupEvent<'a> {
    PrimaryMouseDown {
        target: Option<u64>,
        location: (f32, f32),
        from_touch: bool,
    },
    KeyDown {
        base_appearance: bool,
        key: &'a str,
        alt: bool,
        ctrl: bool,
        spatial_navigation: bool,
        open_with_arrows: bool,
    },
    KeyPress {
        key_code: i32,
        active_session: bool,
        open_with_return: bool,
    },
}

// Kept: MenuListSelectType and InternalPopupMenu lifecycle (select_type.cc:454-591,773-899,968-973).
pub trait ISelectPopupEngine {
    /// None continues normal select handling. Some(false) stops the menu
    /// branch without marking the DOM event handled after focus removed the control.
    fn HandleEvent(
        &self,
        input: &SelectPopupInput<'_>,
        event: SelectPopupEvent<'_>,
    ) -> Option<bool>;
    /// Refresh the open menu after layout. None dismisses a detached owner.
    fn UpdatePopup(
        &self,
        input: &SelectPopupInput<'_>,
        previous: &PopupMenuRequest,
    ) -> Option<PopupMenuRequest>;
    fn HidePopup(&self, input: &SelectPopupInput<'_>);
    fn PopupDidClose(&self, input: &SelectPopupInput<'_>, close: PopupMenuClose);
    fn DidBlur(&self, document: &RefCell<dom::DOM>, node: u64, host: Option<&dyn ISelectPopupHost>);
}

pub struct SelectPopupEngine;

impl ISelectPopupEngine for SelectPopupEngine {
    fn HidePopup(&self, input: &SelectPopupInput<'_>) {
        Self::HidePopupInternal(input);
    }

    fn HandleEvent(
        &self,
        input: &SelectPopupInput<'_>,
        event: SelectPopupEvent<'_>,
    ) -> Option<bool> {
        let open = match event {
            SelectPopupEvent::PrimaryMouseDown {
                target,
                from_touch,
                location,
            } => return Some(Self::HandleMouseDown(input, target, from_touch, location)),
            // MenuListSelectType::ShouldOpenPopupForKeyDownEvent (select_type.cc:538-566).
            SelectPopupEvent::KeyDown {
                base_appearance,
                key,
                alt,
                ctrl,
                spatial_navigation,
                open_with_arrows,
            } => {
                let vertical = matches!(key, "ArrowDown" | "ArrowUp");
                !spatial_navigation
                    && !input.PopupIsVisible()
                    && ((base_appearance
                        && (vertical || matches!(key, "ArrowLeft" | "ArrowRight")))
                        || (vertical && (open_with_arrows || alt))
                        || (!alt && !ctrl && key == "F4"))
            }
            // MenuListSelectType::ShouldOpenPopupForKeyPressEvent (select_type.cc:568-574).
            SelectPopupEvent::KeyPress {
                key_code,
                active_session,
                open_with_return,
            } => {
                (key_code == i32::from(b' ') && !active_session)
                    || (open_with_return && key_code == 13)
            }
        };
        open.then(|| Self::HandlePopupOpenKeyboardEvent(input))
    }

    /// MenuListSelectType::DidBlur (select_type.cc:968-973). Focus owns
    /// the blur change event and releases its borrow before entering here.
    fn DidBlur(
        &self,
        document: &RefCell<dom::DOM>,
        node: u64,
        host: Option<&dyn ISelectPopupHost>,
    ) {
        if !NativePopupIsVisible(document, node) {
            return;
        }
        if let Some(host) = host {
            let identity = document.borrow().GetDocument().RootHandle().Identity();
            host.ClosePopupMenu(identity, node);
        }
        SetNativeSelectPopupIsVisible(document, node, false);
    }
    fn UpdatePopup(
        &self,
        input: &SelectPopupInput<'_>,
        previous: &PopupMenuRequest,
    ) -> Option<PopupMenuRequest> {
        // MenuListSelectType::DidDetachLayoutTree (select_type.cc:991-997).
        // Losing the owner dismisses the surface without accepting a value.
        if !input.NativePopupIsVisible() {
            return None;
        }
        if input.owner.CanOpenPopup() && !input.owner.PickerIsPopover() {
            if let Some(anchor) = input.owner.VisibleBoundsInLocalRoot() {
                if anchor.width > 0.0 && anchor.height > 0.0 {
                    return Some(input.Request(anchor, previous.show_type));
                }
            }
        }
        Self::PopupDidHide(input);
        None
    }

    /// The PagePopupClient side of the closed popup: InternalPopupMenu::
    /// SetValueAndClosePopup (internal_popup_menu.cc:625-670) or CancelPopup
    /// (cc:699-704), each with DidClosePopup's PopupDidHide (cc:680-685).
    fn PopupDidClose(&self, input: &SelectPopupInput<'_>, close: PopupMenuClose) {
        if !input.NativePopupIsVisible() {
            // A popup this select no longer shows (HidePopup already ran).
            return;
        }
        match close {
            PopupMenuClose::SetValue {
                list_index,
                is_keyboard_event,
            } => {
                input.owner.SelectOptionByPopup(list_index);
                // chrome_client_->ClosePagePopup(popup_) → DidClosePopup.
                Self::PopupDidHide(input);
                // We dispatch events on the owner element to match the
                // legacy behavior (cc:646-669): mouseup unless the pick came
                // from the keyboard (crbug.com/40698108), then click.
                if input.DocumentIsActive() {
                    if !is_keyboard_event {
                        input.owner.DispatchPopupMouseEvent("mouseup");
                    }
                    input.owner.DispatchPopupMouseEvent("click");
                }
            }
            PopupMenuClose::Cancel => {
                Self::PopupDidHide(input);
                Self::PopupDidCancel(input);
            }
        }
    }
}

impl SelectPopupEngine {
    /// MenuListSelectType::HandlePopupOpenKeyboardEvent
    /// (select_type.cc:576-591).
    fn HandlePopupOpenKeyboardEvent(input: &SelectPopupInput<'_>) -> bool {
        input.owner.FocusForPopup(false);
        // Calling focus() may cause us to lose our LayoutObject. Return true
        // so that our caller doesn't process the event further, but don't
        // set the event as handled.
        if !input.owner.CanOpenPopup() {
            return false;
        }
        // Save the selection so it can be compared to the new selection when
        // dispatching change events during SelectOption, which gets called
        // from SelectOptionByPopup.
        input.owner.SaveLastSelection();
        Self::ShowPopup(input, PopupMenuShowEventType::kOther);
        true
    }

    /// The mousedown branch of MenuListSelectType::DefaultEventHandler
    /// (select_type.cc:454-528) for a primary-button mousedown.
    fn HandleMouseDown(
        input: &SelectPopupInput<'_>,
        target: Option<u64>,
        from_touch: bool,
        location: (f32, f32),
    ) -> bool {
        let click_dismiss = foundation::RuntimeEnabledFeatures::LightDismissFromClickEnabled();
        if click_dismiss && input.TargetInsidePicker(target) {
            return false;
        }
        if input.owner.PickerIsPopover() {
            if !click_dismiss && input.PopupIsVisible() {
                return false;
            }
            input.picker.SetMouseFocusType();
        } else {
            // select_->Focus(FocusParams(kRestore, kMouse, ...,
            // FocusTrigger::kUserGesture)).
            input.owner.FocusForPopup(true);
        }
        if input.owner.CanOpenPopup() {
            if input.PopupIsVisible() {
                Self::HidePopupInternal(input);
            } else {
                // Save the selection so it can be compared to the new
                // selection when we call onChange during SelectOption, which
                // gets called from SelectOptionByPopup.
                input.owner.SaveLastSelection();
                if input.owner.PickerIsPopover() {
                    input.RememberPickerPress(location, !from_touch && !click_dismiss);
                }
                Self::ShowPopup(
                    input,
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
    fn ShowPopup(input: &SelectPopupInput<'_>, show_type: PopupMenuShowEventType) {
        if input.PopupIsVisible() {
            return;
        }
        if input.owner.PickerIsPopover() {
            if let Some(picker) = input.PickerElement() {
                input.picker.ShowPickerPopover(picker, input.node);
                // Opening can restyle or replace the picker. Cancel the original
                // popover without transitions if the new style requires a native menu.
                if !input.owner.PickerIsPopover() && input.PickerOpen(picker) {
                    input.picker.HidePickerPopover(picker, false);
                }
            }
            return;
        }
        let host = input.owner.PopupHost();
        if host.HasOpenedPopup() {
            return;
        }
        if !input.owner.CanOpenPopup() {
            return;
        }
        // VisibleBoundsInLocalRoot, then the outermost main frame's visual
        // viewport intersection (an empty one shows nothing).
        host.UpdateStyleAndLayoutForPopup();
        let Some(anchor) = input.owner.VisibleBoundsInLocalRoot() else {
            return;
        };
        if anchor.width <= 0.0 || anchor.height <= 0.0 {
            return;
        }
        // SetNativePopupIsVisible(true) starts matching :open; the style
        // update runs before the popup opens (select_type.cc:821-829).
        input.SetNativePopupIsVisible(true);
        host.UpdateStyleAndLayoutForPopup();
        let request = input.Request(anchor, show_type);
        // popup_ = chrome_client.OpenPopupMenu(...); popup_->Show(type).
        if !host.OpenPopupMenu(request) {
            input.SetNativePopupIsVisible(false);
        }
    }

    /// MenuListSelectType::HidePopup (select_type.cc:857-872) for the native
    /// popup: PopupMenu::Hide → InternalPopupMenu::CancelPopup
    /// (internal_popup_menu.cc:699-704,716-718): ClosePagePopup, whose
    /// DidClosePopup runs PopupDidHide, then PopupDidCancel.
    fn HidePopupInternal(input: &SelectPopupInput<'_>) {
        if let Some(picker) = input
            .PickerElement()
            .filter(|&picker| input.PickerOpen(picker))
        {
            input.picker.HidePickerPopover(picker, true);
            return;
        }
        if !input.NativePopupIsVisible() {
            return;
        }
        input
            .owner
            .PopupHost()
            .ClosePopupMenu(input.PopupDocumentIdentity(), input.node);
        Self::PopupDidHide(input);
        Self::PopupDidCancel(input);
    }

    /// MenuListSelectType::PopupDidHide (select_type.cc:874-880).
    fn PopupDidHide(input: &SelectPopupInput<'_>) {
        input.SetNativePopupIsVisible(false);
    }

    /// HTMLSelectElement::PopupDidCancel (html_select_element.cc:1723-1726).
    fn PopupDidCancel(input: &SelectPopupInput<'_>) {
        let index = input.IndexToSelectOnCancel();
        if index >= 0 {
            input.owner.SelectOptionByPopup(index);
        }
    }
}

impl SelectPopupInput<'_> {
    fn Read<R>(&self, read: impl FnOnce(&dom::Document, usize) -> R) -> Option<R> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        Some(read(document, document.FindNodeById(self.node)?))
    }
    fn PickerElement(&self) -> Option<u64> {
        self.Read(|d, index| d.SelectPickerElement(index).map(|i| d.Node(i).Id()))
            .flatten()
    }
    fn PickerOpen(&self, picker: u64) -> bool {
        let owner = self.document.borrow();
        let d = owner.GetDocument();
        d.FindNodeById(picker).is_some_and(|i| d.PopoverOpen(i))
    }
    fn TargetInsidePicker(&self, target: Option<u64>) -> bool {
        self.Read(|d, index| {
            let Some(picker) = d.SelectPickerElement(index) else {
                return false;
            };
            let mut current = target.and_then(|id| d.FindNodeById(id));
            while let Some(node) = current {
                if node == picker {
                    return true;
                }
                if node == index {
                    break;
                }
                current = d.FlatTreeParent(node);
            }
            false
        })
        .unwrap_or(false)
    }
    fn RememberPickerPress(&self, location: (f32, f32), protect_release: bool) {
        let mut owner = self.document.borrow_mut();
        let d = owner.GetDocumentMut();
        let Some(select) = d.FindNodeById(self.node) else {
            return;
        };
        let Some(picker) = d.SelectPickerElement(select) else {
            return;
        };
        if protect_release {
            d.SetPopoverPointerdownTarget(Some(d.Node(picker).Id()));
        }
        d.SetPopoverPickerPointerdown(Some((d.NodeHandle(select), location)));
    }
    fn PopupDocumentIdentity(&self) -> u128 {
        self.document.borrow().GetDocument().RootHandle().Identity()
    }
    fn DocumentIsActive(&self) -> bool {
        self.Read(|d, _| d.IsActive()).unwrap_or(false)
    }
    fn PopupIsVisible(&self) -> bool {
        self.Read(|d, index| d.SelectPopupIsVisible(index))
            .unwrap_or(false)
    }
    fn NativePopupIsVisible(&self) -> bool {
        NativePopupIsVisible(self.document, self.node)
    }
    fn SetNativePopupIsVisible(&self, visible: bool) {
        SetNativeSelectPopupIsVisible(self.document, self.node, visible);
    }
    fn IndexToSelectOnCancel(&self) -> i32 {
        self.Read(|d, index| d.SelectIndexToSelectOnCancel(index))
            .unwrap_or(-1)
    }
}

fn NativePopupIsVisible(document: &RefCell<dom::DOM>, id: u64) -> bool {
    let owner = document.borrow();
    let document = owner.GetDocument();
    document.FindNodeById(id).is_some_and(|index| {
        document.Node(index).IsHTMLElement("select") && document.SelectNativePopupIsVisible(index)
    })
}

/// MenuListSelectType::SetNativePopupIsVisible over the Document's select
/// owner (select_type.cc:892-899).
fn SetNativeSelectPopupIsVisible(document: &RefCell<dom::DOM>, id: u64, visible: bool) {
    let Ok(mut owner) = document.try_borrow_mut() else {
        return;
    };
    let document = owner.GetDocumentMut();
    let Some(select) = document.FindNodeById(id) else {
        return;
    };
    if !document.Node(select).IsHTMLElement("select")
        || document.SelectNativePopupIsVisible(select) == visible
    {
        return;
    }
    document.SetSelectNativePopupIsVisible(select, visible);
}
