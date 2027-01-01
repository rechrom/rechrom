// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-1524.
//! SelectionController word and user-select geometry. Layout loans end
//! before selectstart, focus updates or a write to the frame selection.
use super::{EventTargetRef, FrameMouseSelection, FrameSelectionPositions, P, S};
use interaction_editing_core::core::editing::{
    editing_position_context::{EditingPositionContext, FlatSelection},
    editing_strategy,
    iterators::{
        text_iterator::{RangeLength, TextIterator},
        text_iterator_behavior::TextIteratorBehavior,
    },
    position::{Position, PositionWithAffinity, TextAffinity},
    visible_navigation,
    visible_position::VisiblePosition,
    visible_units::{self, EditingBoundaryCrossingRule as Rule, SnapToClient},
};
use layout::values::{DOMSelection, EditingPositionWithAffinity};
use std::{cmp::Ordering, rc::Rc};

fn OrderedRange(
    ctx: &EditingPositionContext<'_>,
    selection: DOMSelection,
) -> (Position<u64>, Position<u64>) {
    let (a, f, _) = FlatSelection(ctx, selection);
    if ctx.ComparePositions(&a, &f) == Some(Ordering::Greater) {
        (f, a)
    } else {
        (a, f)
    }
}

fn TextBehavior(ctx: &EditingPositionContext<'_>, start: &Position<u64>) -> TextIteratorBehavior {
    let mut behavior = TextIteratorBehavior::default();
    behavior.SetEmitsObjectReplacementCharacter(
        start.AnchorNode().is_some_and(|node| ctx.IsEditable(node)),
    );
    behavior
}

impl FrameMouseSelection<'_> {
    pub fn PositionIsValid(&self, p: &P) -> bool {
        Rc::ptr_eq(
            p.frame.DocumentOwner(),
            self.positions.frame.DocumentOwner(),
        ) && self
            .positions
            .Read(|ctx| ctx.IsValidDOMPosition(p.value))
            .unwrap_or(false)
    }

    // selection_controller.cc:372-413. Measure UTF-16 units without copying
    // the selected text, including object replacement characters in editors.
    pub fn TextDistancesToEndpoints(
        &self,
        start: &P,
        position: &P,
        end: &P,
    ) -> Option<(usize, usize)> {
        self.positions.Read(|ctx| {
            let distance = |a: &P, b: &P| {
                let selection = DOMSelection {
                    anchor: a.value.position,
                    focus: b.value.position,
                    affinity: a.value.affinity,
                };
                let (start, end) = OrderedRange(ctx, selection);
                if start.IsNull() || end.IsNull() {
                    return 0;
                }
                RangeLength(ctx, &start, &end, TextBehavior(ctx, &start))
            };
            (distance(start, position), distance(position, end))
        })
    }

    // selection_controller.cc:749-826. A leading LF disqualifies the whole
    // candidate. Otherwise it needs at least one non-whitespace character.
    pub fn HasSelectableWord(&self, s: &S) -> bool {
        let Some(selection) = s.value else {
            return false;
        };
        self.positions
            .Read(|ctx| {
                let (start, end) = OrderedRange(ctx, selection);
                if start.IsNull() || end.IsNull() {
                    return false;
                }
                let mut text = TextIterator::new(ctx, &start, &end, TextBehavior(ctx, &start));
                let mut first = true;
                while !text.AtEnd() {
                    for index in 0..text.length() {
                        let ch = text.CharacterAt(index);
                        if first && ch == 10 {
                            return false;
                        }
                        if !foundation::unicode::IsSpaceOrNewline(ch) {
                            return true;
                        }
                        first = false;
                    }
                    text.Advance();
                }
                false
            })
            .unwrap_or(false)
    }
}
impl FrameSelectionPositions<'_> {
    pub(super) fn VisiblePosition(&self, value: EditingPositionWithAffinity) -> Option<P> {
        let visible = self.Read(|ctx| {
            let p = VisiblePosition::Create(ctx, ctx.SourceCaretPosition(value));
            ctx.NativeCaretPosition(p.ToPositionWithAffinity())
        })??;
        self.Position(visible)
    }
    pub fn FirstPositionInOrBefore(&self, n: &EventTargetRef) -> Option<P> {
        let node = self.NodeId(n)?;
        let caret = self.Read(|ctx| {
            // SetCaretAtHitTestResult canonicalizes even the fallback position.
            let p = VisiblePosition::Create(
                ctx,
                PositionWithAffinity {
                    position: Position::FirstPositionInOrBeforeNode(ctx, &node),
                    affinity: TextAffinity::Downstream,
                },
            );
            ctx.NativeCaretPosition(p.ToPositionWithAffinity())
        })??;
        self.Position(caret)
    }

    pub fn RootUserSelectAllBounds(&self, n: &EventTargetRef) -> Option<(P, P)> {
        let id = self.NodeId(n)?;
        let (start, end) = self.Read(|ctx| {
            let root = editing_strategy::RootUserSelectAllForNode(ctx, &id)?;
            let start = visible_units::MostBackwardCaretPosition(
                ctx,
                &Position::BeforeNode(root),
                Rule::CanCross,
                SnapToClient::Editing,
            );
            let end = visible_units::MostForwardCaretPosition(
                ctx,
                &Position::AfterNode(root),
                Rule::CanCross,
                SnapToClient::Editing,
            );
            let native = |position| {
                ctx.NativeCaretPosition(&PositionWithAffinity {
                    position,
                    affinity: TextAffinity::Downstream,
                })
            };
            Some((native(start)?, native(end)?))
        })??;
        Some((self.Position(start)?, self.Position(end)?))
    }

    pub fn IsLastPositionInEditableRoot(&self, p: &P, s: &S) -> bool {
        let Some(selection) = s.value else {
            return false;
        };
        self.Read(|ctx| {
            let (start, _) = OrderedRange(ctx, selection);
            let Some(root) = ctx.RootEditableElementOf(&start) else {
                return false;
            };
            let last = VisiblePosition::Create(
                ctx,
                PositionWithAffinity {
                    position: Position::LastPositionInNode(ctx, &root),
                    affinity: TextAffinity::Downstream,
                },
            );
            let position = ctx.SourceCaretPosition(EditingPositionWithAffinity {
                position: p.value.position,
                affinity: selection.affinity,
            });
            position.position == *last.DeepEquivalent()
        })
        .unwrap_or(false)
    }

    pub fn SkipWhitespace(&self, p: &P) -> P {
        self.Read(|ctx| {
            let mut caret = ctx.SourceCaretPosition(p.value);
            caret.position = visible_navigation::SkipWhitespace(ctx, &caret.position);
            ctx.NativeCaretPosition(&caret)
        })
        .flatten()
        .and_then(|value| self.Position(value))
        .unwrap_or_else(|| p.clone())
    }

    pub fn IsSelectionValidAfterEvent(&self, s: &S) -> bool {
        let Some(selection) = s.value else {
            return true;
        };
        // Both endpoints must still belong to this document after selectstart.
        Rc::ptr_eq(self.frame.DocumentOwner(), s.frame.DocumentOwner())
            && self
                .Read(|ctx| {
                    [selection.anchor, selection.focus]
                        .into_iter()
                        .all(|position| {
                            ctx.IsValidDOMPosition(EditingPositionWithAffinity {
                                position,
                                affinity: selection.affinity,
                            })
                        })
                })
                .unwrap_or(false)
    }
    pub fn VisibleSelection(&self, s: &S) -> S {
        let result = s
            .value
            .and_then(|selection| self.Read(|ctx| ctx.VisibleFlatSelection(selection))?);
        self.Selection(result)
    }
}
