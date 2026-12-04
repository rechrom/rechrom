//! Chromium text-transform environment. Hyphenation and phrase breaking are
//! text_break resolvers over the layout input's embedder providers.
//!
//! These callbacks feed inline shaping and line breaking. Keeping them in
//! `layout_algo_inline` makes provider and validation costs directly visible
//! without emitting per-word trace events.

#![allow(non_snake_case)]

use super::*;

// cpp: layoutng/internal/boundary/layout_boundary.cc:472-497
#[inline(never)]
fn TransformWithProvider(
    provider: Option<&dyn TextTransformProvider>,
    transform: TextTransform,
    locale: &str,
    text: &[u16],
    previous_character: u16,
    mut append_offset: impl FnMut(u32, u32),
) -> Vec<u16> {
    let Some(provider) = provider else {
        panic!("text-transform requires ConstraintSpace.text_transform");
    };
    let output = provider.Transform(transform, locale, text, previous_character);
    let mut previous_source = 0;
    let mut previous_target = 0;
    for entry in &output.offset_map {
        if entry.source > text.len()
            || entry.target > output.text.len()
            || entry.source < previous_source
            || entry.target < previous_target
        {
            panic!("TextTransformProvider returned an invalid offset map");
        }
        append_offset(entry.source as u32, entry.target as u32);
        previous_source = entry.source;
        previous_target = entry.target;
    }
    if text.len() != output.text.len() && output.offset_map.is_empty() {
        panic!("TextTransformProvider must map length-changing edits");
    }
    output.text
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:460-471
// cpp: layoutng/internal/boundary/layout_boundary.cc:498-503
pub(super) struct InputTextTransformResolver {
    provider_: Option<Arc<dyn TextTransformProvider>>,
}

impl InputTextTransformResolver {
    pub(super) fn new(provider: Option<Arc<dyn TextTransformProvider>>) -> Self {
        Self {
            provider_: provider,
        }
    }
}

impl TextTransformResolver for InputTextTransformResolver {
    fn Transform(
        &self,
        transform: ETextTransform,
        locale: &AtomicString,
        text: &BlinkString,
        previous_character: u16,
        mut offset_map: Option<&mut TextOffsetMap>,
    ) -> BlinkString {
        let input: Vec<u16> = text.Span16().unwrap_or_default().to_vec();
        let output = TransformWithProvider(
            self.provider_.as_deref(),
            TextTransform(transform.bits()),
            &locale.Utf8(),
            &input,
            previous_character,
            |source, target| {
                if let Some(offset_map) = offset_map.as_deref_mut() {
                    offset_map.Append(source, target);
                }
            },
        );
        BlinkString::from_utf16(&output)
    }
}
