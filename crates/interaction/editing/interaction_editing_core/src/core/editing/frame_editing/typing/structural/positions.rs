//! Structural commands read original DOM positions against the current layout.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! visible_units_paragraph.cc:161-183, editing_commands_utilities.cc:866-879,
//! composite_edit_command.cc:486-495,666-708,868-943,1102-1118.
use super::StructuralCommand;
use crate::core::editing::{
    commands::structural_editing_context::StructuralNodeFacts,
    editing_position_context::{EditingPositionContext, NativeDOMSelection},
    position::{Position, PositionWithAffinity, TextAffinity},
    position_units_paragraph, visible_navigation,
    visible_position::VisiblePosition,
    visible_selection,
    visible_units::{self, EditingBoundaryCrossingRule as Rule, SnapToClient},
    visible_units_commands,
};
use layout::values::DOMSelection;

fn Visible(
    ctx: &EditingPositionContext<'_>,
    p: &Position<u64>,
    affinity: TextAffinity,
) -> VisiblePosition<u64> {
    VisiblePosition::Create(
        ctx,
        PositionWithAffinity {
            position: p.clone(),
            affinity,
        },
    )
}

fn StartOfParagraph(ctx: &EditingPositionContext<'_>, p: &Position<u64>) -> Position<u64> {
    position_units_paragraph::StartOfParagraph(ctx, p, Rule::CannotCross)
}
fn EndOfParagraph(ctx: &EditingPositionContext<'_>, p: &Position<u64>) -> Position<u64> {
    position_units_paragraph::EndOfParagraph(ctx, p, Rule::CannotCross)
}
fn StartOfBlock(ctx: &EditingPositionContext<'_>, p: &Position<u64>) -> Position<u64> {
    ctx.EnclosingBlock(p, Rule::CannotCross)
        .map(Position::FirstPositionInNode)
        .unwrap_or_default()
}
fn EndOfBlock(ctx: &EditingPositionContext<'_>, p: &Position<u64>) -> Position<u64> {
    ctx.EnclosingBlock(p, Rule::CannotCross)
        .map(|block| Position::LastPositionInNode(ctx, &block))
        .unwrap_or_default()
}

impl StructuralCommand<'_> {
    fn ReadPosition<T: Default>(
        &self,
        p: &Position<u64>,
        read: impl FnOnce(&EditingPositionContext<'_>, &Position<u64>) -> T,
    ) -> T {
        if p.IsNull() {
            return T::default();
        }
        self.dom
            .WithPositions(|ctx| read(ctx, p))
            .unwrap_or_default()
    }

    pub fn VisibleDeepEquivalent(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| {
            Visible(ctx, p, TextAffinity::Downstream).IntoDeepEquivalent()
        })
    }
    pub fn UpstreamDeepEquivalent(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| {
            Visible(ctx, p, TextAffinity::Upstream).IntoDeepEquivalent()
        })
    }

    pub fn MostBackwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| {
            visible_units::MostBackwardCaretPosition(
                ctx,
                p,
                Rule::CannotCross,
                SnapToClient::Editing,
            )
        })
    }
    pub fn MostForwardCaretPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| {
            visible_units::MostForwardCaretPosition(
                ctx,
                p,
                Rule::CannotCross,
                SnapToClient::Editing,
            )
        })
    }

    pub fn PreviousCandidate(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, visible_units::PreviousCandidate)
    }

    fn Previous(&self, p: &Position<u64>, rule: Rule) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| {
            let visible = Visible(ctx, p, TextAffinity::Downstream);
            visible_navigation::PreviousPositionOf(ctx, visible.DeepEquivalent(), rule)
                .IntoDeepEquivalent()
        })
    }
    fn Next(&self, p: &Position<u64>, rule: Rule) -> Position<u64> {
        self.ReadPosition(p, |ctx, p| {
            let visible = Visible(ctx, p, TextAffinity::Downstream);
            visible_navigation::NextPositionOf(ctx, visible.ToPositionWithAffinity(), rule)
                .IntoDeepEquivalent()
        })
    }
    pub fn PreviousPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.Previous(p, Rule::CanCross)
    }
    pub fn NextPosition(&self, p: &Position<u64>) -> Position<u64> {
        self.Next(p, Rule::CanCross)
    }
    pub fn PreviousPositionWithinEditable(&self, p: &Position<u64>) -> Position<u64> {
        self.Previous(p, Rule::CannotCross)
    }
    pub fn NextPositionWithinEditable(&self, p: &Position<u64>) -> Position<u64> {
        self.Next(p, Rule::CannotCross)
    }

    pub fn StartOfParagraph(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, StartOfParagraph)
    }
    pub fn EndOfParagraph(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, EndOfParagraph)
    }
    pub fn StartOfBlock(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, StartOfBlock)
    }
    pub fn EndOfBlock(&self, p: &Position<u64>) -> Position<u64> {
        self.ReadPosition(p, EndOfBlock)
    }

    // Derive the boundary from the original position. Compare both deep
    // equivalents in one layout. Only IsBlockEdge accepts two null positions.
    fn MatchesEdge(
        &self,
        p: &Position<u64>,
        edge: fn(&EditingPositionContext<'_>, &Position<u64>) -> Position<u64>,
        allow_null: bool,
    ) -> bool {
        if p.IsNull() {
            return allow_null;
        }
        self.dom
            .WithPositions(|ctx| {
                let visible = Visible(ctx, p, TextAffinity::Downstream);
                if !allow_null && visible.IsNull() {
                    return false;
                }
                let boundary = edge(ctx, p);
                if boundary.IsNull() {
                    return visible.IsNull();
                }
                let other = VisiblePosition::Create(
                    ctx,
                    PositionWithAffinity {
                        position: boundary,
                        affinity: TextAffinity::Downstream,
                    },
                );
                visible.DeepEquivalent() == other.DeepEquivalent()
            })
            .unwrap_or(allow_null)
    }

    pub fn IsStartOfParagraph(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, StartOfParagraph, false)
    }
    pub fn IsEndOfParagraph(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, EndOfParagraph, false)
    }
    pub fn IsStartOfBlock(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, StartOfBlock, false)
    }
    pub fn IsEndOfBlock(&self, p: &Position<u64>) -> bool {
        self.MatchesEdge(p, EndOfBlock, false)
    }
    pub(crate) fn MatchesBlockEdge(&self, p: &Position<u64>, start: bool) -> bool {
        self.MatchesEdge(p, if start { StartOfBlock } else { EndOfBlock }, true)
    }

    pub fn IsRenderedCharacter(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, visible_units_commands::IsRenderedCharacter)
    }
    pub fn IsVisuallyEquivalentCandidate(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, visible_units::IsVisuallyEquivalentCandidate)
    }
    pub fn RendersInDifferentPosition(&self, a: &Position<u64>, b: &Position<u64>) -> bool {
        !b.IsNull()
            && self.ReadPosition(a, |ctx, a| {
                visible_units_commands::RendersInDifferentPosition(ctx, a, b)
            })
    }
    pub fn IsStartOfLine(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, |ctx, p| {
            let visible = Visible(ctx, p, TextAffinity::Downstream);
            visible_units_commands::IsStartOfLine(ctx, &visible)
        })
    }
    pub fn LineBreakExistsAtVisiblePosition(&self, p: &Position<u64>) -> bool {
        self.ReadPosition(p, |ctx, p| {
            let visible = Visible(ctx, p, TextAffinity::Downstream);
            visible_units_commands::LineBreakExistsAtPosition(ctx, visible.DeepEquivalent())
        })
    }
    pub fn NodeFacts(&self, node: u64) -> StructuralNodeFacts {
        self.dom
            .WithPositions(|ctx| ctx.StructuralNodeFacts(node))
            .unwrap_or_default()
    }
    pub fn EnclosingBlock(&self, p: &Position<u64>) -> Option<u64> {
        self.ReadPosition(p, |ctx, p| ctx.EnclosingBlock(p, Rule::CannotCross))
    }

    pub(super) fn CanonicalSelection(
        &self,
        anchor: &Position<u64>,
        focus: &Position<u64>,
    ) -> Option<DOMSelection> {
        if anchor.IsNull() || focus.IsNull() {
            return None;
        }
        self.dom.WithPositions(|ctx| {
            let base = Visible(ctx, anchor, TextAffinity::Downstream);
            let extent = Visible(ctx, focus, TextAffinity::Downstream);
            let visible = visible_selection::CreateVisibleSelection(
                ctx,
                base.DeepEquivalent(),
                extent.DeepEquivalent(),
                base.ToPositionWithAffinity().affinity,
            );
            NativeDOMSelection(&visible.anchor, &visible.focus, visible.affinity)
        })?
    }
}
