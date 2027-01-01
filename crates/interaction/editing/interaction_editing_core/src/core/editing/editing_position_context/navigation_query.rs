//! Adapter for resident DOM and flat-tree navigation. Both remain on the
//! same document sequence for the duration of a movement.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// selection_modifier.cc:54-1165, selection_modifier_line.cc:240-682.
use super::*;
use crate::core::editing::{
    editing_strategy, inline_box_position, position_units_paragraph, position_units_sentence,
    selection_modifier::{
        IEditingBoundaryQuery, ILineNavigationQuery, ISelectionMovementQuery,
        ISentenceNavigationQuery, ITextNavigationQuery, IWordNavigationQuery,
    },
    text_segments::{self, TextSegmentFinder},
};

impl IEditingBoundaryQuery for EditingPositionContext<'_> {
    fn AdjustForEditingBoundary(
        &self,
        candidate: PositionWithAffinity<u64>,
        start: &Position<u64>,
        forward: bool,
    ) -> PositionWithAffinity<u64> {
        if forward {
            editing_boundaries::AdjustForwardPositionToAvoidCrossingEditingBoundaries(
                self, candidate, start,
            )
        } else {
            editing_boundaries::AdjustBackwardPositionToAvoidCrossingEditingBoundaries(
                self, candidate, start,
            )
        }
    }
}

impl ITextNavigationQuery for EditingPositionContext<'_> {
    fn FindBoundary(
        &self,
        position: &Position<u64>,
        finder: &mut dyn TextSegmentFinder,
        backward: bool,
    ) -> Position<u64> {
        text_segments::FindBoundary(self, position, finder, backward)
    }
}

impl IWordNavigationQuery for EditingPositionContext<'_> {
    fn PrecedingWordBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        self.PrecedingWordBoundary(text, offset)
    }
    fn FollowingWordBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        self.FollowingWordBoundary(text, offset)
    }
}

impl ISentenceNavigationQuery for EditingPositionContext<'_> {
    fn StartOfSentence(&self, position: &Position<u64>) -> Position<u64> {
        position_units_sentence::StartOfSentencePosition(self, position)
    }
    fn EndOfSentence(&self, position: &Position<u64>) -> PositionWithAffinity<u64> {
        position_units_sentence::EndOfSentence(
            self,
            position,
            position_units_sentence::SentenceTrailingSpaceBehavior::IncludeSpace,
        )
    }
    fn PrecedingSentenceBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        self.PrecedingSentenceBoundary(text, offset)
    }
    fn FollowingSentenceBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        self.FollowingSentenceBoundary(text, offset)
    }
}

impl ILineNavigationQuery for EditingPositionContext<'_> {
    fn IsVisuallyEquivalentCandidate(&self, position: &Position<u64>) -> bool {
        visible_units::IsVisuallyEquivalentCandidate(self, position)
    }
    fn AdjustInlinePosition(
        &self,
        position: PositionWithAffinity<u64>,
    ) -> PositionWithAffinity<u64> {
        inline_box_position::ComputeInlineAdjustedPosition(self, position, Rule::CanCross)
    }
    fn HasInlineFormattingContext(&self, position: &Position<u64>) -> bool {
        self.InlineFormattingContextForPosition(position).is_some()
    }
    fn RootEditableElementInDOM(&self, node: &u64) -> Option<u64> {
        self.Dom().RootEditableElement(node)
    }
    fn HasLayoutObject(&self, node: &u64) -> bool {
        self.HasLayoutObject(node)
    }
    fn IsEditable(&self, node: &u64) -> bool {
        self.IsEditable(node)
    }
    fn InSameLine(&self, a: &PositionWithAffinity<u64>, b: &PositionWithAffinity<u64>) -> bool {
        self.InSameLine(a, b)
    }
    fn HighestEditableRoot(&self, p: &Position<u64>) -> Option<u64> {
        self.HighestEditableRoot(p)
    }
    fn IsBR(&self, node: &u64) -> bool {
        self.IsBR(node)
    }
    fn CaretMaxOffset(&self, node: &u64) -> usize {
        self.CaretMaxOffset(node)
    }
    fn CaretMinOffset(&self, node: &u64) -> usize {
        self.CaretMinOffset(node)
    }
    fn MostForwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.MostForwardCaretPosition(p)
    }
    fn MostBackwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.MostBackwardCaretPosition(p)
    }
    fn IsLayoutBlock(&self, n: &u64) -> bool {
        self.IsLayoutBlock(n)
    }
    fn DOMContains(&self, a: &u64, n: &u64) -> bool {
        self.DOMContains(a, n)
    }
    fn IsEditablePosition(&self, p: &Position<u64>) -> bool {
        self.IsEditablePosition(p)
    }
    fn DocumentElement(&self, node: &u64) -> Option<u64> {
        self.DocumentElement(node)
    }
    fn IsLayoutBlockFlowNode(&self, node: &u64) -> bool {
        self.Layout(node)
            .is_some_and(|node| node.EditingIsBlockFlow())
    }
    fn NativeLogicalStartOfLine(
        &self,
        position: &PositionWithAffinity<u64>,
    ) -> PositionWithAffinity<u64> {
        self.NativeCaretPosition(position)
            .and_then(|native| {
                self.Layout(&native.position.node_id?)?
                    .LogicalStartOfLine(&native, Default::default())
            })
            .map(|native| self.SourceCaretPosition(native))
            .unwrap_or_default()
    }
    fn NativeLogicalEndOfLine(
        &self,
        position: &PositionWithAffinity<u64>,
    ) -> PositionWithAffinity<u64> {
        self.NativeCaretPosition(position)
            .and_then(|native| {
                self.Layout(&native.position.node_id?)?
                    .LogicalEndOfLine(&native, Default::default())
            })
            .map(|native| self.SourceCaretPosition(native))
            .unwrap_or_default()
    }
    fn NativePositionOnLine(
        &self,
        position: &PositionWithAffinity<u64>,
        coordinate: LayoutUnit,
        adjacent: Option<bool>,
        only_editable: bool,
    ) -> LinePositionResult {
        use layout::values::EditingLinePositionResult as NativeResult;
        // AbstractLineBox::CreateFor normalizes in flat strategy, then resolves
        // the original DOM position on the resident LayoutObject.
        let adjusted = crate::core::editing::inline_box_position::ComputeInlineAdjustedPosition(
            self,
            position.clone(),
            Rule::CanCross,
        );
        let Some(native) = self.NativeCaretPosition(&adjusted) else {
            return LinePositionResult::NoLine;
        };
        let Some(node) = native.position.node_id.and_then(|node| self.Layout(&node)) else {
            return LinePositionResult::NoLine;
        };
        let result = if let Some(next) = adjacent {
            node.EditingPositionOnAdjacentLine(
                &native,
                Default::default(),
                coordinate,
                next,
                only_editable,
            )
        } else {
            node.EditingPositionOnLine(&native, Default::default(), coordinate, only_editable)
        };
        match result {
            NativeResult::NoLine => LinePositionResult::NoLine,
            NativeResult::Line(position) => {
                LinePositionResult::Line(position.map(|p| self.SourceCaretPosition(p)))
            }
        }
    }
    fn AtomicInlineFormattingContextNode(&self, position: &Position<u64>) -> Option<u64> {
        let native = NativePosition(&self.DomPosition(position), TextAffinity::Downstream)?;
        self.Layout(&native.position.node_id?)?
            .EditingAtomicInlineFormattingContextNode(&native.position)
    }
}

impl ISelectionMovementQuery for EditingPositionContext<'_> {
    fn RootUserSelectAllForNode(&self, node: &u64) -> Option<u64> {
        editing_strategy::RootUserSelectAllForNode(self, node)
    }
    fn ParagraphBoundary(&self, position: &Position<u64>, end: bool, rule: Rule) -> Position<u64> {
        if end {
            position_units_paragraph::EndOfParagraph(self, position, rule)
        } else {
            position_units_paragraph::StartOfParagraph(self, position, rule)
        }
    }
    fn AdjacentCharacter(
        &self,
        position: &PositionWithAffinity<u64>,
        forward: bool,
    ) -> VisiblePosition<u64> {
        if forward {
            visible_navigation::NextPositionOf(self, position, Rule::CanSkipOver)
        } else {
            visible_navigation::PreviousPositionOf(self, &position.position, Rule::CanSkipOver)
        }
    }
    fn ContentBoundary(
        &self,
        position: &Position<u64>,
        editable: bool,
        end: bool,
    ) -> Position<u64> {
        match (editable, end) {
            (true, true) => visible_navigation::EndOfEditableContent(self, position),
            (true, false) => visible_navigation::StartOfEditableContent(self, position),
            (false, true) => visible_navigation::EndOfDocument(self, position),
            (false, false) => visible_navigation::StartOfDocument(self, position),
        }
    }
    fn ComparePositions(&self, a: &Position<u64>, b: &Position<u64>) -> Option<Ordering> {
        self.ComparePositions(a, b)
    }
    fn EnclosingBlock(&self, position: &Position<u64>, rule: Rule) -> Option<u64> {
        self.EnclosingBlock(position, rule)
    }
    fn BoundaryCaretPosition(
        &self,
        p: &Position<u64>,
        rule: Rule,
        backward: bool,
    ) -> Position<u64> {
        self.BoundaryCaretPosition(p, rule, backward)
    }
    fn FlatSelectionPositions(&self, selection: DOMSelection) -> VisibleSelection<u64> {
        self.FlatSelectionPositions(selection)
    }
    fn PageMovementFacts(&self, node: u64) -> Option<(bool, i32, i32)> {
        self.PageMovementFacts(node)
    }
    fn BidiVisualOrderCaretMovementEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::BidiVisualOrderCaretMovementEnabled()
    }
    fn SelectionFocusAffinityEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::SelectionFocusAffinityEnabled()
    }
    fn ModifyParagraphCrossEditingBoundaryEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::ModifyParagraphCrossEditingoundaryEnabled()
    }
    fn Behavior(&self) -> EditingBehaviorType {
        self.Behavior()
    }
    fn WithPreparedMovement(&self, run: &mut dyn FnMut() -> bool) -> bool {
        // selection_modifier.cc: Modify and ModifyWithPageGranularity.
        // Layout was prepared before the read. Guard the full movement,
        // including every line traversed by a page step.
        self.AssertLayoutPrepared();
        let _scope = self.document.Lifecycle().DisallowTransition();
        run()
    }
    fn IsSpatialNavigationEnabled(&self) -> bool {
        // Rechrom's Settings do not enable spatial navigation.
        false
    }
    fn CreateVisibleSelectionInFlatTree(
        &self,
        selection: &VisibleSelection<u64>,
    ) -> VisibleSelection<u64> {
        visible_selection::CreateVisibleCharacterSelectionInFlatTree(
            &self.Flat(),
            &selection.anchor,
            &selection.focus,
            selection.affinity,
        )
    }
    fn CreateVisibleSelectionInDOMTree(
        &self,
        selection: &VisibleSelection<u64>,
    ) -> VisibleSelection<u64> {
        let anchor =
            position_conversion::ToPositionInDOMTree(&self.Dom(), &self.Flat(), &selection.anchor);
        let focus =
            position_conversion::ToPositionInDOMTree(&self.Dom(), &self.Flat(), &selection.focus);
        visible_selection::CreateVisibleSelection(&self.Dom(), &anchor, &focus, selection.affinity)
    }
    fn LayoutTextDirection(&self, node: &u64) -> Option<TextDirection> {
        self.Layout(node)?;
        let mut index = self.Index(node)?;
        loop {
            if let Some(style) = self
                .document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
            {
                return Some(style.Direction());
            }
            index = self.document.FlatTreeParent(index)?;
        }
    }
    fn NativeCaretDirections(
        &self,
        adjusted: &PositionWithAffinity<u64>,
    ) -> Option<(TextDirection, TextDirection)> {
        let native = self.NativeCaretPosition(adjusted)?;
        let directions = self
            .Layout(&native.position.node_id?)?
            .EditingCaretDirections(&native, Default::default())?;
        Some((
            directions.resolved_direction,
            directions.line_base_direction,
        ))
    }
    fn NativeMoveCaretVisually(
        &self,
        position: &PositionWithAffinity<u64>,
        level: Option<u8>,
        entered: bool,
        right: bool,
    ) -> VisualCaretMoveResult<u64> {
        use layout::values::VisualCaretMoveDirection;
        let native = self.NativeCaretPosition(position).and_then(|native| {
            Some(self.Layout(&native.position.node_id?)?.MoveCaretVisually(
                &native,
                level,
                entered,
                if right {
                    VisualCaretMoveDirection::Right
                } else {
                    VisualCaretMoveDirection::Left
                },
            ))
        });
        native.map_or_else(
            || VisualCaretMoveResult {
                position: Default::default(),
                bidi_level: None,
                entered_bidi_run: false,
            },
            |result| VisualCaretMoveResult {
                position: self.SourceCaretPosition(result.position),
                bidi_level: result.bidi_level,
                entered_bidi_run: result.entered_bidi_run,
            },
        )
    }
    fn CaretLineDirectionCoordinateIgnoringTransforms(
        &self,
        position: &PositionWithAffinity<u64>,
    ) -> Option<LayoutUnit> {
        let native = self.NativeCaretPosition(position)?;
        let node = self.Layout(&native.position.node_id?)?;
        node.EditingCaretLineDirectionCoordinateIgnoringTransforms(
            &native,
            Default::default(),
            node.CaretBarWidth(),
        )
    }
    fn AbsoluteCaretBounds(&self, position: &PositionWithAffinity<u64>) -> gfx::Rect {
        let dom = self.Dom();
        EditingPositionContext::AbsoluteCaretBoundsOf(
            &dom,
            &PositionWithAffinity {
                position: self.DomPosition(&position.position),
                affinity: position.affinity,
            },
        )
    }
}
