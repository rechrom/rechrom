// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license in Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/select_type.h:27-65,77-103
// Source: core/html/forms/select_type.cc:390-437,922-951,1041-1156.
#![allow(non_snake_case)]

use foundation::Persistent;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use std::{cell::Cell, rc::Rc};

/// The frame lends one live menu and its current SelectType state for the call.
pub struct MenuListSelectionInput<'a> {
    pub node: u64,
    pub owner: &'a dyn IMenuListSelectionOwner,
    pub state: &'a MenuListActiveOptionState,
}

// Kept: HTMLSelectElement and its live MenuListSelectType effects, select_type.cc:390-437,922-951,1041-1156.
pub trait IMenuListSelectionOwner {
    fn SelectedListIndex(&self) -> i32;
    fn ListLength(&self) -> i32;
    /// Walk the shared SelectType list by a signed number of list items.
    fn NextSelectableOption(&self, index: i32, offset: i32) -> Option<u64>;
    fn SelectMenuOption(&self, option: u64);
    fn LastOnChangeOption(&self) -> Option<u64>;
    fn SetLastOnChangeOption(&self, option: Option<u64>);
    fn RefreshLabel(&self);
    fn NativePopupIsVisible(&self) -> bool;
    fn UpdatePopupFromElement(&self);
    fn InvalidateValidity(&self);
    fn DispatchInputAndChange(&self);
    fn CanNotifyActiveOption(&self) -> bool;
    fn OptionIndex(&self, option: u64) -> i32;
    fn OptionAtListIndex(&self, index: usize) -> Option<u64>;
    fn NotifyActiveOptionChanged(&self, previous: Option<u64>);
    fn IndexToSelectOnCancel(&self) -> i32;
    fn IsAppearanceBase(&self) -> bool;
    fn SelectAutofillPopoverPreviewEnabled(&self) -> bool;
    fn SuggestedOption(&self) -> Option<u64>;
    /// A multiple select supplies its count and first selected option in one read.
    fn MultipleSelection(&self) -> Option<(usize, Option<u64>)>;
    fn OptionTextIndentedToRespectGroupLabel(&self, option: &u64) -> Rc<[u16]>;
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
    fn OptionStyle(&self, option: &u64) -> Persistent<ComputedStyle>;
    fn SetOptionStyle(&self, style: Persistent<ComputedStyle>);
    fn InnerStyle(&self) -> Persistent<ComputedStyle>;
    fn InnerHasLayoutObject(&self) -> bool;
    fn SetInnerModifiedStyleOutsideStyleRecalc(&self, style: Persistent<ComputedStyle>);
    fn SetInnerComputedStyle(&self, style: Persistent<ComputedStyle>);
    fn SetInnerTextNodeValue(&self, text: Rc<[u16]>);
    fn HasLayoutBox(&self) -> bool;
    fn AccessibilityTextChanged(&self);
}

// Kept: MenuListSelectType::DefaultEventHandler, DidSelectOption and UpdateTextStyleAndContent (select_type.cc:390-437,922-951,1041-1115).
pub trait IMenuListSelectionEngine {
    fn HandleKeydown(&self, input: &MenuListSelectionInput<'_>, key: &str) -> bool;
    fn DidSelectOption(
        &self,
        input: &MenuListSelectionInput<'_>,
        option: Option<u64>,
        dispatch_events: bool,
        update_popup: bool,
    );
    fn UpdateTextStyleAndContent(&self, input: &MenuListSelectionInput<'_>);
}

pub struct MenuListSelectionEngine;

impl IMenuListSelectionEngine for MenuListSelectionEngine {
    fn HandleKeydown(&self, input: &MenuListSelectionInput<'_>, key: &str) -> bool {
        let owner = input.owner;
        let (start, offset) = match key {
            "ArrowDown" | "ArrowRight" => (owner.SelectedListIndex(), 1),
            "ArrowUp" | "ArrowLeft" => (owner.SelectedListIndex(), -1),
            "PageDown" => (owner.SelectedListIndex(), 3),
            "PageUp" => (owner.SelectedListIndex(), -3),
            "Home" => (-1, 1),
            "End" => (owner.ListLength(), -1),
            _ => return false,
        };
        if let Some(option) = owner.NextSelectableOption(start, offset) {
            owner.SelectMenuOption(option);
        }
        true
    }

    // Dispatch may replace the entire SelectType. Recheck its identity
    // before notifying accessibility, including after a nested selection.
    fn DidSelectOption(
        &self,
        input: &MenuListSelectionInput<'_>,
        option: Option<u64>,
        dispatch_events: bool,
        update_popup: bool,
    ) {
        let owner = input.owner;
        let dispatch = dispatch_events && owner.LastOnChangeOption() != option;
        owner.SetLastOnChangeOption(option);
        owner.RefreshLabel();
        if update_popup && owner.NativePopupIsVisible() {
            owner.UpdatePopupFromElement();
        }
        owner.InvalidateValidity();
        if dispatch {
            owner.DispatchInputAndChange();
        }
        input.state.Update(owner, option);
    }

    fn UpdateTextStyleAndContent(&self, input: &MenuListSelectionInput<'_>) {
        let owner = input.owner;
        let base = owner.IsAppearanceBase();
        let multiple = owner.MultipleSelection();
        let shown = OptionToBeShown(owner, base, multiple);
        let text = UpdateTextStyleInternal(owner, shown, base, multiple);
        input.state.Update(owner, shown);
        owner.SetInnerTextNodeValue(text);
        if owner.HasLayoutBox() {
            owner.AccessibilityTextChanged();
        }
    }
}

/// MenuListSelectType::DidUpdateActiveOption, cc:1117-1141. This source
/// notification state retires with the menu-list subtype, not the Document.
pub struct MenuListActiveOptionState {
    last_index: Cell<i32>,
    has_updated: Cell<bool>,
}
impl Default for MenuListActiveOptionState {
    fn default() -> Self {
        Self {
            last_index: Cell::new(-1),
            has_updated: Cell::new(false),
        }
    }
}
impl MenuListActiveOptionState {
    fn Update(&self, owner: &dyn IMenuListSelectionOwner, option: Option<u64>) {
        if !owner.CanNotifyActiveOption() {
            return;
        }
        let index = option.map_or(-1, |option| owner.OptionIndex(option));
        if self.last_index.get() == index {
            return;
        }
        let previous = self.last_index.replace(index);
        if self.has_updated.replace(true) {
            owner.NotifyActiveOptionChanged(
                usize::try_from(previous)
                    .ok()
                    .and_then(|i| owner.OptionAtListIndex(i)),
            );
        }
    }
}

// select_type.cc:1141-1156. An uncommitted popup preview wins over autofill.
fn OptionToBeShown(
    owner: &dyn IMenuListSelectionOwner,
    is_base: bool,
    multiple: Option<(usize, Option<u64>)>,
) -> Option<u64> {
    if let Some(option) = usize::try_from(owner.IndexToSelectOnCancel())
        .ok()
        .and_then(|index| owner.OptionAtListIndex(index))
    {
        return Some(option);
    }
    if !is_base && !owner.SelectAutofillPopoverPreviewEnabled() {
        if let Some(option) = owner.SuggestedOption() {
            return Some(option);
        }
    }
    match multiple {
        Some((_, first)) => first,
        None => owner.LastOnChangeOption(),
    }
}

// select_type.cc:1041-1106. A single selection supplies both text and
// style. A count label has no originating option style.
fn UpdateTextStyleInternal(
    owner: &dyn IMenuListSelectionOwner,
    shown: Option<u64>,
    is_appearance_base: bool,
    multiple: Option<(usize, Option<u64>)>,
) -> Rc<[u16]> {
    let label_option = match multiple {
        Some((1, first)) => first,
        Some(_) => None,
        None => shown,
    };
    let (text, option_style) = if let Some(option) = label_option {
        let style = owner.OptionStyle(&option);
        (owner.OptionTextIndentedToRespectGroupLabel(&option), style)
    } else if let Some((count, _)) = multiple {
        (
            owner.MultipleOptionsSelectedText(count),
            Persistent::default(),
        )
    } else {
        (Rc::from([]), Persistent::default())
    };
    owner.SetOptionStyle(option_style.clone());
    if !is_appearance_base {
        let inner_owner = owner.InnerStyle();
        if let (Some(inner), Some(option)) = (unsafe { inner_owner.Get().as_ref() }, unsafe {
            option_style.Get().as_ref()
        }) {
            if option.Direction() != inner.Direction()
                || option.GetUnicodeBidi() != inner.GetUnicodeBidi()
                || option.GetTextAlignForLine(true) != inner.GetTextAlignForLine(true)
            {
                let mut builder = ComputedStyleBuilder::from_style(inner);
                builder.SetDirection(option.Direction());
                builder.SetUnicodeBidi(option.GetUnicodeBidi());
                builder.SetTextAlign(option.GetTextAlignForLine(true));
                let style = Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
                if owner.InnerHasLayoutObject() {
                    owner.SetInnerModifiedStyleOutsideStyleRecalc(style);
                } else {
                    owner.SetInnerComputedStyle(style);
                }
            }
        }
    }
    // WTF::String::StripWhiteSpace's default Unicode predicate.
    let start = text
        .iter()
        .position(|&c| !foundation::unicode::IsSpaceOrNewline(c))
        .unwrap_or(text.len());
    let end = text
        .iter()
        .rposition(|&c| !foundation::unicode::IsSpaceOrNewline(c))
        .map_or(start, |i| i + 1);
    if start == 0 && end == text.len() {
        text
    } else {
        Rc::from(&text[start..end])
    }
}
