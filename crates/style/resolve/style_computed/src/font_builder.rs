// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use layout_style::style::computed_style::ComputedStyleBuilder;

// cpp: platform/fonts/font_data.cc:33; generated computed_style_base.h SetFont (no source lines).
// This document assembly runs before Layout's font-resolver scope. Its complete
// FontDescription is installed in an actual Font; layout binds font data from
// the frame's FontCache (its FontEngineHandle) before using font metrics. No metric-dependent CSS unit is
// admitted while the description-only font is present.
pub fn StageFontDescription(
    builder: &mut ComputedStyleBuilder,
    description: &font_engine::description::FontDescription,
) {
    // FontBuilder marks language override dirty independently of the source's
    // FontDescription equality, which does not compare language_override_.
    // font_builder.cc:577-582 also compares palette owner pointers even when
    // font_description.cc:154 ValuesEquivalent sees equal palette values.
    if builder.GetFontDescription() != description
        || builder.GetFontDescription().FontLanguageOverride() != description.FontLanguageOverride()
        || builder.GetFontDescription().GetFontPalette() != description.GetFontPalette()
    {
        builder.SetFont(foundation::Member::from_ptr(
            foundation::MakeGarbageCollected(font_engine::description::Font::new(
                description.clone(),
            )),
        ));
    }
}
