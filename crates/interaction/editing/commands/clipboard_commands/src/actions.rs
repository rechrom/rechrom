//! Chromium clipboard_commands.cc:226-663,819-900. Clipboard acquisition is
//! an embedding service; event cancellation, frame reentry and editing gates
//! remain in the command owner. A snapshot is scoped to one Paste invocation.

use super::{frame::ClipboardCommandsOwner, paste::Paste, Source};

/// Menu/keybinding branch: selection-mode restoration is represented by a
/// primary-selection read, so no mutable global clipboard mode escapes this
/// synchronous command or listener reentry.
pub(crate) fn ExecutePasteGlobalSelection(
    commands: &ClipboardCommandsOwner<'_>,
) -> Result<bool, &'static str> {
    if !commands.Behavior()?.SupportsGlobalSelection() {
        return Ok(false);
    }
    let snapshot = commands.ReadPrimarySelection()?;
    Paste(commands, &snapshot, false)
}
/// clipboard_commands.cc:569-663,819-825,842-900: menu/keybinding entry points.
pub(crate) fn ExecutePaste(commands: &ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    if commands.Source() == Source::kDom && commands.HasActiveEditContext() {
        return Ok(true);
    }
    let snapshot = commands.ReadClipboard()?;
    Paste(commands, &snapshot, false)
}
pub(crate) fn ExecutePasteAndMatchStyle(
    commands: &ClipboardCommandsOwner<'_>,
) -> Result<bool, &'static str> {
    let mut snapshot = commands.ReadClipboard()?;
    snapshot.html = None;
    Paste(commands, &snapshot, true)
}
/// clipboard_commands.cc:360-403,427-493. Clipboard event handlers run before
/// selection gates; cancelled writable events commit their DataTransfer.
pub(crate) fn ExecuteCopy(commands: &ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    commands.UpdateStyleAndLayoutForEditing()?;
    if !commands.DispatchCopyOrCut(false)? || !commands.FrameIsCurrent() || !commands.CanCopy() {
        return Ok(true);
    }
    commands.UpdateStyleAndLayoutForEditing()?;
    if !commands.SelectionIsHidden() {
        commands.WriteSelectionToClipboard()?;
    }
    Ok(true)
}
pub(crate) fn ExecuteCut(commands: &ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    let menu = commands.Source() == Source::kMenuOrKeyBinding;
    if !menu && commands.HasActiveEditContext() {
        return Ok(true);
    }
    commands.UpdateStyleAndLayoutForEditing()?;
    if !commands.DispatchCopyOrCut(true)? || !commands.FrameIsCurrent() || !commands.CanCut() {
        return Ok(true);
    }
    commands.UpdateStyleAndLayoutForEditing()?;
    if menu && !commands.SelectionHasFocus() || !commands.CanCut() {
        return Ok(true);
    }
    commands.WriteSelectionToClipboard()?;
    if !menu
        || commands.DispatchBeforeCut()?
            && commands.FrameIsCurrent()
            && !commands.HasActiveEditContext()
    {
        commands.DeleteSelection()?;
    }
    Ok(true)
}
