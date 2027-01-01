// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! indent_outdent_command.h:34-71; indent_outdent_command.cc:66-608.
use super::insert::{
    self, CanMergeLists, ElementSibling, EnclosingList, EnclosingListChild,
    HighestEnclosingNodeOfType, InsertListCommand, ListType,
};
use dom::DOMRangeHandle;
use interaction_editing_core::core::editing::commands::structural_editing_context::StructuralCommand;
use interaction_editing_core::core::editing::commands::{
    block_formatting::{BlockElementFormatter, BlockFormattingContext, IBlockFormattingEngine},
    composite_edit_command,
    paragraph_editing_context::{EditResult, EditingAborted, MovingParagraphHost, ParagraphEdit},
    paragraph_iteration::EnclosingTableCell,
    structural_editing_context::Contains,
};
use interaction_editing_core::core::editing::position::Position;
use interaction_editing_core::core::editing::position::{PositionDOM as _, PositionTree as _};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndentType {
    Indent,
    Outdent,
}
pub struct IndentOutdentCommand<'a> {
    blocks: &'a dyn IBlockFormattingEngine,
    action: IndentType,
}

struct IndentFormatter<'a, 'b, 'c, 'd> {
    action: IndentType,
    host: &'a MovingParagraphHost<'b, 'c, 'd>,
}
impl BlockElementFormatter for IndentFormatter<'_, '_, '_, '_> {
    fn CreateBlockElement(&self, c: &StructuralCommand) -> EditResult<u64> {
        IndentOutdentCommand::CreateBlockElement(c)
    }
    fn FormatSelection(
        &self,
        c: &StructuralCommand,
        start: &Position<u64>,
        end: &Position<u64>,
        walk: &dyn Fn() -> EditResult,
    ) -> EditResult {
        if self.action == IndentType::Outdent {
            IndentOutdentCommand::OutdentRegion(c, self.host, start, end)
        } else {
            walk()
        }
    }
    fn FormatRange(
        &self,
        c: &StructuralCommand,
        from: &Position<u64>,
        to: &Position<u64>,
        _: &Position<u64>,
        block: &mut Option<u64>,
        next: &mut Option<DOMRangeHandle>,
    ) -> EditResult {
        if IndentOutdentCommand::TryIndentingAsListItem(c, from, to, next)? {
            *block = None;
            Ok(())
        } else {
            IndentOutdentCommand::IndentIntoBlockquote(c, from, to, block)
        }
    }
}
impl<'a> IndentOutdentCommand<'a> {
    pub fn new(action: IndentType, blocks: &'a dyn IBlockFormattingEngine) -> Self {
        Self { action, blocks }
    }
}
impl ParagraphEdit for IndentOutdentCommand<'_> {
    fn PreservesTypingStyle(&self) -> bool {
        true
    }
    /// Shared ApplyBlockElementCommand preparation and paragraph iteration.
    fn Apply(
        &self,
        host: &MovingParagraphHost<'_, '_, '_>,
        start: Position<u64>,
        end: Position<u64>,
    ) -> EditResult {
        self.blocks.Apply(BlockFormattingContext {
            command: host.Context(),
            formatter: &IndentFormatter {
                action: self.action,
                host,
            },
            start,
            end,
        })
    }
}
impl IndentOutdentCommand<'_> {
    /// indent_outdent_command.cc:486-575. An entire list child may move in one
    /// command, so disconnected next-paragraph anchors are recovered from the
    /// command's ending selection before advancing.
    fn OutdentRegion(
        c: &StructuralCommand,
        host: &MovingParagraphHost<'_, '_, '_>,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult {
        let mut current = c.EndOfParagraph(start);
        let last = c.EndOfParagraph(end);
        if current == last {
            return Self::OutdentParagraph(c, host, start);
        }
        let original_end = c.EndingRange().1;
        let after = c.EndOfParagraph(&c.NextPosition(&last));
        while !current.IsNull() && current != after {
            let mut next = c.EndOfParagraph(&c.NextPosition(&current));
            let caret = if current == last {
                original_end.clone()
            } else {
                current.clone()
            };
            c.SetEndingRange(&caret, &caret);
            Self::OutdentParagraph(c, host, &caret)?;
            if !after.IsNull() && !after.AnchorNode().is_some_and(|n| c.IsConnected(n)) {
                break;
            }
            c.UpdateStyleAndLayout();
            if !next.IsNull() && !next.AnchorNode().is_some_and(|n| c.IsConnected(n)) {
                let ending = c.EndingRange().0;
                if let Some(child) = ending
                    .AnchorNode()
                    .and_then(|n| EnclosingListChild(c, *n))
                    .filter(|n| c.Tag(*n, "li"))
                {
                    c.SetEndingPosition(&Position::LastPositionInNode(c, &child));
                }
                let ending = c.VisibleDeepEquivalent(&c.EndingRange().1);
                next = c.EndOfParagraph(&c.NextPosition(&ending));
            }
            if current == next {
                break;
            }
            current = c.VisibleDeepEquivalent(&next);
        }
        Ok(())
    }
    fn CreateBlockElement(c: &StructuralCommand) -> EditResult<u64> {
        let quote = c.CreateElement("blockquote")?;
        // indent_outdent_command.cc:66-72.
        c.SetInlineStyleText(quote, "margin: 0 0 0 40px; border: none; padding: 0px;")?;
        Ok(quote)
    }
    /// indent_outdent_command.cc:74-175. The list container is a sibling of
    /// the selected LI, as in Chromium's markup-preserving clone path.
    fn TryIndentingAsListItem(
        c: &StructuralCommand,
        start: &Position<u64>,
        end: &Position<u64>,
        next_paragraph: &mut Option<DOMRangeHandle>,
    ) -> EditResult<bool> {
        let Some(list) = start.AnchorNode().and_then(|n| EnclosingList(c, *n)) else {
            return Ok(false);
        };
        let Some(item) = c.EnclosingBlock(start).filter(|n| c.Tag(*n, "li")) else {
            return Ok(false);
        };
        let previous = ElementSibling(c, item, false);
        let next = ElementSibling(c, item, true);
        let new_list = c.CreateElement(if c.Tag(list, "ol") { "ol" } else { "ul" })?;
        c.InsertBefore(new_list, item)?;
        c.UpdateStyleAndLayout();
        let last = c.ChildAt(&item, c.ChildCount(&item).saturating_sub(1));
        let keep = end
            .AnchorNode()
            .is_some_and(|n| *n == item || last.is_some_and(|last| Contains(c, last, *n)));
        let (from, to) = if keep {
            (start.clone(), end.clone())
        } else {
            let first = c.ChildAt(&item, 0).ok_or(EditingAborted)?;
            (
                Position::BeforeNode(first),
                Position::AfterNode(last.ok_or(EditingAborted)?),
            )
        };
        let from = c.VisibleDeepEquivalent(&from);
        let to = c.VisibleDeepEquivalent(&to);
        if from.IsNull() || to.IsNull() {
            return Err(EditingAborted);
        }
        if !keep {
            let next = c.EndOfParagraph(&c.NextPosition(&to));
            if !next.IsNull() {
                *next_paragraph = Some(c.Track(&next)?);
            }
        }
        c.MoveParagraphWithClones(&from, &to, new_list, item)?;
        if !keep && c.IsConnected(&item) {
            c.Remove(item)?;
        }
        c.UpdateStyleAndLayout();
        if let Some(previous) = previous.filter(|n| CanMergeLists(c, *n, new_list)) {
            c.MergeIdenticalElements(previous, new_list)?;
        }
        c.UpdateStyleAndLayout();
        if let Some(next) = next.filter(|n| CanMergeLists(c, new_list, *n)) {
            c.MergeIdenticalElements(new_list, next)?;
        }
        Ok(true)
    }
    /// :177-277. Split only within the editable root, list block, or table cell
    /// selected by the source command; the blockquote owner is reused in order.
    fn IndentIntoBlockquote(
        c: &StructuralCommand,
        start: &Position<u64>,
        end: &Position<u64>,
        target: &mut Option<u64>,
    ) -> EditResult {
        let container = start.ComputeContainerNode(c).ok_or(EditingAborted)?;
        let split_to = EnclosingTableCell(c, start).or_else(|| {
            if EnclosingList(c, container).is_some() {
                c.EnclosingBlock(start)
            } else {
                c.RootEditable(container)
            }
        });
        let Some(split_to) = split_to else {
            return Ok(());
        };
        let outer = if container == split_to {
            container
        } else {
            composite_edit_command::SplitTreeToNode(c, container, split_to)?
        };
        c.UpdateStyleAndLayout();
        let highest_inline =
            HighestEnclosingNodeOfType(c, end, Some(outer), |c, n| c.IsInlineElement(n));
        if let Some(inline) = highest_inline {
            let next = c.MostForwardCaretPosition(&c.NextPosition(end));
            if c.IsStartOfParagraph(&next)
                && next.AnchorNode().is_some_and(|n| Contains(c, inline, *n))
            {
                let highest_block =
                    HighestEnclosingNodeOfType(c, &next, Some(inline), |c, n| c.NodeFacts(n).block);
                let highest_inline =
                    HighestEnclosingNodeOfType(c, &next, Some(inline), |c, n| c.IsInlineElement(n));
                let split = highest_block
                    .or(highest_inline)
                    .or_else(|| next.AnchorNode().copied())
                    .ok_or(EditingAborted)?;
                c.SplitElement(inline, split)?;
            }
        }
        c.UpdateStyleAndLayout();
        let mut from = c.VisibleDeepEquivalent(start);
        let quote = if let Some(quote) = *target {
            quote
        } else {
            let quote = Self::CreateBlockElement(c)?;
            if outer == container {
                if c.Tag(outer, "blockquote") {
                    c.InsertBefore(quote, outer)?;
                } else {
                    composite_edit_command::InsertNodeAt(c, quote, start)?;
                }
            } else {
                c.InsertBefore(quote, outer)?;
            }
            *target = Some(quote);
            c.UpdateStyleAndLayout();
            from = c.VisibleDeepEquivalent(&Position::AfterNode(quote));
            quote
        };
        let end = c.VisibleDeepEquivalent(end);
        if !from.IsNull() && !end.IsNull() {
            c.MoveParagraphWithClones(&from, &end, quote, outer)?;
        }
        Ok(())
    }
    /// :279-484. List outdent delegates to InsertListCommand. Blockquotes
    /// either lose their wrapper or split around the paragraph being removed.
    fn OutdentParagraph(
        c: &StructuralCommand,
        host: &MovingParagraphHost<'_, '_, '_>,
        position: &Position<u64>,
    ) -> EditResult {
        let start = c.StartOfParagraph(position);
        let end = c.EndOfParagraph(&start);
        let mut runner = start.AnchorNode().copied();
        let mut enclosing = None;
        while let Some(node) = runner {
            if insert::IsList(c, node) || c.Tag(node, "blockquote") {
                enclosing = Some(node);
                break;
            }
            if !c.Editable(node) {
                break;
            }
            runner = c.Parent(&node);
        }
        let Some(enclosing) =
            enclosing.filter(|n| c.Parent(n).is_some_and(|parent| c.Editable(parent)))
        else {
            return Ok(());
        };
        if insert::IsList(c, enclosing) {
            let list_type = if c.Tag(enclosing, "ol") {
                ListType::Ordered
            } else {
                ListType::Unordered
            };
            let selection = c.EndingRange();
            InsertListCommand::new(list_type).Apply(host, selection.0, selection.1)?;
            return Ok(());
        }
        let first = c.VisibleDeepEquivalent(&Position::FirstPositionInNode(enclosing));
        let block_start = if c.NodeFacts(enclosing).inline {
            first
        } else {
            c.StartOfBlock(&first)
        };
        let block_end = c.EndOfBlock(&Position::LastPositionInNode(c, &enclosing));
        let tracked_start = c.Track(&start)?;
        let tracked_end = c.Track(&end)?;
        if start == block_start && end == block_end {
            let first_child = c.ChildAt(&enclosing, 0);
            let last_child = c.ChildAt(&enclosing, c.ChildCount(&enclosing).saturating_sub(1));
            let split_point = c.NextSibling(&enclosing);
            let children: Vec<_> = (0..c.ChildCount(&enclosing))
                .filter_map(|i| c.ChildAt(&enclosing, i))
                .collect();
            for child in children {
                c.Remove(child)?;
                c.InsertBefore(child, enclosing)?;
            }
            c.Remove(enclosing)?;
            if let Some(point) = split_point {
                if let Some(parent) = c.Parent(&point).filter(|n| {
                    c.Tag(*n, "blockquote")
                        && !c.Tag(point, "blockquote")
                        && c.Parent(n).is_some_and(|p| c.Editable(p))
                }) {
                    c.SplitElement(parent, point)?;
                }
            }
            c.UpdateStyleAndLayout();
            let from = first_child
                .map(Position::BeforeNode)
                .unwrap_or_else(|| c.Tracked(&tracked_start));
            if !c.IsStartOfParagraph(&from) {
                let br = c.CreateElement("br")?;
                composite_edit_command::InsertNodeAt(c, br, &from)?;
            }
            c.UpdateStyleAndLayout();
            let to = last_child
                .map(Position::AfterNode)
                .unwrap_or_else(|| c.Tracked(&tracked_end));
            if !c.IsEndOfParagraph(&to) || split_point.is_some_and(|n| c.Tag(n, "br")) {
                let br = c.CreateElement("br")?;
                composite_edit_command::InsertNodeAt(c, br, &to)?;
            }
            return Ok(());
        }
        let mut split = enclosing;
        if let Some(block) = c.EnclosingBlock(&start) {
            if block != enclosing {
                let previous = c.PreviousCandidate(&start);
                let mut previous_node = previous.AnchorNode().copied();
                let mut previous_quote = None;
                while let Some(node) = previous_node {
                    if insert::IsList(c, node) || c.Tag(node, "blockquote") {
                        previous_quote = Some(node);
                        break;
                    }
                    previous_node = c.Parent(&node);
                }
                let end = c.Parent(&enclosing).unwrap_or(enclosing);
                if previous_quote.is_none() || previous_quote == Some(enclosing) {
                    split = composite_edit_command::SplitTreeToNode(c, block, end)?;
                } else if let Some(node) = start.AnchorNode().copied() {
                    composite_edit_command::SplitTreeToNode(c, node, end)?;
                }
            } else if let Some(node) = start.AnchorNode().copied() {
                if let Some(previous) = c
                    .PreviousSibling(&enclosing)
                    .filter(|n| c.NodeFacts(*n).inline && !c.Tag(*n, "br"))
                {
                    let br = c.CreateElement("br")?;
                    composite_edit_command::InsertNodeAt(c, br, &Position::AfterNode(previous))?;
                }
                let highest = HighestEnclosingNodeOfType(c, &start, Some(enclosing), |c, n| {
                    c.IsInlineElement(n)
                })
                .unwrap_or(node);
                c.SplitElement(enclosing, highest)?;
            }
        }
        c.UpdateStyleAndLayout();
        let from = c.StartOfParagraph(&c.Tracked(&tracked_start));
        let to = c.EndOfParagraph(&c.Tracked(&tracked_end));
        if from.IsNull() || to.IsNull() {
            return Ok(());
        }
        let placeholder = c.CreateElement("br")?;
        c.InsertBefore(placeholder, split)?;
        c.UpdateStyleAndLayout();
        let destination = Position::BeforeNode(placeholder);
        host.MoveParagraphs(&from, &to, &destination, true, None)
    }
}
