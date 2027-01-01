// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source selection_modifier.h:43-156; selection_modifier.cc:54-1165.
// This is a call-stack owner over original DOM/flat positions. It never
// publishes another retained selection model or approximates a layout query.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::selection_modifier::NoXPosForVerticalArrowNavigation;
pub use interaction_editing_core::core::editing::{
    commands::editor_command_input_type::SelectionModifyDirection,
    selection_modifier::{
        IEditingBoundaryQuery, ILineNavigationQuery, ISelectionModifierEngine,
        ISelectionMovementQuery, ISentenceNavigationQuery, ITextNavigationQuery,
        IWordNavigationQuery, SelectionModifyAlteration, SelectionModifyVerticalDirection,
        SelectionMove, SelectionMovement,
    },
    text_granularity::TextGranularity,
};
use interaction_editing_core::core::editing::{
    editing_behavior::EditingBehaviorType,
    position::{Position, TextAffinity},
    visible_position::VisiblePosition,
    visible_selection::VisibleSelection,
    visible_units::EditingBoundaryCrossingRule as Rule,
};
use TextGranularity as G;

use foundation::{LayoutUnit, TextDirection};
use std::cmp::Ordering;

pub use line_navigation::{ILineNavigationEngine, LineNavigationEngine, PositionWithAffinity};

pub use sentence_navigation::{
    ISentenceNavigationEngine, SentenceNavigation, SentenceNavigationEngine,
};
pub use word_navigation::{IWordNavigationEngine, WordNavigation, WordNavigationEngine};

pub struct SelectionModifierEngine {
    words: Box<dyn IWordNavigationEngine>,
    sentences: Box<dyn ISentenceNavigationEngine>,
    lines: Box<dyn ILineNavigationEngine>,
}

impl SelectionModifierEngine {
    pub fn new(
        words: Box<dyn IWordNavigationEngine>,
        sentences: Box<dyn ISentenceNavigationEngine>,
        lines: Box<dyn ILineNavigationEngine>,
    ) -> Self {
        Self {
            words,
            sentences,
            lines,
        }
    }
}

impl Default for SelectionModifierEngine {
    fn default() -> Self {
        Self::new(
            Box::new(WordNavigationEngine),
            Box::new(SentenceNavigationEngine),
            Box::new(LineNavigationEngine),
        )
    }
}

impl ISelectionModifierEngine for SelectionModifierEngine {
    fn Modify(
        &self,
        geometry: &dyn ISelectionMovementQuery,
        state: &mut SelectionMovement,
        alteration: SelectionModifyAlteration,
        movement: SelectionMove,
    ) -> bool {
        let mut modifier = SelectionModifier {
            engines: self,
            state,
            raw_visual_position: PositionWithAffinity::default(),
        };
        geometry.WithPreparedMovement(&mut || match movement {
            SelectionMove::Step {
                direction,
                granularity,
            } => modifier.Modify(geometry, alteration, direction, granularity),
            SelectionMove::Page {
                direction,
                distance,
            } => modifier.ModifyWithPageGranularity(geometry, alteration, distance, direction),
        })
    }

    fn DirectionOfSelection(
        &self,
        geometry: &dyn ISelectionMovementQuery,
        state: &SelectionMovement,
    ) -> TextDirection {
        direction_of(geometry, &state.prepared)
    }
}

// Source helpers return original strategy positions. Text segmentation and
// line movement are the existing owning modules; native leaves borrow the
// resident caret/line cursor, with no copied fragment or DOM model.
fn visible(
    ctx: &dyn ISelectionMovementQuery,
    position: Position<u64>,
    affinity: TextAffinity,
) -> VisiblePosition<u64> {
    ctx.VisiblePosition(PositionWithAffinity { position, affinity })
}
fn none<N: Clone + PartialEq>(selection: &VisibleSelection<N>) -> bool {
    selection.anchor.IsNull()
}
fn range<N: Clone + PartialEq>(selection: &VisibleSelection<N>) -> bool {
    !none(selection) && selection.anchor != selection.focus
}
fn anchor_first(ctx: &dyn ISelectionMovementQuery, s: &VisibleSelection<u64>) -> bool {
    ctx.ComparePositions(&s.anchor, &s.focus)
        .expect("visible selection retains comparable flat-tree positions")
        != Ordering::Greater
}
fn start(ctx: &dyn ISelectionMovementQuery, s: &VisibleSelection<u64>) -> Position<u64> {
    if none(s) {
        return Position::default();
    }
    if anchor_first(ctx, s) {
        s.anchor.clone()
    } else {
        s.focus.clone()
    }
}
fn end(ctx: &dyn ISelectionMovementQuery, s: &VisibleSelection<u64>) -> Position<u64> {
    if none(s) {
        return Position::default();
    }
    if anchor_first(ctx, s) {
        s.focus.clone()
    } else {
        s.anchor.clone()
    }
}
// VisibleSelection.cc:317-345; ranges use endpoint-specific affinities.
fn visible_start(
    ctx: &dyn ISelectionMovementQuery,
    s: &VisibleSelection<u64>,
) -> VisiblePosition<u64> {
    visible(
        ctx,
        start(ctx, s),
        if range(s) {
            TextAffinity::Downstream
        } else {
            s.affinity
        },
    )
}
fn visible_end(
    ctx: &dyn ISelectionMovementQuery,
    s: &VisibleSelection<u64>,
) -> VisiblePosition<u64> {
    visible(
        ctx,
        end(ctx, s),
        if range(s) {
            TextAffinity::Upstream
        } else {
            s.affinity
        },
    )
}
fn visible_anchor(
    ctx: &dyn ISelectionMovementQuery,
    s: &VisibleSelection<u64>,
) -> VisiblePosition<u64> {
    visible(
        ctx,
        s.anchor.clone(),
        if range(s) {
            if anchor_first(ctx, s) {
                TextAffinity::Upstream
            } else {
                TextAffinity::Downstream
            }
        } else {
            s.affinity
        },
    )
}
fn visible_focus(
    ctx: &dyn ISelectionMovementQuery,
    s: &VisibleSelection<u64>,
) -> VisiblePosition<u64> {
    visible(
        ctx,
        s.focus.clone(),
        if range(s) {
            if anchor_first(ctx, s) {
                TextAffinity::Downstream
            } else {
                TextAffinity::Upstream
            }
        } else {
            s.affinity
        },
    )
}
fn compute_visible_focus(
    ctx: &dyn ISelectionMovementQuery,
    s: &VisibleSelection<u64>,
) -> VisiblePosition<u64> {
    let mut affinity = s.affinity;
    if ctx.SelectionFocusAffinityEnabled()
        && range(s)
        && s.focus
            .AnchorNode()
            .is_some_and(|node| ctx.HasLayoutObject(node))
    {
        let downstream = PositionWithAffinity {
            position: s.focus.clone(),
            affinity: TextAffinity::Downstream,
        };
        let upstream = PositionWithAffinity {
            position: s.focus.clone(),
            affinity: TextAffinity::Upstream,
        };
        if !ctx.InSameLine(&downstream, &upstream) {
            affinity = if anchor_first(ctx, s) {
                TextAffinity::Downstream
            } else {
                TextAffinity::Upstream
            };
        }
    }
    visible(ctx, s.focus.clone(), affinity)
}
fn block_direction(ctx: &dyn ISelectionMovementQuery, position: &Position<u64>) -> TextDirection {
    if position.IsNull() {
        return TextDirection::kLtr;
    }
    let node = position
        .ComputeContainerNode(ctx)
        .expect("non-null visible position has a container");
    let position = Position::FirstPositionInOrBeforeNode(ctx, &node);
    ctx.EnclosingBlock(&position, Rule::CannotCross)
        .and_then(|node| ctx.LayoutTextDirection(&node))
        .unwrap_or(TextDirection::kLtr)
}
fn caret_directions(
    ctx: &dyn ISelectionMovementQuery,
    position: &PositionWithAffinity<u64>,
) -> Option<(TextDirection, TextDirection)> {
    if position.position.IsNull() {
        return None;
    }
    let adjusted = ctx.AdjustInlinePosition(position.clone());
    if adjusted.position.IsNull() || !ctx.HasInlineFormattingContext(&adjusted.position) {
        return None;
    }
    ctx.NativeCaretDirections(&adjusted)
}
fn direction_of(ctx: &dyn ISelectionMovementQuery, s: &VisibleSelection<u64>) -> TextDirection {
    let a = caret_directions(ctx, visible_start(ctx, s).ToPositionWithAffinity()).map(|d| d.0);
    let b = caret_directions(ctx, visible_end(ctx, s).ToPositionWithAffinity()).map(|d| d.0);
    if let (Some(a), Some(b)) = (a, b) {
        if a == b {
            return a;
        }
    }
    block_direction(ctx, &s.focus)
}
fn paragraph_boundary(
    ctx: &dyn ISelectionMovementQuery,
    p: &VisiblePosition<u64>,
    end: bool,
    rule: Rule,
) -> VisiblePosition<u64> {
    let position = ctx.ParagraphBoundary(p.DeepEquivalent(), end, rule);
    visible(ctx, position, TextAffinity::Downstream)
}

struct SelectionModifier<'a> {
    engines: &'a SelectionModifierEngine,
    state: &'a mut SelectionMovement,
    raw_visual_position: PositionWithAffinity<u64>,
}
impl SelectionModifier<'_> {
    fn PrepareToModifySelection(
        &self,
        ctx: &dyn ISelectionMovementQuery,
        alter: SelectionModifyAlteration,
        direction: SelectionModifyDirection,
    ) -> VisibleSelection<u64> {
        let selection = ctx.CreateVisibleSelectionInFlatTree(&self.state.current);
        if alter != SelectionModifyAlteration::Extend || none(&selection) || !range(&selection) {
            return selection;
        }
        let anchor_is_start = if self.state.directional {
            anchor_first(ctx, &selection)
        } else {
            match direction {
                SelectionModifyDirection::Right => {
                    direction_of(ctx, &selection) == TextDirection::kLtr
                }
                SelectionModifyDirection::Forward => true,
                SelectionModifyDirection::Left => {
                    direction_of(ctx, &selection) != TextDirection::kLtr
                }
                SelectionModifyDirection::Backward => false,
            }
        };
        let (first, last) = (start(ctx, &selection), end(ctx, &selection));
        ctx.CreateVisibleSelectionInFlatTree(&VisibleSelection {
            anchor: if anchor_is_start {
                first.clone()
            } else {
                last.clone()
            },
            focus: if anchor_is_start { last } else { first },
            affinity: TextAffinity::Downstream,
        })
    }
    fn PositionForPlatform(
        &self,
        ctx: &dyn ISelectionMovementQuery,
        get_start: bool,
    ) -> VisiblePosition<u64> {
        if ctx.Behavior() == EditingBehaviorType::Mac {
            if get_start {
                visible_start(ctx, &self.state.prepared)
            } else {
                visible_end(ctx, &self.state.prepared)
            }
        } else if anchor_first(ctx, &self.state.prepared) {
            visible_end(ctx, &self.state.prepared)
        } else {
            visible_start(ctx, &self.state.prepared)
        }
    }
    fn LineDirectionPoint(
        &mut self,
        ctx: &dyn ISelectionMovementQuery,
        p: &Position<u64>,
    ) -> LayoutUnit {
        if none(&self.state.prepared) {
            return LayoutUnit::default();
        }
        if self.state.x_pos == NoXPosForVerticalArrowNavigation() {
            let position = visible(ctx, p.clone(), self.state.prepared.affinity);
            self.state.x_pos = if position.IsNull() {
                LayoutUnit::default()
            } else {
                ctx.CaretLineDirectionCoordinateIgnoringTransforms(
                    position.ToPositionWithAffinity(),
                )
                .unwrap_or_default()
            };
        }
        self.state.x_pos
    }
    // selection_modifier.cc: line, paragraph and page walks all canonicalize
    // the returned flat position in the same geometry read.
    fn AdjacentLine(
        &self,
        ctx: &dyn ISelectionMovementQuery,
        position: &VisiblePosition<u64>,
        coordinate: LayoutUnit,
        direction: SelectionModifyVerticalDirection,
    ) -> VisiblePosition<u64> {
        ctx.VisiblePosition(self.engines.lines.AdjacentLine(
            ctx,
            position.ToPositionWithAffinity(),
            coordinate,
            direction,
        ))
    }

    fn ParagraphPosition(
        &self,
        ctx: &dyn ISelectionMovementQuery,
        passed: &VisiblePosition<u64>,
        x: LayoutUnit,
        direction: SelectionModifyVerticalDirection,
    ) -> VisiblePosition<u64> {
        let mut position = passed.clone();
        loop {
            let new = self.AdjacentLine(ctx, &position, x, direction);
            if new.IsNull() || new.DeepEquivalent() == position.DeepEquivalent() {
                break;
            }
            position = new;
            let rule = if ctx.ModifyParagraphCrossEditingBoundaryEnabled() {
                Rule::CanCross
            } else {
                Rule::CannotCross
            };
            if passed.IsNull()
                || paragraph_boundary(ctx, passed, false, rule).DeepEquivalent()
                    != paragraph_boundary(ctx, &position, false, rule).DeepEquivalent()
            {
                break;
            }
        }
        position
    }
    fn TryVisual(
        &mut self,
        ctx: &dyn ISelectionMovementQuery,
        right: bool,
    ) -> Option<VisiblePosition<u64>> {
        if !ctx.BidiVisualOrderCaretMovementEnabled() {
            return None;
        }
        let result = ctx.NativeMoveCaretVisually(
            compute_visible_focus(ctx, &self.state.prepared).ToPositionWithAffinity(),
            self.state.caret_bidi_level,
            self.state.entered_bidi_run,
            right,
        );
        if result.position.position.IsNull() {
            return None;
        }
        self.state.caret_bidi_level = result.bidi_level;
        self.state.entered_bidi_run = result.entered_bidi_run;
        self.raw_visual_position = result.position.clone();
        Some(ctx.VisiblePosition(result.position))
    }
    fn LogicalPosition(
        &mut self,
        ctx: &dyn ISelectionMovementQuery,
        forward: bool,
        granularity: G,
        extend: bool,
    ) -> VisiblePosition<u64> {
        let focus = compute_visible_focus(ctx, &self.state.prepared);
        let platform = || self.PositionForPlatform(ctx, !forward);
        match granularity {
            G::kCharacter => {
                if !extend && range(&self.state.prepared) {
                    return visible(
                        ctx,
                        if forward {
                            end(ctx, &self.state.prepared)
                        } else {
                            start(ctx, &self.state.prepared)
                        },
                        self.state.prepared.affinity,
                    );
                }
                ctx.AdjacentCharacter(focus.ToPositionWithAffinity(), forward)
            }
            G::kWord => {
                let movement = if forward {
                    WordNavigation::Next {
                        skip_spaces: ctx.Behavior().ShouldSkipSpaceWhenMovingRight(),
                    }
                } else {
                    WordNavigation::Previous
                };
                ctx.VisiblePosition(self.engines.words.WordPosition(
                    ctx,
                    focus.ToPositionWithAffinity(),
                    movement,
                ))
            }
            G::kSentence => ctx.VisiblePosition(self.engines.sentences.SentencePosition(
                ctx,
                focus.ToPositionWithAffinity(),
                if forward {
                    SentenceNavigation::Next
                } else {
                    SentenceNavigation::Previous
                },
            )),
            G::kLine | G::kParagraph => {
                let position = if extend { focus } else { platform() };
                let selection_focus = self.state.prepared.focus.clone();
                let x = self.LineDirectionPoint(ctx, &selection_focus);
                let direction = if forward {
                    SelectionModifyVerticalDirection::Down
                } else {
                    SelectionModifyVerticalDirection::Up
                };
                if granularity == G::kLine {
                    self.AdjacentLine(ctx, &position, x, direction)
                } else {
                    self.ParagraphPosition(ctx, &position, x, direction)
                }
            }
            G::kSentenceBoundary => ctx.VisiblePosition(self.engines.sentences.SentencePosition(
                ctx,
                platform().ToPositionWithAffinity(),
                if forward {
                    SentenceNavigation::End
                } else {
                    SentenceNavigation::Start
                },
            )),
            G::kLineBoundary => ctx.VisiblePosition(self.engines.lines.LogicalLineBoundary(
                ctx,
                platform().ToPositionWithAffinity(),
                forward,
            )),
            G::kParagraphBoundary => {
                let position = platform();
                let rule = if !extend && ctx.IsEditablePosition(position.DeepEquivalent()) {
                    Rule::CanSkipOver
                } else {
                    Rule::CannotCross
                };
                paragraph_boundary(ctx, &position, forward, rule)
            }
            G::kDocumentBoundary => {
                let position = platform();
                let editable = ctx.IsEditablePosition(position.DeepEquivalent());
                visible(
                    ctx,
                    ctx.ContentBoundary(position.DeepEquivalent(), editable, forward),
                    TextAffinity::Downstream,
                )
            }
        }
    }
    fn AdjustForUserSelectAll(
        &self,
        ctx: &dyn ISelectionMovementQuery,
        position: VisiblePosition<u64>,
        forward: bool,
    ) -> VisiblePosition<u64> {
        let Some(root) = position
            .DeepEquivalent()
            .AnchorNode()
            .and_then(|node| ctx.RootUserSelectAllForNode(node))
        else {
            return position;
        };
        let boundary = if forward {
            Position::AfterNode(root)
        } else {
            Position::BeforeNode(root)
        };
        let position = ctx.BoundaryCaretPosition(&boundary, Rule::CanCross, !forward);
        visible(ctx, position, TextAffinity::Downstream)
    }
    fn ComputeModifyPosition(
        &mut self,
        ctx: &dyn ISelectionMovementQuery,
        alter: SelectionModifyAlteration,
        direction: SelectionModifyDirection,
        granularity: G,
    ) -> VisiblePosition<u64> {
        let extend = alter == SelectionModifyAlteration::Extend;
        let block_ltr = block_direction(ctx, &self.state.prepared.focus) == TextDirection::kLtr;
        match direction {
            SelectionModifyDirection::Forward | SelectionModifyDirection::Backward => {
                let forward = direction == SelectionModifyDirection::Forward;
                let position = self.LogicalPosition(ctx, forward, granularity, extend);
                if extend {
                    self.AdjustForUserSelectAll(
                        ctx,
                        position,
                        if forward { block_ltr } else { !block_ltr },
                    )
                } else {
                    position
                }
            }
            SelectionModifyDirection::Left | SelectionModifyDirection::Right => {
                let right = direction == SelectionModifyDirection::Right;
                if extend {
                    let forward = match granularity {
                        G::kCharacter | G::kWord | G::kLineBoundary => right == block_ltr,
                        _ => right,
                    };
                    let position = if granularity == G::kCharacter {
                        self.TryVisual(ctx, right).unwrap_or_else(|| {
                            self.LogicalPosition(ctx, forward, granularity, true)
                        })
                    } else {
                        self.LogicalPosition(ctx, forward, granularity, true)
                    };
                    return self.AdjustForUserSelectAll(ctx, position, right == block_ltr);
                }
                if granularity == G::kLineBoundary {
                    let position = self.PositionForPlatform(ctx, true);
                    return ctx.VisiblePosition(self.engines.lines.LogicalLineBoundary(
                        ctx,
                        position.ToPositionWithAffinity(),
                        right == block_ltr,
                    ));
                }
                if granularity == G::kCharacter && range(&self.state.prepared) {
                    return visible(
                        ctx,
                        if right == (direction_of(ctx, &self.state.prepared) == TextDirection::kLtr)
                        {
                            end(ctx, &self.state.prepared)
                        } else {
                            start(ctx, &self.state.prepared)
                        },
                        self.state.prepared.affinity,
                    );
                }
                if granularity == G::kCharacter {
                    if let Some(position) = self.TryVisual(ctx, right) {
                        return position;
                    }
                }
                let directional = granularity == G::kCharacter
                    || granularity == G::kWord
                    || ctx.BidiVisualOrderCaretMovementEnabled();
                let ltr = if directional {
                    let directions = caret_directions(
                        ctx,
                        visible_focus(ctx, &self.state.prepared).ToPositionWithAffinity(),
                    );
                    if granularity == G::kCharacter || !ctx.BidiVisualOrderCaretMovementEnabled() {
                        directions.map(|d| d.1)
                    } else {
                        directions.map(|d| d.0)
                    }
                    .unwrap_or_else(|| block_direction(ctx, &self.state.prepared.focus))
                        == TextDirection::kLtr
                } else {
                    true
                };
                self.LogicalPosition(ctx, right == ltr, granularity, false)
            }
        }
    }
    fn Modify(
        &mut self,
        ctx: &dyn ISelectionMovementQuery,
        alter: SelectionModifyAlteration,
        direction: SelectionModifyDirection,
        granularity: G,
    ) -> bool {
        self.state.prepared = self.PrepareToModifySelection(ctx, alter, direction);
        if none(&self.state.prepared) {
            return false;
        }
        let was_range = range(&self.state.prepared);
        let original_start = visible_start(ctx, &self.state.prepared);
        let mut position = self.ComputeModifyPosition(ctx, alter, direction, granularity);
        if position.IsNull() {
            return false;
        }
        if ctx.IsSpatialNavigationEnabled()
            && !was_range
            && alter == SelectionModifyAlteration::Move
            && position.DeepEquivalent() == original_start.DeepEquivalent()
        {
            return false;
        }
        let old_start = start(ctx, &self.state.prepared);
        let x = self.LineDirectionPoint(ctx, &old_start);
        match alter {
            SelectionModifyAlteration::Move => {
                let pwa = if ctx.BidiVisualOrderCaretMovementEnabled()
                    && !self.raw_visual_position.position.IsNull()
                {
                    std::mem::take(&mut self.raw_visual_position)
                } else {
                    position.ToPositionWithAffinity().clone()
                };
                self.state.current = VisibleSelection {
                    anchor: pwa.position.clone(),
                    focus: pwa.position,
                    affinity: pwa.affinity,
                };
            }
            SelectionModifyAlteration::Extend => {
                if ctx.BidiVisualOrderCaretMovementEnabled()
                    && !self.raw_visual_position.position.IsNull()
                {
                    let raw = std::mem::take(&mut self.raw_visual_position);
                    self.state.current = VisibleSelection {
                        anchor: self.state.prepared.anchor.clone(),
                        focus: raw.position,
                        affinity: TextAffinity::Downstream,
                    };
                } else {
                    if range(&self.state.prepared)
                        && matches!(granularity, G::kWord | G::kParagraph | G::kLine)
                        && !ctx
                            .Behavior()
                            .ShouldExtendSelectionByWordOrLineAcrossCaret()
                    {
                        let new = ctx.CreateVisibleSelectionInFlatTree(&VisibleSelection {
                            anchor: self.state.prepared.anchor.clone(),
                            focus: position.DeepEquivalent().clone(),
                            affinity: self.state.prepared.affinity,
                        });
                        if anchor_first(ctx, &self.state.prepared) != anchor_first(ctx, &new) {
                            position = visible_anchor(ctx, &self.state.prepared);
                        }
                    }
                    if !ctx
                        .Behavior()
                        .ShouldAlwaysGrowSelectionWhenExtendingToBoundary()
                        || !range(&self.state.prepared)
                        || !matches!(
                            granularity,
                            G::kLineBoundary | G::kParagraphBoundary | G::kDocumentBoundary
                        )
                    {
                        self.state.current = VisibleSelection {
                            anchor: self.state.prepared.anchor.clone(),
                            focus: position.DeepEquivalent().clone(),
                            affinity: TextAffinity::Downstream,
                        };
                    } else {
                        let ltr =
                            block_direction(ctx, &self.state.prepared.focus) == TextDirection::kLtr;
                        let forward = direction == SelectionModifyDirection::Forward
                            || (ltr && direction == SelectionModifyDirection::Right)
                            || (!ltr && direction == SelectionModifyDirection::Left);
                        let anchor_is_start = anchor_first(ctx, &self.state.prepared);
                        self.state.current = if forward {
                            VisibleSelection {
                                anchor: if anchor_is_start {
                                    self.state.prepared.anchor.clone()
                                } else {
                                    position.DeepEquivalent().clone()
                                },
                                focus: if anchor_is_start {
                                    position.DeepEquivalent().clone()
                                } else {
                                    self.state.prepared.focus.clone()
                                },
                                affinity: TextAffinity::Downstream,
                            }
                        } else {
                            VisibleSelection {
                                anchor: if anchor_is_start {
                                    position.DeepEquivalent().clone()
                                } else {
                                    self.state.prepared.anchor.clone()
                                },
                                focus: if anchor_is_start {
                                    self.state.prepared.focus.clone()
                                } else {
                                    position.DeepEquivalent().clone()
                                },
                                affinity: TextAffinity::Downstream,
                            }
                        };
                    }
                }
            }
        }
        if matches!(granularity, G::kLine | G::kParagraph) {
            self.state.x_pos = x;
        }
        true
    }
    fn ModifyWithPageGranularity(
        &mut self,
        ctx: &dyn ISelectionMovementQuery,
        alter: SelectionModifyAlteration,
        vertical_distance: i32,
        direction: SelectionModifyVerticalDirection,
    ) -> bool {
        if vertical_distance == 0 {
            return false;
        }
        let up = direction == SelectionModifyVerticalDirection::Up;
        self.state.prepared = self.PrepareToModifySelection(
            ctx,
            alter,
            if up {
                SelectionModifyDirection::Backward
            } else {
                SelectionModifyDirection::Forward
            },
        );
        let (position, x) = if alter == SelectionModifyAlteration::Move {
            let p = if up {
                start(ctx, &self.state.prepared)
            } else {
                end(ctx, &self.state.prepared)
            };
            let position = visible(ctx, p.clone(), self.state.prepared.affinity);
            let x = self.LineDirectionPoint(ctx, &p);
            (position, x)
        } else {
            let focus = self.state.prepared.focus.clone();
            (
                compute_visible_focus(ctx, &self.state.prepared),
                self.LineDirectionPoint(ctx, &focus),
            )
        };
        let caret_y = |position: &VisiblePosition<u64>| {
            let rect = ctx.AbsoluteCaretBounds(position.ToPositionWithAffinity());
            if rect.IsEmpty() {
                None
            } else {
                let y = rect.y() + rect.height() / 2;
                Some(if up { -y } else { y })
            }
        };
        let Some(start_y) = caret_y(&position) else {
            return false;
        };
        let mut last_y = start_y;
        let mut result = VisiblePosition::default();
        let mut p = position;
        for _ in 0..1024 {
            let next = self.AdjacentLine(ctx, &p, x, direction);
            if next.IsNull() || next.DeepEquivalent() == p.DeepEquivalent() {
                break;
            }
            let Some(next_y) = caret_y(&next) else {
                break;
            };
            if i64::from(next_y) - i64::from(start_y) > i64::from(vertical_distance) {
                break;
            }
            if next_y >= last_y {
                last_y = next_y;
                result = next.clone();
            }
            p = next;
        }
        if result.IsNull() {
            return false;
        }
        self.state.current = if alter == SelectionModifyAlteration::Move {
            VisibleSelection {
                anchor: result.DeepEquivalent().clone(),
                focus: result.DeepEquivalent().clone(),
                affinity: if up {
                    TextAffinity::Upstream
                } else {
                    TextAffinity::Downstream
                },
            }
        } else {
            VisibleSelection {
                anchor: self.state.prepared.anchor.clone(),
                focus: result.DeepEquivalent().clone(),
                affinity: TextAffinity::Downstream,
            }
        };
        true
    }
}
