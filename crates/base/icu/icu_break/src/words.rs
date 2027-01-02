//! UTF-16 word segmentation and the per-page editing locale.
use std::{ffi::CString, sync::Arc};
use icu_properties::{props::Script, CodePointMapData};
use icu_segmenter::{options::WordType, WordSegmenter, WordSegmenterBorrowed};
use unicode_segmentation::UnicodeSegmentation;

/// The editing locale travels with its Page's word iterator factory.
#[derive(Clone)]
pub struct TextBreakLocale {
    pub locale: CString,
    pub word_break: Arc<dyn WordBreakProvider>,
}

impl Default for TextBreakLocale {
    fn default() -> Self {
        Self {
            locale: CString::default(),
            word_break: if cfg!(target_arch = "wasm32") {
                Arc::new(UnicodeWordBreakProvider)
            } else {
                Arc::new(IcuWordBreakProvider)
            },
        }
    }
}

impl std::fmt::Debug for TextBreakLocale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextBreakLocale")
            .field("locale", &self.locale)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordKind {
    None,
    Letter,
    Number,
}

pub trait WordBreakProvider: Send + Sync {
    /// Report each segment's end in UTF-16 code units and kind, in order.
    /// Include whitespace and punctuation as segments of kind None.
    fn segments(&self, locale: &str, text: &[u16], emit: &mut dyn FnMut(usize, WordKind));
}

pub struct IcuWordBreakProvider;
pub struct UnicodeWordBreakProvider;

impl WordBreakProvider for IcuWordBreakProvider {
    fn segments(&self, _: &str, text: &[u16], emit: &mut dyn FnMut(usize, WordKind)) {
        segments(WordSegmenter::new_auto(Default::default()), text, emit)
    }
}

impl WordBreakProvider for UnicodeWordBreakProvider {
    fn segments(&self, _: &str, text: &[u16], emit: &mut dyn FnMut(usize, WordKind)) {
        // The portable preset has no word dictionary or neural model.
        // Use UAX #29 in CJK runs so double-click does not select a paragraph.
        let mut start = 0;
        segments(
            WordSegmenter::new_for_non_complex_scripts(Default::default()),
            text,
            &mut |end, kind| {
                let span = &text[start..end];
                let first = char::decode_utf16(span.iter().copied())
                    .next()
                    .and_then(Result::ok);
                if span.len() > 1
                    && first.is_some_and(|ch| {
                        matches!(
                            CodePointMapData::<Script>::new().get(ch),
                            Script::Han | Script::Hiragana | Script::Katakana
                        )
                    })
                {
                    let mut pos = start;
                    for word in String::from_utf16_lossy(span).split_word_bounds() {
                        pos += word.encode_utf16().count();
                        emit(
                            pos,
                            if word.unicode_words().next().is_some() {
                                WordKind::Letter
                            } else {
                                WordKind::None
                            },
                        );
                    }
                } else {
                    emit(end, kind);
                }
                start = end;
            },
        );
    }
}

fn segments(
    segmenter: WordSegmenterBorrowed<'_>,
    text: &[u16],
    emit: &mut dyn FnMut(usize, WordKind),
) {
    let mut iter = segmenter.segment_utf16(text);
    while let Some(end) = iter.next() {
        if end != 0 {
            emit(
                end,
                match iter.word_type() {
                    WordType::Number => WordKind::Number,
                    WordType::Letter => WordKind::Letter,
                    _ => WordKind::None,
                },
            );
        }
    }
}
