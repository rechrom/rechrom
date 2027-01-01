// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! format_block_command.{h,cc}. Derived range formatting uses the shared
//! ApplyBlockElementCommand lifecycle and markup-preserving paragraph cloning.
use dom::DOMRangeHandle;
use interaction_editing_core::core::editing::commands::structural_editing_context::StructuralCommand;
use interaction_editing_core::core::editing::commands::{
    block_formatting::{BlockElementFormatter, BlockFormattingContext, IBlockFormattingEngine},
    composite_edit_command,
    local_editor_commands::editor_command_queries::CommandQuery,
    paragraph_editing_context::{
        EditResult, EditingAborted, MovingParagraphHost, ParagraphEdit, UndoSelection,
    },
    structural_editing_context::Contains,
};
use interaction_editing_core::core::editing::position::Position;
use interaction_editing_core::core::editing::position::{PositionDOM as _, PositionTree as _};
use std::cell::Cell;

const FORMAT_BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "div",
    "dl",
    "dt",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hgroup",
    "main",
    "nav",
    "p",
    "pre",
    "section",
];
// format_block_command.cc:160-195. Use the same tag set for the
// command value and for the ancestor that can be replaced.
pub fn FormatBlockValue(c: &CommandQuery<'_>) -> String {
    if c.HasActiveEditContext() {
        return String::new();
    }
    let Some((start, end, _)) = c.Selection() else {
        return String::new();
    };
    let mut common = Some(start);
    while common.is_some_and(|node| !c.Contains(node, end)) {
        common = common.and_then(|node| c.Parent(node));
    }
    while let Some(node) = common {
        if let Some(tag) = FORMAT_BLOCK_TAGS.iter().find(|tag| c.IsTag(node, tag)) {
            return if c
                .RootEditableElement(start)
                .is_some_and(|root| !c.Contains(node, root))
            {
                (*tag).into()
            } else {
                String::new()
            };
        }
        common = c.Parent(node);
    }
    String::new()
}

pub struct FormatBlockCommand<'a> {
    blocks: &'a dyn IBlockFormattingEngine,
    tag: &'static str,
    did_apply: Cell<bool>,
}
impl<'a> FormatBlockCommand<'a> {
    /// editor_command.cc:671-686. All accepted qualified names are the source
    /// HTML block tag set; syntactically valid unsupported names also fail.
    pub fn FromCommandValue(value: &str, blocks: &'a dyn IBlockFormattingEngine) -> Option<Self> {
        let value = value
            .strip_prefix('<')
            .and_then(|v| v.strip_suffix('>'))
            .unwrap_or(value);
        let tag = FORMAT_BLOCK_TAGS
            .iter()
            .copied()
            .find(|tag| tag.eq_ignore_ascii_case(value))?;
        Some(Self {
            blocks,
            tag,
            did_apply: Cell::new(false),
        })
    }
}
impl ParagraphEdit for FormatBlockCommand<'_> {
    fn UndoSelection(&self) -> UndoSelection {
        UndoSelection::Dom
    }
    fn PreservesTypingStyle(&self) -> bool {
        true
    }
    fn DidApply(&self) -> bool {
        self.did_apply.get()
    }
    fn Apply(
        &self,
        host: &MovingParagraphHost<'_, '_, '_>,
        start: Position<u64>,
        end: Position<u64>,
    ) -> EditResult {
        self.blocks.Apply(BlockFormattingContext {
            command: host.Context(),
            formatter: self,
            start,
            end,
        })
    }
}
fn IsFormatBlock(c: &StructuralCommand, node: u64) -> bool {
    FORMAT_BLOCK_TAGS.iter().any(|tag| c.Tag(node, tag))
}
fn EnclosingBlockToSplitTreeTo(c: &StructuralCommand, start: u64) -> u64 {
    let mut last_block = start;
    let mut runner = Some(start);
    while let Some(node) = runner {
        if !c.Editable(node) {
            return last_block;
        }
        let parent = c.Parent(&node);
        if c.NodeFacts(node).table_cell
            || c.Tag(node, "body")
            || parent.is_none_or(|parent| !c.Editable(parent))
            || IsFormatBlock(c, node)
        {
            return node;
        }
        if c.NodeFacts(node).block {
            last_block = node;
        }
        if c.Tag(node, "ol") || c.Tag(node, "ul") {
            return parent.filter(|parent| c.Editable(*parent)).unwrap_or(node);
        }
        runner = parent;
    }
    last_block
}
impl BlockElementFormatter for FormatBlockCommand<'_> {
    fn CreateBlockElement(&self, c: &StructuralCommand) -> EditResult<u64> {
        c.CreateElement(self.tag)
    }
    fn FormatSelection(
        &self,
        _: &StructuralCommand,
        _: &Position<u64>,
        _: &Position<u64>,
        walk: &dyn Fn() -> EditResult,
    ) -> EditResult {
        let result = walk();
        self.did_apply.set(true);
        result
    }
    fn FormatRange(
        &self,
        c: &StructuralCommand,
        start: &Position<u64>,
        end: &Position<u64>,
        end_of_selection: &Position<u64>,
        block: &mut Option<u64>,
        _next: &mut Option<DOMRangeHandle>,
    ) -> EditResult {
        let visible_end = c.VisibleDeepEquivalent(end);
        let mut reference = visible_end.AnchorNode().copied();
        while reference.is_some_and(|node| !c.NodeFacts(node).block_flow) {
            reference = reference.and_then(|node| c.Parent(&node));
        }
        let root = start
            .ComputeContainerNode(c)
            .and_then(|node| c.RootEditable(node));
        let (Some(reference), Some(root)) = (reference, root) else {
            return Ok(());
        };
        let start_node = *start.AnchorNode().ok_or(EditingAborted)?;
        let split_to = EnclosingBlockToSplitTreeTo(c, start_node);
        let outer = if start_node == split_to {
            start_node
        } else {
            composite_edit_command::SplitTreeToNode(c, start_node, split_to)?
        };
        let mut insertion = outer;
        c.UpdateStyleAndLayout();
        if IsFormatBlock(c, reference)
            && c.IsStartOfBlock(start)
            && (c.IsEndOfBlock(end) || c.ApplyVisiblyContained(reference, start, end_of_selection))
            && reference != root
            && !Contains(c, reference, root)
        {
            if c.Tag(reference, self.tag) {
                return Ok(());
            }
            insertion = reference;
        }
        let target = if let Some(block) = *block {
            block
        } else {
            let element = self.CreateBlockElement(c)?;
            c.InsertBefore(element, insertion)?;
            *block = Some(element);
            c.UpdateStyleAndLayout();
            element
        };
        let last = c
            .ChildCount(&target)
            .checked_sub(1)
            .and_then(|offset| c.ChildAt(&target, offset))
            .map(Position::AfterNode)
            .unwrap_or_default();
        let was_end = c.IsEndOfParagraph(&last);
        let from = c.VisibleDeepEquivalent(start);
        let to = c.VisibleDeepEquivalent(end);
        if from.IsNull() || to.IsNull() {
            return Err(EditingAborted);
        }
        c.MoveParagraphWithClones(&from, &to, target, outer)?;
        if !last.IsValidFor(c, c.DocumentIdentity(&target)) {
            return Err(EditingAborted);
        }
        if outer != insertion {
            c.CopyInlineStyle(insertion, target)?;
        }
        c.UpdateStyleAndLayout();
        if was_end && !c.IsEndOfParagraph(&last) && !c.IsStartOfParagraph(&last) {
            let br = c.CreateElement("br")?;
            composite_edit_command::InsertNodeAt(c, br, &last)?;
        }
        Ok(())
    }
}
