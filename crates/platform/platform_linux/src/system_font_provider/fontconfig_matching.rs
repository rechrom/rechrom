/*
 * Copyright 2009-2015 Google Inc.
 *
 * Use of this source code is governed by a BSD-style license that can be
 * found in the LICENSE file.
 */
// Skia cacf77bdba7ba7df8ea7236d7e14b08c658ff368, pinned by Chromium
// 6c1d401f. src/ports/SkFontConfigInterface_direct.cpp:161-349,554-700.
// FontServiceApp::MatchFamilyName uses this interface on Linux.

use super::{Api, Config, FontconfigWeight, HostFace, OwnedFontSet, OwnedPattern, Pattern};

/// The first class that lists a name wins, including for CJK substitutes
/// shared by multiple classes in Skia's table.
fn FontEquivClass(name: &str) -> Option<usize> {
    const CLASSES: &[&[&str]] = &[
        &["Arial", "Arimo", "Liberation Sans"],
        &["Times New Roman", "Tinos", "Liberation Serif"],
        &["Courier New", "Cousine", "Liberation Mono"],
        &["Symbol", "Symbol Neu"],
        &[
            "MS PGothic",
            "ＭＳ Ｐゴシック",
            "Noto Sans CJK JP",
            "IPAPGothic",
            "MotoyaG04Gothic",
        ],
        &[
            "MS Gothic",
            "ＭＳ ゴシック",
            "Noto Sans Mono CJK JP",
            "IPAGothic",
            "MotoyaG04GothicMono",
        ],
        &[
            "MS PMincho",
            "ＭＳ Ｐ明朝",
            "Noto Serif CJK JP",
            "IPAPMincho",
            "MotoyaG04Mincho",
        ],
        &[
            "MS Mincho",
            "ＭＳ 明朝",
            "Noto Serif CJK JP",
            "IPAMincho",
            "MotoyaG04MinchoMono",
        ],
        &[
            "Simsun",
            "宋体",
            "Noto Serif CJK SC",
            "MSung GB18030",
            "Song ASC",
        ],
        &[
            "NSimsun",
            "新宋体",
            "Noto Serif CJK SC",
            "MSung GB18030",
            "N Song ASC",
        ],
        &[
            "Simhei",
            "黑体",
            "Noto Sans CJK SC",
            "MYingHeiGB18030",
            "MYingHeiB5HK",
        ],
        &["PMingLiU", "新細明體", "Noto Serif CJK TC", "MSung B5HK"],
        &["MingLiU", "細明體", "Noto Serif CJK TC", "MSung B5HK"],
        &[
            "PMingLiU_HKSCS",
            "新細明體_HKSCS",
            "Noto Serif CJK TC",
            "MSung B5HK",
        ],
        &[
            "MingLiU_HKSCS",
            "細明體_HKSCS",
            "Noto Serif CJK TC",
            "MSung B5HK",
        ],
        &["Cambria", "Caladea"],
        &["Calibri", "Carlito"],
    ];
    CLASSES
        .iter()
        .position(|class| class.iter().any(|n| n.eq_ignore_ascii_case(name)))
}

struct FamilyMatch<'a> {
    requested: &'a str,
    configured: String,
    class: Option<usize>,
    allow_fallback: bool,
}

impl FamilyMatch<'_> {
    unsafe fn Accept(&self, api: &Api, candidate: Pattern) -> Option<HostFace> {
        if self.allow_fallback {
            return api.Face(candidate);
        }
        for i in 0..255 {
            let name = api.String(candidate, c"family", i)?;
            if self.requested.eq_ignore_ascii_case(&name)
                || self.configured.eq_ignore_ascii_case(&name)
                || (self.class.is_some() && self.class == FontEquivClass(&name))
            {
                return api.Face(candidate);
            }
        }
        None
    }
}

/// Fontconfig appends the default family even for unknown names. Only the
/// first family after configuration is a substitute for the requested name.
pub(super) unsafe fn MatchFamily(
    api: &Api,
    config: Config,
    requested: &str,
    weight: f64,
    italic: bool,
    character: Option<u32>,
) -> Option<HostFace> {
    if !weight.is_finite() || requested.len() > 2048 {
        return None;
    }
    let raw = (api.pattern_new)();
    if raw.is_null() {
        return None;
    }
    let owned = OwnedPattern { api, raw };
    let pattern = owned.raw;
    if !requested.is_empty() && !api.AddString(pattern, c"family", requested) {
        return None;
    }
    // MatchFamilyName uses family and style only. A fallback coverage
    // check must not change which face the family lookup selects.
    api.AddString(pattern, c"fontwrapper", "SFNT");
    (api.add_double)(pattern, c"weight".as_ptr(), FontconfigWeight(weight));
    (api.add_integer)(pattern, c"slant".as_ptr(), if italic { 100 } else { 0 });
    (api.add_bool)(pattern, c"scalable".as_ptr(), 1);
    (api.substitute)(config, pattern, 0);
    (api.defaults)(pattern);
    let usable = |candidate| {
        api.HasNativeWrapper(candidate) && character.is_none_or(|c| api.HasGlyph(candidate, c))
    };
    let matcher = FamilyMatch {
        requested,
        configured: api.String(pattern, c"family", 0).unwrap_or_default(),
        class: FontEquivClass(requested),
        allow_fallback: requested.is_empty()
            || ["sans", "serif", "monospace"]
                .iter()
                .any(|n| n.eq_ignore_ascii_case(requested)),
    };
    let mut result = 0;
    let raw = (api.font_match)(config, pattern, &mut result);
    if !raw.is_null() {
        let direct = OwnedPattern { api, raw };
        if let Some(face) = matcher.Accept(api, direct.raw) {
            return usable(direct.raw).then_some(face);
        }
    }
    // A direct match can hide an acceptable family later in the list.
    // Keep all faces, even when an earlier font covers the same characters.
    let raw = (api.font_sort)(config, pattern, 0, std::ptr::null_mut(), &mut result);
    if raw.is_null() {
        return None;
    }
    let set = OwnedFontSet { api, raw };
    for i in 0..(*set.raw).count.max(0) as usize {
        let candidate = *(*set.raw).fonts.add(i);
        if let Some(face) = matcher.Accept(api, candidate) {
            return usable(candidate).then_some(face);
        }
    }
    None
}

// ui/linux/fallback_linux_ui.cc:54-72 and ui/gfx/font_render_params_linux.cc.
// Without a toolkit the default UI family comes from a normal-weight 12 px
// query with no family. The actual CSS weight and style are applied later.
pub(super) unsafe fn SystemFontFamily(api: &Api, config: Config) -> Option<String> {
    let raw = (api.pattern_new)();
    if raw.is_null() {
        return None;
    }
    let pattern = OwnedPattern { api, raw };
    (api.add_bool)(pattern.raw, c"scalable".as_ptr(), 1);
    api.AddString(pattern.raw, c"fontwrapper", "SFNT");
    (api.add_double)(pattern.raw, c"pixelsize".as_ptr(), 12.);
    (api.add_integer)(pattern.raw, c"slant".as_ptr(), 0);
    (api.add_integer)(pattern.raw, c"weight".as_ptr(), 80);
    (api.substitute)(config, pattern.raw, 0);
    (api.defaults)(pattern.raw);
    let mut result = 0;
    let raw = (api.font_match)(config, pattern.raw, &mut result);
    if raw.is_null() {
        return None;
    }
    let matched = OwnedPattern { api, raw };
    api.String(matched.raw, c"family", 0)
}
