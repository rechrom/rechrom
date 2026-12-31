//! Native leaves for Editor selection commands, over the resident owners.
use super::*;
use crate::core::editing::{
    selection_modifier::{
        NoXPosForVerticalArrowNavigation, SelectionModifier, SelectionModifyAlteration,
        SelectionModifyVerticalDirection,
    },
    text_granularity::TextGranularity,
    visible_units_commands,
};
use text_break::word_break_iterator::TextBreakLocale;
pub enum EditorSelectionGeometryQuery {
    Expand {
        selection: DOMSelection,
        granularity: TextGranularity,
    },
    Union {
        selection: DOMSelection,
        mark: DOMSelection,
    },
    Transpose(DOMSelection),
    Page {
        page_overlap_limit: Option<u32>,
        selection: DOMSelection,
        directional: bool,
        focused: Option<u64>,
        alteration: SelectionModifyAlteration,
        direction: SelectionModifyVerticalDirection,
    },
}
pub enum EditorSelectionGeometryResult {
    Selection(Option<DOMSelection>),
    Range(Option<dom::DOMStaticRange>),
}
fn Source(ctx: &EditingPositionContext<'_>, s: DOMSelection) -> VisibleSelection<u64> {
    let anchor = SourcePosition(EditingPositionWithAffinity {
        position: s.anchor,
        affinity: s.affinity,
    });
    let focus = SourcePosition(EditingPositionWithAffinity {
        position: s.focus,
        affinity: s.affinity,
    });
    visible_selection::CreateVisibleSelection(
        ctx,
        &anchor.position,
        &focus.position,
        anchor.affinity,
    )
}
fn Native(
    anchor: Position<u64>,
    focus: Position<u64>,
    affinity: TextAffinity,
) -> Option<DOMSelection> {
    let anchor = NativePosition(&anchor, affinity)?;
    let focus = NativePosition(&focus, affinity)?;
    Some(DOMSelection {
        anchor: anchor.position,
        focus: focus.position,
        affinity: anchor.affinity,
    })
}
pub fn Query(
    document: &Document,
    layout: LayoutOutput<'_>,
    locale: &TextBreakLocale,
    behavior: EditingBehaviorType,
    query: EditorSelectionGeometryQuery,
) -> EditorSelectionGeometryResult {
    use EditorSelectionGeometryQuery as Q;
    use EditorSelectionGeometryResult as R;
    let flat = EditingPositionContext::NewForSelectionModifier(document, layout, locale, behavior);
    let dom = flat.Dom();
    match query {
        Q::Expand {
            selection,
            granularity,
        } => R::Selection(
            ExpandSelectionToGranularity(&dom, &Source(&dom, selection), granularity)
                .and_then(|(a, f)| Native(a, f, TextAffinity::Downstream)),
        ),
        Q::Union { selection, mark } => {
            let selection = Source(&dom, selection);
            let mark = Source(&dom, mark);
            let range = visible_selection::NormalizeSelectionRange(
                &dom,
                &selection.anchor,
                &selection.focus,
            )
            .zip(visible_selection::NormalizeSelectionRange(
                &dom,
                &mark.anchor,
                &mark.focus,
            ))
            .and_then(|(a, b)| UnionEphemeralRanges(&dom, a, b));
            R::Selection(range.and_then(|(a, f)| Native(a, f, TextAffinity::Downstream)))
        }
        Q::Transpose(selection) => R::Range(
            ComputeRangeForTranspose(&dom, &Source(&dom, selection)).and_then(|(a, f)| {
                Some(dom::DOMStaticRange {
                    start: DOMBoundaryPoint {
                        node_id: a.ComputeContainerNode(&dom)?,
                        offset: a.ComputeOffsetInContainerNode(&dom),
                    },
                    end: DOMBoundaryPoint {
                        node_id: f.ComputeContainerNode(&dom)?,
                        offset: f.ComputeOffsetInContainerNode(&dom),
                    },
                })
            }),
        ),
        Q::Page {
            page_overlap_limit,
            selection,
            directional,
            focused,
            alteration,
            direction,
        } => {
            let distance = focused
                .and_then(|id| {
                    layout
                        .Node(id)
                        .and_then(|node| node.EditingPageMovementFacts())
                        .map(|(overflow, padding, height)| {
                            VerticalScrollDistance(
                                overflow,
                                dom.IsEditableNodeValue(&id),
                                padding,
                                height,
                                page_overlap_limit,
                            )
                        })
                })
                .unwrap_or(0);
            if distance == 0 {
                return R::Selection(None);
            }
            let (anchor, focus, affinity) =
                super::selection_geometry::FlatSelection(&flat, selection);
            let mut modifier = SelectionModifier::new(
                VisibleSelection {
                    anchor,
                    focus,
                    affinity,
                },
                NoXPosForVerticalArrowNavigation(),
            );
            modifier.SetSelectionIsDirectional(directional);
            if !modifier.ModifyWithPageGranularity(&flat, alteration, distance, direction) {
                return R::Selection(None);
            }
            let selection = modifier.Selection(&flat);
            R::Selection(Native(
                selection.anchor,
                selection.focus,
                selection.affinity,
            ))
        }
    }
}

// editor_command.cc:260-281,325-342,382-396. These queries borrow the live
// position context, including its document and layout for this call.
fn ExpandSelectionToGranularity(
    ctx: &EditingPositionContext<'_>,
    selection: &VisibleSelection<u64>,
    granularity: TextGranularity,
) -> Option<(Position<u64>, Position<u64>)> {
    let expanded = visible_selection::ExpandWithGranularity(ctx, selection, granularity);
    let range = visible_selection::NormalizeSelectionRange(ctx, &expanded.anchor, &expanded.focus)?;
    (range.0 != range.1).then_some(range)
}
fn UnionEphemeralRanges(
    ctx: &EditingPositionContext<'_>,
    a: (Position<u64>, Position<u64>),
    b: (Position<u64>, Position<u64>),
) -> Option<(Position<u64>, Position<u64>)> {
    // Retain the source endpoint comparisons, including its <= end choice.
    let start = if ctx.ComparePositions(&a.0, &b.0)? != Ordering::Greater {
        a.0
    } else {
        b.0
    };
    let end = if ctx.ComparePositions(&a.1, &b.1)? != Ordering::Greater {
        a.1
    } else {
        b.1
    };
    Some((start, end))
}
fn ComputeRangeForTranspose(
    ctx: &EditingPositionContext<'_>,
    selection: &VisibleSelection<u64>,
) -> Option<(Position<u64>, Position<u64>)> {
    if selection.anchor.IsNull() || selection.anchor != selection.focus {
        return None;
    }
    let caret = VisiblePosition::Create(
        ctx,
        PositionWithAffinity {
            position: selection.anchor.clone(),
            affinity: selection.affinity,
        },
    );
    let next = if visible_units_commands::IsEndOfParagraph(ctx, &caret) {
        caret
    } else {
        visible_navigation::NextPositionOf(ctx, caret.ToPositionWithAffinity(), Rule::CannotCross)
    };
    let previous =
        visible_navigation::PreviousPositionOf(ctx, next.DeepEquivalent(), Rule::CannotCross);
    if next.DeepEquivalent() == previous.DeepEquivalent() {
        return None;
    }
    let before =
        visible_navigation::PreviousPositionOf(ctx, previous.DeepEquivalent(), Rule::CannotCross);
    if next.IsNull()
        || visible_units_commands::StartOfParagraph(ctx, &next).DeepEquivalent()
            != visible_units_commands::StartOfParagraph(ctx, &before).DeepEquivalent()
    {
        return None;
    }
    Some((
        before.DeepEquivalent().clone(),
        next.DeepEquivalent().clone(),
    ))
}

/// move_commands.cc:65-112. The host supplies resident LayoutBox/viewport facts.
fn VerticalScrollDistance(
    overflow_scrollable: bool,
    editable: bool,
    padding_height: i32,
    visible_height: i32,
    page_overlap_limit: Option<u32>,
) -> i32 {
    if !overflow_scrollable && !editable {
        return 0;
    }
    interaction_scrolling::cc::input::scroll_utils::ScrollUtils::CalculatePageStep(
        padding_height.min(visible_height),
        page_overlap_limit,
    )
}
