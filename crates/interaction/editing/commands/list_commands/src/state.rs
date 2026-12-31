//! editor_command.cc:347-380,1373-1379. SelectionListState.
use interaction_editing_core::core::editing::commands::{
    editor_command_table::EditingTriState as T,
    local_editor_commands::editor_command_queries::CommandQuery,
};

pub(super) fn ListState(c: &CommandQuery<'_>, ordered: bool) -> T {
    if c.HasActiveEditContext() {
        return T::kFalse;
    }
    let Some((start, end, caret)) = c.Selection() else {
        return T::kFalse;
    };
    let tag = if ordered { "ol" } else { "ul" };
    let enclosing = |mut node| loop {
        if c.IsTag(node, tag) {
            return Some(node);
        }
        let Some(parent) = c.Parent(node) else {
            return None;
        };
        node = parent;
    };
    let Some(list) = enclosing(start) else {
        return T::kFalse;
    };
    if caret {
        return T::kTrue;
    }
    if enclosing(end) != Some(list) {
        return T::kFalse;
    }
    let mut node = c.NextNode(list);
    while let Some(current) = node {
        if !c.Contains(list, current) {
            break;
        }
        if c.IsTag(current, if ordered { "ul" } else { "ol" }) {
            return T::kFalse;
        }
        node = c.NextNode(current);
    }
    T::kTrue
}
