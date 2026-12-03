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

use super::select_type::SelectEvent;
use super::type_ahead::{kCycleFirstChar, kMatchPrefix, TypeAhead, TypeAheadDataSource};
use std::rc::Rc;

// Borrowed indexed access is the retained DOM collection itself, including
// non-option list entries. No Vec of DOM nodes crosses this boundary.
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait SelectFormDataOperations {
    type Option;
    fn NameForFormData(&self) -> Rc<[u16]>;
    fn OptionLen(&self) -> usize;
    fn Option(&self, index: usize) -> Self::Option;
    fn Selected(&self, option: &Self::Option) -> bool;
    fn IsDisabled(&self, option: &Self::Option) -> bool;
    fn ValueForFormData(&self, option: &Self::Option) -> Rc<[u16]>;
}
// Source: html_select_element.h:493-504.
pub const kDeselectOtherOptionsFlag: u32 = 1;
pub const kDispatchInputAndChangeEventFlag: u32 = 2;
pub const kMakeOptionDirtyFlag: u32 = 4;
pub const kDontUpdateSelectedcontentFlag: u32 = 8;
pub const USER_SELECTION_FLAGS: u32 = 1 | 2 | 4;

// Source: html_select_element.h ResetReason; cc:778-821.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ResetReason {
    Reset,
    SelectedOptionRemoved,
    OptionInsertedOrRemoved,
}

pub struct HTMLSelectElement;
impl HTMLSelectElement {
    /// html_select_element.cc:1328-1338. Iterate the canonical option list,
    /// using each option's own disabledness rather than select list indexes.
    pub fn AppendWithOperations<O: SelectFormDataOperations>(
        owner: &O,
        data: &mut interaction_event_dispatch::core::fileapi::form_data::FormData,
    ) {
        let name = owner.NameForFormData();
        if name.is_empty() {
            return;
        }
        for index in 0..owner.OptionLen() {
            let option = owner.Option(index);
            if owner.Selected(&option) && !owner.IsDisabled(&option) {
                data.AppendFromElement(&name, &owner.ValueForFormData(&option));
            }
        }
    }
    // Source: html_select_element.cc:1683-1689.
    pub fn ValueMissingWithState(
        required: bool,
        selected_index: Option<i32>,
        placeholder: bool,
    ) -> bool {
        required && selected_index.is_none_or(|index| index == 0 && placeholder)
    }
}

// Source: html_select_element.cc:1576-1580: FocusUnit code
// (interaction_focus core/html/forms/html_select_element.rs).
pub use interaction_focus::core::html::forms::html_select_element::NativeArrowKeyAxes;

/// Borrowed HTMLSelectElement control facts. Persistent keyboard selection
/// fields remain in ListBoxSelectionState, and last-on-change identity remains
/// on the canonical DOM select owner.
// TODO(I2): one impl (Page select operations, O = u64); collapse with the O-generic select
// operation family.
pub trait SelectElementKeyboardOperations<O: Clone>:
    super::select_type::SelectKeyboardOperations<O> + SelectResetOperations<O>
{
    fn HasLayoutObject(&self) -> bool;
    fn IsDisabledFormControl(&self) -> bool;
    fn IsAppearanceBase(&self) -> bool;
    fn SetUserHasEditedTheField(&self);
}
impl HTMLSelectElement {
    // Source html_select_element.cc:1380-1416; select_type.cc:358-437,
    // 1444-1596. Only the reachable keyboard/default-action ranges use this
    // borrowed entry; popup host lifecycle remains a separate capability.
    pub fn HandleKeyboardWithOperations<O: Clone>(
        owner: &impl SelectTypeAheadOperations<O>,
        state: &super::select_type::ListBoxSelectionState<O>,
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
        let handled = if owner.IsAppearanceBase() {
            false
        } else if owner.UsesMenuList() {
            if input.kind == "keydown" && input.keyboard && input.modifiers & 15 == 0 {
                super::select_type::HandleMenuListKeydownWithOperations(owner, input)
            } else if input.kind == "keypress" && input.keyboard && input.key_code == 13 {
                owner.SubmitImplicitly();
                Self::DispatchEventsIfSelectedOptionChangedWithOperations(owner);
                true
            } else {
                false
            }
        } else {
            state.HandleKeyboard(owner, input)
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
    pub fn SelectMenuOptionWithOperations<O: Clone>(
        owner: &impl SelectElementKeyboardOperations<O>,
        option: O,
    ) {
        Self::SelectOptionWithOperations(owner, Some(option), USER_SELECTION_FLAGS, 0);
    }
    pub fn DispatchEventsIfSelectedOptionChangedWithOperations<O: Clone>(
        owner: &impl SelectElementKeyboardOperations<O>,
    ) {
        let selected = owner.SelectedOption();
        if !owner.Same(owner.LastOnChangeOption().as_ref(), selected.as_ref()) {
            owner.SetLastOnChangeOption(selected.as_ref());
            owner.DispatchInputEvent();
            owner.DispatchChangeEvent();
        }
    }
}

/// Source selection transaction's live state/effect leaves. The native
/// retained owner and the borrowed DOM adapter use this same implementation.
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait SelectOptionOperations<O: Clone>:
    super::select_type::SelectOptionStateOperations<O>
{
    fn SetSelectionAutofillState(&self, state: u8);
    fn SelectedcontentSpecEnabled(&self) -> bool;
    fn UpdateSelectedcontentsSingle(&self, option: Option<&O>);
    fn UpdateSelectedcontentsMultiple(&self);
    fn DidSelectOption(&self, option: Option<O>, flags: u32, update_popup: bool);
    fn UpdateOptionMutationObserver(&self, option: &O);
    fn DocumentIsActive(&self) -> bool;
    fn DidChangeSelectionInSelectControl(&self);
}
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait SelectResetOperations<O: Clone>: SelectOptionOperations<O> {
    fn DefaultSelected(&self, option: &O) -> bool;
    fn SetDirtyState(&self, option: &O, dirty: bool);
    fn Size(&self) -> u32;
    fn SetLastOnChangeOption(&self, option: Option<&O>);
    fn UpdateTextStyleAndContent(&self);
    fn SetResetNeedsValidityCheck(&self);
    fn BaseResetImpl(&self);
}
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait SelectFormStateOperations<O: Clone>: SelectResetOperations<O> {
    fn ValueForFormState(&self, option: &O) -> Rc<[u16]>;
}
impl HTMLSelectElement {
    pub fn SaveFormControlStateWithOperations<O: Clone>(
        owner: &impl SelectFormStateOperations<O>,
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
    pub fn RestoreFormControlStateWithOperations<O: Clone>(
        owner: &impl SelectFormStateOperations<O>,
        state: &[Rc<[u16]>],
    ) {
        use crate::platform::wtf::text::string_to_number::StringToUintLoose;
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
                Self::ResetToDefaultSelectionWithOperations(owner, ResetReason::Reset);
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
    pub fn SelectOptionWithOperations<O: Clone>(
        owner: &impl SelectOptionOperations<O>,
        option: Option<O>,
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
        if !owner.SelectedcontentSpecEnabled() || flags & kDontUpdateSelectedcontentFlag == 0 {
            if owner.IsMultiple() {
                owner.UpdateSelectedcontentsMultiple();
            } else {
                owner.UpdateSelectedcontentsSingle(option.as_ref());
            }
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
    pub fn DeselectItemsWithoutValidationWithOperations<O: Clone>(
        owner: &impl super::select_type::SelectOptionStateOperations<O>,
        exclude: Option<&O>,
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
    // Source html_select_element.cc:778-821.
    pub fn ResetToDefaultSelectionWithOperations<O: Clone>(
        owner: &impl SelectResetOperations<O>,
        reason: ResetReason,
    ) {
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
                last_selected = Some(option.clone());
            }
            if first_enabled.is_none() && !owner.Disabled(&option) {
                first_enabled = Some(option);
                if reason == ResetReason::SelectedOptionRemoved {
                    break;
                }
            }
        }
        if last_selected.is_none()
            && owner.Size() <= 1
            && first_enabled.as_ref().is_none_or(|o| !owner.Selected(o))
        {
            let flags = match reason {
                ResetReason::SelectedOptionRemoved => kDontUpdateSelectedcontentFlag,
                ResetReason::OptionInsertedOrRemoved => {
                    kDeselectOtherOptionsFlag | kDontUpdateSelectedcontentFlag
                }
                ResetReason::Reset => kDeselectOtherOptionsFlag,
            };
            Self::SelectOptionWithOperations(owner, first_enabled.clone(), flags, 0);
            last_selected = first_enabled;
            changed = true;
        }
        if changed {
            owner.SetResetNeedsValidityCheck();
        }
        owner.SetLastOnChangeOption(last_selected.as_ref());
    }
    // Source html_select_element.cc:1340-1348.
    pub fn ResetWithOperations<O: Clone>(owner: &impl SelectResetOperations<O>) {
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            owner.SetSelected(&option, owner.DefaultSelected(&option), false);
            owner.SetDirtyState(&option, false);
        }
        Self::ResetToDefaultSelectionWithOperations(owner, ResetReason::Reset);
        owner.UpdateTextStyleAndContent();
        owner.SetResetNeedsValidityCheck();
        owner.BaseResetImpl();
    }
}
// Source html_select_element.h:527-530; html_select_element.cc:1469-1510.
// The TypeAheadDataSource reads the same live list/labels as SelectType; only
// the source focus and final change callbacks are added to the transaction.
// TODO(I2): one impl (Page select operations, O = u64); collapse with the O-generic select
// operation family.
pub trait SelectTypeAheadOperations<O: Clone>:
    SelectElementKeyboardOperations<O> + TypeAheadDataSource
{
    fn TypeAheadCustomizablePopupVisible(&self) -> bool;
    fn OptionDisplayLabel(&self, option: &O) -> Rc<[u16]>;
    fn FocusOptionWithScriptTrigger(&self, option: &O);
    fn TypeAheadListBoxOnChange(&self);
}
impl HTMLSelectElement {
    // Source html_select_element.cc:1469-1483. Use list indices, including
    // optgroup/hr slots; disabled option labels deliberately do not match.
    pub fn TypeAheadSelectedListIndexWithOperations<O: Clone>(
        owner: &impl SelectTypeAheadOperations<O>,
    ) -> i32 {
        owner
            .SelectedOption()
            .as_ref()
            .map_or(-1, |option| owner.ListIndex(option))
    }
    pub fn TypeAheadOptionCountWithOperations<O: Clone>(
        owner: &impl SelectTypeAheadOperations<O>,
    ) -> i32 {
        owner.ListLen() as i32
    }
    pub fn TypeAheadOptionAtIndexWithOperations<O: Clone>(
        owner: &impl SelectTypeAheadOperations<O>,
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
    pub fn TypeAheadFindWithOperations<O: Clone>(
        owner: &impl SelectTypeAheadOperations<O>,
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
