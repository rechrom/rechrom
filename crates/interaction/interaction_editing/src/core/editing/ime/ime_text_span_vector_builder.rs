// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/ime/ime_text_span_vector_builder.cc
//! WebFrameWidgetImpl::ImeSetComposition / ImeCommitText build Blink's
//! ImeTextSpans from the browser's `ui::ImeTextSpan`s before entering
//! InputMethodController::SetComposition / CommitText.
use super::ime_text_span::ImeTextSpan;
use interaction_input::ui::base::ime::ime_text_span::ImeTextSpan as UiImeTextSpan;

/// ImeTextSpanVectorBuilder::Build: one ImeTextSpan(const ui::ImeTextSpan&)
/// per browser span, in order.
pub fn Build(ime_text_spans: &[UiImeTextSpan]) -> Vec<ImeTextSpan> {
    let mut result = Vec::with_capacity(ime_text_spans.len());
    for span in ime_text_spans {
        result.push(ImeTextSpan::FromUi(span));
    }
    result
}
