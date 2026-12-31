/*
 * Copyright (C) 2010 Nokia Corporation and/or its subsidiary(-ies).
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2009, 2010, 2011 Apple Inc.
 * All rights reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2009 Torch Mobile Inc. All rights reserved.
 * (http://www.torchmobile.com/)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB. If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/html_select_element.h:493-504
// Source: core/html/forms/html_select_element.cc:778-821,1050-1187,1340-1348,1380-1416,1683-1689,1697-1737
// DOM owns the option collection and selectedness. This wrapper borrows those
// same owners and keeps no second option tree or selected-option cache.

use crate::{ControlKeyEvent as SelectEvent, IListBoxSelectionOwner, ListBoxKey};
use interaction_type_ahead::{kCycleFirstChar, kMatchPrefix, TypeAhead};
// The select's live DOM owner for one synchronous default-action transaction
// (the HTMLSelectElement members these algorithms call), and its form-data
// reads. Borrowed indexed access is the retained DOM collection itself,
// including non-option list entries; no Vec of DOM nodes crosses here.
use crate::control::PageSelectOperations;
use std::rc::Rc;

// Source: html_select_element.h:493-504.
pub const kDeselectOtherOptionsFlag: u32 = 1;
pub const kDispatchInputAndChangeEventFlag: u32 = 2;
pub const kMakeOptionDirtyFlag: u32 = 4;
pub const USER_SELECTION_FLAGS: u32 = 1 | 2 | 4;

pub struct HTMLSelectElement;

// Persistent keyboard selection fields remain in ListBoxSelectionState, and
// last-on-change identity remains on the canonical DOM select owner.
impl HTMLSelectElement {
    // Source html_select_element.cc:1380-1416; select_type.cc:358-437,
    // 1444-1596. Only the reachable keyboard/default-action ranges use this
    // borrowed entry; popup host lifecycle remains a separate capability.
    pub(crate) fn HandleKeyboardWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        popup: &dyn crate::ISelectPopupEngine,
        type_ahead: &TypeAhead,
        input: &SelectEvent,
    ) -> bool {
        if !owner.HasLayoutObject() {
            return false;
        }
        if input.kind == "keydown" && !input.repeat {
            owner.SetUserHasEditedTheField();
        }
        if owner.IsDisabledFormControl() || input.repeat {
            return false;
        }
        use crate::SelectPopupEvent;
        let handled = if owner.UsesMenuList() {
            // MenuListSelectType::DefaultEventHandler, select_type.cc:369-452.
            if input.kind == "keydown" && input.keyboard {
                let event = SelectPopupEvent::KeyDown {
                    key: &input.key,
                    base_appearance: owner.IsAppearanceBase(),
                    alt: input.alt,
                    ctrl: input.ctrl,
                    spatial_navigation: owner.SpatialNavigationEnabled(),
                    open_with_arrows: owner.PopsMenuByArrowKeys(),
                };
                if let Some(handled) = popup.HandleEvent(&owner.PopupInput(), event) {
                    handled
                } else if owner.PopsMenuByArrowKeys() && !owner.SpatialNavigationEnabled() {
                    // The key handling below isn't used for non spatial
                    // navigation mode Mac (cc:384-388).
                    false
                } else if input.modifiers & 15 == 0 && !owner.IsAppearanceBase() {
                    owner
                        .MenuInput()
                        .is_some_and(|menu| owner.menu.HandleKeydown(&menu, &input.key))
                } else {
                    false
                }
            } else if input.kind == "keypress" && input.keyboard {
                let event = SelectPopupEvent::KeyPress {
                    key_code: input.key_code,
                    active_session: type_ahead.HasActiveSession(input),
                    open_with_return: owner.PopsMenuByReturnKey(),
                };
                if let Some(handled) = popup.HandleEvent(&owner.PopupInput(), event) {
                    handled
                } else if !owner.PopsMenuByReturnKey() && input.key_code == 13 {
                    owner.SubmitImplicitly();
                    Self::DispatchEventsIfSelectedOptionChangedWithOperations(owner);
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else if owner.IsAppearanceBase() {
            false
        } else {
            let key = match input.kind.as_str() {
                "keydown" if input.keyboard => Some(ListBoxKey::Down {
                    key: &input.key,
                    code: input.key_code,
                    shift: input.shift,
                    accelerator: if owner.UsesMetaAccelerator() {
                        input.meta
                    } else {
                        input.ctrl
                    },
                }),
                "keypress" if input.keyboard => Some(ListBoxKey::Press {
                    code: input.key_code,
                }),
                _ => None,
            };
            owner
                .ListBoxInput()
                .zip(key)
                .is_some_and(|(list, key)| owner.list_box.HandleKeyboard(&list, key))
        };
        if handled {
            return true;
        }
        if input.keyboard && TypeAhead::ShouldHandleKeyboardEvent(input) {
            Self::TypeAheadFindWithOperations(owner, type_ahead, input);
            return true;
        }
        false
    }
    // Source html_select_element.cc:1050-1111; select_type.cc:922-961.
    // This is the source menu-list selection transaction, including pointer
    // identity comparison before input/change dispatch (equal values are not
    // equal options).
    pub(crate) fn SelectMenuOptionWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        option: u64,
    ) {
        Self::SelectOptionWithOperations(owner, Some(option), USER_SELECTION_FLAGS, 0);
    }
    pub(crate) fn DispatchEventsIfSelectedOptionChangedWithOperations(
        owner: &PageSelectOperations<'_, '_>,
    ) {
        let selected = owner.SelectedOption();
        if !owner.Same(owner.LastOnChangeOption().as_ref(), selected.as_ref()) {
            owner.SetLastOnChangeOption(selected.as_ref());
            owner.DispatchInputEvent();
            owner.DispatchChangeEvent();
        }
    }
}

impl HTMLSelectElement {
    pub(crate) fn SaveFormControlStateWithOperations(
        owner: &PageSelectOperations<'_, '_>,
    ) -> Vec<Rc<[u16]>> {
        let mut state = Vec::new();
        for index in 0..owner.ListLen() {
            let Some(option) = owner
                .ListOption(index)
                .filter(|option| owner.Selected(option))
            else {
                continue;
            };
            state.push(owner.ValueForFormState(&option));
            state.push(index.to_string().encode_utf16().collect::<Vec<_>>().into());
            if !owner.IsMultiple() {
                break;
            }
        }
        state
    }
    pub(crate) fn RestoreFormControlStateWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        state: &[Rc<[u16]>],
    ) {
        use foundation::number_conversion::string_to_number::StringToUintLoose;
        let size = owner.ListLen();
        if size == 0 || state.len() < 2 || state.len() % 2 != 0 {
            return;
        }
        Self::SelectOptionWithOperations(owner, None, kDeselectOtherOptionsFlag, 0);
        let search = |value: &[u16], begin: usize, end: usize| -> Option<usize> {
            (begin..end.min(owner.ListLen())).find(|&index| {
                owner
                    .ListOption(index)
                    .is_some_and(|option| owner.ValueForFormState(&option).as_ref() == value)
            })
        };
        if !owner.IsMultiple() {
            let index = StringToUintLoose(&state[1]).unwrap_or(0) as usize;
            let option = (index < size)
                .then(|| owner.ListOption(index))
                .flatten()
                .filter(|option| owner.ValueForFormState(option) == state[0])
                .or_else(|| search(&state[0], 0, size).and_then(|index| owner.ListOption(index)));
            if let Some(option) = option {
                owner.SetSelected(&option, true, false);
                owner.SetDirty(&option);
                owner.SetLastOnChangeOption(Some(&option));
            } else {
                Self::ResetToDefaultSelectionWithOperations(owner);
            }
            owner.UpdateSelectedcontentsSingle(owner.LastOnChangeOption().as_ref());
        } else {
            let mut start = 0;
            for values in state.chunks_exact(2) {
                let index = StringToUintLoose(&values[1]).unwrap_or(0) as usize;
                let found = if index < size
                    && owner
                        .ListOption(index)
                        .is_some_and(|option| owner.ValueForFormState(&option) == values[0])
                {
                    Some(index)
                } else {
                    search(&values[0], start, size).or_else(|| search(&values[0], 0, start))
                };
                if let Some(index) = found {
                    let option = owner.ListOption(index).expect("source matched option");
                    owner.SetSelected(&option, true, false);
                    owner.SetDirty(&option);
                    start = index + 1;
                }
            }
            owner.UpdateSelectedcontentsMultiple();
        }
        owner.SetResetNeedsValidityCheck();
        owner.UpdateTextStyleAndContent();
    }
}
impl HTMLSelectElement {
    // Source html_select_element.cc:1050-1111.
    pub(crate) fn SelectOptionWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        option: Option<u64>,
        flags: u32,
        autofill_state: u8,
    ) {
        let mut update_popup = false;
        owner.SetSelectionAutofillState(if option.is_some() { autofill_state } else { 0 });
        if let Some(option) = &option {
            update_popup = !owner.Selected(option);
            owner.SetSelected(option, true, true);
            if flags & kMakeOptionDirtyFlag != 0 {
                owner.SetDirty(option);
            }
        }
        if flags & kDeselectOtherOptionsFlag != 0 {
            update_popup |=
                Self::DeselectItemsWithoutValidationWithOperations(owner, option.as_ref());
        }
        if owner.IsMultiple() {
            owner.UpdateSelectedcontentsMultiple();
        } else {
            owner.UpdateSelectedcontentsSingle(option.as_ref());
        }
        owner.DidSelectOption(option.clone(), flags, update_popup);
        if let Some(option) = &option {
            owner.UpdateOptionMutationObserver(option);
        }
        owner.NotifyFormStateChanged();
        if owner.DocumentIsActive() {
            owner.DidChangeSelectionInSelectControl();
        }
        owner.SetSelectionAutofillState(if option.is_some() { autofill_state } else { 0 });
    }
    // Source html_select_element.h:508-509; cc:1165-1187.
    // LastOnChangeOption is the canonical select-owned identity. Preserve its
    // single-menu fast path and the fallback's owner check and update order.
    pub(crate) fn DeselectItemsWithoutValidationWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        exclude: Option<&u64>,
    ) -> bool {
        if !owner.IsMultiple() && owner.UsesMenuList() {
            if let Some(last) = owner.LastOnChangeOption() {
                if !owner.Same(Some(&last), exclude) {
                    owner.SetSelected(&last, false, false);
                    return true;
                }
            }
        }
        let mut changed = false;
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            if owner.Same(Some(&option), exclude) || !owner.OptionHasOwnerSelect(&option) {
                continue;
            }
            changed |= owner.Selected(&option);
            owner.SetSelected(&option, false, false);
        }
        changed
    }
    // html_select_element.cc:778-821, 1253, 1345. History and form reset
    // use the default reason. Document::ResetSelectToDefaultSelection owns
    // option insertion and removal while the DOM tree is being mutated.
    fn ResetToDefaultSelectionWithOperations(owner: &PageSelectOperations<'_, '_>) {
        if owner.IsMultiple() {
            return;
        }
        let mut first_enabled = None;
        let mut last_selected = None;
        let mut changed = false;
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            if owner.Selected(&option) {
                if let Some(previous) = &last_selected {
                    owner.SetSelected(previous, false, false);
                    changed = true;
                }
                last_selected = Some(option);
            }
            if first_enabled.is_none() && !owner.Disabled(&option) {
                first_enabled = Some(option);
            }
        }
        if last_selected.is_none()
            && owner.Size() <= 1
            && first_enabled.as_ref().is_none_or(|o| !owner.Selected(o))
        {
            Self::SelectOptionWithOperations(owner, first_enabled, kDeselectOtherOptionsFlag, 0);
            last_selected = first_enabled;
            changed = true;
        }
        if changed {
            owner.SetResetNeedsValidityCheck();
        }
        owner.SetLastOnChangeOption(last_selected.as_ref());
    }
    // Source html_select_element.cc:1340-1348.
    pub(crate) fn ResetWithOperations(owner: &PageSelectOperations<'_, '_>) {
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            owner.SetSelected(&option, owner.DefaultSelected(&option), false);
            owner.SetDirtyState(&option, false);
        }
        Self::ResetToDefaultSelectionWithOperations(owner);
        owner.UpdateTextStyleAndContent();
        owner.SetResetNeedsValidityCheck();
        owner.BaseResetImpl();
    }
}
// Source html_select_element.h:527-530; html_select_element.cc:1469-1510.
// The TypeAheadDataSource reads the same live list/labels as SelectType; only
// the source focus and final change callbacks are added to the transaction.
impl HTMLSelectElement {
    // Source html_select_element.cc:1469-1483. Use list indices, including
    // optgroup/hr slots; disabled option labels deliberately do not match.
    pub(crate) fn TypeAheadSelectedListIndexWithOperations(
        owner: &PageSelectOperations<'_, '_>,
    ) -> i32 {
        owner
            .SelectedOption()
            .as_ref()
            .map_or(-1, |option| owner.ListIndex(option))
    }
    pub(crate) fn TypeAheadOptionCountWithOperations(owner: &PageSelectOperations<'_, '_>) -> i32 {
        owner.ListLen() as i32
    }
    pub(crate) fn TypeAheadOptionAtIndexWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        index: i32,
    ) -> Rc<[u16]> {
        if let Some(option) = usize::try_from(index)
            .ok()
            .and_then(|i| owner.ListOption(i))
        {
            if !owner.Disabled(&option) {
                return owner.OptionDisplayLabel(&option);
            }
        }
        Rc::from([])
    }
    // Source html_select_element.cc:1485-1510. Session matching completes
    // before selection/focus callbacks, so listener reentry borrows live owners.
    pub(crate) fn TypeAheadFindWithOperations(
        owner: &PageSelectOperations<'_, '_>,
        type_ahead: &TypeAhead,
        event: &SelectEvent,
    ) {
        let index = type_ahead.HandleEvent(
            owner,
            event,
            event.char_code as u16,
            kMatchPrefix | kCycleFirstChar,
        );
        if index < 0 {
            return;
        }
        let option = owner
            .ListOption(index as usize)
            .expect("typeahead matched a live option");
        let customizable_popup = owner.TypeAheadCustomizablePopupVisible();
        let customizable_in_page = !owner.UsesMenuList() && owner.IsAppearanceBase();
        if customizable_popup || customizable_in_page {
            owner.FocusOptionWithScriptTrigger(&option);
            return;
        }
        Self::SelectOptionWithOperations(owner, Some(option), USER_SELECTION_FLAGS, 0);
        owner.TypeAheadListBoxOnChange();
    }
}

impl HTMLSelectElement {
    // html_select_element.cc:1113-1141. A single menu commits by identity,
    // while an in-page list can toggle even its only selected option off.
    pub(crate) fn SelectOptionFromPopoverPickerOrListbox(
        owner: &PageSelectOperations<'_, '_>,
        option: u64,
    ) {
        if owner.UsesMenuList() && !owner.IsMultiple() {
            owner.SelectOptionByPopupIdentity(Some(option));
            crate::IOptionSelectionOwner::HidePopup(owner);
            return;
        }
        owner.SetSelected(&option, !owner.Selected(&option), false);
        owner.SetDirty(&option);
        if !owner.IsMultiple() {
            owner.DeselectItems(Some(&option));
        }
        owner.SetNeedsValidityCheck();
        owner.DispatchInputEvent();
        owner.DispatchChangeEvent();
        if owner.IsMultiple() {
            owner.UpdateSelectedcontentsMultiple();
        } else {
            owner.UpdateSelectedcontentsSingle(owner.Selected(&option).then_some(&option));
        }
        owner.UpdateTextStyleAndContent();
    }
}
