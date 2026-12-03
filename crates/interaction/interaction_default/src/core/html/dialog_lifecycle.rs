// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: html_dialog_element.cc:148-238,552-616,664-676,709-750.
// The frame's live popup lifecycle (the HTMLDialogElement, Document and
// CloseWatcher members these steps call) is `PopupLifecycle`.
use crate::default_actions_unit::popup_lifecycle::{PointerDomError, PopupLifecycle};

struct Closing<'a, 'p> {
    e: &'a PopupLifecycle<'p>,
    node: u64,
}
impl Drop for Closing<'_, '_> {
    fn drop(&mut self) {
        self.e.EndClose(self.node);
    }
}

// Source: html_dialog_element.cc:148-224.
pub fn Close(
    e: &PopupLifecycle<'_>,
    node: u64,
    value: Option<&[u16]>,
    source: Option<u64>,
    open_being_removed: bool,
) -> Result<(), PointerDomError> {
    if !e.BeginClose(node) {
        return Ok(());
    }
    let was_modal;
    {
        let _closing = Closing { e, node };
        if !e.DialogIsOpen(node) && !open_being_removed {
            return Ok(());
        }
        e.ToggleEvents(node, false, source, false)?;
        if !e.DialogIsOpen(node) && !open_being_removed {
            return Ok(());
        }
        e.RemoveOpenAttribute(node);
        was_modal = e.DialogIsModal(node);
        e.SetModal(node, false);
        if e.Connected(node) {
            e.EraseOpenDialog(node);
        }
        if was_modal {
            e.ScheduleDialogForTopLayerRemoval(node);
        }
        e.InertSubtreesChanged();
        e.SetReturnValue(node, value);
        e.ScheduleCloseEvent(node)?;
        e.DestroyCloseWatcher(node);
    }
    if !open_being_removed {
        if let Some(previous) = e.TakePreviousFocus(node) {
            if was_modal || e.ContainsFocused(node) {
                e.FocusWithPreventScroll(previous);
            }
        }
    }
    Ok(())
}

// Source: html_dialog_element.cc:225-238. The CloseWatcher owner supplies
// the cancel/close event lifetime; dialog never dispatches a parallel loop.
pub fn RequestCloseInternal(
    e: &PopupLifecycle<'_>,
    node: u64,
    value: Option<&[u16]>,
    source: Option<u64>,
) -> Result<(), PointerDomError> {
    if !e.DialogIsOpen(node) || !e.IsDocumentActive() {
        return Ok(());
    }
    e.SetRequestClose(node, value, source);
    e.CloseWatcherRequestCloseAlways(node)?;
    e.SetCloseWatcherEnabledState(node);
    Ok(())
}

// Source: html_dialog_element.cc:552-616.
pub fn ShowModal(
    e: &PopupLifecycle<'_>,
    node: u64,
    source: Option<u64>,
) -> Result<(), PointerDomError> {
    if e.DialogIsOpen(node) {
        if !e.DialogIsModal(node) {
            return Err(e.InvalidState("dialog is already open as a non-modal dialog"));
        }
        return Ok(());
    }
    if !e.Connected(node) {
        return Err(e.InvalidState("dialog is not in a Document"));
    }
    if e.PopoverOpen(node) {
        return Err(e.InvalidState("dialog is already open as a Popover"));
    }
    if !e.IsDocumentActive() {
        return Err(e.InvalidState("dialog Document is not fully active"));
    }
    if !e.ToggleEvents(node, true, source, true)? {
        return Ok(());
    }
    e.AddToTopLayer(node);
    e.SetModal(node, true);
    e.AddOpenAttribute(node);
    e.InertSubtreesChanged();
    e.SetCloseWatcherEnabledState(node);
    e.HidePopoversForDialog(node)?;
    e.SetFocusForDialog(node);
    Ok(())
}
