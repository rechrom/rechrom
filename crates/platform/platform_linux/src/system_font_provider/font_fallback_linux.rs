//! Chromium 6c1d401f, ui/gfx/font_fallback_linux.cc:38-56, 441-516
//! and Blink platform/fonts/linux/font_cache_linux.cc:67-139.

use super::{
    fontconfig_matching::MatchFamily, Api, Config, HostFace, LinuxFontHost, OwnedFontSet,
    OwnedPattern,
};
use font_engine::description::{kBoldThreshold, GenericFamilyType};
use font_engine::system::{FontPresentation, SystemFontQuery};
use std::ffi::{c_char, c_int, CString};

impl LinuxFontHost {
    // CachedFontSet::CreateFcFontSetForLocale. Store the set alongside its
    // config. A provider context change drops both, including borrowed charsets.
    unsafe fn FontSetForLocale(
        &mut self,
        api: &'static Api,
        config: Config,
        locale: &str,
    ) -> Option<&OwnedFontSet<'static>> {
        if !self.font_sets.contains_key(locale) {
            let raw = (api.pattern_new)();
            if raw.is_null() {
                return None;
            }
            let pattern = OwnedPattern { api, raw };
            if !locale.is_empty() && !api.AddString(pattern.raw, c"lang", locale) {
                return None;
            }
            (api.add_bool)(pattern.raw, c"scalable".as_ptr(), 1);
            (api.substitute)(config, pattern.raw, 0);
            (api.defaults)(pattern.raw);
            if locale.is_empty() {
                (api.pattern_del)(pattern.raw, c"lang".as_ptr());
            }
            let mut result = 0;
            let raw = (api.font_sort)(config, pattern.raw, 0, std::ptr::null_mut(), &mut result);
            if raw.is_null() {
                return None;
            }
            self.font_sets
                .insert(locale.to_owned(), OwnedFontSet { api, raw });
        }
        self.font_sets.get(locale)
    }

    pub(super) unsafe fn Fallback(
        &mut self,
        api: &'static Api,
        config: Config,
        query: &SystemFontQuery,
        base: Option<&HostFace>,
    ) -> Vec<HostFace> {
        let SystemFontQuery::Fallback {
            text,
            locale,
            weight,
            italic,
            presentation,
            generic_family,
            ..
        } = query
        else {
            return Vec::new();
        };
        if !weight.is_finite() {
            return Vec::new();
        }
        let mut faces = Vec::new();
        let mut admit = |mut face: HostFace| {
            if !locale.is_empty() {
                face.locales.push(locale.clone());
            }
            if !faces.contains(&face) {
                faces.push(face);
            }
        };
        // The iterator can request a priority face followed by text fallback
        // in a single host request. Blink uses FAMILY as the color emoji hint.
        if *presentation == FontPresentation::Emoji && !text.is_empty() {
            if let Some(face) = self
                .FontSetForLocale(api, config, "und-zsye")
                .and_then(|set| set.GetFallbackFontForChar(0x1f46a))
            {
                admit(face);
            }
        }
        let fonts = self.FontSetForLocale(api, config, locale);
        let mut seen = std::collections::HashSet::new();
        for character in char::decode_utf16(text.iter().copied())
            .flatten()
            .map(u32::from)
        {
            if matches!(character, 0x200c..=0x200d | 0xfe00..=0xfe0f | 0xe0100..=0xe01ef)
                || !seen.insert(character)
            {
                continue;
            }
            let regular = if *italic || *weight >= f64::from(kBoldThreshold.ToFloat()) {
                base.and_then(|face| {
                    MatchFamily(api, config, &face.family, 400., false, Some(character))
                })
            } else {
                None
            };
            let candidate = regular
                .or_else(|| fonts.and_then(|set| set.GetFallbackFontForChar(character)))
                .or_else(|| {
                    // GetLastResortFallbackFont (font_cache_skia.cc:146-174).
                    // Resolve the raw generic without reapplying script preferences.
                    [GetFallbackFontFamily(*generic_family), "sans", "Arial"]
                        .into_iter()
                        .find_map(|family| {
                            MatchFamily(api, config, family, *weight, *italic, Some(character))
                        })
                });
            if let Some(face) = candidate {
                admit(face);
            }
        }
        faces
    }
}

impl OwnedFontSet<'_> {
    unsafe fn GetFallbackFontForChar(&self, character: u32) -> Option<HostFace> {
        unsafe extern "C" {
            fn access(path: *const c_char, mode: c_int) -> c_int;
        }
        for i in 0..(*self.raw).count.max(0) as usize {
            let pattern = *(*self.raw).fonts.add(i);
            if !self.api.HasGlyph(pattern, character) {
                continue;
            }
            let Some(face) = self.api.Face(pattern) else {
                continue;
            };
            let path = CString::new(face.path.as_str()).ok()?;
            if access(path.as_ptr(), 4 /* R_OK */) != 0 {
                continue;
            }
            // gfx selects just the first covering face. A web container may
            // win that query but cannot be opened as a native SFNT typeface.
            // A failed platform face advances Blink to last resort.
            return self.api.HasNativeWrapper(pattern).then_some(face);
        }
        None
    }
}

// Blink platform/fonts/alternate_font_family.h:106-125.
fn GetFallbackFontFamily(generic: GenericFamilyType) -> &'static str {
    use GenericFamilyType::*;
    match generic {
        kSansSerifFamily => "sans-serif",
        kSerifFamily => "serif",
        kMonospaceFamily => "monospace",
        kCursiveFamily => "cursive",
        kFantasyFamily => "fantasy",
        _ => "",
    }
}
