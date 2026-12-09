//! Chromium clipboard_commands.cc:226-663,819-900. Clipboard acquisition is
//! an embedding service; event cancellation, frame reentry and editing gates
//! remain in the command owner. A snapshot is scoped to one Paste invocation.

// The clipboard values the upward ChromeClient carries live in the output
// leaf (next to FrameView's doors); this module keeps their paths.
pub use interaction_output::core::editing::clipboard_values::{
    ClipboardAccessPolicy, ClipboardHostError, ClipboardHtml, PrimaryClipboardSnapshot,
};
// Kept: embedder service, Blink SystemClipboard / mojom::blink::ClipboardHost (system_clipboard.h); impl in rechrom_app (PrimaryClipboard).
pub trait ClipboardHost {
    fn ReadPrimarySelection(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError>;
    fn ReadClipboard(&self) -> Result<PrimaryClipboardSnapshot, ClipboardHostError> {
        Err(ClipboardHostError::Unavailable)
    }
    fn WriteClipboard(
        &self,
        _snapshot: &PrimaryClipboardSnapshot,
    ) -> Result<(), ClipboardHostError> {
        Err(ClipboardHostError::Unavailable)
    }
}
pub fn CanReadClipboard(
    policy: ClipboardAccessPolicy,
    source: super::editor_command_table::EditorCommandSource,
) -> bool {
    source == super::editor_command_table::EditorCommandSource::kMenuOrKeyBinding
        || policy.javascript_can_access_clipboard && policy.dom_paste_allowed
        || policy.allow_read
}
pub fn CanWriteClipboard(
    policy: ClipboardAccessPolicy,
    source: super::editor_command_table::EditorCommandSource,
    transient_activation: bool,
) -> bool {
    source == super::editor_command_table::EditorCommandSource::kMenuOrKeyBinding
        || policy.javascript_can_access_clipboard
        || transient_activation
        || policy.allow_write
}
/// clipboard_commands.cc:177-219, stable container-node target branch.
pub(crate) fn FindEventTargetForClipboardEvent(
    context: &crate::core::editing::editing_position_context::ClipboardEventTarget<'_>,
) -> Option<u64> {
    if context.SelectionIsHidden() {
        if let Some(focused) = context.FocusedElement().filter(|n| !context.IsEditable(n)) {
            return Some(focused);
        }
        return context.Body();
    }
    let Some(container) = context.SelectionStartContainer() else {
        return context.Body();
    };
    let Some(target) = (if context.IsElement(&container) {
        Some(container)
    } else {
        context.ParentElement(&container)
    }) else {
        return context.Body();
    };
    if context.IsInUserAgentShadowRoot(&target) {
        context.OwnerShadowHost(&target)
    } else {
        Some(target)
    }
}
/// Menu/keybinding branch: selection-mode restoration is represented by a
/// primary-selection read, so no mutable global clipboard mode escapes this
/// synchronous command or listener reentry.
pub(crate) fn ExecutePasteGlobalSelection(commands: &crate::core::editing::commands::local_editor_commands::clipboard_commands::ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    if !commands.Behavior()?.SupportsGlobalSelection() {
        return Ok(false);
    }
    let snapshot = commands.ReadPrimarySelection()?;
    Paste(commands, &snapshot, false)
}
/// clipboard_commands.cc:569-663,819-825,842-900: menu/keybinding entry points.
pub(crate) fn ExecutePaste(commands: &crate::core::editing::commands::local_editor_commands::clipboard_commands::ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    if commands.Source() == super::editor_command_table::EditorCommandSource::kDom
        && commands.HasActiveEditContext()
    {
        return Ok(true);
    }
    let snapshot = commands.ReadClipboard()?;
    Paste(commands, &snapshot, false)
}
pub(crate) fn ExecutePasteAndMatchStyle(commands: &crate::core::editing::commands::local_editor_commands::clipboard_commands::ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    let mut snapshot = commands.ReadClipboard()?;
    snapshot.html = None;
    Paste(commands, &snapshot, true)
}
fn Paste(
    commands: &crate::core::editing::commands::local_editor_commands::clipboard_commands::ClipboardCommandsOwner<'_>,
    snapshot: &PrimaryClipboardSnapshot,
    plain: bool,
) -> Result<bool, &'static str> {
    if !commands.DispatchPaste(snapshot)? || !commands.FrameIsCurrent() || !commands.CanPaste() {
        return Ok(!plain);
    }
    commands.UpdateStyleAndLayoutForEditing()?;
    let menu =
        commands.Source() == super::editor_command_table::EditorCommandSource::kMenuOrKeyBinding;
    if menu && !commands.SelectionHasFocus() {
        return Ok(!plain);
    }
    let rich = !plain && commands.CanEditRichly();
    if menu
        && (!commands.DispatchBeforeInput(snapshot, rich)?
            || !commands.FrameIsCurrent()
            || commands.HasActiveEditContext())
    {
        return Ok(true);
    }
    if rich {
        commands.PasteFromClipboard(snapshot)?;
    } else {
        commands.PasteAsPlainText(snapshot)?;
    }
    Ok(true)
}

/// clipboard_commands.cc:360-403,427-493. Clipboard event handlers run before
/// selection gates; cancelled writable events commit their DataTransfer.
pub(crate) fn ExecuteCopy(commands: &crate::core::editing::commands::local_editor_commands::clipboard_commands::ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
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
pub(crate) fn ExecuteCut(commands: &crate::core::editing::commands::local_editor_commands::clipboard_commands::ClipboardCommandsOwner<'_>) -> Result<bool, &'static str> {
    let menu =
        commands.Source() == super::editor_command_table::EditorCommandSource::kMenuOrKeyBinding;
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
