//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! plain_text_range.cc:59-205 and commands/apply_style_command.cc:242-353.
use super::*;
use crate::core::editing::iterators::text_iterator::TextIterator;

pub(super) struct TextRunPositions {
    start: Position<u64>,
    pub(super) end: Position<u64>,
}

impl TextRunPositions {
    pub(super) fn Current(ctx: &EditingPositionContext<'_>, iterator: &TextIterator<'_>) -> Self {
        Self {
            start: iterator
                .StartPositionInCurrentContainer()
                .ToOffsetInAnchor(ctx),
            end: iterator
                .EndPositionInCurrentContainer()
                .ToOffsetInAnchor(ctx),
        }
    }

    // A single break, tab or atomic inline can end at the next run's start.
    // Report whether we already advanced to it so a second endpoint can use it.
    pub(super) fn ResolveEnd(
        &mut self,
        ctx: &EditingPositionContext<'_>,
        iterator: &mut TextIterator<'_>,
        rule: Rule,
    ) -> bool {
        if iterator.length() != 1
            || !(matches!(iterator.CharacterAt(0), 10 | 9)
                || iterator.IsInsideAtomicInlineElement())
        {
            return false;
        }
        iterator.Advance();
        if iterator.AtEnd() {
            let visible = VisiblePosition::Create(
                ctx,
                PositionWithAffinity {
                    position: self.start.clone(),
                    affinity: TextAffinity::Downstream,
                },
            );
            let next =
                visible_navigation::NextPositionOf(ctx, &visible.ToPositionWithAffinity(), rule);
            if !next.IsNull() {
                self.end = next.IntoDeepEquivalent();
            }
        } else {
            self.end = iterator.StartPositionInCurrentContainer();
        }
        true
    }

    pub(super) fn PositionAt(
        &self,
        ctx: &EditingPositionContext<'_>,
        offset: usize,
    ) -> Position<u64> {
        if let Some(node) = self
            .start
            .ComputeContainerNode(ctx)
            .filter(|node| ctx.IsText(node))
        {
            Position::new(node, self.start.ComputeOffsetInContainerNode(ctx) + offset)
        } else if offset == 0 {
            self.start.clone()
        } else {
            self.end.clone()
        }
    }
}
