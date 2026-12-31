// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_element.cc:1938-2245,2260-2478,2498-2803.
use crate::PopoverInput;
use dom_values::popup_types::HidePopoverFocusBehavior;
use interaction_focus::core::dom::focus_delegate;
impl PopoverInput<'_> {
    // PopoverElementForAppearanceBase::ParentSelect (select_type.cc:137-247).
    // A change of SelectType can retire the old shadow picker during script.
    pub(super) fn PickerOwner(&self, picker: u64) -> Option<u64> {
        self.frame.Read(|d| {
            let index = d.FindNodeById(picker)?;
            let (select, _) = d.SelectUAPart(index)?;
            (d.SelectPickerElement(select) == Some(index)).then(|| d.Node(select).Id())
        })
    }

    // select_type.cc:144-179. Focusability may run layout, so the option
    // collection is retained by identity and the DOM borrow ends first.
    pub(super) fn FocusSelectPicker(&self, picker: u64, select: u64) {
        if !self.frame.PopoverOpen(picker) || self.PickerOwner(picker) != Some(select) {
            return;
        }
        let Some(delegates) = self.frame.FocusDelegates() else {
            return;
        };
        let Some((dialog, options, selected)) = self.frame.Read(|d| {
            let index = d.FindNodeById(select)?;
            let options = d.SelectCollection(index);
            let selected = options
                .OptionNodeIds()
                .iter()
                .copied()
                .find(|&id| d.FindNodeById(id).is_some_and(|i| d.OptionSelected(i)));
            Some((d.SelectIsInDialogMode(index), options, selected))
        }) else {
            return;
        };
        let target = if dialog {
            focus_delegate::GetFocusDelegate(&delegates, select, false)
        } else {
            selected
                .filter(|&id| delegates.IsFocusable(id))
                .or_else(|| {
                    options
                        .OptionNodeIds()
                        .iter()
                        .copied()
                        .find(|&id| delegates.IsFocusable(id))
                })
        };
        if let Some(target) = target {
            if self.frame.PopoverOpen(picker) && self.PickerOwner(picker) == Some(select) {
                self.frame.Focus(target, false);
            }
        }
    }

    pub(super) fn FocusOnShow(&self, node: u64) {
        let Some(focus) = &self.frame.focus else {
            return;
        };
        focus.lifecycle.UpdateStyleAndLayoutTreeForElement(node);
        let delegates = focus.FocusDelegates(self.frame.navigation.as_deref());
        if delegates.IsDialog(node) {
            self.host.FocusDialog(node);
            return;
        }
        let control = if delegates.IsAutofocusable(node) {
            Some(node)
        } else {
            focus_delegate::GetAutofocusDelegate(&delegates, node)
        };
        if let Some(control) = control {
            self.frame.Focus(control, false);
            self.frame.FinalizeAutofocusIfActive();
        }
    }
    pub(super) fn RestoreFocusOnHide(&self, node: u64, focus: HidePopoverFocusBehavior) {
        let (previous, watcher) = self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .popovers
                .get_mut(&node)
                .map_or((None, None), |data| {
                    (
                        data.previously_focused_element.take(),
                        data.close_watcher.take(),
                    )
                })
        });
        if let Some(previous) = previous {
            let contains = self.frame.Read(|d| {
                self.frame
                    .interaction_state
                    .borrow()
                    .focused_element
                    .and_then(|focused| focused.Index(d))
                    .zip(d.FindNodeById(node))
                    .is_some_and(|(focused, node)| d.ContainsNodeInTree(node, focused, false))
            });
            if focus == HidePopoverFocusBehavior::FocusPreviousElement && contains {
                self.host.SuppressNextFocus(previous, node);
                self.frame.Focus(previous, true);
            }
        }
        if let Some(watcher) = watcher {
            self.watchers.Destroy(&self.watcher_input, watcher);
        }
        // PopoverElementForAppearanceBase::HidePopoverInternal, select_type.cc:181-199.
        // The same path runs when Escape closes the picker via CloseWatcher.
        if focus == HidePopoverFocusBehavior::FocusPreviousElement {
            if let Some(select) = self.PickerOwner(node) {
                self.frame.Focus(select, false);
            }
        }
    }
    pub(super) fn RememberPreviouslyFocused(&self, node: u64, focused: Option<u64>) {
        self.frame.Write(|d| {
            if let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) {
                data.previously_focused_element = focused;
            }
        });
    }
}
