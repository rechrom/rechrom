//! Android NDK font_matcher.h and font.h (API 29). Match the actual UTF-16
//! run for fallback, preserving the system's locale, TTC index and axes.
//! Font bytes are still opened by BrowserSystemFontProvider on demand.
use super::{FontVariation, HostFace, SystemFontQuery};
use font_engine::system::FontPresentation;
use std::ffi::{c_char, c_void, CStr, CString};

#[link(name = "android")]
extern "C" {
    fn AFontMatcher_create() -> *mut c_void;
    fn AFontMatcher_destroy(matcher: *mut c_void);
    fn AFontMatcher_setStyle(matcher: *mut c_void, weight: u16, italic: bool);
    fn AFontMatcher_setLocales(matcher: *mut c_void, locales: *const c_char);
    fn AFontMatcher_match(
        matcher: *mut c_void,
        family: *const c_char,
        text: *const u16,
        length: u32,
        run: *mut u32,
    ) -> *mut c_void;
    fn AFont_getFontFilePath(font: *mut c_void) -> *const c_char;
    fn AFont_getWeight(font: *mut c_void) -> u16;
    fn AFont_isItalic(font: *mut c_void) -> bool;
    fn AFont_getCollectionIndex(font: *mut c_void) -> usize;
    fn AFont_getAxisCount(font: *mut c_void) -> usize;
    fn AFont_getAxisTag(font: *mut c_void, index: u32) -> u32;
    fn AFont_getAxisValue(font: *mut c_void, index: u32) -> f32;
    fn AFont_getLocale(font: *mut c_void) -> *const c_char;
    fn AFont_close(font: *mut c_void);
}

pub(super) fn query(query: &SystemFontQuery, base: Option<&HostFace>) -> Vec<HostFace> {
    let (family, weight, italic, locale, text, emoji): (&str, f64, bool, &str, &[u16], bool) =
        match query {
            SystemFontQuery::MatchGeneric {
                generic,
                weight,
                italic,
                locale,
            } => (generic, *weight, *italic, locale, &[0x20], false),
            SystemFontQuery::MatchFamily {
                family,
                weight,
                italic,
                locale,
            } => (family, *weight, *italic, locale, &[0x20], false),
            SystemFontQuery::Fallback {
                text,
                weight,
                italic,
                locale,
                presentation,
                ..
            } => (
                base.map_or("sans-serif", |f| f.family.as_str()),
                *weight,
                *italic,
                locale,
                text,
                *presentation == FontPresentation::Emoji,
            ),
            _ => return Vec::new(),
        };
    if text.is_empty() {
        return Vec::new();
    }
    let name = family.to_ascii_lowercase();
    let generic = match name.as_str() {
        "system-ui" | "ui-sans-serif" | "arial" | "helvetica" | "roboto" | "-webkit-standard" => {
            "sans-serif"
        }
        "ui-serif" | "times new roman" | "times" => "serif",
        "ui-monospace" | "courier" | "courier new" => "monospace",
        other => other,
    };
    let Ok(request) = CString::new(generic) else {
        return Vec::new();
    };
    let locales = if emoji { "und-Zsye" } else { locale };
    let Ok(locales) = CString::new(locales) else {
        return Vec::new();
    };
    unsafe {
        let matcher = AFontMatcher_create();
        if matcher.is_null() {
            return Vec::new();
        }
        AFontMatcher_setStyle(matcher, weight.round().clamp(1., 1000.) as u16, italic);
        if !locales.as_bytes().is_empty() {
            AFontMatcher_setLocales(matcher, locales.as_ptr())
        }
        let font = AFontMatcher_match(
            matcher,
            request.as_ptr(),
            text.as_ptr(),
            text.len() as u32,
            std::ptr::null_mut(),
        );
        AFontMatcher_destroy(matcher);
        if font.is_null() {
            return Vec::new();
        }
        let path = CStr::from_ptr(AFont_getFontFilePath(font))
            .to_string_lossy()
            .into_owned();
        let language = AFont_getLocale(font);
        let locales = if language.is_null() {
            Vec::new()
        } else {
            CStr::from_ptr(language)
                .to_string_lossy()
                .split(',')
                .map(str::to_owned)
                .collect()
        };
        let variations = (0..AFont_getAxisCount(font) as u32)
            .map(|i| FontVariation {
                tag: AFont_getAxisTag(font, i),
                value: AFont_getAxisValue(font, i),
            })
            .collect();
        let color = path.to_ascii_lowercase().contains("emoji");
        let face = HostFace {
            family: generic.to_owned(),
            path,
            index: AFont_getCollectionIndex(font) as u32,
            weight: AFont_getWeight(font) as f64,
            italic: AFont_isItalic(font),
            locales,
            color,
            variations,
            unique_name: String::new(),
        };
        AFont_close(font);
        // Android substitutes its default face for unknown family names.
        // Let CSS try the next family instead of accepting that substitution.
        if matches!(query, SystemFontQuery::MatchFamily { .. })
            && !matches!(
                generic,
                "sans-serif" | "serif" | "monospace" | "cursive" | "fantasy"
            )
            && !generic.starts_with("sans-serif-")
            && !face
                .path
                .to_ascii_lowercase()
                .replace('-', "")
                .contains(&generic.replace([' ', '-'], ""))
        {
            return Vec::new();
        }
        vec![face]
    }
}
