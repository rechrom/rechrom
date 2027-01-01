//! Native visible-position leaves for SelectionController. A query borrows
//! the current DOM and resident Layout result only until it returns.
use super::*;
use text_break::word_break_iterator::SentenceBreakIterator;
use text_break::word_break_iterator::{kTextBreakDone, WordBreakIterator};
use crate::core::editing::{
    position_units_word,
    selection_adjuster::WordSide,
    visible_selection, visible_units_commands,
};

// InlineContentsContext
impl EditingPositionContext<'_> {
    pub fn InlineContentsRange(
        &self,
        c: &EditingInlineContentsBlockIdentity,
    ) -> Option<(Position<u64>, Position<u64>)> {
        let (a, b) = c.GetRange()?;
        let source = |p| {
            SourcePosition(EditingPositionWithAffinity {
                position: p,
                affinity: EditingTextAffinity::Downstream,
            })
            .position
        };
        Some((source(a), source(b)))
    }
    pub fn FirstPositionAfterBlockFlow(&self, c: &EditingInlineContentsBlockIdentity) -> Position<u64> {
        SourcePosition(EditingPositionWithAffinity {
            position: c.FirstPositionAfterBlockFlow(),
            affinity: EditingTextAffinity::Downstream,
        })
        .position
    }
    pub fn LastPositionBeforeBlockFlow(&self, c: &EditingInlineContentsBlockIdentity) -> Position<u64> {
        SourcePosition(EditingPositionWithAffinity {
            position: c.LastPositionBeforeBlockFlow(),
            affinity: EditingTextAffinity::Downstream,
        })
        .position
    }
}
// WordBreakContext
impl EditingPositionContext<'_> {
    pub fn FollowingWordBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        WordBreakIterator(text, self.ui_locale?, |iterator| {
            Some(iterator.Following(i32::try_from(offset).ok()?))
        })
        .flatten()
        .filter(|boundary| *boundary != kTextBreakDone)
        .map(|boundary| boundary as usize)
    }
    pub fn PrecedingWordBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        WordBreakIterator(text, self.ui_locale?, |iterator| {
            Some(iterator.Preceding(i32::try_from(offset).ok()?))
        })
        .flatten()
        .filter(|boundary| *boundary != kTextBreakDone)
        .map(|boundary| boundary as usize)
    }
}
// SentenceBreakContext
impl EditingPositionContext<'_> {
    pub fn FollowingSentenceBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        SentenceBreakIterator(text, &self.ui_locale?.locale, |iterator| {
            Some(iterator.Following(i32::try_from(offset).ok()?))
        })
        .flatten()
        .filter(|boundary| *boundary != kTextBreakDone)
        .map(|boundary| boundary as usize)
    }
    pub fn PrecedingSentenceBoundary(&self, text: &[u16], offset: usize) -> Option<usize> {
        SentenceBreakIterator(text, &self.ui_locale?.locale, |iterator| {
            Some(iterator.Preceding(i32::try_from(offset).ok()?))
        })
        .flatten()
        .filter(|boundary| *boundary != kTextBreakDone)
        .map(|boundary| boundary as usize)
    }
}
// GranularityContext
impl EditingPositionContext<'_> {
    pub fn StartOfSentence(&self, p: &Position<u64>) -> Position<u64> {
        crate::core::editing::position_units_sentence::StartOfSentencePosition(
            self, p,
        )
    }
    pub fn EndOfSentence(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64> {
        crate::core::editing::position_units_sentence::EndOfVisibleSentence(self,p,crate::core::editing::position_units_sentence::SentenceTrailingSpaceBehavior::IncludeSpace)
    }
    pub fn EndOfLine(&self, p: &PositionWithAffinity<u64>) -> PositionWithAffinity<u64> {
        crate::core::editing::visible_units_line::EndOfLine(self, p)
    }
    pub fn StartOfParagraph(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64> {
        visible_units_commands::StartOfParagraph(self, p)
    }
    pub fn EndOfParagraph(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64> {
        visible_units_commands::EndOfParagraph(self, p)
    }
    pub fn StartOfDocument(&self, p: &Position<u64>) -> Position<u64> {
        visible_navigation::StartOfDocument(self, p)
    }
    pub fn EndOfDocument(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64> {
        VisiblePosition::Create(
            self,
            PositionWithAffinity {
                position: visible_navigation::EndOfDocument(self, p.DeepEquivalent()),
                affinity: TextAffinity::Downstream,
            },
        )
    }
    pub fn PreviousPosition(&self, p: &VisiblePosition<u64>) -> VisiblePosition<u64> {
        visible_navigation::PreviousPositionOf(self, p.DeepEquivalent(), Rule::CanCross)
    }
}
// FlatSelectionBoundaryContext
impl EditingPositionContext<'_> {
    pub fn SelectionEditingBoundarySlottedContentEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::SelectionEditingBoundarySlottedContentEnabled()
    }
    pub fn AssignedSlotWithoutRecalc(&self, n: &u64) -> Option<u64> {
        self.document
            .AssignedSlotWithoutRecalc(self.Index(n)?)
            .map(|i| self.document.Node(i).Id())
    }
    pub fn OwnerShadowHost(&self, n: &u64) -> Option<u64> {
        self.document
            .OwnerShadowHost(self.Index(n)?)
            .map(|i| self.document.Node(i).Id())
    }
    pub fn IsSlot(&self, n: &u64) -> bool {
        self.Index(n)
            .is_some_and(|i| self.document.Node(i).IsHTMLElement("slot"))
    }
    pub fn HasAssignedNodesNoRecalc(&self, n: &u64) -> bool {
        self.Index(n)
            .is_some_and(|i| self.document.HasAssignedNodesNoRecalc(i))
    }
}
// SelectionStyleContext
impl EditingPositionContext<'_> {
    pub fn IsTextControlForUserSelect(&self, n: &u64) -> bool {
        EditingPositionContext::IsTextControl(self, n)
    }
    pub fn LayoutUsedValueOfUserSelect(&self, n: &u64) -> Option<style_values::EUserSelect> {
        self.Layout(n)?;
        let mut index = self.Index(n)?;
        loop {
            if let Some(style) = self
                .document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
            {
                return Some(style.UsedUserSelect());
            }
            index = self.document.FlatTreeParent(index)?;
        }
    }
}
// WordGranularityContext
impl EditingPositionContext<'_> {
    pub fn CompareWordPositions(&self, a: &Position<u64>, b: &Position<u64>) -> Option<Ordering> {
        EditingPositionContext::ComparePositions(self, a, b)
    }
    pub fn StartOfWord(&self, p: &Position<u64>, s: WordSide) -> Position<u64> {
        position_units_word::StartOfWordPosition(self, p, s)
    }
    pub fn EndOfWord(&self, p: &Position<u64>, s: WordSide) -> Position<u64> {
        position_units_word::EndOfWordPosition(self, p, s)
    }
    pub fn MiddleOfWord(&self, a: &Position<u64>, b: &Position<u64>) -> Position<u64> {
        position_units_word::MiddleOfWordPosition(self, a, b)
    }
    pub fn IsStartOfLine(&self, p: &VisiblePosition<u64>) -> bool {
        visible_units_commands::IsStartOfLine(self, p)
    }
    pub fn IsEndOfLine(&self, p: &VisiblePosition<u64>) -> bool {
        visible_units_commands::IsEndOfLine(self, p)
    }
    pub fn IsEndOfParagraph(&self, p: &VisiblePosition<u64>) -> bool {
        visible_units_commands::IsEndOfParagraph(self, p)
    }
    pub fn IsEndOfEditableOrNonEditableContent(&self, p: &VisiblePosition<u64>) -> bool {
        visible_navigation::IsEndOfEditableOrNonEditableContent(self, p.DeepEquivalent())
    }
    pub fn NextPosition(&self, p: &VisiblePosition<u64>, cannot_cross: bool) -> VisiblePosition<u64> {
        visible_navigation::NextPositionOf(
            self,
            p.ToPositionWithAffinity(),
            if cannot_cross {
                Rule::CannotCross
            } else {
                Rule::CanCross
            },
        )
    }
    pub fn IsEmptyTableCell(&self, n: Option<&u64>) -> bool {
        let mut current = n.copied();
        while let Some(node) = current {
            if let Some(layout) = self.Layout(&node) {
                return layout.EditingIsEmptyTableCell();
            }
            // The source first finds a rendered DOM ancestor, independently
            // of the flat strategy used for the selection endpoints.
            current = self.Dom().Parent(&node);
        }
        false
    }
    pub fn EnclosingTableCell(&self, p: &Position<u64>) -> Option<u64> {
        let mut node = p.ComputeContainerNode(self);
        while let Some(n) = node {
            if self
                .Layout(&n)
                .is_some_and(|n| n.EditingParagraphLayoutFacts().table_cell)
            {
                return Some(n);
            }
            node = PositionTree::Parent(self, &n);
        }
        None
    }
    pub fn TableElementJustBefore(&self, p: &VisiblePosition<u64>) -> Option<u64> {
        let upstream = visible_units::MostBackwardCaretPosition(
            self,
            p.DeepEquivalent(),
            Rule::CannotCross,
            SnapToClient::Editing,
        );
        let n = *upstream.AnchorNode()?;
        (PositionDOM::IsDisplayInsideTable(self, &n) && upstream.AtLastEditingPositionForNode(self))
            .then_some(n)
    }
    pub fn IsEnclosingBlock(&self, n: &u64) -> bool {
        self.Layout(n)
            .is_some_and(|n| n.EditingParagraphLayoutFacts().is_enclosing_block)
    }
}
pub fn FlatSelection(
    ctx: &EditingPositionContext<'_>,
    s: DOMSelection,
) -> (Position<u64>, Position<u64>, TextAffinity) {
    let a = SourcePosition(EditingPositionWithAffinity {
        position: s.anchor,
        affinity: s.affinity,
    });
    let f = SourcePosition(EditingPositionWithAffinity {
        position: s.focus,
        affinity: s.affinity,
    });
    (
        position_conversion::ToPositionInFlatTree(&ctx.Dom(), &ctx.Flat(), &a.position),
        position_conversion::ToPositionInFlatTree(&ctx.Dom(), &ctx.Flat(), &f.position),
        a.affinity,
    )
}
pub fn DomSelection(
    ctx: &EditingPositionContext<'_>,
    s: visible_selection::VisibleSelection<u64>,
) -> Option<DOMSelection> {
    NativeDOMSelection(
        &position_conversion::ToPositionInDOMTree(&ctx.Dom(), &ctx.Flat(), &s.anchor),
        &position_conversion::ToPositionInDOMTree(&ctx.Dom(), &ctx.Flat(), &s.focus),
        s.affinity,
    )
}

impl EditingPositionContext<'_> {
    /// Resolve the source endpoints together before crossing back into DOM order.
    pub fn VisibleFlatSelection(&self, selection: DOMSelection) -> Option<DOMSelection> {
        let (anchor, focus, affinity) = FlatSelection(self, selection);
        DomSelection(self, visible_selection::CreateVisibleCharacterSelectionInFlatTree(
            &self.Flat(), &anchor, &focus, affinity,
        ))
    }
    pub fn IsValidDOMPosition(&self, position: EditingPositionWithAffinity) -> bool {
        SourcePosition(position).position.IsValidFor(&self.Dom(), self.document.RootHandle().Identity())
    }
}
