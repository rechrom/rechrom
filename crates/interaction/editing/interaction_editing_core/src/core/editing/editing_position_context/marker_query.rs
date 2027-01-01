//! Geometry shared by DocumentMarkerController and TextSuggestionController.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// selection_controller.cc:1360-1370, annotation_agent_impl.cc:199-215,
// text_suggestion_controller.cc:78-103,215-254,565-599.
use super::{EditingPositionContext, Position, PositionDOM, PositionTree};
use crate::core::editing::{
    position_conversion, position_units_word, selection_adjuster::WordSide,
    spellcheck::spell_checker, text_offset_mapping,
    text_suggestion_controller::ComputeRangeSurroundingCaret,
};
use interaction_query::markers::{IMarkerGeometryQuery, MarkerProbe, MarkerTextRange};
use layout::values::EditingPositionWithAffinity as Caret;

impl IMarkerGeometryQuery for EditingPositionContext<'_> {
    fn VisitMarkerText(
        &self,
        caret: Caret,
        probe: MarkerProbe,
        visit: &mut dyn FnMut(MarkerTextRange) -> bool,
    ) {
        let flat = self.Flat();
        let dom = self.Dom();
        let mut emit = |node, start, end| {
            visit(MarkerTextRange {
                document: flat.DocumentIdentity(&node),
                node,
                start,
                end,
                text_length: if start == end {
                    flat.CharacterDataLength(&node)
                } else {
                    None
                },
            })
        };
        let mut position = dom.SourceCaretPosition(caret).position;
        match probe {
            MarkerProbe::Suggestion => {
                let caret = flat.SourceCaretPosition(caret);
                VisitSuggestionText(&flat, &caret.position, &mut emit);
                return;
            }
            MarkerProbe::Spelling {
                focused,
                page_default,
            } => {
                if position.IsNull() {
                    return;
                }
                position = position.ParentAnchoredEquivalent(&dom);
                if !spell_checker::IsSpellCheckingEnabledAt(&dom, focused, &position, page_default)
                {
                    return;
                }
            }
            MarkerProbe::Word => {}
        }
        let position = position_conversion::ToPositionInFlatTree(&dom, &flat, &position);
        VisitWordText(&flat, &position, emit);
    }
}

fn VisitSuggestionText(
    context: &EditingPositionContext<'_>,
    caret: &Position<u64>,
    visit: &mut dyn FnMut(u64, usize, usize) -> bool,
) {
    let range = ComputeRangeSurroundingCaret(context, caret);
    let start = range.StartPosition();
    let end = range.EndPosition();
    let start_node = start.ComputeContainerNode(context);
    let end_node = end.ComputeContainerNode(context);
    for node in range.Nodes(context).filter(|n| context.IsText(n)) {
        let a = if Some(&node) == start_node.as_ref() {
            start.ComputeOffsetInContainerNode(context)
        } else {
            0
        };
        let b = if Some(&node) == end_node.as_ref() {
            end.ComputeOffsetInContainerNode(context)
        } else {
            context.CharacterDataLength(&node).unwrap_or(0)
        };
        if !visit(node, a, b) {
            break;
        }
    }
}

/// Source controller.cc:177-187,628-664,759-819. Word boundaries and flat
/// range traversal come from existing Editing owners, never DOM text concat.
pub(crate) fn VisitWordText(
    ctx: &EditingPositionContext<'_>,
    position: &Position<u64>,
    mut visit: impl FnMut(u64, usize, usize) -> bool,
) {
    if position.IsNull() {
        return;
    }
    let mut start =
        position_units_word::StartOfWordPosition(ctx, position, WordSide::PreviousWordIfOnBoundary);
    let mut end =
        position_units_word::EndOfWordPosition(ctx, position, WordSide::NextWordIfOnBoundary);
    if start.IsNull() {
        start = position.clone()
    }
    if end.IsNull() {
        end = position.clone()
    }
    if ctx.VisibleContext().CompareFlatPositions(&start, &end) == Some(std::cmp::Ordering::Greater)
    {
        return;
    }
    let start_node = start.ComputeContainerNode(ctx);
    let end_node = end.ComputeContainerNode(ctx);
    let start_offset = start.ComputeOffsetInContainerNode(ctx);
    let end_offset = end.ComputeOffsetInContainerNode(ctx);
    let past = end.NodeAsRangePastLastNode(ctx);
    let mut node = text_offset_mapping::NodeAsRangeFirstNode(ctx, &start);
    while node != past {
        let Some(current) = node else { break };
        node = text_offset_mapping::NextNode(ctx, &current, None);
        if !ctx.IsText(&current) {
            continue;
        }
        let a = if Some(&current) == start_node.as_ref() {
            start_offset
        } else {
            0
        };
        let b = if Some(&current) == end_node.as_ref() {
            end_offset
        } else {
            ctx.CharacterDataLength(&current).expect("Text")
        };
        if !visit(current, a, b) {
            return;
        }
    }
}

// Chromium document_marker_controller.cc:412-486,823-876.
// TextIterator emits rendered DOM runs. Intersections walk all text nodes.
use crate::core::editing::iterators::{
    text_iterator::TextIterator, text_iterator_behavior::TextIteratorBehavior,
};
use interaction_query::markers::MarkerRangeTree;

impl interaction_query::markers::ICompositionMarkerQuery for EditingPositionContext<'_> {
    fn IsTextControl(&self, node: &u64) -> bool {
        self.IsTextControl(node)
    }
    fn ImeSpanRange(
        &self,
        root: &u64,
        start: usize,
        end: usize,
    ) -> Option<(Position<u64>, Position<u64>)> {
        self.ImeSpanRange(root, start, end)
    }
    fn SpellCheckingEnabledAt(&self, position: &Position<u64>) -> bool {
        self.SpellCheckingEnabledAt(position)
    }
    fn DocumentIdentity(&self, node: &u64) -> u128 {
        PositionDOM::DocumentIdentity(self, node)
    }

    fn VisitRenderedMarkerText(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        visit: &mut dyn FnMut(u64, usize, usize),
    ) {
        assert!(
            !self.IsFlatTreeStrategy(),
            "DocumentMarkerController adds markers through source DOM TextIterator"
        );
        let mut it = TextIterator::new(self, start, end, TextIteratorBehavior::default());
        while !it.AtEnd() {
            let a = it.StartOffsetInCurrentContainer();
            let b = it.EndOffsetInCurrentContainer();
            let node = it.CurrentContainer();
            if a != b && self.IsText(&node) {
                assert!(b <= self.CharacterDataLength(&node).expect("Text"));
                visit(node, a, b);
            }
            it.Advance();
        }
    }

    fn VisitMarkerRange(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        tree: MarkerRangeTree,
        visit: &mut dyn FnMut(u64, usize, usize) -> bool,
    ) {
        match tree {
            MarkerRangeTree::DOM => VisitIntersectionText(self, start, end, visit),
            MarkerRangeTree::Flat => {
                let flat = self.Flat();
                let start = position_conversion::ToPositionInFlatTree(self, &flat, start);
                let end = position_conversion::ToPositionInFlatTree(self, &flat, end);
                VisitIntersectionText(&flat, &start, &end, visit);
            }
        }
    }
}

fn VisitIntersectionText(
    ctx: &EditingPositionContext<'_>,
    start: &Position<u64>,
    end: &Position<u64>,
    visit: &mut dyn FnMut(u64, usize, usize) -> bool,
) {
    let (start_node, end_node) = (
        start.ComputeContainerNode(ctx),
        end.ComputeContainerNode(ctx),
    );
    let (start_offset, end_offset) = (
        start.ComputeOffsetInContainerNode(ctx),
        end.ComputeOffsetInContainerNode(ctx),
    );
    let past = end.NodeAsRangePastLastNode(ctx);
    let mut node = text_offset_mapping::NodeAsRangeFirstNode(ctx, start);
    while node != past {
        let Some(current) = node else {
            break;
        };
        node = text_offset_mapping::NextNode(ctx, &current, None);
        if !ctx.IsText(&current) {
            continue;
        }
        let max = ctx
            .CharacterDataLength(&current)
            .expect("source Text length");
        let a = if Some(&current) == start_node.as_ref() {
            start_offset
        } else {
            0
        };
        let b = if Some(&current) == end_node.as_ref() {
            end_offset
        } else {
            max
        };
        // Preserve the exact source's second (max,0) boundary guard.
        if a == 0 && b == 0 || a == max && b == 0 {
            continue;
        }
        if !visit(current, a, b) {
            break;
        }
    }
}
