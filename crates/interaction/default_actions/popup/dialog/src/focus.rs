// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_dialog_element.cc:58-111,672-705.
use crate::DialogInput;
use interaction_focus::core::dom::focus_delegate;
impl DialogInput<'_> {
    // HTMLDialogElement::SetFocusForDialog (html_dialog_element.cc).
    pub(super) fn SetFocusForDialog(&self, node: u64) {
        let Some(focus) = &self.frame.focus else {
            return;
        };
        focus.lifecycle.UpdateStyleAndLayoutTreeForElement(node);
        if foundation::RuntimeEnabledFeatures::DialogNewFocusBehaviorEnabled() {
            self.SetFocusForDialogNewBehavior(node);
        } else {
            self.SetFocusForDialogLegacy(node);
        }
    }
    // HTMLDialogElement's focus steps on the dialog owner. The steps read the
    // Document through DocumentFocusDelegates, which borrows it per query, so the
    // writes run between the reads.
    // dialog->previously_focused_element_ = document.FocusedElement().
    fn SetDialogPreviouslyFocusedElement(&self, dialog: u64, focused: Option<u64>) {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .entry(dialog)
                .or_default()
                .previously_focused_element = focused
        });
    }
    // Source: html_dialog_element.cc:58-111 SetFocusForDialogLegacy.
    // FlatTreeTraversal skips the children of nested dialogs, but still
    // considers the nested dialog element itself.
    fn SetFocusForDialogLegacy(&self, dialog: u64) {
        let Some(t) = self.frame.FocusDelegates() else {
            return;
        };
        if !self.frame.Connected(dialog) {
            return;
        }
        self.SetDialogPreviouslyFocusedElement(dialog, t.FocusedElement());
        let mut control = None;
        let mut node = t.FirstFlatChild(dialog);
        while let Some(current) = node {
            node = t.NextFlatNode(current, dialog, t.IsDialog(current));
            if !t.IsElement(current) {
                continue;
            }
            if t.IsAutofocusable(current) && t.IsFocusable(current) {
                control = Some(current);
                break;
            }
            if control.is_none() && t.IsFocusable(current) {
                control = Some(current);
            }
        }
        let control = control.unwrap_or(dialog);
        if t.IsFocusable(control) {
            self.frame.Focus(control, false);
        } else {
            // Document::ClearFocusedElement with this turn's focus events.
            self.frame.host.ClearFocusedElement();
        }
        self.frame.FinalizeAutofocusIfActive();
    }
    // Source: html_dialog_element.cc:672-705 HTMLDialogElement::
    // SetFocusForDialog under DialogNewFocusBehavior.
    pub(super) fn SetFocusForDialogNewBehavior(&self, dialog: u64) {
        let Some(t) = self.frame.FocusDelegates() else {
            return;
        };
        self.SetDialogPreviouslyFocusedElement(dialog, t.FocusedElement());
        let mut control = focus_delegate::GetFocusDelegate(&t, dialog, false);
        if t.IsAutofocusable(dialog) {
            control = Some(dialog);
        }
        let control = control.unwrap_or(dialog);
        if t.IsFocusable(control) {
            self.frame.Focus(control, false);
        } else if self.DialogIsModal(dialog) {
            // Document::ClearFocusedElement with this turn's focus events.
            self.frame.host.ClearFocusedElement();
        }
        self.frame.FinalizeAutofocusIfActive();
    }
    pub(super) fn TakePreviousFocus(&self, node: u64) -> Option<u64> {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .get_mut(&node)
                .and_then(|data| data.previously_focused_element.take())
        })
    }
    pub(super) fn ContainsFocused(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            self.frame
                .interaction_state
                .borrow()
                .focused_element
                .and_then(|focused| focused.Index(d))
                .zip(d.FindNodeById(node))
                .is_some_and(|(focused, node)| d.ContainsNodeInTree(node, focused, true))
        })
    }
    pub(super) fn FocusWithPreventScroll(&self, node: u64) {
        self.frame.FocusWithSelection(
            node,
            interaction_focus::core::dom::element::SelectionBehaviorOnFocus::kNone,
            true,
        );
    }
}
