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
impl dyn crate::core::editing::editing_event_dispatch::EditingEventDispatch + '_ {
    /// Shared with DragController's deleteByDrag. Resolve the container on
    /// demand since paste or beforeinput listeners may have moved selection.
    pub fn ClipboardEventTarget(
        &self,
        has_focus: bool,
    ) -> Option<interaction_event_dispatch::core::dom::events::event::EventTargetRef> {
        use crate::core::editing::local_frame_selection::{
            CompositionTextQuery as Query, CompositionTextResult as ResultValue,
        };
        let frame = self.FrameSelection();
        let focused = self.KeyboardState().borrow().focused_element.map(dom::Element::Id);
        let ResultValue::ClipboardEventTarget(target) =
            frame.CompositionText(Query::ClipboardEventTarget {
                selection: frame.Current(),
                focused,
                has_focus,
            })?
        else {
            return None;
        };
        self.KeyboardTargets().ResolveTarget(target?)
    }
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
