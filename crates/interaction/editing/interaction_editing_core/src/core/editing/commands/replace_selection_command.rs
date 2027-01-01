//! Shared fragment data and structural operations for composite commands.
//! Chromium editing_commands_utilities.cc:65-91, composite_edit_command.cc:498-507.
use super::paragraph_editing_context::EditResult;
use crate::core::editing::commands::structural_editing_context::StructuralCommand;
use crate::core::editing::position::{Position, PositionTree};
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};

#[derive(Clone, Copy, Default)]
pub struct ReplaceSelectionOptions {
    pub select_replacement: bool,
    pub smart_replace: bool,
    pub match_style: bool,
    pub prevent_nesting: bool,
    pub moving_paragraph: bool,
    pub sanitize_fragment: bool,
}
#[derive(Clone)]
pub struct ReplacementRange {
    pub start: Position<u64>,
    pub end: Position<u64>,
}
/// The prepared fragment retains its detached root, interchange flags and
/// immutable event data. The destination document owns every node.
pub struct ReplacementFragment {
    pub root: u64,
    pub interchange_start: bool,
    pub interchange_end: bool,
    pub trivial_text: Option<dom::persistent_document::CharacterData>,
}
impl ReplacementFragment {
    pub fn new(root: u64) -> Self {
        Self {
            root,
            interchange_start: false,
            interchange_end: false,
            trivial_text: None,
        }
    }
    pub fn FirstChild<C: PositionTree<Node = u64>>(&self, c: &C) -> Option<u64> {
        c.ChildAt(&self.root, 0)
    }
    pub fn LastChild<C: PositionTree<Node = u64>>(&self, c: &C) -> Option<u64> {
        c.ChildCount(&self.root)
            .checked_sub(1)
            .and_then(|i| c.ChildAt(&self.root, i))
    }
    pub fn IsEmpty<C: PositionTree<Node = u64>>(&self, c: &C) -> bool {
        self.FirstChild(c).is_none() && !self.interchange_start && !self.interchange_end
    }
}
/// editing_commands_utilities.cc:65-91 and composite_edit_command.cc:498-507.
pub fn RemoveNodeAndPruneAncestors(ctx: &StructuralCommand, node: u64) -> EditResult {
    let parent = ctx.Parent(&node);
    ctx.Remove(node)?;
    PruneAncestors(ctx, parent)
}
/// Shared CompositeEditCommand::Prune after an existing child/text mutation.
/// The source algorithm below is also used by RemoveNodeAndPruneAncestors.
pub fn PruneAncestors(ctx: &StructuralCommand, parent: Option<u64>) -> EditResult {
    let root = parent.and_then(|n| ctx.RootEditable(n));
    let mut current = parent;
    let mut previous = None;
    while let Some(n) = current {
        let facts = ctx.NodeFacts(n);
        if facts.has_layout {
            let mut child = ctx.ChildAt(&n, 0);
            let mut has_rendered = false;
            while let Some(c) = child {
                if Some(c) == previous {
                    child = crate::core::editing::text_offset_mapping::NextSkippingChildren(
                        ctx,
                        &c,
                        Some(&n),
                    );
                    continue;
                }
                if ctx.NodeFacts(c).has_layout {
                    has_rendered = true;
                    break;
                }
                child = crate::core::editing::text_offset_mapping::NextNode(ctx, &c, Some(&n));
            }
            if !ctx.LayoutCanHaveChildren(n) || has_rendered || Some(n) == root {
                if let Some(remove) = previous {
                    ctx.Remove(remove)?;
                }
                return Ok(());
            }
        }
        previous = Some(n);
        current = ctx.Parent(&n);
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
pub struct ReplacementWhiteSpaceFacts {
    pub has_inline_white_space: bool,
    pub has_author_white_space: bool,
    pub collapse_breaks_and_wrap: Option<(bool, bool)>,
}
