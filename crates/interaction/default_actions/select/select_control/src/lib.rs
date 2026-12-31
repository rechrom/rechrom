//! HTMLSelectElement interaction, history and live SelectType ownership.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/forms/html_select_element.cc:1159,1375-1416,
//! select_type.cc:358-528,968-989,1287-1307,1444-1596.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

mod control;
mod element;
pub mod host;
mod selection;

use control::PageSelectOperations;
pub use control::SelectControlState;
use element::HTMLSelectElement;
use interaction_output::core::page::popup_menu::{PopupMenuClose, PopupMenuRequest};
pub use interaction_type_ahead::ControlKeyEvent;
use interaction_type_ahead::TypeAhead;
pub use list_box_selection::{
    IListBoxAutoscroll, IListBoxSelectionEngine, IListBoxSelectionOwner, ListBoxKey,
    ListBoxSelectionEngine, ListBoxSelectionInput, ListBoxSelectionState, SelectMouseEvent,
    SkipDirection,
};
pub use menu_list_selection::{
    IMenuListSelectionEngine, IMenuListSelectionOwner, MenuListActiveOptionState,
    MenuListSelectionEngine, MenuListSelectionInput,
};
pub use option_selection::{
    IOptionSelectionEngine, IOptionSelectionOwner, OptionEvent, OptionScroll,
    OptionSelectionEngine, OptionSelectionInput,
};
pub use select_popup::{
    ISelectPickerHost, ISelectPopupEngine, ISelectPopupHost, ISelectPopupOwner, SelectPopupEngine,
    SelectPopupEvent, SelectPopupInput,
};
use std::{cell::RefCell, rc::Rc};

type InteractionDocument = Rc<RefCell<dom::DOM>>;

/// The caller retains the native Event and marks it handled on success.
pub enum SelectControlEvent<'a> {
    GestureTap { target: Option<u64>, shift: bool },
    Option { option: u64, event: OptionEvent<'a> },
    Mouse(SelectMouseEvent),
    Keyboard(&'a ControlKeyEvent),
    Other,
}

// Kept: HTMLSelectElement's synchronous frame effects, implemented by interaction_default.
pub trait ISelectControlFrame: ISelectPickerHost {
    fn EmitMutation(&self, mutation: &dom::dom_mutation::DOMMutation);
    fn EmitOutput(&self, effect: interaction_output::ChromeEffect);
    fn DispatchInputEvent(&self, node: u64);
    fn DispatchChangeEvent(&self, node: u64);
    fn DispatchPopupMouseEvent(&self, node: u64, kind: &str);
    fn OptionIsFocusable(&self, node: u64) -> bool;
    fn FocusForSelect(&self, node: u64, mouse: bool);
    fn FocusWithScriptTrigger(&self, option: u64);
    fn SetMultiSelectFocused(&self, option: u64, focused: bool);
    fn SubmitImplicitly(&self, node: u64);
}

pub struct SelectControlInput<'a> {
    pub node: u64,
    pub document: &'a InteractionDocument,
    pub state: &'a SelectControlState,
    pub frame: &'a dyn ISelectControlFrame,
    pub autoscroll: &'a dyn IListBoxAutoscroll,
    pub open_select_with_arrows: bool,
    pub meta_accelerator: bool,
    pub use_touch_select_menu: bool,
}

impl SelectControlInput<'_> {
    fn DocumentIdentity(&self) -> u128 {
        self.document.borrow().GetDocument().RootHandle().Identity()
    }

    fn UsesMenuList(&self) -> Option<bool> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(self.node)?;
        document
            .Node(index)
            .IsHTMLElement("select")
            .then(|| document.SelectUsesMenuList(index))
    }
}

// Kept: Blink HTMLSelectElement / SelectType virtuals, installed by interaction_default.
pub trait ISelectControlEngine {
    fn HandleEvent(&self, input: &SelectControlInput<'_>, event: SelectControlEvent<'_>) -> bool;
    fn SelectAll(&self, input: &SelectControlInput<'_>) -> bool;
    fn StopAutoscroll(&self, input: &SelectControlInput<'_>);
    fn ListItemsChanged(&self, state: &SelectControlState, node: u64, removed_option: Option<u64>);
    fn DidBlur(&self, state: &SelectControlState, document: &InteractionDocument, node: u64);
    /// Refresh the open menu after layout. None dismisses a detached owner.
    fn UpdatePopup(
        &self,
        input: &SelectControlInput<'_>,
        previous: &PopupMenuRequest,
    ) -> Option<PopupMenuRequest>;
    fn PopupDidClose(&self, input: &SelectControlInput<'_>, close: PopupMenuClose);
    fn RefreshTextStyleAndContent(&self, input: &SelectControlInput<'_>);
    fn FinishParsingChildren(&self, input: &SelectControlInput<'_>);
    fn Reset(&self, input: &SelectControlInput<'_>);
    fn SaveFormControlState(&self, input: &SelectControlInput<'_>) -> Vec<Rc<[u16]>>;
    fn RestoreFormControlState(&self, input: &SelectControlInput<'_>, state: &[Rc<[u16]>]);
}

pub struct SelectControlEngine {
    popup: Box<dyn ISelectPopupEngine>,
    menu: Box<dyn IMenuListSelectionEngine>,
    list_box: Box<dyn IListBoxSelectionEngine>,
    option: Box<dyn IOptionSelectionEngine>,
}

impl SelectControlEngine {
    pub fn new(
        popup: Box<dyn ISelectPopupEngine>,
        menu: Box<dyn IMenuListSelectionEngine>,
        list_box: Box<dyn IListBoxSelectionEngine>,
        option: Box<dyn IOptionSelectionEngine>,
    ) -> Self {
        Self {
            popup,
            menu,
            list_box,
            option,
        }
    }

    fn Bind<'a, 'b>(
        &'a self,
        input: &'a SelectControlInput<'b>,
        menu: bool,
    ) -> (PageSelectOperations<'a, 'b>, Rc<TypeAhead>) {
        let (subtype, session) = input.state.Select(input.node, menu);
        (
            PageSelectOperations {
                c: input,
                node: input.node,
                subtype,
                popup: self.popup.as_ref(),
                menu: self.menu.as_ref(),
                list_box: self.list_box.as_ref(),
            },
            session,
        )
    }
}

impl Default for SelectControlEngine {
    fn default() -> Self {
        Self::new(
            Box::new(SelectPopupEngine),
            Box::new(MenuListSelectionEngine),
            Box::new(ListBoxSelectionEngine),
            Box::new(OptionSelectionEngine),
        )
    }
}

impl ISelectControlEngine for SelectControlEngine {
    fn HandleEvent(&self, input: &SelectControlInput<'_>, event: SelectControlEvent<'_>) -> bool {
        let Some(menu) = input.UsesMenuList() else {
            return false;
        };
        let (owner, type_ahead) = self.Bind(input, menu);
        match event {
            SelectControlEvent::Option { option, event } => {
                let in_page = !menu && owner.IsAppearanceBase();
                if !in_page && !(menu && owner.PickerIsPopover()) {
                    return false;
                }
                let Some(collection) = owner.Collection() else {
                    return false;
                };
                self.option.HandleEvent(
                    &OptionSelectionInput {
                        select: input.node,
                        option,
                        options: collection.OptionNodeIds(),
                        in_page,
                        owner: &owner,
                    },
                    event,
                )
            }
            SelectControlEvent::Keyboard(key) => HTMLSelectElement::HandleKeyboardWithOperations(
                &owner,
                self.popup.as_ref(),
                &type_ahead,
                key,
            ),
            SelectControlEvent::Other => false,
            _ if !owner.HasLayoutObject()
                || owner.IsDisabledFormControl()
                || (!menu && owner.IsAppearanceBase()) =>
            {
                false
            }
            SelectControlEvent::Mouse(SelectMouseEvent::Down {
                target,
                from_touch,
                location,
                ..
            }) if menu => self
                .popup
                .HandleEvent(
                    &owner.PopupInput(),
                    SelectPopupEvent::PrimaryMouseDown {
                        target,
                        from_touch,
                        location,
                    },
                )
                .unwrap_or(false),
            SelectControlEvent::Mouse(event) => owner
                .ListBoxInput()
                .is_some_and(|list| self.list_box.HandleMouse(&list, event)),
            SelectControlEvent::GestureTap { target, shift } => owner
                .ListBoxInput()
                .is_some_and(|list| self.list_box.HandleGestureTap(&list, target, shift)),
        }
    }

    fn SelectAll(&self, input: &SelectControlInput<'_>) -> bool {
        // A single-select list box consumes Select All without changing it.
        if input.UsesMenuList() != Some(false) {
            return false;
        }
        let (owner, _) = self.Bind(input, false);
        if owner.HasLayoutObject() {
            if let Some(list) = owner.ListBoxInput() {
                self.list_box.SelectAll(&list);
            }
        }
        true
    }

    fn StopAutoscroll(&self, input: &SelectControlInput<'_>) {
        if input.UsesMenuList() == Some(false) {
            let (owner, _) = self.Bind(input, false);
            if !owner.IsDisabledFormControl() {
                if let Some(list) = owner.ListBoxInput() {
                    self.list_box.HandleMouseRelease(&list);
                }
            }
        }
    }

    fn ListItemsChanged(&self, state: &SelectControlState, node: u64, removed_option: Option<u64>) {
        if let Some(list) = state.ListBoxState(node) {
            if let Some(option) = removed_option {
                self.list_box.OptionRemoved(&list, option);
            }
            self.list_box.ClearLastOnChangeSelection(&list);
        }
    }

    fn DidBlur(&self, state: &SelectControlState, document: &InteractionDocument, node: u64) {
        state.ResetSelectTypeAheadForBlur(node);
        if let Some(list) = state.ListBoxState(node) {
            // ListBoxSelectType::DidBlur, select_type.cc:1628-1630.
            self.list_box.ClearLastOnChangeSelection(&list);
        } else {
            let host = state.PopupHost();
            self.popup.DidBlur(document, node, host.as_deref());
        }
    }

    fn UpdatePopup(
        &self,
        input: &SelectControlInput<'_>,
        previous: &PopupMenuRequest,
    ) -> Option<PopupMenuRequest> {
        // The original menu may have changed to a list box since it opened.
        let menu = input.UsesMenuList()?;
        let (owner, _) = self.Bind(input, menu);
        self.popup.UpdatePopup(&owner.PopupInput(), previous)
    }

    fn PopupDidClose(&self, input: &SelectControlInput<'_>, close: PopupMenuClose) {
        if input.UsesMenuList() == Some(true) {
            self.popup
                .PopupDidClose(&self.Bind(input, true).0.PopupInput(), close);
        }
    }

    fn RefreshTextStyleAndContent(&self, input: &SelectControlInput<'_>) {
        if let Some(menu) = input.UsesMenuList() {
            self.Bind(input, menu).0.UpdateTextStyleAndContent();
        }
    }

    fn FinishParsingChildren(&self, input: &SelectControlInput<'_>) {
        if input.UsesMenuList() == Some(false) {
            let (owner, _) = self.Bind(input, false);
            if let Some(list) = owner.ListBoxInput() {
                self.list_box.FinishParsingChildren(&list);
            }
        }
    }

    fn Reset(&self, input: &SelectControlInput<'_>) {
        if let Some(menu) = input.UsesMenuList() {
            HTMLSelectElement::ResetWithOperations(&self.Bind(input, menu).0);
        }
    }

    fn SaveFormControlState(&self, input: &SelectControlInput<'_>) -> Vec<Rc<[u16]>> {
        let Some(menu) = input.UsesMenuList() else {
            return Vec::new();
        };
        HTMLSelectElement::SaveFormControlStateWithOperations(&self.Bind(input, menu).0)
    }

    fn RestoreFormControlState(&self, input: &SelectControlInput<'_>, state: &[Rc<[u16]>]) {
        if let Some(menu) = input.UsesMenuList() {
            HTMLSelectElement::RestoreFormControlStateWithOperations(
                &self.Bind(input, menu).0,
                state,
            );
        }
    }
}
