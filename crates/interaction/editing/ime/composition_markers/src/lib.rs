// Copyright (C) 2004, 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/ime/input_method_controller.cc:810-887,1370-1375,2051-2060
//! Apply one composition update to the original document marker controller.
//! The caller publishes ranges and invalidates paint after releasing Layout.
#![allow(non_snake_case, non_camel_case_types)]

mod spans;
use dom::DOMStaticRange;
use interaction_editing_core::core::editing::{
    editing_position_context::{EditingPositionContext, RangePositions},
    markers::{
        document_marker_controller::{
            DocumentMarkerController, MarkerEffect, MarkerType, MarkerTypes,
        },
        styleable_marker::{StyleableMarker, SuggestionType},
    },
};
pub use spans::{Build, ImeTextSpan, Type as ImeSpanType};

pub type CompositionMarkerEffect = MarkerEffect<u64>;
pub struct CompositionMarkerContext<'a> {
    pub positions: &'a EditingPositionContext<'a>,
    pub markers: &'a DocumentMarkerController<u64>,
}

pub enum CompositionMarkerUpdate<'a> {
    ReplaceComposition(Option<DOMStaticRange>),
    RemoveSuggestionsOnFinish(DOMStaticRange),
    RemoveAutocorrect,
    AddImeSpans {
        root: u64,
        offset: usize,
        spans: &'a [ImeTextSpan],
    },
}

// Kept: a page may replace the IME's underline and suggestion policy while
// keeping the native live range, event queue and editor transaction.
pub trait ICompositionMarkerEngine {
    fn Update(
        &self,
        ctx: &CompositionMarkerContext<'_>,
        update: CompositionMarkerUpdate<'_>,
    ) -> Vec<CompositionMarkerEffect>;
}

pub struct CompositionMarkerEngine;

impl ICompositionMarkerEngine for CompositionMarkerEngine {
    fn Update(
        &self,
        ctx: &CompositionMarkerContext<'_>,
        update: CompositionMarkerUpdate<'_>,
    ) -> Vec<CompositionMarkerEffect> {
        let positions = ctx.positions;
        let markers = ctx.markers;
        match update {
            CompositionMarkerUpdate::ReplaceComposition(range) => {
                let mut effects =
                    markers.RemoveMarkersOfTypes(MarkerTypes::Single(MarkerType::Composition));
                if let Some(range) = range {
                    let (start, end) = RangePositions(range);
                    effects.extend(markers.AddCompositionMarker(
                        positions,
                        &start,
                        &end,
                        &StyleableMarker::default(),
                    ));
                }
                effects
            }
            CompositionMarkerUpdate::RemoveSuggestionsOnFinish(range) => {
                let (start, end) = RangePositions(range);
                markers.RemoveSuggestionMarkerInRangeOnFinish(positions, &start, &end)
            }
            CompositionMarkerUpdate::RemoveAutocorrect => {
                markers.RemoveSuggestionMarkerByType(SuggestionType::Autocorrect)
            }
            CompositionMarkerUpdate::AddImeSpans {
                root,
                offset,
                spans,
            } => AddImeTextSpans(positions, markers, spans, &root, offset),
        }
    }
}

// Source: input_method_controller.cc:810-887. Marker storage and invalidation
// stay with the original DocumentMarkerController; the host only supplies the
// live PlainTextRange and spellcheck leaves.
fn AddImeTextSpans(
    context: &EditingPositionContext<'_>,
    markers: &DocumentMarkerController<u64>,
    spans: &[spans::ImeTextSpan],
    root: &u64,
    offset: usize,
) -> Vec<CompositionMarkerEffect> {
    use interaction_editing_core::core::editing::markers::styleable_marker::{
        ImeTextSpanUnderlineStyle, SuggestionMarkerProperties, SuggestionType,
    };
    use spans::Type;
    let mut effects = Vec::new();
    for span in spans {
        let (Some(start), Some(end)) = (
            offset.checked_add(span.StartOffset()),
            offset.checked_add(span.EndOffset()),
        ) else {
            continue;
        };
        if span.kind == Type::kComposition {
            let mut style = span.style.clone();
            if span.interim_char_selection {
                style.underline_style = ImeTextSpanUnderlineStyle::Solid;
            }
            if context.IsTextControl(root) {
                effects.extend(markers.AddTextControlCompositionMarker(*root, start, end, style));
            } else if let Some((start, end)) = context.ImeSpanRange(root, start, end) {
                effects.extend(markers.AddCompositionMarker(context, &start, &end, &style));
            }
            continue;
        }
        let Some((start, end)) = context.ImeSpanRange(root, start, end) else {
            continue;
        };
        match span.kind {
            Type::kPreviewStylusGesture => effects.extend(markers.AddPreviewStylusGestureMarker(
                context,
                &start,
                &end,
                span.style.background_color,
            )),
            kind => {
                let kind = match kind {
                    Type::kAutocorrect => SuggestionType::Autocorrect,
                    Type::kGrammarSuggestion => SuggestionType::Grammar,
                    Type::kMisspellingSuggestion => SuggestionType::Misspelling,
                    Type::kSuggestion => SuggestionType::NotMisspelling,
                    _ => unreachable!(),
                };
                if kind == SuggestionType::Misspelling && !context.SpellCheckingEnabledAt(&start) {
                    continue;
                }
                if kind == SuggestionType::Grammar {
                    let flat = context.FlatContext();
                    let flat_start = context.ToFlatTreePosition(&flat, &start);
                    let flat_end = context.ToFlatTreePosition(&flat, &end);
                    if !markers
                        .MarkersIntersectingRange(
                            &flat,
                            &flat_start,
                            &flat_end,
                            MarkerTypes::Single(MarkerType::Spelling),
                        )
                        .is_empty()
                    {
                        continue;
                    }
                }
                effects.extend(markers.AddSuggestionMarker(
                    context,
                    &start,
                    &end,
                    &SuggestionMarkerProperties {
                        style: span.style.clone(),
                        kind,
                        remove_on_finish_composing: span.remove_on_finish_composing,
                        suggestions: span.suggestions.clone(),
                        highlight_color: span.suggestion_highlight_color,
                        hide_suggestion_menu: span.should_hide_suggestion_menu,
                    },
                ));
            }
        }
    }
    effects
}
