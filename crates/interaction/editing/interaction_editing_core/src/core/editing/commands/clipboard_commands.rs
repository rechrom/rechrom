//! Clipboard host, access policy and event target shared by frame editing.
//! Source: clipboard_commands.cc:135-175, system_clipboard.h.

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
    source: super::command::EditorCommandSource,
) -> bool {
    source == super::command::EditorCommandSource::kMenuOrKeyBinding
        || policy.javascript_can_access_clipboard && policy.dom_paste_allowed
        || policy.allow_read
}
pub fn CanWriteClipboard(
    policy: ClipboardAccessPolicy,
    source: super::command::EditorCommandSource,
    transient_activation: bool,
) -> bool {
    source == super::command::EditorCommandSource::kMenuOrKeyBinding
        || policy.javascript_can_access_clipboard
        || transient_activation
        || policy.allow_write
}

use super::command::EditorCommandSource;
use crate::core::editing::editing_event_dispatch::EditingEventDispatch;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;

enum ClipboardFocus {
    Known(bool),
    FromSelection,
}

impl dyn EditingEventDispatch + '_ {
    /// DragController supplies its own focus policy for deleteByDrag.
    pub fn ClipboardEventTarget(&self, has_focus: bool) -> Option<EventTargetRef> {
        self.ResolveClipboardEventTarget(ClipboardFocus::Known(has_focus))
    }

    /// A DOM command bypasses the menu's selection focus check.
    pub fn ClipboardEventTargetForCommand(
        &self,
        source: EditorCommandSource,
    ) -> Option<EventTargetRef> {
        self.ResolveClipboardEventTarget(match source {
            EditorCommandSource::kDom => ClipboardFocus::Known(true),
            EditorCommandSource::kMenuOrKeyBinding => ClipboardFocus::FromSelection,
        })
    }

    fn ResolveClipboardEventTarget(&self, focus: ClipboardFocus) -> Option<EventTargetRef> {
        let target = self.WithCommandSelection(|ctx, selection, focused| {
            let has_focus = match focus {
                ClipboardFocus::Known(value) => value,
                ClipboardFocus::FromSelection => ctx.SelectionHasFocus(selection, focused),
            };
            ctx.FindEventTargetForClipboardEvent(selection, focused, has_focus)
        })??;
        self.KeyboardTargets().ResolveTarget(target)
    }
}
