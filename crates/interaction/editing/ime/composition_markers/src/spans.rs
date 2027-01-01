// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/ime/ime_text_span.h:40-120
// Source: third_party/blink/renderer/core/editing/ime/ime_text_span.cc:32-68
use foundation::Color;
use interaction_editing_core::core::editing::markers::styleable_marker::{
    ImeTextSpanThickness, ImeTextSpanUnderlineStyle, StyleableMarker,
};
use interaction_input::ui::base::ime::ime_text_span::ImeTextSpan as UiImeTextSpan;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    kComposition,
    kSuggestion,
    kMisspellingSuggestion,
    kAutocorrect,
    kGrammarSuggestion,
    kPreviewStylusGesture,
}

#[derive(Clone, Debug)]
pub struct ImeTextSpan {
    pub kind: Type,
    start_offset: usize,
    end_offset: usize,
    pub style: StyleableMarker,
    pub suggestion_highlight_color: Color,
    pub remove_on_finish_composing: bool,
    pub interim_char_selection: bool,
    // Host IME values cross the input queue before the document sequence owns
    // them. Retain immutable UTF-16 owners through marker publication.
    pub suggestions: Vec<Arc<[u16]>>,
    pub should_hide_suggestion_menu: bool,
}
impl ImeTextSpan {
    pub fn new(kind: Type, start: usize, end: usize, style: StyleableMarker) -> Self {
        let start_offset = start.min(usize::MAX - 1);
        Self {
            kind,
            start_offset,
            end_offset: end.max(start_offset + 1),
            style,
            suggestion_highlight_color: Color::kTransparent,
            remove_on_finish_composing: false,
            interim_char_selection: false,
            suggestions: Vec::new(),
            should_hide_suggestion_menu: false,
        }
    }
    pub fn StartOffset(&self) -> usize {
        self.start_offset
    }
    pub fn EndOffset(&self) -> usize {
        self.end_offset
    }

    /// ImeTextSpan::ImeTextSpan(const ui::ImeTextSpan&) (ime_text_span.cc,
    /// after the anonymous-namespace ConvertUiTypeToType,
    /// ConvertUiThicknessToThickness and ConvertUiUnderlineToUnderline): the
    /// browser's span delegates to the main constructor with its colors read
    /// as Color::FromSkColor and its std::string suggestions as Strings.
    pub fn FromUi(span: &UiImeTextSpan) -> Self {
        use interaction_input::ui::base::ime::ime_text_span::{
            Thickness as UiThickness, Type as UiType, UnderlineStyle as UiUnderline,
        };
        let kind = match span.r#type {
            UiType::kComposition => Type::kComposition,
            UiType::kSuggestion => Type::kSuggestion,
            UiType::kMisspellingSuggestion => Type::kMisspellingSuggestion,
            UiType::kAutocorrect => Type::kAutocorrect,
            UiType::kGrammarSuggestion => Type::kGrammarSuggestion,
        };
        let thickness = match span.thickness {
            UiThickness::kNone => ImeTextSpanThickness::None,
            UiThickness::kThin => ImeTextSpanThickness::Thin,
            UiThickness::kThick => ImeTextSpanThickness::Thick,
        };
        let underline_style = match span.underline_style {
            UiUnderline::kNone => ImeTextSpanUnderlineStyle::None,
            UiUnderline::kSolid => ImeTextSpanUnderlineStyle::Solid,
            UiUnderline::kDot => ImeTextSpanUnderlineStyle::Dot,
            UiUnderline::kDash => ImeTextSpanUnderlineStyle::Dash,
            UiUnderline::kSquiggle => ImeTextSpanUnderlineStyle::Squiggle,
        };
        let mut result = Self::new(
            kind,
            span.start_offset as usize,
            span.end_offset as usize,
            StyleableMarker {
                underline_color: Color::FromRGBA32(span.underline_color),
                thickness,
                underline_style,
                text_color: Color::FromRGBA32(span.text_color),
                background_color: Color::FromRGBA32(span.background_color),
            },
        );
        result.suggestion_highlight_color = Color::FromRGBA32(span.suggestion_highlight_color);
        result.remove_on_finish_composing = span.remove_on_finish_composing;
        result.interim_char_selection = span.interim_char_selection;
        result.should_hide_suggestion_menu = span.should_hide_suggestion_menu;
        // ConvertStdVectorOfStdStringsToVectorOfStrings.
        result.suggestions = span
            .suggestions
            .iter()
            .map(|suggestion| Arc::from(suggestion.encode_utf16().collect::<Vec<u16>>()))
            .collect();
        result
    }
}

// Source: third_party/blink/renderer/core/editing/ime/ime_text_span_vector_builder.cc
/// ImeTextSpanVectorBuilder::Build: one ImeTextSpan(const ui::ImeTextSpan&)
/// per browser span, in order.
pub fn Build(ime_text_spans: &[UiImeTextSpan]) -> Vec<ImeTextSpan> {
    let mut result = Vec::with_capacity(ime_text_spans.len());
    for span in ime_text_spans {
        result.push(ImeTextSpan::FromUi(span));
    }
    result
}
