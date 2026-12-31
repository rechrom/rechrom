// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license in Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/html/forms/select_type.h:27-65,77-103
// Source: core/html/forms/select_type.cc:1287-1307,1325-1626,1649-1771,1794-1946,2201-2253.
#![allow(non_snake_case, non_camel_case_types)]

use std::cell::{Cell, RefCell};

// Source: select_type.h:85.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum SkipDirection {
    kSkipBackwards = -1,
    kSkipForwards = 1,
}

/// Only the fields used by ListBoxSelectType. Borrow the key from the native event.
#[derive(Clone, Copy)]
pub enum ListBoxKey<'a> {
    Down {
        key: &'a str,
        code: i32,
        shift: bool,
        accelerator: bool,
    },
    Press {
        code: i32,
    },
}

/// MouseEvent's primary-button path. Resolve the raw target only after
/// focus and lifecycle work, either of which can replace the option.
#[derive(Clone, Copy, Debug)]
pub enum SelectMouseEvent {
    Down {
        target: Option<u64>,
        shift: bool,
        accelerator: bool,
        from_touch: bool,
        location: (f32, f32),
    },
    Drag {
        target: Option<u64>,
    },
    Up,
}

// Kept: EventHandler and Page::GetAutoscrollController (select_type.cc:1378-1441).
pub trait IListBoxAutoscroll {
    fn SetMouseDownMayStartAutoscroll(&self);
    fn InResizeMode(&self) -> bool;
    fn StartAutoscrollForSelection(&self, node: u64);
    /// True when StopAutoscroll delivered the release to the pressed node.
    fn StopAutoscrollFor(&self, node: u64) -> bool;
}

// Kept: ListBoxSelectType's live HTMLSelectElement and option operations (select_type.cc:1444-1946).
pub trait IListBoxSelectionOwner {
    fn FocusForSelection(&self);
    fn IsLiveListBox(&self) -> bool;
    fn IsDisabledFormControl(&self) -> bool;
    fn EventTargetOption(&self, target: Option<u64>) -> Option<u64>;
    fn NextValidOption(&self, index: i32, direction: SkipDirection, skip: i32) -> Option<u64>;
    fn DeselectItems(&self, exclude: Option<&u64>);
    fn BlockDirectionKeys(&self) -> (&'static str, &'static str);
    fn Disabled(&self, option: &u64) -> bool;
    fn DispatchChangeEvent(&self);
    fn DispatchInputEvent(&self);
    fn Index(&self, option: &u64) -> i32;
    fn IsFinishedParsingChildren(&self) -> bool;
    fn IsMultiple(&self) -> bool;
    fn LastSelectedOption(&self) -> Option<u64>;
    fn ListBoxSize(&self) -> i32;
    fn ListIndex(&self, option: &u64) -> i32;
    fn ListLen(&self) -> usize;
    fn ListOption(&self, index: usize) -> Option<u64>;
    fn ListboxActiveIndexChanged(&self);
    fn NotifyFormStateChanged(&self);
    fn Option(&self, index: usize) -> u64;
    fn OptionHasLayout(&self, option: &u64) -> bool;
    fn OptionLen(&self) -> usize;
    fn ScrollToOption(&self, option: Option<&u64>);
    fn Selected(&self, option: &u64) -> bool;
    fn SelectedOption(&self) -> Option<u64>;
    fn SetDirty(&self, option: &u64);
    fn SetMultiSelectFocused(&self, option: &u64, focused: bool);
    fn SetNeedsValidityCheck(&self);
    fn SetSelected(&self, option: &u64, selected: bool, skip_observer: bool);
    fn SpatialNavigationEnabled(&self) -> bool;
    fn SubmitImplicitly(&self);
}

/// One synchronous selection transaction. The control owns the state for
/// this list box, and retains no option collection across callbacks.
pub struct ListBoxSelectionInput<'a> {
    pub node: u64,
    pub owner: &'a dyn IListBoxSelectionOwner,
    pub autoscroll: &'a dyn IListBoxAutoscroll,
    pub state: &'a ListBoxSelectionState,
}

impl ListBoxSelectionInput<'_> {
    // Focus dispatches script. Recheck the subtype before resolving the
    // original raw target, without retaining an option across the callback.
    fn FocusAndFindOption(&self, target: Option<u64>) -> Option<u64> {
        self.owner.FocusForSelection();
        if !self.owner.IsLiveListBox() {
            return None;
        }
        self.owner.EventTargetOption(target)
    }
}

// Kept: ListBoxSelectType selection transactions (select_type.cc:1325-1626,1756-1771,1892-1895).
pub trait IListBoxSelectionEngine {
    fn HandleGestureTap(
        &self,
        input: &ListBoxSelectionInput<'_>,
        target: Option<u64>,
        shift: bool,
    ) -> bool;
    fn HandleMouse(&self, input: &ListBoxSelectionInput<'_>, event: SelectMouseEvent) -> bool;
    fn HandleKeyboard(&self, input: &ListBoxSelectionInput<'_>, key: ListBoxKey<'_>) -> bool;
    fn SelectAll(&self, input: &ListBoxSelectionInput<'_>);
    fn HandleMouseRelease(&self, input: &ListBoxSelectionInput<'_>);
    fn ListBoxOnChange(&self, input: &ListBoxSelectionInput<'_>);
    fn DidSelectOption(
        &self,
        input: &ListBoxSelectionInput<'_>,
        option: Option<u64>,
        deselect_others: bool,
    );
    fn OptionRemoved(&self, state: &ListBoxSelectionState, option: u64);
    fn ClearLastOnChangeSelection(&self, state: &ListBoxSelectionState);
    fn FinishParsingChildren(&self, input: &ListBoxSelectionInput<'_>);
}

pub struct ListBoxSelectionEngine;
impl IListBoxSelectionEngine for ListBoxSelectionEngine {
    // select_type.cc:1334-1353. A tap commits immediately. Consuming an
    // option prevents GestureManager from replaying it as a mouse click.
    fn HandleGestureTap(
        &self,
        input: &ListBoxSelectionInput<'_>,
        target: Option<u64>,
        shift: bool,
    ) -> bool {
        let Some(option) = input.FocusAndFindOption(target) else {
            return false;
        };
        if !input.owner.IsDisabledFormControl() {
            let mode = if shift {
                SelectionMode::kRange
            } else {
                SelectionMode::kNotChangeOthers
            };
            input.state.UpdateSelectedState(input.owner, option, mode);
            self.ListBoxOnChange(input);
        }
        true
    }

    // ListBoxSelectType::DefaultEventHandler (select_type.cc:1355-1443).
    fn HandleMouse(&self, input: &ListBoxSelectionInput<'_>, event: SelectMouseEvent) -> bool {
        let owner = input.owner;
        let state = input.state;
        match event {
            SelectMouseEvent::Down {
                target,
                shift,
                accelerator,
                ..
            } => {
                let Some(option) = input.FocusAndFindOption(target) else {
                    return false;
                };
                if owner.IsDisabledFormControl() {
                    return false;
                }
                if !owner.Disabled(&option) {
                    let mode = if shift {
                        SelectionMode::kRange
                    } else if accelerator {
                        SelectionMode::kNotChangeOthers
                    } else {
                        SelectionMode::kDeselectOthers
                    };
                    state.UpdateSelectedState(owner, option, mode);
                }
                input.autoscroll.SetMouseDownMayStartAutoscroll();
                return true;
            }
            SelectMouseEvent::Drag { target } => {
                if input.autoscroll.InResizeMode() {
                    return false;
                }
                input.autoscroll.StartAutoscrollForSelection(input.node);
                if !owner.IsLiveListBox()
                    || owner.IsDisabledFormControl()
                    || state.last_on_change_selection.borrow().is_empty()
                {
                    return false;
                }
                if let Some(option) = owner.EventTargetOption(target) {
                    let multiple = owner.IsMultiple();
                    if multiple {
                        if state.active_selection_anchor.borrow().is_none() {
                            return false;
                        }
                    } else {
                        state.SetActiveSelectionAnchor(owner, Some(option));
                    }
                    *state.active_selection_end.borrow_mut() = Some(option);
                    state.UpdateListBoxSelection(owner, !multiple, true);
                }
            }
            SelectMouseEvent::Up => {
                if !input.autoscroll.StopAutoscrollFor(input.node) {
                    self.HandleMouseRelease(input);
                }
            }
        }
        false
    }

    fn HandleKeyboard(&self, input: &ListBoxSelectionInput<'_>, key: ListBoxKey<'_>) -> bool {
        input.state.HandleKeyboard(input.owner, key)
    }
    fn SelectAll(&self, input: &ListBoxSelectionInput<'_>) {
        input.state.SelectAll(input.owner);
    }
    fn HandleMouseRelease(&self, input: &ListBoxSelectionInput<'_>) {
        input.state.HandleMouseRelease(input.owner);
    }
    fn ListBoxOnChange(&self, input: &ListBoxSelectionInput<'_>) {
        input.state.ListBoxOnChange(input.owner);
    }
    fn DidSelectOption(
        &self,
        input: &ListBoxSelectionInput<'_>,
        option: Option<u64>,
        deselect_others: bool,
    ) {
        input
            .state
            .DidSelectOption(input.owner, option, deselect_others);
    }
    // ListBoxSelectType::OptionRemoved, select_type.cc:1619-1626.
    fn OptionRemoved(&self, state: &ListBoxSelectionState, option: u64) {
        for slot in [
            &state.option_to_scroll_to,
            &state.active_selection_anchor,
            &state.active_selection_end,
        ] {
            let mut target = slot.borrow_mut();
            if *target == Some(option) {
                *target = None;
            }
        }
    }
    // ListBoxSelectType::ClearLastOnChangeSelection, select_type.cc:1939-1942.
    fn ClearLastOnChangeSelection(&self, state: &ListBoxSelectionState) {
        state.last_on_change_selection.borrow_mut().clear();
    }
    fn FinishParsingChildren(&self, input: &ListBoxSelectionInput<'_>) {
        input
            .owner
            .ScrollToOption(input.owner.SelectedOption().as_ref());
        input.owner.ListboxActiveIndexChanged();
    }
}

// Source select_type.cc:1287-1307,1649-1669,1794-1946. These are the
// source list-box owner's scalar/identity and selection-snapshot fields. DOM
// remains the collection/selectedness owner; no option tree is retained here.
#[derive(Default)]
pub struct ListBoxSelectionState {
    option_to_scroll_to: RefCell<Option<u64>>,
    cached_state: RefCell<Vec<bool>>,
    last_on_change_selection: RefCell<Vec<bool>>,
    active_selection_anchor: RefCell<Option<u64>>,
    active_selection_end: RefCell<Option<u64>>,
    non_contiguous: Cell<bool>,
    active_selection_state: Cell<bool>,
}
impl ListBoxSelectionState {
    /// ListBoxSelectType::ScrollToOption, cc:1704-1718. The original option
    /// identity replaces the pending target without posting a second task.
    pub fn QueueScrollToOption(&self, option: u64) -> bool {
        self.option_to_scroll_to
            .borrow_mut()
            .replace(option)
            .is_none()
    }
    /// ScrollToOptionTask releases its target before any lifecycle work.
    pub fn TakeScrollOption(&self) -> Option<u64> {
        self.option_to_scroll_to.borrow_mut().take()
    }
    /// Source ListBoxSelectType::SelectAll, select_type.cc:1756-1771. The
    /// caller has already admitted the list-box subtype and prepared layout.
    fn SelectAll(&self, owner: &dyn IListBoxSelectionOwner) {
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
        owner: &dyn IListBoxSelectionOwner,
        start: Option<&u64>,
        direction: SkipDirection,
    ) -> Option<u64> {
        let index = start.map_or(
            if direction == SkipDirection::kSkipForwards {
                -1
            } else {
                owner.ListLen() as i32
            },
            |o| owner.ListIndex(o),
        );
        owner.NextValidOption(index, direction, 1)
    }
    fn PageAway(
        &self,
        owner: &dyn IListBoxSelectionOwner,
        start: Option<&u64>,
        direction: SkipDirection,
    ) -> Option<u64> {
        let page = owner.ListBoxSize() - 1;
        let index = start.map_or(-1, |o| owner.ListIndex(o));
        let edge = if direction == SkipDirection::kSkipForwards {
            0
        } else {
            owner.ListLen() as i32 - 1
        };
        owner.NextValidOption(
            edge,
            direction,
            page + if direction == SkipDirection::kSkipForwards {
                index
            } else {
                edge - index
            },
        )
    }
    fn SaveLastSelection(&self, owner: &dyn IListBoxSelectionOwner) {
        *self.last_on_change_selection.borrow_mut() = (0..owner.ListLen())
            .map(|i| owner.ListOption(i).is_some_and(|o| owner.Selected(&o)))
            .collect();
    }
    fn SetActiveSelectionAnchor(&self, owner: &dyn IListBoxSelectionOwner, option: Option<u64>) {
        *self.active_selection_anchor.borrow_mut() = option;
        self.SaveListboxActiveSelection(owner);
    }
    fn SaveListboxActiveSelection(&self, owner: &dyn IListBoxSelectionOwner) {
        *self.cached_state.borrow_mut() = (0..owner.OptionLen())
            .map(|i| owner.Selected(&owner.Option(i)))
            .collect();
    }
    fn ScrollToSelection(&self, owner: &dyn IListBoxSelectionOwner) {
        if !owner.IsFinishedParsingChildren() {
            return;
        }
        let end = (*self.active_selection_end.borrow()).or_else(|| owner.LastSelectedOption());
        owner.ScrollToOption(end.as_ref());
        owner.ListboxActiveIndexChanged();
    }
    fn UpdateMultiSelectFocus(&self, owner: &dyn IListBoxSelectionOwner) {
        if !owner.IsMultiple() {
            return;
        }
        let end = *self.active_selection_end.borrow();
        for i in 0..owner.OptionLen() {
            let option = owner.Option(i);
            if owner.Disabled(&option) || !owner.OptionHasLayout(&option) {
                continue;
            }
            owner.SetMultiSelectFocused(&option, Some(option) == end && self.non_contiguous.get());
        }
        self.ScrollToSelection(owner);
    }
    fn UpdateListBoxSelection(
        &self,
        owner: &dyn IListBoxSelectionOwner,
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
    fn UpdateSelectedState(
        &self,
        owner: &dyn IListBoxSelectionOwner,
        option: u64,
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
            owner.DeselectItems(Some(&option));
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
            self.SetActiveSelectionAnchor(owner, Some(option));
        }
        *self.active_selection_end.borrow_mut() = Some(option);
        self.UpdateListBoxSelection(owner, mode != SelectionMode::kNotChangeOthers, true);
    }
    fn ToggleSelection(&self, owner: &dyn IListBoxSelectionOwner, option: u64) {
        self.active_selection_state
            .set(!self.active_selection_state.get());
        self.UpdateSelectedState(owner, option, SelectionMode::kNotChangeOthers);
        self.ListBoxOnChange(owner);
    }
    /// Source ListBoxSelectType::HandleMouseRelease, select_type.cc:1892-1895.
    /// Keep the retained cache private and share this original release branch
    /// with native SelectType and the call-scoped DOM operations adapter.
    fn HandleMouseRelease(&self, owner: &dyn IListBoxSelectionOwner) {
        if !self.last_on_change_selection.borrow().is_empty() {
            self.ListBoxOnChange(owner);
        }
    }
    fn ListBoxOnChange(&self, owner: &dyn IListBoxSelectionOwner) {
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
    fn DidSelectOption(
        &self,
        owner: &dyn IListBoxSelectionOwner,
        option: Option<u64>,
        deselect: bool,
    ) {
        if let Some(option) = option {
            let single = !owner.IsMultiple();
            if self.active_selection_anchor.borrow().is_none() || single || deselect {
                self.SetActiveSelectionAnchor(owner, Some(option));
            }
            if self.active_selection_end.borrow().is_none() || single || deselect {
                *self.active_selection_end.borrow_mut() = Some(option);
            }
        }
        self.ScrollToSelection(owner);
        owner.SetNeedsValidityCheck();
    }
    // Source select_type.cc:1444-1596. The original keyboard branches and
    // source selection calls are shared with the native ListBoxSelectType.
    fn HandleKeyboard(&self, owner: &dyn IListBoxSelectionOwner, input: ListBoxKey<'_>) -> bool {
        match input {
            ListBoxKey::Down {
                key,
                code,
                shift,
                accelerator,
            } => {
                let (next, previous) = owner.BlockDirectionKeys();
                let active = *self.active_selection_end.borrow();
                let start = active.or_else(|| {
                    if key == next || key == "PageDown" {
                        owner.LastSelectedOption()
                    } else {
                        owner.SelectedOption()
                    }
                });
                let end = if key == next {
                    self.Next(owner, start.as_ref(), SkipDirection::kSkipForwards)
                } else if key == previous {
                    self.Next(owner, start.as_ref(), SkipDirection::kSkipBackwards)
                } else if key == "PageDown" {
                    self.PageAway(owner, start.as_ref(), SkipDirection::kSkipForwards)
                } else if key == "PageUp" {
                    self.PageAway(owner, start.as_ref(), SkipDirection::kSkipBackwards)
                } else if key == "Home" {
                    self.Next(owner, None, SkipDirection::kSkipForwards)
                } else if key == "End" {
                    self.Next(owner, None, SkipDirection::kSkipBackwards)
                } else {
                    None
                };
                if owner.SpatialNavigationEnabled()
                    && (matches!(key, "ArrowLeft" | "ArrowRight")
                        || matches!(key, "ArrowDown" | "ArrowUp") && end == active)
                {
                    return false;
                }
                if owner.IsMultiple() && code == 32 && accelerator {
                    if let Some(end) = active {
                        self.ToggleSelection(owner, end);
                        return true;
                    }
                }
                if let Some(end) = end {
                    self.SaveLastSelection(owner);
                    *self.active_selection_end.borrow_mut() = Some(end);
                    self.non_contiguous.set(owner.IsMultiple() && accelerator);
                    let should_select_active_option = !owner.IsMultiple()
                        || shift
                        || (!owner.SpatialNavigationEnabled() && !self.non_contiguous.get());
                    if should_select_active_option {
                        self.active_selection_state.set(true);
                    }
                    let deselect = !owner.IsMultiple() || (!shift && should_select_active_option);
                    if self.active_selection_anchor.borrow().is_none() || deselect {
                        if deselect {
                            owner.DeselectItems(None);
                        }
                        self.SetActiveSelectionAnchor(owner, Some(end));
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
            }
            ListBoxKey::Press { code } => {
                if code == 13 {
                    owner.SubmitImplicitly();
                    return true;
                }
                if owner.IsMultiple()
                    && code == 32
                    && (owner.SpatialNavigationEnabled() || self.non_contiguous.get())
                {
                    let option = (*self.active_selection_end.borrow()).or_else(|| {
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
        }
        false
    }
}
// Source: select_type.cc:1287-1307.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SelectionMode {
    kDeselectOthers,
    kRange,
    kNotChangeOthers,
}
