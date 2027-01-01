// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/typing_command.cc:179-193,931-1067,1124-1223.
use interaction_editing_core::core::editing::{
    commands::typing_deletion::{IDeletionQuery, TypingDeletionGeometry},
    commands::{
        editor_command_input_type::SelectionModifyDirection as D,
        editor_command_target_ranges::NarrowSelectionToBackwardDeletionUnit,
    },
    editing_owners::ImeTypingSelection as TypingDeletionSelection,
    position::{Position, PositionWithAffinity, TextAffinity},
    selection_modifier::SelectionMovement,
    text_granularity::TextGranularity as G,
    visible_position::VisiblePosition,
    visible_selection::VisibleSelection,
};

/// Native positions and the modifier move between reads. Layout, the
/// document and their guards remain local to each individual read.
pub(super) struct BackwardDeletionGeometry {
    modifier: SelectionMovement,
    visible_start: VisiblePosition<u64>,
    previous: VisiblePosition<u64>,
    cell: Option<u64>,
    pub(super) needs_list_breakout: bool,
}
pub(super) enum Action {
    None,
    Select(TypingDeletionSelection),
    Delete {
        selection: TypingDeletionSelection,
        after_undo: Option<TypingDeletionSelection>,
    },
}
fn start(ctx: &dyn IDeletionQuery, s: &VisibleSelection<u64>) -> Position<u64> {
    if ctx.ComparePositions(&s.anchor, &s.focus) == Some(std::cmp::Ordering::Greater) {
        s.focus.clone()
    } else {
        s.anchor.clone()
    }
}
fn end(ctx: &dyn IDeletionQuery, s: &VisibleSelection<u64>) -> Position<u64> {
    if ctx.ComparePositions(&s.anchor, &s.focus) == Some(std::cmp::Ordering::Greater) {
        s.anchor.clone()
    } else {
        s.focus.clone()
    }
}
fn visible(ctx: &dyn IDeletionQuery, p: Position<u64>) -> VisiblePosition<u64> {
    VisiblePosition::Create(
        ctx,
        PositionWithAffinity {
            position: p,
            affinity: TextAffinity::Downstream,
        },
    )
}
fn visible_start(ctx: &dyn IDeletionQuery, s: &VisibleSelection<u64>) -> VisiblePosition<u64> {
    VisiblePosition::Create(
        ctx,
        PositionWithAffinity {
            position: start(ctx, s),
            affinity: if range(s) {
                TextAffinity::Downstream
            } else {
                s.affinity
            },
        },
    )
}
fn selection_visible_end(
    ctx: &dyn IDeletionQuery,
    s: &VisibleSelection<u64>,
) -> VisiblePosition<u64> {
    VisiblePosition::Create(
        ctx,
        PositionWithAffinity {
            position: end(ctx, s),
            affinity: if range(s) {
                TextAffinity::Upstream
            } else {
                s.affinity
            },
        },
    )
}
fn range(s: &VisibleSelection<u64>) -> bool {
    !s.anchor.IsNull() && s.anchor != s.focus
}
fn caret(s: &VisibleSelection<u64>) -> bool {
    !s.anchor.IsNull() && s.anchor == s.focus
}
/// Source typing_command.cc:179-193. Layout returns only actual resident facts;
/// this source owner decides whether the special placeholder case applies.
fn AfterBlockIfBeforeAnonymousPlaceholder(
    ctx: &dyn IDeletionQuery,
    position: &Position<u64>,
) -> Option<Position<u64>> {
    if !position.IsBeforeAnchor() {
        return None;
    }
    let facts = ctx.AnonymousPlaceholderFacts(position.AnchorNode()?)?;
    if !facts.is_br || facts.has_layout_sibling || !facts.parent_is_anonymous {
        return None;
    }
    Some(Position::AfterNode(facts.previous_parent_non_pseudo_node?))
}

// The following source geometry stages execute under a short resident borrow.
fn ModifierForDeletion(
    ctx: &TypingDeletionGeometry<'_>,
    ending: &TypingDeletionSelection,
    directional: bool,
    granularity: G,
    kill_ring: bool,
    forward: bool,
) -> SelectionMovement {
    let mut modifier =
        SelectionMovement::new(ctx.ConvertRawDOMSelectionToFlat(ending), directional);
    let direction = if forward { D::Forward } else { D::Backward };
    ctx.Extend(&mut modifier, direction, granularity);
    if kill_ring && caret(&modifier.Selection(ctx.Geometry())) && granularity != G::kCharacter {
        ctx.Extend(&mut modifier, direction, G::kCharacter);
    }
    modifier
}

pub(super) fn BeginBackwardDeletionGeometry(
    ctx: &TypingDeletionGeometry<'_>,
    ending_selection: &TypingDeletionSelection,
    directional: bool,
    granularity: G,
    kill_ring: bool,
) -> BackwardDeletionGeometry {
    let dom = ctx.DOMGeometry();
    let modifier = ModifierForDeletion(
        ctx,
        ending_selection,
        directional,
        granularity,
        kill_ring,
        false,
    );
    let ending = ctx.ComputeVisibleDOMSelection(ending_selection);
    let visible_start = visible_start(dom, &ending);
    let previous = dom.PreviousPosition(visible_start.DeepEquivalent());
    let cell = dom.EnclosingTableCell(visible_start.DeepEquivalent());
    let needs_list_breakout =
        previous.IsNull() || cell != dom.EnclosingTableCell(previous.DeepEquivalent());
    BackwardDeletionGeometry {
        modifier,
        visible_start,
        previous,
        cell,
        needs_list_breakout,
    }
}
pub(super) fn BackwardDeletionNeedsEmptyRoot(
    ctx: &TypingDeletionGeometry<'_>,
    geometry: &BackwardDeletionGeometry,
) -> bool {
    let dom = ctx.DOMGeometry();
    geometry.previous.IsNull()
        && dom
            .NextPosition(geometry.visible_start.ToPositionWithAffinity())
            .IsNull()
}
pub(super) fn FinishBackwardDeletionGeometry(
    ctx: &TypingDeletionGeometry<'_>,
    geometry: BackwardDeletionGeometry,
    ending_selection: &TypingDeletionSelection,
    starting_selection: &TypingDeletionSelection,
    granularity: G,
) -> Action {
    let dom = ctx.DOMGeometry();
    let BackwardDeletionGeometry {
        mut modifier,
        visible_start,
        previous,
        cell,
        ..
    } = geometry;
    if cell.as_ref().is_some_and(|cell| {
        visible_start.DeepEquivalent()
            == visible(dom, Position::FirstPositionInNode(cell.clone())).DeepEquivalent()
    }) {
        return Action::None;
    }
    if ctx
        .Geometry()
        .Behavior()
        .ShouldMergeContentWithTablesOnBackspace()
        && dom.IsStartOfParagraph(&visible_start)
        && dom.TableElementJustBefore(&previous).is_some()
    {
        if dom.TableElementJustAfter(&visible_start).is_some() {
            return Action::None;
        }
        ctx.Extend(&mut modifier, D::Backward, granularity);
    } else if let Some(table) = dom.TableElementJustBefore(&visible_start) {
        let result = ctx.BuildDOMSelection(&VisibleSelection {
            anchor: Position::BeforeNode(table),
            focus: start(dom, &ctx.RawDOMSelection(ending_selection)),
            affinity: TextAffinity::Downstream,
        });
        return Action::Select(result);
    }
    let mut selection = modifier.Selection(ctx.Geometry());
    if granularity == G::kCharacter {
        if caret(&selection) {
            if let Some(after) = AfterBlockIfBeforeAnonymousPlaceholder(dom, &selection.anchor) {
                selection.focus = after;
            }
        } else {
            selection = NarrowSelectionToBackwardDeletionUnit(dom, &selection);
        }
    }
    let to_delete = ctx.BuildDOMSelection(&selection);
    let starting = ctx.RawDOMSelection(starting_selection);
    if !range(&starting) || selection.anchor != start(dom, &starting) {
        return Action::Delete {
            selection: to_delete,
            after_undo: None,
        };
    }
    let after_undo = ctx.BuildDOMSelection(&VisibleSelection {
        anchor: end(dom, &starting),
        focus: visible(dom, selection.focus).DeepEquivalent().clone(),
        affinity: TextAffinity::Downstream,
    });
    Action::Delete {
        selection: to_delete,
        after_undo: Some(after_undo),
    }
}

pub(super) fn ForwardDeletionGeometry(
    ctx: &TypingDeletionGeometry<'_>,
    ending_selection: &TypingDeletionSelection,
    starting_selection: &TypingDeletionSelection,
    directional: bool,
    granularity: G,
    kill_ring: bool,
) -> Action {
    let dom = ctx.DOMGeometry();
    let raw = ctx.RawDOMSelection(ending_selection);
    let mut modifier = ModifierForDeletion(
        ctx,
        ending_selection,
        directional,
        granularity,
        kill_ring,
        true,
    );
    let ending = ctx.ComputeVisibleDOMSelection(ending_selection);
    let mut downstream_end = dom.MostForwardCaretPosition(&end(dom, &raw));
    let visible_end = selection_visible_end(dom, &ending);
    if dom
        .EnclosingTableCell(visible_end.DeepEquivalent())
        .is_some_and(|cell| {
            visible_end.DeepEquivalent()
                == visible(dom, Position::LastPositionInNode(dom, &cell)).DeepEquivalent()
        })
    {
        return Action::None;
    }
    if visible_end.DeepEquivalent() == dom.EndOfParagraph(&visible_end).DeepEquivalent() {
        let next = dom.NextPosition(visible_end.ToPositionWithAffinity());
        downstream_end = dom.MostForwardCaretPosition(next.DeepEquivalent());
    }
    if let Some(container) = downstream_end.ComputeContainerNode(dom) {
        if dom.IsDisplayInsideTable(&container)
            && downstream_end.ComputeOffsetInContainerNode(dom)
                <= dom.TableCaretMinOffset(&container)
        {
            let result = ctx.BuildDOMSelection(&VisibleSelection {
                anchor: end(dom, &raw),
                focus: Position::AfterNode(container),
                affinity: TextAffinity::Downstream,
            });
            return Action::Select(result);
        }
    }
    let modified = modifier.Selection(ctx.Geometry());
    if granularity == G::kParagraphBoundary
        && caret(&modified)
        && dom.IsEndOfParagraph(&selection_visible_end(dom, &modified))
    {
        ctx.Extend(&mut modifier, D::Forward, G::kCharacter);
    }
    let selection = modifier.Selection(ctx.Geometry());
    let to_delete = ctx.BuildDOMSelection(&selection);
    let starting = ctx.RawDOMSelection(starting_selection);
    if !range(&starting)
        || dom.MostBackwardCaretPosition(&selection.anchor) != start(dom, &starting)
    {
        return Action::Delete {
            selection: to_delete,
            after_undo: None,
        };
    }
    let extent = end(dom, &starting);
    let selected_end = end(dom, &selection);
    let focus = if extent.ComputeContainerNode(dom) != selected_end.ComputeContainerNode(dom) {
        selection.focus.clone()
    } else {
        let selected_start = start(dom, &selection);
        let extra =
            if selected_start.ComputeContainerNode(dom) == selected_end.ComputeContainerNode(dom) {
                selected_end.ComputeOffsetInContainerNode(dom)
                    - selected_start.ComputeOffsetInContainerNode(dom)
            } else {
                selected_end.ComputeOffsetInContainerNode(dom)
            };
        Position::new(
            extent
                .ComputeContainerNode(dom)
                .expect("nonnull source undo extent"),
            extent.ComputeOffsetInContainerNode(dom) + extra,
        )
    };
    let after_undo = ctx.BuildDOMSelection(&VisibleSelection {
        anchor: start(dom, &starting),
        focus,
        affinity: TextAffinity::Downstream,
    });
    Action::Delete {
        selection: to_delete,
        after_undo: Some(after_undo),
    }
}
