//! Chromium frame_selection.cc:1049-1130. Root selection and publication stay
//! with FrameSelection; native facts are borrowed only for each synchronous call.
use super::{
    frame_selection::FrameSelection,
    set_selection_options::{SetSelectionBy, SetSelectionOptions},
};
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;

pub struct SelectAllFacts {
    pub visible_selection_is_none: bool,
    pub hidden: bool,
    pub editable_root: Option<u64>,
    pub editable_root_is_empty: bool,
    pub shadow_root: Option<u64>,
    pub shadow_host: Option<u64>,
    pub document_element: Option<u64>,
    pub body: Option<u64>,
}
/// editor_command.cc:1320-1364 (native/menu source).
pub fn EnabledSelectAll(facts: &SelectAllFacts) -> bool {
    EnabledSelectAllForSource(facts, SetSelectionBy::kUser)
}
pub fn EnabledSelectAllForSource(facts: &SelectAllFacts, by: SetSelectionBy) -> bool {
    facts.visible_selection_is_none
        || (by == SetSelectionBy::kUser && facts.hidden)
        || !facts.editable_root_is_empty
}
impl FrameSelection {
    pub(super) fn SelectAllWithOptions(
        &self,
        context: &crate::core::editing::commands::local_editor_commands::MovementContext<'_>,
        by: SetSelectionBy,
        canonicalize: bool,
    ) -> Result<(), &'static str> {
        if context.SelectFocusedControl()? {
            return Ok(());
        }
        let Some(facts) = context.Facts() else {
            return Ok(());
        };
        let (root, target) = if by == SetSelectionBy::kUser && facts.hidden {
            (facts.document_element, facts.body)
        } else if let Some(root) = facts.editable_root {
            (Some(root), facts.shadow_host.or(Some(root)))
        } else if let Some(root) = facts.shadow_root {
            (Some(root), facts.shadow_host)
        } else {
            (facts.document_element, facts.body)
        };
        let Some(root) = root.filter(|root| !context.EditingIgnoresContent(*root)) else {
            return Ok(());
        };
        if let Some(target) = target {
            let document = self.selection_editor.DocumentIdentity();
            if context.DispatchSelectStartForSelectAll(target) != DispatchEventResult::kNotCanceled
                || !self.selection_editor.IsAvailable()
                || document != self.selection_editor.DocumentIdentity()
                || !context.IsConnected(root)
            {
                return Ok(());
            }
        }
        self.SetSelection(
            context.SelectAllChildren(root, canonicalize).0,
            SetSelectionOptions {
                should_close_typing: true,
                should_clear_typing_style: true,
                should_show_handle: self.is_handle_visible.get(),
                ..Default::default()
            },
        );
        self.SelectFrameElementInParentIfFullySelected();
        self.NotifyTextControlOfSelectionChange(SetSelectionBy::kUser);
        if self.is_handle_visible.get() {
            context.Dispatch().ShowSelectionContextMenu();
        }
        Ok(())
    }
}
