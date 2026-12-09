//! Chromium suggestion/text_suggestion_controller.cc:78-103,215-254,565-599.
use crate::core::editing::editing_position_context::EditingPositionContext;
#[allow(unused_imports)]
use crate::core::editing::{
    position::{PositionDOM as _, PositionTree as _},
    position_conversion::PositionTreeScope as _,
};
use super::{
    ephemeral_range::EphemeralRange,
    markers::document_marker_controller::{
        DocumentMarker, DocumentMarkerController, MarkerType, MarkerTypes,
    },
    position::Position,
    position_iterator::{NextGraphemePosition, PreviousGraphemePosition},
};
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub struct TextSuggestionControllerState {
    pub is_suggestion_menu_open: Cell<bool>,
}
// TextSuggestionController::text_suggestion_host_ (mojom::blink::
// TextSuggestionHost) is not translated: the browser binds its receiver only
// on Android (content/browser/browser_interface_binders.cc), so on the
// supported desktop platforms StartSuggestionMenuTimer reaches no host.
pub fn ComputeRangeSurroundingCaret(
    context: &EditingPositionContext<'_>,
    caret: &Position<u64>,
) -> EphemeralRange<u64> {
    let offset = caret.ComputeOffsetInContainerNode(context);
    if let Some(text) = caret
        .ComputeContainerNode(context)
        .filter(|n| context.IsText(n))
    {
        if offset != 0 && Some(offset) != context.CharacterDataLength(&text) {
            return EphemeralRange::new(
                Position::new(text.clone(), offset - 1),
                Position::new(text, offset + 1),
            );
        }
    }
    let previous = PreviousGraphemePosition(context, caret);
    let next = NextGraphemePosition(context, caret);
    EphemeralRange::new(
        if previous.IsNull() {
            caret.clone()
        } else {
            previous
        },
        if next.IsNull() { caret.clone() } else { next },
    )
}
pub fn FirstMarkerIntersectingRange(
    context: &EditingPositionContext<'_>,
    markers: &DocumentMarkerController<u64>,
    range: &EphemeralRange<u64>,
    types: MarkerTypes,
) -> Option<(u64, Rc<DocumentMarker>)> {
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
        if let Some(marker) =
            markers.FirstMarkerIntersectingOffsetRange(context, &node, a, b, types)
        {
            return Some((node, marker));
        }
    }
    None
}
pub fn HasPotentialSuggestionTap(
    context: &EditingPositionContext<'_>,
    markers: &DocumentMarkerController<u64>,
    caret: &Position<u64>,
) -> bool {
    let types = MarkerTypes::Misspelling().Union(MarkerTypes::Single(MarkerType::Suggestion));
    let range = ComputeRangeSurroundingCaret(context, caret);
    FirstMarkerIntersectingRange(context, markers, &range, types).is_some_and(|(_, marker)| {
        marker
            .Suggestion()
            .is_none_or(|s| !s.Suggestions().is_empty())
    })
}
