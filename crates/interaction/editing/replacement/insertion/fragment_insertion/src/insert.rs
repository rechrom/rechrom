//! Chromium replace_selection_command.cc:1372-2068,2287-2380.
use crate::{markup, positions, styles, FragmentInsertionEngine};
use interaction_editing_core::core::editing::{
    commands::{
        self,
        apply_style_command::StyleApplication,
        paragraph_break::ParagraphBreak,
        paragraph_editing_context::{EditResult, EditingAborted},
        replace_selection_command::{
            ReplaceSelectionOptions, ReplacementFragment, ReplacementRange,
        },
        selection_deletion::SelectionDeletionOptions,
        structural_editing_context::StructuralCommand,
        whitespace_rebalance::WhitespaceEdit,
    },
    editing_owners::NativeEditingStyle,
    position::{Position, PositionDOM, PositionTree},
    text_offset_mapping,
};
use interaction_event_dispatch::core::events::input_event::InputType;
use positions::{ElementToSplitToAvoidPastingIntoInlineElementsWithStyle, ShouldRemoveEndBR};

pub(super) struct ReplaceSelectionCommand<'a> {
    engine: &'a FragmentInsertionEngine,
    pub options: ReplaceSelectionOptions,
    pub input_type: InputType,
    pub inserted_range: Option<ReplacementRange>,
}
impl<'a> ReplaceSelectionCommand<'a> {
    pub fn new(
        engine: &'a FragmentInsertionEngine,
        options: ReplaceSelectionOptions,
        input_type: InputType,
    ) -> Self {
        Self {
            engine,
            options,
            input_type,
            inserted_range: None,
        }
    }
    /// `false` is Chromium's ordinary decline into DoApply's general fragment
    /// path. The caller must continue that source path, never report success.
    pub fn PerformTrivialReplace(
        &mut self,
        ctx: &StructuralCommand,
        fragment: &ReplacementFragment,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult<bool> {
        if self.options.smart_replace || fragment.interchange_start || fragment.interchange_end {
            return Ok(false);
        }
        let Some(child) = fragment
            .FirstChild(ctx)
            .filter(|&n| Some(n) == fragment.LastChild(ctx))
        else {
            return Ok(false);
        };
        let Some(replacement_text) = ctx.GetDocument().TextNodeData(child) else {
            return Ok(false);
        };
        if ElementToSplitToAvoidPastingIntoInlineElementsWithStyle(ctx, start)?.is_some() {
            return Ok(false);
        }
        ctx.UpdateStyleAndLayout();
        let node_after = ctx
            .MostForwardCaretPosition(end)
            .AnchorNode()
            .copied();
        let Some(text_node) = start.ComputeContainerNode(ctx).filter(|n| ctx.IsText(n)) else {
            return Ok(false);
        };
        if Some(text_node) != end.ComputeContainerNode(ctx)
            || ctx.IsTabSpanElementTextNode(text_node)
        {
            return Ok(false);
        }
        let start_offset = start.ComputeOffsetInContainerNode(ctx);
        let end_offset = end.ComputeOffsetInContainerNode(ctx);
        ctx.ReplaceText(
            text_node,
            start_offset,
            end_offset - start_offset,
            &replacement_text,
        )?;
        let inserted_end = Position::new(text_node, start_offset + replacement_text.len());
        ctx.UpdateStyleAndLayout();
        if let Some(node) = node_after.filter(|n| {
            if ctx.Parent(n).is_none() || !ctx.NodeFacts(*n).br {
                return false;
            }
            let original =
                ctx.VisibleDeepEquivalent(&Position::BeforeNode(*n));
            ShouldRemoveEndBR(ctx, *n, &original)
        }) {
            ctx.RemoveNodeAndPruneAncestors(node)?;
        }
        let range = ReplacementRange {
            start: start.clone(),
            end: inserted_end,
        };
        self.NormalizePaste(ctx, &range)?;
        ctx.SetEndingReplacementSelection(
            if self.options.select_replacement {
                &range.start
            } else {
                &range.end
            },
            &range.end,
        );
        self.inserted_range = Some(range);
        Ok(true)
    }
}

fn Ancestor(
    c: &StructuralCommand,
    p: &Position<u64>,
    predicate: impl Fn(u64) -> bool,
) -> Option<u64> {
    let mut node = p.AnchorNode().copied();
    while let Some(n) = node {
        if predicate(n) {
            return Some(n);
        }
        node = c.Parent(&n);
    }
    None
}
fn BlockAtAnchor(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    p.AnchorNode()
        .and_then(|n| c.EnclosingBlock(&Position::FirstPositionInNode(*n)))
}
fn IsMailQuote(c: &StructuralCommand, node: u64) -> bool {
    c.Tag(node, "blockquote") && c.AttributeEquals(node, "type", "cite")
}
fn MailQuote(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    Ancestor(c, p, |n| IsMailQuote(c, n))
}
fn EnclosingListChild(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    Ancestor(c, p, |n| {
        c.Tag(n, "li")
            || c.Parent(&n)
                .is_some_and(|p| markup::IsHtmlListElement(c, p))
    })
}
fn EnclosingCell(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    Ancestor(c, p, |n| c.NodeFacts(n).table_cell)
}
fn EnclosingList(c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
    let container = p.ComputeContainerNode(c)?;
    Ancestor(c, &Position::FirstPositionInNode(container), |n| {
        markup::IsHtmlListElement(c, n)
    })
}
fn First<C: PositionDOM<Node = u64>>(c: &C, n: u64) -> Position<u64> {
    Position::FirstPositionInOrBeforeNode(c, &n)
}
fn Last<C: PositionDOM<Node = u64>>(c: &C, n: u64) -> Position<u64> {
    Position::LastPositionInOrAfterNode(c, &n)
}
fn Visible(c: &StructuralCommand, p: &Position<u64>) -> Position<u64> {
    c.UpdateStyleAndLayout();
    c.VisibleDeepEquivalent(p)
}
fn EndVisible(c: &StructuralCommand, p: &Position<u64>) -> Position<u64> {
    c.UpdateStyleAndLayout();
    if let Some(select) = Ancestor(c, p, |n| c.Tag(n, "select")) {
        c.VisibleDeepEquivalent(&Last(c, select))
    } else {
        c.VisibleDeepEquivalent(p)
    }
}
fn IsPlainTextMarkup(c: &StructuralCommand, node: u64) -> bool {
    if !c.Tag(node, "div") || !c.HasAttributes(node) {
        return false;
    }
    let first = c.ChildAt(&node, 0);
    if c.ChildCount(&node) == 1 {
        return first.is_some_and(|n| c.IsText(&n) || c.ChildCount(&n) > 0);
    }
    c.ChildCount(&node) == 2
        && first
            .and_then(|n| c.ChildAt(&n, 0))
            .is_some_and(|n| c.IsTabSpanElementTextNode(n))
        && c.ChildAt(&node, 1).is_some_and(|n| c.IsText(&n))
}
fn EnclosingInline(c: &StructuralCommand, mut node: u64) -> u64 {
    while let Some(parent) = c.Parent(&node) {
        if c.NodeFacts(parent).block_flow || c.Tag(parent, "body") {
            return node;
        }
        let mut sibling = c.PreviousSibling(&node);
        while let Some(n) = sibling {
            if c.NodeFacts(n).block_flow {
                return node;
            }
            sibling = c.PreviousSibling(&n);
        }
        node = parent;
    }
    node
}
fn ShouldMerge(c: &StructuralCommand, source: &Position<u64>, destination: &Position<u64>) -> bool {
    if source.IsNull() || destination.IsNull() {
        return false;
    }
    let (Some(source_node), Some(destination_node), Some(block)) = (
        source.AnchorNode(),
        destination.AnchorNode(),
        BlockAtAnchor(c, source),
    ) else {
        return false;
    };
    (!c.Tag(block, "blockquote") || IsMailQuote(c, block))
        && EnclosingListChild(c, source) == EnclosingListChild(c, destination)
        && EnclosingCell(c, source) == EnclosingCell(c, destination)
        && (!markup::IsHtmlHeaderElement(c, block)
            || BlockAtAnchor(c, destination).is_some_and(|b| {
                ["h1", "h2", "h3", "h4", "h5", "h6"]
                    .iter()
                    .any(|t| c.Tag(block, t) && c.Tag(b, t))
            }))
        && !c.NodeFacts(*source_node).block
        && !c.NodeFacts(*destination_node).block
}
fn QuoteLevel(c: &StructuralCommand, p: &Position<u64>) -> usize {
    let mut count = 0;
    let mut n = p.AnchorNode().copied();
    while let Some(node) = n {
        if IsMailQuote(c, node) {
            count += 1;
        }
        n = c.Parent(&node);
    }
    count
}
fn ShouldMergeStart(
    c: &StructuralCommand,
    range: &ReplacementRange,
    started_at_start: bool,
    newline: bool,
    in_quote: bool,
    moving: bool,
) -> bool {
    if moving {
        return false;
    }
    let start = Visible(c, &range.start);
    let prev = c.PreviousPositionWithinEditable(&start);
    if prev.IsNull() {
        return false;
    }
    if c.IsStartOfParagraph(&start)
        && in_quote
        && MailQuote(c, &range.end).is_some()
        && QuoteLevel(c, &prev) == QuoteLevel(c, &range.end)
    {
        return true;
    }
    !started_at_start
        && !newline
        && c.IsStartOfParagraph(&start)
        && !start.AnchorNode().is_some_and(|n| c.NodeFacts(*n).br)
        && ShouldMerge(c, &start, &prev)
}
fn ShouldMergeEnd(c: &StructuralCommand, range: &ReplacementRange, ended_at_end: bool) -> bool {
    let end = EndVisible(c, &range.end);
    let next = c.NextPositionWithinEditable(&end);
    !next.IsNull()
        && !ended_at_end
        && c.IsEndOfParagraph(&end)
        && !end.AnchorNode().is_some_and(|n| c.NodeFacts(*n).br)
        && ShouldMerge(c, &end, &next)
}
impl<'a> ReplaceSelectionCommand<'a> {
    /// replace_selection_command.cc:1372-1491. Selection deletion and the
    /// paragraph split remain source-owned and happen before fragment insertion.
    fn InsertParagraphSeparatorIfNeeds(
        &mut self,
        c: &StructuralCommand,
        fragment: &ReplacementFragment,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult<Position<u64>> {
        let visible_start = Visible(c, start);
        let visible_end = Visible(c, end);
        let start_edge = c.IsStartOfParagraph(&visible_start);
        let end_edge = c.IsEndOfParagraph(&visible_end);
        let root = start.AnchorNode().and_then(|n| c.RootEditable(*n));
        let block = BlockAtAnchor(c, &visible_start);
        let quote = MailQuote(c, start).is_some();
        let plain = start
            .AnchorNode()
            .is_some_and(|n| !c.NodeFacts(*n).richly_editable);
        if start_edge && end_edge && !quote
            || block == root
            || block.is_some_and(|n| c.Tag(n, "li"))
            || plain
        {
            self.options.prevent_nesting = false;
        }
        let mut insertion = if start != end {
            let merge =
                quote || end_edge || c.IsStartOfBlock(&visible_start);
            c.DeleteSelection(
                (start.clone(), end.clone()),
                SelectionDeletionOptions {
                    merge_blocks: merge,
                    ..Default::default()
                },
            )?
        } else {
            start.clone()
        };
        if fragment.interchange_start {
            c.UpdateStyleAndLayout();
            let visible = Visible(c, &insertion);
            let next = c.NextPositionWithinEditable(&visible);
            insertion = if c.IsEndOfParagraph(&visible)
                && !c.IsStartOfParagraph(&visible)
                && !next.IsNull()
            {
                next
            } else {
                c.InsertBreak(ParagraphBreak::BeforePaste(insertion))?
            };
            c.SetEndingPosition(&insertion);
            c.UpdateStyleAndLayout();
        }
        if start == end
            && self.options.prevent_nesting
            && !quote
            && !c.IsEndOfParagraph(&insertion)
            && !c.IsStartOfParagraph(&insertion)
            && (markup::HasBlockLevelContent(c, fragment.root)
                || matches!(
                    self.input_type,
                    InputType::kInsertFromPaste
                        | InputType::kInsertFromDrop
                        | InputType::kInsertReplacementText
                ))
        {
            insertion = c.InsertBreak(ParagraphBreak::BeforePaste(insertion))?;
            c.UpdateStyleAndLayout();
            insertion = c.PreviousPosition(&Visible(c, &insertion));
            c.SetEndingPosition(&insertion);
        }
        Ok(insertion)
    }
    /// Source :1493-2068. Helpers mutate one live DOM and one InsertedNodes
    /// owner; all source cleanup/paragraph/smart-replacement phases are reached.
    pub fn DoApply(
        &mut self,
        c: &StructuralCommand,
        fragment: &ReplacementFragment,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult {
        if self.PerformTrivialReplace(c, fragment, start, end)? {
            return Ok(());
        }
        c.UpdateStyleAndLayout();
        let root = start
            .ComputeContainerNode(c)
            .and_then(|n| c.RootEditable(n))
            .ok_or(EditingAborted)?;
        if start
            .AnchorNode()
            .is_some_and(|n| !c.NodeFacts(*n).richly_editable)
            && end
                .AnchorNode()
                .is_some_and(|n| !c.NodeFacts(*n).richly_editable)
        {
            self.options.match_style = false;
        }
        let insertion_style = if style::editing_style::ENABLED && self.options.match_style {
            Some(c.MergeTypingStyle(c.CaptureStyle(start, false)?)?)
        } else {
            None
        };
        let in_quote = MailQuote(c, start).is_some();
        let plain = start
            .AnchorNode()
            .is_some_and(|n| !c.NodeFacts(*n).richly_editable);
        let ended_at_end = c.IsEndOfParagraph(end);
        let started_at_start = c.IsStartOfParagraph(start);
        let mut insertion = self.InsertParagraphSeparatorIfNeeds(c, fragment, start, end)?;
        if MailQuote(c, &insertion).is_some()
            && self.options.prevent_nesting
            && Ancestor(c, &insertion, |n| c.NodeFacts(n).table_structure).is_none()
        {
            let br = c.InsertBreak(ParagraphBreak::SplitQuote(&insertion))?;
            let node = *br.AnchorNode().ok_or(EditingAborted)?;
            insertion = Position::BeforeNode(node).ToOffsetInAnchor(c);
            c.Remove(node)?;
        }
        c.RebalanceWhitespace(WhitespaceEdit::BeforeSplit(&mut insertion))?;
        c.UpdateStyleAndLayout();
        let placeholder = if !c.RemoveCollapsedPlaceholderGate()
            || insertion
                .AnchorNode()
                .is_some_and(|n| c.Editable(*n) && c.NodeFacts(*n).richly_editable)
        {
            positions::ComputePlaceholderToCollapseAt(c, &insertion)
        } else {
            Position::default()
        };
        let forward = c.MostForwardCaretPosition(&insertion);
        if forward.AnchorNode().is_none() {
            return Ok(());
        }
        let end_br = forward
            .AnchorNode()
            .copied()
            .filter(|n| c.NodeFacts(*n).br)
            .filter(|n| !c.IsInTextControl(*n) || c.IsTextControlPlaceholderBreak(*n));
        let before_br = end_br.map(|n| {
            c.PreviousPosition(&Visible(c, &Position::BeforeNode(n)))
        });
        let mut insertion_block = BlockAtAnchor(c, &insertion);
        if self.options.prevent_nesting
            && insertion_block.is_some_and(|n| n != root && !c.NodeFacts(n).table_cell)
            && !in_quote
        {
            let block = insertion_block.unwrap();
            if c.IsEndOfBlock(&insertion)
                && !(c.IsStartOfBlock(&insertion)
                    && fragment.interchange_end)
            {
                insertion = Position::AfterNode(block).ToOffsetInAnchor(c);
            } else if c.IsStartOfBlock(&insertion) {
                insertion = Position::BeforeNode(block).ToOffsetInAnchor(c);
            }
        }
        insertion = positions::PositionAvoidingSpecialElementBoundary(c, &insertion)?;
        if style::editing_style::ENABLED {
            c.SetTypingStyle(None);
        }
        markup::RemoveHeadContents(c, fragment.root)?;
        c.UpdateStyleAndLayout();
        insertion = positions::PositionAvoidingPrecedingNodes(c, &insertion);
        insertion = positions::PositionOutsideTabSpan(c, &insertion)?;
        if style::editing_style::ENABLED {
            styles::HandleStyleSpansBeforeInsertion(
                c,
                &insertion,
                fragment.root,
                self.options.moving_paragraph,
                self.input_type == InputType::kInsertFromPaste,
            )?;
        }
        if fragment.IsEmpty(c) || fragment.FirstChild(c).is_none() {
            return Ok(());
        }
        if !self.options.match_style && EnclosingList(c, &insertion).is_none() {
            if let Some(text) = insertion.ComputeContainerNode(c).filter(|n| c.IsText(n)) {
                let offset = insertion.ComputeOffsetInContainerNode(c);
                if offset > 0 && offset < c.CharacterDataLength(&text).unwrap_or(0) {
                    c.SplitText(text, offset)?;
                    insertion = Position::FirstPositionInNode(text);
                }
            }
            if let Some(split) =
                ElementToSplitToAvoidPastingIntoInlineElementsWithStyle(c, &insertion)?
            {
                if insertion.ComputeContainerNode(c) != c.Parent(&split) {
                    let start = insertion
                        .ComputeNodeAfterPosition(c)
                        .or_else(|| insertion.ComputeContainerNode(c))
                        .ok_or(EditingAborted)?;
                    let node = commands::composite_edit_command::SplitTreeToNode(
                        c,
                        start,
                        c.Parent(&split).ok_or(EditingAborted)?,
                    )?;
                    insertion = if insertion.IsAfterAnchorOrAfterChildren() {
                        Position::AfterNode(node)
                    } else {
                        Position::BeforeNode(node)
                    }
                    .ToOffsetInAnchor(c);
                }
            }
        }
        let first = fragment.FirstChild(c).ok_or(EditingAborted)?;
        let mut inserted = InsertedNodes::default();
        inserted.ref_node = Some(first);
        let mut node = c.NextSibling(&first);
        c.GetDocument().RemoveFragmentNode(first)?;
        let block_start = BlockAtAnchor(c, &insertion);
        if (markup::IsHtmlListElement(c, first)
            || c.Tag(first, "li")
            || c.ChildAt(&first, 0)
                .is_some_and(|n| markup::IsHtmlListElement(c, n)))
            && block_start.is_some_and(|n| {
                c.NodeFacts(n).list_item && c.Parent(&n).is_some_and(|p| c.Editable(p))
            })
        {
            inserted.ref_node = Some(markup::InsertAsListItems(
                c,
                first,
                block_start.unwrap(),
                &insertion,
                &mut inserted,
            )?);
            if let Some(block) = block_start.filter(|n| c.Tag(*n, "li") && c.ChildCount(n) == 0) {
                c.Remove(block)?;
            }
        } else {
            commands::composite_edit_command::InsertNodeAt(c, first, &insertion)?;
            inserted.RespondToNodeInsertion(first);
        }
        let Some(reference) = inserted.ref_node.filter(|n| c.IsConnected(n)) else {
            return Ok(());
        };
        let mut plain_fragment = IsPlainTextMarkup(c, reference);
        let mut scan = node;
        while let Some(n) = scan.filter(|_| plain_fragment) {
            plain_fragment = IsPlainTextMarkup(c, n);
            scan = c.NextSibling(&n);
        }
        // CompositeEditCommand::InsertNodeListAfter captures the original source
        // list before mutation reentry; retain only its native node identities.
        let mut nodes = Vec::new();
        while let Some(n) = node {
            nodes.push(n);
            node = c.NextSibling(&n);
        }
        let mut reference = reference;
        for n in nodes {
            c.GetDocument().RemoveFragmentNode(n)?;
            commands::composite_edit_command::InsertNodeAt(c, n, &Position::AfterNode(reference))?;
            inserted.RespondToNodeInsertion(n);
            reference = n;
        }
        inserted.ref_node = Some(reference);
        if insertion
            .AnchorNode()
            .is_some_and(|n| c.NodeFacts(*n).richly_editable)
        {
            markup::RemoveUnrenderedTextNodesAtEnds(c, &mut inserted)?;
            if inserted.ref_node.is_none() {
                return Err(EditingAborted);
            }
        }
        c.UpdateStyleAndLayout();
        let Some(first) = inserted.first.filter(|n| c.IsConnected(n)) else {
            return Ok(());
        };
        insertion_block = insertion_block.filter(|n| c.IsConnected(n));
        let start_visible = Visible(c, &First(c, first));
        if !start_visible.IsNull()
            && insertion_block.is_some_and(|block| {
                insertion.AnchorNode() == c.Parent(&block).as_ref()
                    && insertion.ComputeEditingOffset(c) < c.NodeIndex(&block)
            })
            && !c.IsStartOfParagraph(&start_visible)
        {
            let br = c.CreateElement("br")?;
            commands::composite_edit_command::InsertNodeAt(c, br, &start_visible)?;
        }
        c.UpdateStyleAndLayout();
        if let (Some(br), Some(original)) = (end_br, before_br.as_ref()) {
            if plain_fragment
                || c.NodeFacts(root).inline
                || ShouldRemoveEndBR(c, br, original) && !(fragment.interchange_end && plain)
            {
                inserted.WillRemoveNode(c, br);
                if inserted.ref_node.is_none() {
                    return Err(EditingAborted);
                }
                c.RemoveNodeAndPruneAncestors(br)?;
            }
        }
        markup::MakeInsertedContentRoundTrippableWithHTMLTreeBuilder(c, &inserted)?;
        if style::editing_style::ENABLED {
            styles::RemoveRedundantStylesAndKeepStyleSpanInline(
                c,
                &mut inserted,
                self.options.moving_paragraph,
            )?;
            if self.options.sanitize_fragment {
                if let Some(first) = inserted.first {
                    commands::simplify_markup_command::SimplifyMarkupCommand::Apply(
                        c,
                        first,
                        inserted.PastLastLeaf(c),
                    )?;
                }
            }
        }
        let mut range = ReplacementRange {
            start: inserted.first.map(|n| First(c, n)).unwrap_or_default(),
            end: inserted
                .LastLeafInserted(c)
                .map(|n| Last(c, n))
                .unwrap_or_default(),
        };
        let merge_end = ShouldMergeEnd(c, &range, ended_at_end);
        if ShouldMergeStart(
            c,
            &range,
            started_at_start,
            fragment.interchange_start,
            in_quote,
            self.options.moving_paragraph,
        ) {
            let moving_start = Visible(c, &range.start);
            let destination = c.PreviousPosition(&moving_start);
            if let Some(destination_node) = destination.AnchorNode() {
                let inline = EnclosingInline(c, *destination_node);
                if merge_end && *destination_node != inline && c.NextSibling(&inline).is_some() {
                    let br = c.CreateElement("br")?;
                    c.InsertBefore(br, inserted.ref_node.ok_or(EditingAborted)?)?;
                }
            }
            let moving_end = EndVisible(c, &range.end);
            if c.StartOfParagraph(&moving_end) == moving_start
            {
                let br = c.CreateElement("br")?;
                commands::composite_edit_command::InsertNodeAt(c, br, &moving_end)?;
                if !moving_start.IsConnected(c) {
                    return Ok(());
                }
            }
            c.UpdateStyleAndLayout();
            let moving_start = Visible(c, &moving_start);
            let destination = Visible(c, &destination);
            let paragraph_end =
                c.EndOfParagraph(&moving_start);
            let block = c.EnclosingBlock(&moving_start).ok_or(EditingAborted)?;
            let moved = c.MoveParagraph(&moving_start, &paragraph_end, &destination, block)?;
            c.SetEndingReplacementSelection(&moved.start, &moved.end);
            c.UpdateStyleAndLayout();
            range.start = c.MostForwardCaretPosition(&moved.start);
            if !range.end.IsConnected(c) {
                range.end = c.MostBackwardCaretPosition(&moved.end);
            }
        }
        let mut last_to_select = Position::default();
        if fragment.interchange_end {
            let end = EndVisible(c, &range.end);
            let next = c.NextPositionWithinEditable(&end);
            if ended_at_end
                || !c.IsEndOfParagraph(&end)
                || next.IsNull()
            {
                if c.IsInTextControl(root) {
                    if let Some(last) = inserted.LastLeafInserted(c) {
                        if c.NextSibling(&last).is_none() {
                            let br = c.CreateTextControlPlaceholderBreak(root)?;
                            commands::composite_edit_command::InsertNodeAt(
                                c,
                                br,
                                &Position::AfterNode(last),
                            )?;
                        }
                        last_to_select = Position::AfterNode(last);
                        c.SetEndingPosition(&last_to_select);
                        last_to_select = Visible(c, &last_to_select);
                    }
                } else if !c.IsStartOfParagraph(&end) {
                    c.SetEndingPosition(&end);
                    if let Some(block) = c.EnclosingBlock(&end).filter(|n| c.Tag(*n, "li")) {
                        let li = c.CreateElement("li")?;
                        commands::composite_edit_command::InsertNodeAt(
                            c,
                            li,
                            &Position::AfterNode(block),
                        )?;
                        last_to_select = Position::FirstPositionInNode(li);
                        c.SetEndingPosition(&last_to_select);
                    } else {
                        let stop = inserted.first.and_then(|n| c.Parent(&n));
                        let mut node = end.AnchorNode().copied();
                        let mut pasted_quote = false;
                        while let Some(n) = node.filter(|n| Some(*n) != stop) {
                            pasted_quote |= IsMailQuote(c, n);
                            node = c.Parent(&n);
                        }
                        last_to_select = c.InsertBreak(ParagraphBreak::AfterPaste {
                            caret: end,
                            pasted_quote: !in_quote && pasted_quote,
                        })?;
                    }
                    c.UpdateStyleAndLayout();
                    last_to_select = Visible(c, &last_to_select);
                    if let Some(n) = last_to_select.AnchorNode() {
                        if range.start.IsNull() {
                            range.start = First(c, *n);
                        }
                        range.end = Last(c, *n);
                    }
                }
            } else {
                last_to_select = c.MostForwardCaretPosition(&next);
            }
        } else {
            self.MergeEndIfNeeded(c, &mut range, merge_end)?;
        }
        if self.options.smart_replace && !c.IsPasswordField(&range.start) {
            self.engine.spacing.AddSpaces(c, &mut range)?;
        }
        if plain_fragment {
            self.options.match_style = false;
        }
        self.CompleteHtmlReplacement(c, range, insertion_style, &last_to_select)?;
        if !placeholder.IsNull() {
            positions::RemovePlaceholderAt(c, &placeholder)?;
        }
        if let Some(range) = &self.inserted_range {
            self.NormalizePaste(c, range)?;
        }
        Ok(())
    }
    fn NormalizePaste(&self, command: &StructuralCommand, range: &ReplacementRange) -> EditResult {
        if matches!(
            self.input_type,
            InputType::kInsertFromPaste | InputType::kInsertFromDrop
        ) {
            self.engine.normalization.Normalize(command, range)?;
        }
        Ok(())
    }
    fn MergeEndIfNeeded(
        &self,
        c: &StructuralCommand,
        range: &mut ReplacementRange,
        merge: bool,
    ) -> EditResult {
        if !merge || self.options.moving_paragraph {
            return Ok(());
        }
        let start = Visible(c, &range.start);
        let end = EndVisible(c, &range.end);
        let same = c.StartOfParagraph(&start)
            == c.StartOfParagraph(&end);
        let forward = !(same && !c.IsStartOfParagraph(&start));
        let mut destination = if forward {
            c.NextPosition(&end)
        } else {
            end.clone()
        };
        let mut moving_start = if forward {
            c.StartOfParagraph(&end)
        } else {
            c.NextPosition(&end)
        };
        if c.EndOfParagraph(&moving_start) == destination {
            let br = c.CreateElement("br")?;
            c.InsertBefore(br, *moving_start.AnchorNode().ok_or(EditingAborted)?)?;
            c.UpdateStyleAndLayout();
            destination = Visible(c, &Position::BeforeNode(br));
            moving_start = Visible(c, &moving_start);
        }
        let moving_end = c.EndOfParagraph(&moving_start);
        let block = c.EnclosingBlock(&moving_start).ok_or(EditingAborted)?;
        let moved = c.MoveParagraph(&moving_start, &moving_end, &destination, block)?;
        c.SetEndingReplacementSelection(&moved.start, &moved.end);
        c.UpdateStyleAndLayout();
        if forward {
            if !range.start.IsConnected(c) {
                range.start = Visible(c, &moved.start);
            }
            range.end = Visible(c, &moved.end);
            if range.end.IsNull() {
                range.end = range.start.clone();
            }
        }
        Ok(())
    }
    /// Source :2214-2285. Range relocation is the DOM's registered live Range;
    /// ApplyStyle consumes the same captured compiled declaration owner.
    fn CompleteHtmlReplacement(
        &mut self,
        c: &StructuralCommand,
        range: ReplacementRange,
        style: Option<NativeEditingStyle>,
        last: &Position<u64>,
    ) -> EditResult {
        let mut start = Visible(c, &range.start);
        let mut end = EndVisible(c, &range.end);
        if !start.IsNull() && start.IsConnected(c) && !end.IsNull() && end.IsConnected(c) {
            c.RebalanceWhitespace(WhitespaceEdit::Boundary(&start))?;
            c.RebalanceWhitespace(WhitespaceEdit::Boundary(&end))?;
            if style::editing_style::ENABLED && self.options.match_style {
                let a = c.Track(&start)?;
                let b = c.Track(&end)?;
                c.ApplyStyle(
                    StyleApplication::Range(style.ok_or(EditingAborted)?),
                    &start,
                    &end,
                )?;
                start = c.Tracked(&a);
                end = c.Tracked(&b);
            }
            if !last.IsNull() {
                end = last.clone();
            }
            MergeTextNodesAroundPosition(c, &mut start, &mut end)?;
        } else if !last.IsNull() {
            start = last.clone();
            end = last.clone();
        } else {
            return Ok(());
        }
        self.inserted_range = Some(ReplacementRange {
            start: start.clone(),
            end: end.clone(),
        });
        c.SetEndingReplacementSelection(
            if self.options.select_replacement {
                &start
            } else {
                &end
            },
            &end,
        );
        Ok(())
    }
}
#[derive(Default)]
/// ReplaceSelectionCommand::InsertedNodes (replace_selection_command.h): typed
/// mutations of the one owner; helpers never retain a second interval.
pub(crate) struct InsertedNodes {
    first: Option<u64>,
    last: Option<u64>,
    ref_node: Option<u64>,
}
impl InsertedNodes {
    pub(crate) fn FirstNodeInserted(&self) -> Option<u64> {
        self.first
    }
    pub(crate) fn RespondToNodeInsertion(&mut self, node: u64) {
        if self.first.is_none() {
            self.first = Some(node);
        }
        self.last = Some(node);
    }
    pub(crate) fn LastLeafInserted<C: PositionTree<Node = u64>>(&self, c: &C) -> Option<u64> {
        let mut node = self.last?;
        while let Some(child) = c
            .ChildCount(&node)
            .checked_sub(1)
            .and_then(|i| c.ChildAt(&node, i))
        {
            node = child;
        }
        Some(node)
    }
    pub(crate) fn PastLastLeaf<C: PositionTree<Node = u64>>(&self, c: &C) -> Option<u64> {
        text_offset_mapping::NextNode(c, &self.LastLeafInserted(c)?, None)
    }
    pub(crate) fn WillRemoveNodePreservingChildren<C: PositionTree<Node = u64>>(
        &mut self,
        c: &C,
        node: u64,
    ) {
        if self.first == Some(node) {
            self.first = text_offset_mapping::NextNode(c, &node, None);
        }
        if self.last == Some(node) {
            self.last = c
                .ChildCount(&node)
                .checked_sub(1)
                .and_then(|i| c.ChildAt(&node, i))
                .or_else(|| text_offset_mapping::NextSkippingChildren(c, &node, None));
        }
        if self.ref_node == Some(node) {
            self.ref_node = text_offset_mapping::NextNode(c, &node, None);
        }
    }
    pub(crate) fn DidReplaceNode(&mut self, old: u64, new: u64) {
        if self.first == Some(old) {
            self.first = Some(new);
        }
        if self.last == Some(old) {
            self.last = Some(new);
        }
        if self.ref_node == Some(old) {
            self.ref_node = Some(new);
        }
    }
    pub(crate) fn WillRemoveNode<C: PositionTree<Node = u64>>(&mut self, c: &C, node: u64) {
        if self.first == Some(node) && self.last == Some(node) {
            self.first = None;
            self.last = None;
        } else if self.first == Some(node) {
            self.first = text_offset_mapping::NextSkippingChildren(c, &node, None);
        } else if self.last == Some(node) {
            let mut ancestor = Some(node);
            self.last = None;
            while let Some(current) = ancestor {
                if let Some(previous) = c.PreviousSibling(&current) {
                    self.last = Some(previous);
                    break;
                }
                ancestor = c.Parent(&current);
            }
        }
        if self
            .ref_node
            .is_some_and(|n| n == node || text_offset_mapping::IsDescendantOf(c, &n, &node))
        {
            self.ref_node = text_offset_mapping::NextSkippingChildren(c, &node, None);
        }
    }
}
use interaction_editing_core::core::editing::editing_utilities::ComputePositionForNodeRemoval;
/// Source :2287-2380, including the UTF-16 surrogate and 1024-unit guards.
fn MergeTextNodesAroundPosition(
    c: &StructuralCommand,
    p: &mut Position<u64>,
    other: &mut Position<u64>,
) -> EditResult {
    let offset = p.IsOffsetInAnchor();
    let other_offset = other.IsOffsetInAnchor();
    let text = p
        .ComputeContainerNode(c)
        .filter(|n| offset && c.IsText(n))
        .or_else(|| p.ComputeNodeBeforePosition(c).filter(|n| c.IsText(n)))
        .or_else(|| p.ComputeNodeAfterPosition(c).filter(|n| c.IsText(n)));
    let Some(text) = text else {
        return Ok(());
    };
    let data = c.GetDocument().TextNodeData(text).ok_or(EditingAborted)?;
    let incomplete = data.first().is_some_and(|u| (0xDC00..=0xDFFF).contains(u))
        || data.last().is_some_and(|u| (0xD800..=0xDBFF).contains(u));
    if !incomplete && data.len() > 1024 {
        return Ok(());
    }
    if let Some(previous) = c.PreviousSibling(&text).filter(|n| c.IsText(n)) {
        let data = c
            .GetDocument()
            .TextNodeData(previous)
            .ok_or(EditingAborted)?;
        if incomplete || data.len() <= 1024 {
            c.InsertText(text, 0, &data)?;
            *p = if offset {
                Position::new(
                    p.ComputeContainerNode(c).unwrap(),
                    data.len() + p.ComputeOffsetInContainerNode(c),
                )
            } else {
                ComputePositionForNodeRemoval(c, p, previous)
            };
            if other_offset {
                if other.ComputeContainerNode(c) == Some(text) {
                    *other =
                        Position::new(text, data.len() + other.ComputeOffsetInContainerNode(c));
                } else if other.ComputeContainerNode(c) == Some(previous) {
                    *other = Position::new(text, other.ComputeOffsetInContainerNode(c));
                }
            } else {
                *other = ComputePositionForNodeRemoval(c, other, previous);
            }
            c.Remove(previous)?;
        }
    }
    if let Some(next) = c.NextSibling(&text).filter(|n| c.IsText(n)) {
        let data = c.GetDocument().TextNodeData(next).ok_or(EditingAborted)?;
        if !incomplete && data.len() > 1024 {
            return Ok(());
        }
        let length = c.CharacterDataLength(&text).unwrap_or(0);
        c.InsertText(text, length, &data)?;
        if !offset {
            *p = ComputePositionForNodeRemoval(c, p, next);
        }
        if other_offset && other.ComputeContainerNode(c) == Some(next) {
            *other = Position::new(text, length + other.ComputeOffsetInContainerNode(c));
        } else {
            *other = ComputePositionForNodeRemoval(c, other, next);
        }
        c.Remove(next)?;
    }
    Ok(())
}
