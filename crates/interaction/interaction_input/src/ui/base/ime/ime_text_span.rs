// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: ui/base/ime/ime_text_span.h (struct ImeTextSpan)
//! The browser's IME text span value (`ui::ImeTextSpan`), carried by the
//! host composition and commit input. Blink converts it to its core
//! `ImeTextSpan` in `ImeTextSpanVectorBuilder::Build`
//! (core/editing/ime/ime_text_span_vector_builder.cc) on entry to
//! `InputMethodController::SetComposition` / `CommitText`.

/// ui::ImeTextSpan::Type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Type {
    /// Creates a composition marker.
    #[default]
    kComposition,
    /// Creates a suggestion marker that isn't cleared after the user picks a
    /// replacement.
    kSuggestion,
    /// Creates a suggestion marker that is cleared after the user picks a
    /// replacement, and will be ignored if added to an element with
    /// spellcheck="false" set.
    kMisspellingSuggestion,
    /// Creates an autocorrect marker that isn't cleared by itself.
    kAutocorrect,
    /// Creates a grammar marker that isn't cleared after the user picks a
    /// replacement.
    kGrammarSuggestion,
}

/// ui::ImeTextSpan::Thickness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Thickness {
    kNone,
    #[default]
    kThin,
    kThick,
}

/// ui::ImeTextSpan::UnderlineStyle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnderlineStyle {
    kNone,
    #[default]
    kSolid,
    kDot,
    kDash,
    kSquiggle,
}

/// SkColor: 32-bit ARGB.
pub type SkColor = u32;
pub const SK_COLOR_TRANSPARENT: SkColor = 0;

/// ui::ImeTextSpan. Offsets are UTF-16 code units within the composition
/// (or committed) text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImeTextSpan {
    pub r#type: Type,
    pub start_offset: u32,
    pub end_offset: u32,
    pub underline_color: SkColor,
    pub thickness: Thickness,
    pub underline_style: UnderlineStyle,
    pub text_color: SkColor,
    pub background_color: SkColor,
    pub suggestion_highlight_color: SkColor,
    pub remove_on_finish_composing: bool,
    pub interim_char_selection: bool,
    pub should_hide_suggestion_menu: bool,
    pub suggestions: Vec<String>,
}

impl Default for ImeTextSpan {
    // ime_text_span.h: ImeTextSpan(Type type = Type::kComposition,
    // size_t start_offset = 0, size_t end_offset = 0,
    // Thickness thickness = Thickness::kThin,
    // UnderlineStyle underline_style = UnderlineStyle::kSolid,
    // SkColor background_color = SK_ColorTRANSPARENT,
    // SkColor suggestion_highlight_color = SK_ColorTRANSPARENT,
    // const std::vector<std::string>& suggestions = {}); the member
    // initializers leave underline_color and text_color transparent.
    fn default() -> Self {
        Self {
            r#type: Type::kComposition,
            start_offset: 0,
            end_offset: 0,
            underline_color: SK_COLOR_TRANSPARENT,
            thickness: Thickness::kThin,
            underline_style: UnderlineStyle::kSolid,
            text_color: SK_COLOR_TRANSPARENT,
            background_color: SK_COLOR_TRANSPARENT,
            suggestion_highlight_color: SK_COLOR_TRANSPARENT,
            remove_on_finish_composing: false,
            interim_char_selection: false,
            should_hide_suggestion_menu: false,
            suggestions: Vec::new(),
        }
    }
}
