// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license in Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/select_type.h:27-65,77-103
// Source: core/html/forms/select_type.cc:338-343,358-591,922-974,987-989,
// 1325-1630,1649-1702,1756-1946,2064-2075,2201-2253
// The menu-list and list-box algorithms over the Document's live select and
// option owners; platform popup construction/rendering stays with its owner.

use super::html_select_element::{
    kDeselectOtherOptionsFlag, kDispatchInputAndChangeEventFlag, HTMLSelectElement,
};
use foundation::Persistent;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Same DOM text and ComputedStyle owners; native methods are the individual
/// LayoutObject/AX/locale effects of select_type.cc:1041-1115.
// TODO(I2): one impl (Page select operations, O = u64); collapse with the O-generic select
// operation family.
pub trait MenuListTextOperations<O> {
    fn SelectAutofillPopoverPreviewEnabled(&self) -> bool;
    fn SuggestedOption(&self) -> Option<O>;
    fn OptionTextIndentedToRespectGroupLabel(&self, option: &O) -> Rc<[u16]>;
    fn OptionStyle(&self, option: &O) -> Persistent<ComputedStyle>;
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]>;
    fn InnerStyle(&self) -> Persistent<ComputedStyle>;
    fn InnerHasLayoutObject(&self) -> bool;
    fn SetInnerModifiedStyleOutsideStyleRecalc(&self, style: Persistent<ComputedStyle>);
    fn SetInnerComputedStyle(&self, style: Persistent<ComputedStyle>);
    fn SetInnerTextNodeValue(&self, text: &[u16]);
    fn HasLayoutBox(&self) -> bool;
    fn AccessibilityTextChanged(&self);
}

// A per-event scalar projection, captured with the original EventRef retained.
// Source: select_type.cc:368,454,1332-1333,1446,1570.
#[derive(Default)]
pub struct SelectEvent {
    pub kind: String,
    pub keyboard: bool,
    pub mouse: bool,
    pub gesture: bool,
    pub key: String,
    pub key_code: i32,
    pub char_code: i32,
    pub platform_time_us: i64,
    pub modifiers: i32,
    pub repeat: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
    pub button: i16,
    pub button_down: bool,
    pub from_touch: bool,
    pub target_inside_picker: bool,
    pub absolute_x: f64,
    pub absolute_y: f64,
}
// Source select_type.cc:1287-1307,1649-1669,1794-1946. These are the
// source list-box owner's scalar/identity and selection-snapshot fields. DOM
// remains the collection/selectedness owner; no option tree is retained here.
pub struct ListBoxSelectionState<O> {
    option_to_scroll_to: RefCell<Option<O>>,
    cached_state: RefCell<Vec<bool>>,
    last_on_change_selection: RefCell<Vec<bool>>,
    active_selection_anchor: RefCell<Option<O>>,
    active_selection_end: RefCell<Option<O>>,
    non_contiguous: Cell<bool>,
    active_selection_state: Cell<bool>,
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
    pub fn Update<O: Clone>(
        &self,
        owner: &impl SelectOptionStateOperations<O>,
        option: Option<&O>,
        notify: impl FnOnce(Option<O>),
    ) {
        let index = option.map_or(-1, |option| owner.Index(option));
        if self.last_index.get() == index {
            return;
        }
        let previous = usize::try_from(self.last_index.replace(index))
            .ok()
            .and_then(|index| owner.ListOption(index));
        if self.has_updated.replace(true) {
            notify(previous);
        }
    }
}
impl<O> Default for ListBoxSelectionState<O> {
    fn default() -> Self {
        Self {
            option_to_scroll_to: RefCell::new(None),
            cached_state: RefCell::new(Vec::new()),
            last_on_change_selection: RefCell::new(Vec::new()),
            active_selection_anchor: RefCell::new(None),
            active_selection_end: RefCell::new(None),
            non_contiguous: Cell::new(false),
            active_selection_state: Cell::new(false),
        }
    }
}
/// Live collection access and individual source effects, borrowed for one
/// synchronous default-action transaction. O retains only DOM identity.
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait SelectOptionStateOperations<O: Clone> {
    fn Same(&self, a: Option<&O>, b: Option<&O>) -> bool;
    fn ListLen(&self) -> usize;
    fn ListOption(&self, index: usize) -> Option<O>;
    fn OptionLen(&self) -> usize;
    fn Option(&self, index: usize) -> O;
    fn ListIndex(&self, option: &O) -> i32;
    fn Index(&self, option: &O) -> i32;
    fn Selected(&self, option: &O) -> bool;
    fn Disabled(&self, option: &O) -> bool;
    fn DisplayNone(&self, option: &O) -> bool;
    fn OptionHasLayout(&self, option: &O) -> bool;
    fn SetSelected(&self, option: &O, selected: bool, skip_observer: bool);
    fn SetDirty(&self, option: &O);
    fn IsMultiple(&self) -> bool;
    fn UsesMenuList(&self) -> bool;
    fn LastOnChangeOption(&self) -> Option<O>;
    fn OptionHasOwnerSelect(&self, option: &O) -> bool;
    fn NotifyFormStateChanged(&self);
    fn SelectedOption(&self) -> Option<O> {
        (0..self.OptionLen())
            .map(|i| self.Option(i))
            .find(|o| self.Selected(o))
    }
    fn LastSelectedOption(&self) -> Option<O> {
        (0..self.OptionLen())
            .rev()
            .map(|i| self.Option(i))
            .find(|o| self.Selected(o))
    }
}
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait SelectKeyboardOperations<O: Clone>: SelectOptionStateOperations<O> {
    fn SetMultiSelectFocused(&self, option: &O, focused: bool);
    fn SpatialNavigationEnabled(&self) -> bool;
    fn BlockDirectionKeys(&self) -> (&'static str, &'static str);
    fn ListBoxSize(&self) -> i32;
    fn ScrollToOption(&self, option: Option<&O>);
    fn IsFinishedParsingChildren(&self) -> bool;
    fn ListboxActiveIndexChanged(&self);
    fn SetNeedsValidityCheck(&self);
    fn DispatchInputEvent(&self);
    fn DispatchChangeEvent(&self);
    fn SelectMenuOption(&self, option: O);
    fn SubmitImplicitly(&self);
}
// TODO(I2): one impl after the dead native select owners were removed (Page, O = u64); collapse
// the O-generic select operation family.
pub trait MenuListSelectionOperations<O: Clone>: SelectKeyboardOperations<O> {
    fn SetLastOnChangeOption(&self, option: Option<&O>);
    fn UpdateTextStyleAndContent(&self);
    fn NativePopupIsVisible(&self) -> bool;
    fn UpdatePopupFromElement(&self);
    fn HasLayoutObject(&self) -> bool;
    fn WillBeDestroyed(&self) -> bool;
    fn DidUpdateActiveOption(&self, option: Option<&O>);
}
/// MenuListSelectType::DidSelectOption, select_type.cc:922-951. Preserve
/// label/popup/validity work before input/change callbacks and revalidate the
/// subtype before the final active-option accessibility notification.
pub fn DidSelectMenuOptionWithOperations<O: Clone>(
    owner: &impl MenuListSelectionOperations<O>,
    option: Option<O>,
    flags: u32,
    update_popup: bool,
) {
    let dispatch = flags & kDispatchInputAndChangeEventFlag != 0
        && !owner.Same(owner.LastOnChangeOption().as_ref(), option.as_ref());
    owner.SetLastOnChangeOption(option.as_ref());
    owner.UpdateTextStyleAndContent();
    if owner.NativePopupIsVisible() && update_popup {
        owner.UpdatePopupFromElement();
    }
    owner.SetNeedsValidityCheck();
    if dispatch {
        owner.DispatchInputEvent();
        owner.DispatchChangeEvent();
    }
    if owner.HasLayoutObject() && !owner.WillBeDestroyed() {
        owner.DidUpdateActiveOption(option.as_ref());
    }
}
// Source select_type.cc:2201-2253. Both native SelectType and the live DOM
// adapter use the same navigation decisions over the original list indices.
pub fn NextValidOptionWithOperations<O: Clone>(
    owner: &impl SelectKeyboardOperations<O>,
    mut index: i32,
    direction: SkipDirection,
    mut skip: i32,
) -> Option<O> {
    let mut last = None;
    index += direction as i32;
    while index >= 0 && index < owner.ListLen() as i32 {
        skip -= 1;
        if let Some(option) = owner.ListOption(index as usize) {
            if !owner.DisplayNone(&option)
                && !owner.Disabled(&option)
                && (owner.UsesMenuList() || owner.OptionHasLayout(&option))
            {
                last = Some(option);
                if skip <= 0 {
                    break;
                }
            }
        }
        index += direction as i32;
    }
    last
}
impl<O: Clone> ListBoxSelectionState<O> {
    /// ListBoxSelectType::ScrollToOption, cc:1704-1718. The original option
    /// identity replaces the pending target without posting a second task.
    pub fn QueueScrollToOption(&self, option: O) -> bool {
        self.option_to_scroll_to
            .borrow_mut()
            .replace(option)
            .is_none()
    }
    /// ScrollToOptionTask releases its target before any lifecycle work.
    pub fn TakeScrollOption(&self) -> Option<O> {
        self.option_to_scroll_to.borrow_mut().take()
    }
    /// Source ListBoxSelectType::SelectAll, select_type.cc:1756-1771. The
    /// caller has already admitted the list-box subtype and prepared layout.
    pub fn SelectAll(&self, owner: &impl SelectKeyboardOperations<O>) {
        if !owner.IsMultiple() {
            return;
        }
        self.SaveLastSelection(owner);
        self.active_selection_state.set(true);
        self.SetActiveSelectionAnchor(owner, self.Next(owner, None, SkipDirection::kSkipForwards));
        *self.active_selection_end.borrow_mut() =
            self.Next(owner, None, SkipDirection::kSkipBackwards);
        self.UpdateListBoxSelection(owner, false, false);
        self.ListBoxOnChange(owner);
    }

    fn Next(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        start: Option<&O>,
        direction: SkipDirection,
    ) -> Option<O> {
        let index = start.map_or(
            if direction == SkipDirection::kSkipForwards {
                -1
            } else {
                owner.ListLen() as i32
            },
            |o| owner.ListIndex(o),
        );
        NextValidOptionWithOperations(owner, index, direction, 1)
    }
    fn PageAway(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        start: Option<&O>,
        direction: SkipDirection,
    ) -> Option<O> {
        let page = owner.ListBoxSize() - 1;
        let index = start.map_or(-1, |o| owner.ListIndex(o));
        let edge = if direction == SkipDirection::kSkipForwards {
            0
        } else {
            owner.ListLen() as i32 - 1
        };
        NextValidOptionWithOperations(
            owner,
            edge,
            direction,
            page + if direction == SkipDirection::kSkipForwards {
                index
            } else {
                edge - index
            },
        )
    }
    pub fn SaveLastSelection(&self, owner: &impl SelectKeyboardOperations<O>) {
        *self.last_on_change_selection.borrow_mut() = (0..owner.ListLen())
            .map(|i| owner.ListOption(i).is_some_and(|o| owner.Selected(&o)))
            .collect();
    }
    pub fn SetActiveSelectionAnchor(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        option: Option<O>,
    ) {
        *self.active_selection_anchor.borrow_mut() = option;
        self.SaveListboxActiveSelection(owner);
    }
    pub fn SaveListboxActiveSelection(&self, owner: &impl SelectKeyboardOperations<O>) {
        *self.cached_state.borrow_mut() = (0..owner.OptionLen())
            .map(|i| owner.Selected(&owner.Option(i)))
            .collect();
    }
    pub fn ScrollToSelection(&self, owner: &impl SelectKeyboardOperations<O>) {
        if !owner.IsFinishedParsingChildren() {
            return;
        }
        let end = self
            .active_selection_end
            .borrow()
            .clone()
            .or_else(|| owner.LastSelectedOption());
        owner.ScrollToOption(end.as_ref());
        owner.ListboxActiveIndexChanged();
    }
    pub fn UpdateMultiSelectFocus(&self, owner: &impl SelectKeyboardOperations<O>) {
        if !owner.IsMultiple() {
            return;
        }
        let end = self.active_selection_end.borrow().clone();
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            if owner.Disabled(&option) || !owner.OptionHasLayout(&option) {
                continue;
            }
            owner.SetMultiSelectFocused(
                &option,
                owner.Same(Some(&option), end.as_ref()) && self.non_contiguous.get(),
            );
        }
        self.ScrollToSelection(owner);
    }
    pub fn DeselectItems(&self, owner: &impl SelectKeyboardOperations<O>, exclude: Option<&O>) {
        HTMLSelectElement::DeselectItemsWithoutValidationWithOperations(owner, exclude);
    }
    pub fn UpdateListBoxSelection(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        deselect: bool,
        scroll: bool,
    ) {
        let anchor = self
            .active_selection_anchor
            .borrow()
            .as_ref()
            .map_or(-1, |o| owner.Index(o));
        let end = self
            .active_selection_end
            .borrow()
            .as_ref()
            .map_or(-1, |o| owner.Index(o));
        let start = anchor.min(end);
        let end = anchor.max(end);
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            if owner.Disabled(&option) || !owner.OptionHasLayout(&option) {
                continue;
            }
            if i as i32 >= start && i as i32 <= end {
                owner.SetSelected(&option, self.active_selection_state.get(), false);
                owner.SetDirty(&option);
            } else if deselect || i >= self.cached_state.borrow().len() {
                owner.SetSelected(&option, false, false);
                owner.SetDirty(&option);
            } else {
                let selected = self.cached_state.borrow()[i];
                owner.SetSelected(&option, selected, false);
            }
        }
        self.UpdateMultiSelectFocus(owner);
        owner.SetNeedsValidityCheck();
        if scroll {
            self.ScrollToSelection(owner);
        }
        owner.NotifyFormStateChanged();
    }
    pub fn UpdateSelectedState(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        option: O,
        mut mode: SelectionMode,
    ) {
        self.SaveLastSelection(owner);
        self.active_selection_state.set(true);
        if !owner.IsMultiple() {
            mode = SelectionMode::kDeselectOthers;
        }
        if owner.Selected(&option) && mode == SelectionMode::kNotChangeOthers {
            self.active_selection_state.set(false);
            owner.SetSelected(&option, false, false);
            owner.SetDirty(&option);
        }
        if mode == SelectionMode::kDeselectOthers {
            self.DeselectItems(owner, Some(&option));
        }
        if self.active_selection_anchor.borrow().is_none()
            && mode != SelectionMode::kNotChangeOthers
        {
            self.SetActiveSelectionAnchor(owner, owner.SelectedOption());
        }
        if !owner.Disabled(&option) {
            owner.SetSelected(&option, true, false);
            owner.SetDirty(&option);
        }
        if self.active_selection_anchor.borrow().is_none() || mode != SelectionMode::kRange {
            self.SetActiveSelectionAnchor(owner, Some(option.clone()));
        }
        *self.active_selection_end.borrow_mut() = Some(option);
        self.UpdateListBoxSelection(owner, mode != SelectionMode::kNotChangeOthers, true);
    }
    pub fn ToggleSelection(&self, owner: &impl SelectKeyboardOperations<O>, option: O) {
        self.active_selection_state
            .set(!self.active_selection_state.get());
        self.UpdateSelectedState(owner, option, SelectionMode::kNotChangeOthers);
        self.ListBoxOnChange(owner);
    }
    /// Source ListBoxSelectType::HandleMouseRelease, select_type.cc:1892-1895.
    /// Keep the retained cache private and share this original release branch
    /// with native SelectType and the call-scoped DOM operations adapter.
    pub fn HandleMouseRelease(&self, owner: &impl SelectKeyboardOperations<O>) {
        if !self.last_on_change_selection.borrow().is_empty() {
            self.ListBoxOnChange(owner);
        }
    }
    pub fn ListBoxOnChange(&self, owner: &impl SelectKeyboardOperations<O>) {
        if self.last_on_change_selection.borrow().is_empty()
            || self.last_on_change_selection.borrow().len() != owner.ListLen()
        {
            owner.DispatchChangeEvent();
            return;
        }
        let mut changed = false;
        for i in 0..owner.ListLen() {
            let selected = owner.ListOption(i).is_some_and(|o| owner.Selected(&o));
            let mut cache = self.last_on_change_selection.borrow_mut();
            changed |= selected != cache[i];
            cache[i] = selected;
        }
        if changed {
            owner.DispatchInputEvent();
            owner.DispatchChangeEvent();
        }
    }
    // Source select_type.cc:1598-1617,1619-1626. Keep retained anchor/end
    // identities when selection is programmatic; clear only a removed option.
    pub fn DidSelectOption(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        option: Option<O>,
        flags: u32,
    ) {
        if let Some(option) = option {
            let single = !owner.IsMultiple();
            let deselect = flags & kDeselectOtherOptionsFlag != 0;
            if self.active_selection_anchor.borrow().is_none() || single || deselect {
                self.SetActiveSelectionAnchor(owner, Some(option.clone()));
            }
            if self.active_selection_end.borrow().is_none() || single || deselect {
                *self.active_selection_end.borrow_mut() = Some(option);
            }
        }
        self.ScrollToSelection(owner);
        owner.SetNeedsValidityCheck();
    }
    pub fn ForgetRemovedOptions(&self, owner: &impl SelectKeyboardOperations<O>) {
        let anchor = self.active_selection_anchor.borrow().clone();
        if anchor.as_ref().is_some_and(|o| owner.ListIndex(o) < 0) {
            self.active_selection_anchor.borrow_mut().take();
        }
        let end = self.active_selection_end.borrow().clone();
        if end.as_ref().is_some_and(|o| owner.ListIndex(o) < 0) {
            self.active_selection_end.borrow_mut().take();
        }
    }
    // Source select_type.cc:1444-1596. The original keyboard branches and
    // source selection calls are shared with the native ListBoxSelectType.
    pub fn HandleKeyboard(
        &self,
        owner: &impl SelectKeyboardOperations<O>,
        input: &SelectEvent,
    ) -> bool {
        if !input.keyboard {
            return false;
        }
        if input.kind == "keydown" {
            let (next, previous) = owner.BlockDirectionKeys();
            let active = self.active_selection_end.borrow().clone();
            let start = active.clone().or_else(|| {
                if input.key == next || input.key == "PageDown" {
                    owner.LastSelectedOption()
                } else {
                    owner.SelectedOption()
                }
            });
            let end = if input.key == next {
                self.Next(owner, start.as_ref(), SkipDirection::kSkipForwards)
            } else if input.key == previous {
                self.Next(owner, start.as_ref(), SkipDirection::kSkipBackwards)
            } else if input.key == "PageDown" {
                self.PageAway(owner, start.as_ref(), SkipDirection::kSkipForwards)
            } else if input.key == "PageUp" {
                self.PageAway(owner, start.as_ref(), SkipDirection::kSkipBackwards)
            } else if input.key == "Home" {
                self.Next(owner, None, SkipDirection::kSkipForwards)
            } else if input.key == "End" {
                self.Next(owner, None, SkipDirection::kSkipBackwards)
            } else {
                None
            };
            if owner.SpatialNavigationEnabled()
                && (matches!(input.key.as_str(), "ArrowLeft" | "ArrowRight")
                    || matches!(input.key.as_str(), "ArrowDown" | "ArrowUp")
                        && owner.Same(end.as_ref(), active.as_ref()))
            {
                return false;
            }
            let control = if cfg!(target_os = "macos") {
                input.meta
            } else {
                input.ctrl
            };
            if owner.IsMultiple() && input.key_code == 32 && control {
                if let Some(end) = active {
                    self.ToggleSelection(owner, end);
                    return true;
                }
            }
            if let Some(end) = end {
                self.SaveLastSelection(owner);
                *self.active_selection_end.borrow_mut() = Some(end.clone());
                self.non_contiguous.set(owner.IsMultiple() && control);
                let should_select_active_option = !owner.IsMultiple()
                    || input.shift
                    || (!owner.SpatialNavigationEnabled() && !self.non_contiguous.get());
                if should_select_active_option {
                    self.active_selection_state.set(true);
                }
                let deselect = !owner.IsMultiple() || (!input.shift && should_select_active_option);
                if self.active_selection_anchor.borrow().is_none() || deselect {
                    if deselect {
                        self.DeselectItems(owner, None);
                    }
                    self.SetActiveSelectionAnchor(owner, Some(end.clone()));
                }
                owner.ScrollToOption(Some(&end));
                if should_select_active_option || self.non_contiguous.get() {
                    if should_select_active_option {
                        self.UpdateListBoxSelection(owner, deselect, true);
                        self.ListBoxOnChange(owner);
                    }
                    self.UpdateMultiSelectFocus(owner);
                } else {
                    self.ScrollToSelection(owner);
                }
                return true;
            }
        } else if input.kind == "keypress" {
            if input.key_code == 13 {
                owner.SubmitImplicitly();
                return true;
            }
            if owner.IsMultiple()
                && input.key_code == 32
                && (owner.SpatialNavigationEnabled() || self.non_contiguous.get())
            {
                let option = self.active_selection_end.borrow().clone().or_else(|| {
                    self.Next(
                        owner,
                        owner.LastSelectedOption().as_ref(),
                        SkipDirection::kSkipForwards,
                    )
                });
                if let Some(option) = option {
                    self.ToggleSelection(owner, option);
                    return true;
                }
            }
        }
        false
    }
}
// Source select_type.cc:390-437. Popup and spatial-navigation policy gates
// remain in the caller; selection/navigation executes once here.
pub fn HandleMenuListKeydownWithOperations<O: Clone>(
    owner: &impl SelectKeyboardOperations<O>,
    input: &SelectEvent,
) -> bool {
    let index = owner
        .SelectedOption()
        .as_ref()
        .map_or(-1, |o| owner.ListIndex(o));
    let option = match input.key.as_str() {
        "ArrowDown" | "ArrowRight" => {
            NextValidOptionWithOperations(owner, index, SkipDirection::kSkipForwards, 1)
        }
        "ArrowUp" | "ArrowLeft" => {
            NextValidOptionWithOperations(owner, index, SkipDirection::kSkipBackwards, 1)
        }
        "PageDown" => NextValidOptionWithOperations(owner, index, SkipDirection::kSkipForwards, 3),
        "PageUp" => NextValidOptionWithOperations(owner, index, SkipDirection::kSkipBackwards, 3),
        "Home" => NextValidOptionWithOperations(owner, -1, SkipDirection::kSkipForwards, 1),
        "End" => NextValidOptionWithOperations(
            owner,
            owner.ListLen() as i32,
            SkipDirection::kSkipBackwards,
            1,
        ),
        _ => return false,
    };
    if let Some(option) = option {
        owner.SelectMenuOption(option);
    }
    true
}

// Source: select_type.h:85.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SkipDirection {
    kSkipBackwards = -1,
    kSkipForwards = 1,
}
// Shared source algorithm from select_type.cc:1041-1106 over the Document's
// canonical option/style owners.
/// MenuListSelectType::OptionToBeShown, cc:1141-1156. Preserve cancel-preview
/// option identity and the source autofill/base-appearance admission.
pub fn MenuListOptionToBeShownWithOperations<O: Clone>(
    owner: &impl SelectOptionStateOperations<O>,
    text: &dyn MenuListTextOperations<O>,
    cancel_index: i32,
    is_base: bool,
) -> Option<O> {
    if let Some(option) = usize::try_from(cancel_index)
        .ok()
        .and_then(|index| owner.ListOption(index))
    {
        return Some(option);
    }
    if !text.SelectAutofillPopoverPreviewEnabled() && !is_base {
        if let Some(option) = text.SuggestedOption() {
            return Some(option);
        }
    }
    if owner.IsMultiple() {
        owner.SelectedOption()
    } else {
        owner.LastOnChangeOption()
    }
}
pub fn UpdateMenuListTextStyleWithOperations<O: Clone>(
    owner: &impl SelectOptionStateOperations<O>,
    text_owner: &dyn MenuListTextOperations<O>,
    shown: Option<&O>,
    option_style_owner: &RefCell<Persistent<ComputedStyle>>,
    is_appearance_base: bool,
) -> Rc<[u16]> {
    let mut option_style = Persistent::default();
    let text = if owner.IsMultiple() {
        let mut count = 0;
        let mut selected = None;
        for index in 0..owner.OptionLen() {
            let option = owner.Option(index);
            if owner.Selected(&option) {
                count += 1;
                if count == 1 {
                    selected = Some(option);
                }
            }
        }
        if count == 1 {
            let selected = selected.expect("one selected option");
            option_style = text_owner.OptionStyle(&selected);
            text_owner.OptionTextIndentedToRespectGroupLabel(&selected)
        } else {
            text_owner.MultipleOptionsSelectedText(count)
        }
    } else if let Some(option) = shown {
        option_style = text_owner.OptionStyle(option);
        text_owner.OptionTextIndentedToRespectGroupLabel(option)
    } else {
        Rc::from([])
    };
    *option_style_owner.borrow_mut() = option_style.clone();
    if !is_appearance_base {
        let inner_owner = text_owner.InnerStyle();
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
                if text_owner.InnerHasLayoutObject() {
                    text_owner.SetInnerModifiedStyleOutsideStyleRecalc(style);
                } else {
                    text_owner.SetInnerComputedStyle(style);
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
    Rc::from(&text[start..end])
}
// Source: select_type.cc:1287-1307.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SelectionMode {
    kDeselectOthers,
    kRange,
    kNotChangeOthers,
}
