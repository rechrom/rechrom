//! On-demand CoreText discovery at the browser's host boundary.
//!
//! Give Skia the selected CTFont when opening the face. FontEngine
//! uses only its metadata and bytes. See Chromium 6c1d401fcca5,
//! third_party/blink/renderer/platform/fonts/mac/font_cache_mac.mm:127-183,
//! 199-278,313-373 and font_fallback_iterator.cc:242-284.
#![allow(non_snake_case)]

use font_engine::{
    description::FontVariation,
    system::{FontPresentation, SystemFontQuery},
};
use platform::font::HostFace;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::ptr;

type Ref = *const c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Range {
    location: isize,
    length: isize,
}

#[cfg_attr(
    target_vendor = "apple",
    link(name = "CoreFoundation", kind = "framework")
)]
extern "C" {
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFURLGetTypeID() -> usize;
    #[cfg(target_vendor = "apple")]
    fn CFDataGetLength(data: Ref) -> isize;
    #[cfg(target_vendor = "apple")]
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFCharacterSetIsLongCharacterMember(set: Ref, character: u32) -> bool;
    fn CFStringCreateWithCharacters(allocator: Ref, chars: *const u16, count: isize) -> Ref;
    fn CFStringGetLength(string: Ref) -> isize;
    fn CFStringGetCharacters(string: Ref, range: Range, buffer: *mut u16);
    fn CFNumberCreate(allocator: Ref, kind: isize, value: Ref) -> Ref;
    fn CFNumberGetValue(number: Ref, kind: isize, value: *mut c_void) -> bool;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFDictionaryGetCount(dictionary: Ref) -> isize;
    fn CFDictionaryGetKeysAndValues(dictionary: Ref, keys: *mut Ref, values: *mut Ref);
    fn CFArrayCreate(allocator: Ref, values: *const Ref, count: isize, callbacks: Ref) -> Ref;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFSetCreate(allocator: Ref, values: *const Ref, count: isize, callbacks: Ref) -> Ref;
    fn CFURLCopyFileSystemPath(url: Ref, style: isize) -> Ref;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    static kCFTypeArrayCallBacks: u8;
    static kCFTypeSetCallBacks: u8;
}

#[cfg_attr(target_vendor = "apple", link(name = "CoreText", kind = "framework"))]
extern "C" {
    fn CTFontDescriptorCreateWithAttributes(attributes: Ref) -> Ref;
    fn CTFontDescriptorCreateCopyWithAttributes(descriptor: Ref, attributes: Ref) -> Ref;
    fn CTFontDescriptorCreateMatchingFontDescriptors(descriptor: Ref, mandatory: Ref) -> Ref;
    fn CTFontCopyFontDescriptor(font: Ref) -> Ref;
    fn CTFontCreateWithFontDescriptor(descriptor: Ref, size: f64, matrix: Ref) -> Ref;
    fn CTFontCreateUIFontForLanguage(ui_type: u32, size: f64, language: Ref) -> Ref;
    fn CTFontCreateForString(font: Ref, string: Ref, range: Range) -> Ref;
    fn CTFontCreateWithName(name: Ref, size: f64, matrix: Ref) -> Ref;
    fn CTFontCopyAttribute(font: Ref, attribute: Ref) -> Ref;
    fn CTFontCopyFamilyName(font: Ref) -> Ref;
    fn CTFontCopyFullName(font: Ref) -> Ref;
    fn CTFontCopyPostScriptName(font: Ref) -> Ref;
    fn CTFontCopySupportedLanguages(font: Ref) -> Ref;
    fn CTFontCopyTraits(font: Ref) -> Ref;
    fn CTFontCopyCharacterSet(font: Ref) -> Ref;
    #[cfg(target_vendor = "apple")]
    fn CTFontCopyTable(font: Ref, tag: u32, options: u32) -> Ref;
    fn CTFontCopyDefaultCascadeListForLanguages(font: Ref, languages: Ref) -> Ref;
    fn CTFontGetSymbolicTraits(font: Ref) -> u32;
    fn CTFontCopyVariation(font: Ref) -> Ref;
    static kCTFontFamilyNameAttribute: Ref;
    static kCTFontNameAttribute: Ref;
    static kCTFontDisplayNameAttribute: Ref;
    static kCTFontURLAttribute: Ref;
    static kCTFontTraitsAttribute: Ref;
    static kCTFontLanguagesAttribute: Ref;
    static kCTFontWeightTrait: Ref;
    static kCTFontSymbolicTrait: Ref;
    static kCTFontCascadeListAttribute: Ref;
}

/// Owns a Create/Copy result. Borrowed values never enter this wrapper.
struct Owned(Ref);
impl Owned {
    unsafe fn new(value: Ref) -> Option<Self> {
        (!value.is_null()).then(|| Self(value))
    }
    fn get(&self) -> Ref {
        self.0
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

// CTFont is immutable and safe to retain across threads. This guarantee
// applies only to the selected font, not to arbitrary CF objects in Owned.
// https://developer.apple.com/documentation/coretext
struct NativeFont(Owned);
unsafe impl Send for NativeFont {}
unsafe impl Sync for NativeFont {}

#[derive(Clone)]
pub(super) struct MatchedFont {
    face: HostFace,
    native: std::sync::Arc<NativeFont>,
}

impl MatchedFont {
    #[cfg(test)]
    pub(super) fn standalone_fixture(face: HostFace) -> Self {
        // Only the file identity is exercised in the standalone SFNT test.
        let mut selected = unsafe { Generic("system-ui", 400., false, "en") }
            .pop()
            .unwrap();
        selected.face = face;
        selected
    }

    pub(super) fn open_typeface(
        &self,
        bytes: &font_engine::embedder::SharedFontBytes,
        index: u32,
    ) -> Option<font_engine::embedder::SharedFontBytes> {
        // SAFETY: self.native owns the CTFont for this call. Skia retains it.
        unsafe { raster::SkiaFontBackendFactory::FromCTFont(bytes, index, self.font()) }
    }

    fn font(&self) -> Ref {
        self.native.0.get()
    }
}
impl std::ops::Deref for MatchedFont {
    type Target = HostFace;
    fn deref(&self) -> &HostFace {
        &self.face
    }
}

unsafe fn String16(chars: &[u16]) -> Option<Owned> {
    Owned::new(CFStringCreateWithCharacters(
        ptr::null(),
        chars.as_ptr(),
        chars.len().try_into().ok()?,
    ))
}
unsafe fn StringRef(value: &str) -> Option<Owned> {
    String16(&value.encode_utf16().collect::<Vec<_>>())
}
unsafe fn ReadString(value: Ref) -> Option<String> {
    if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
        return None;
    }
    let length = CFStringGetLength(value);
    let mut chars = vec![0; usize::try_from(length).ok()?];
    CFStringGetCharacters(
        value,
        Range {
            location: 0,
            length,
        },
        chars.as_mut_ptr(),
    );
    String::from_utf16(&chars).ok()
}
unsafe fn ReadNumber(value: Ref) -> Option<f64> {
    if value.is_null() || CFGetTypeID(value) != CFNumberGetTypeID() {
        return None;
    }
    let mut result = 0.0f64;
    (CFNumberGetValue(
        value,
        6, /* kCFNumberFloat64Type */
        ptr::from_mut(&mut result).cast(),
    ) && result.is_finite())
    .then_some(result)
}
unsafe fn Number(value: f64) -> Option<Owned> {
    Owned::new(CFNumberCreate(ptr::null(), 6, ptr::from_ref(&value).cast()))
}
unsafe fn Dictionary(entries: &[(Ref, Ref)]) -> Option<Owned> {
    let keys: Vec<_> = entries.iter().map(|(key, _)| *key).collect();
    let values: Vec<_> = entries.iter().map(|(_, value)| *value).collect();
    Owned::new(CFDictionaryCreate(
        ptr::null(),
        keys.as_ptr(),
        values.as_ptr(),
        entries.len() as isize,
        ptr::addr_of!(kCFTypeDictionaryKeyCallBacks).cast(),
        ptr::addr_of!(kCFTypeDictionaryValueCallBacks).cast(),
    ))
}
unsafe fn Array(values: &[Ref]) -> Option<Owned> {
    Owned::new(CFArrayCreate(
        ptr::null(),
        values.as_ptr(),
        values.len() as isize,
        ptr::addr_of!(kCFTypeArrayCallBacks).cast(),
    ))
}
unsafe fn ReadArray(value: Ref) -> Vec<Ref> {
    if value.is_null() || CFGetTypeID(value) != CFArrayGetTypeID() {
        return Vec::new();
    }
    (0..CFArrayGetCount(value))
        .map(|i| CFArrayGetValueAtIndex(value, i))
        .collect()
}

// CoreText's weight scale is non-linear. The standard NSFont/CoreText weights
// map to the corresponding CSS classes; interpolate for variable-font values.
const WEIGHTS: [(f64, f64); 9] = [
    (100.0, -0.8),
    (200.0, -0.6),
    (300.0, -0.4),
    (400.0, 0.0),
    (500.0, 0.23),
    (600.0, 0.3),
    (700.0, 0.4),
    (800.0, 0.56),
    (900.0, 0.62),
];
fn Interpolate(value: f64, from_css: bool) -> f64 {
    let points = WEIGHTS.map(|(css, native)| {
        if from_css {
            (css, native)
        } else {
            (native, css)
        }
    });
    let value = if value.is_finite() {
        value
    } else if from_css {
        400.0
    } else {
        0.0
    };
    if value <= points[0].0 {
        return points[0].1;
    }
    for pair in points.windows(2) {
        if value <= pair[1].0 {
            let t = (value - pair[0].0) / (pair[1].0 - pair[0].0);
            return pair[0].1 + t * (pair[1].1 - pair[0].1);
        }
    }
    points[8].1
}

// third_party/blink/renderer/platform/fonts/mac/font_matcher_mac.mm
// BetterWeightMatch. CSS Fonts 4 uses a directional search around 400/500,
// not absolute nearest-weight selection.
fn BetterWeightMatch(desired: i32, chosen: i32, candidate: i32) -> bool {
    const LOWER: i32 = 400;
    const UPPER: i32 = 500;
    if desired > UPPER {
        let chosen_above = chosen >= desired;
        let candidate_above = candidate >= desired;
        if chosen_above != candidate_above {
            return candidate_above;
        }
    } else if desired < LOWER {
        let chosen_below = chosen <= desired;
        let candidate_below = candidate <= desired;
        if chosen_below != candidate_below {
            return candidate_below;
        }
    } else {
        let priority = |weight: i32| {
            if weight >= desired && weight <= UPPER {
                0
            } else if weight < desired {
                1
            } else {
                2
            }
        };
        let chosen_priority = priority(chosen);
        let candidate_priority = priority(candidate);
        if chosen_priority != candidate_priority {
            return candidate_priority < chosen_priority;
        }
    }
    (candidate - desired).abs() < (chosen - desired).abs()
}

fn BetterFamilyChoice(
    desired_weight: f64,
    desired_italic: bool,
    chosen: &HostFace,
    candidate: &HostFace,
) -> bool {
    let chosen_italic_mismatch = chosen.italic != desired_italic;
    let candidate_italic_mismatch = candidate.italic != desired_italic;
    if chosen_italic_mismatch != candidate_italic_mismatch {
        return !candidate_italic_mismatch;
    }
    BetterWeightMatch(
        desired_weight.round() as i32,
        chosen.weight.round() as i32,
        candidate.weight.round() as i32,
    )
}

unsafe fn Variations(font: Ref) -> Vec<FontVariation> {
    let Some(variation) = Owned::new(CTFontCopyVariation(font)) else {
        return Vec::new();
    };
    if CFGetTypeID(variation.get()) != CFDictionaryGetTypeID() {
        return Vec::new();
    }
    let count = CFDictionaryGetCount(variation.get()).max(0) as usize;
    let mut keys = vec![ptr::null(); count];
    let mut values = vec![ptr::null(); count];
    CFDictionaryGetKeysAndValues(variation.get(), keys.as_mut_ptr(), values.as_mut_ptr());
    let mut result: Vec<_> = keys
        .into_iter()
        .zip(values)
        .filter_map(|(key, value)| {
            let tag = ReadNumber(key)?;
            let value = ReadNumber(value)? as f32;
            (tag >= 0.0 && tag <= u32::MAX as f64 && value.is_finite()).then_some(FontVariation {
                tag: tag as u32,
                value,
            })
        })
        .collect();
    result.sort_by_key(|axis| axis.tag);
    result
}

unsafe fn Face(selected: Owned) -> Option<MatchedFont> {
    let font = selected.get();
    let family = Owned::new(CTFontCopyFamilyName(font))?;
    let family = ReadString(family.get())?;
    if family == "LastResort" || family == ".LastResort" {
        return None;
    }
    let name = Owned::new(CTFontCopyPostScriptName(font))?;
    let unique_name = ReadString(name.get())?;
    if SameName(&unique_name, "LastResort") || SameName(&unique_name, ".LastResort") {
        return None;
    }
    let url = Owned::new(CTFontCopyAttribute(font, kCTFontURLAttribute))?;
    if CFGetTypeID(url.get()) != CFURLGetTypeID() {
        return None;
    }
    let path = Owned::new(CFURLCopyFileSystemPath(
        url.get(),
        0, /* kCFURLPOSIXPathStyle */
    ))?;
    let path = ReadString(path.get())?;
    if !std::path::Path::new(&path).is_absolute() {
        return None;
    }
    let symbolic = CTFontGetSymbolicTraits(font);
    let weight = Owned::new(CTFontCopyTraits(font))
        .and_then(|traits| ReadNumber(CFDictionaryGetValue(traits.get(), kCTFontWeightTrait)))
        .map(|weight| Interpolate(weight, false))
        .unwrap_or(400.0);
    let locales = Owned::new(CTFontCopySupportedLanguages(font))
        .map(|languages| {
            ReadArray(languages.get())
                .into_iter()
                .filter_map(|value| ReadString(value))
                .collect()
        })
        .unwrap_or_default();
    let variations = Variations(font);
    let weight = variations
        .iter()
        .find(|axis| axis.tag == u32::from_be_bytes(*b"wght"))
        .map_or(weight, |axis| f64::from(axis.value));
    let face = HostFace {
        family,
        unique_name,
        path,
        index: 0,
        weight,
        italic: symbolic & 1 != 0,
        locales,
        color: symbolic & (1 << 13) != 0,
        variations,
    };
    Some(MatchedFont {
        face,
        native: std::sync::Arc::new(NativeFont(selected)),
    })
}

unsafe fn Matching(
    key: Ref,
    value: &str,
    weight: f64,
    italic: bool,
    locale: &str,
) -> Vec<MatchedFont> {
    let requested_value = value;
    let desired_weight = weight;
    let Some(value) = StringRef(requested_value) else {
        return Vec::new();
    };
    let Some(weight) = Number(Interpolate(desired_weight, true)) else {
        return Vec::new();
    };
    let Some(symbolic) = Number(if italic { 1.0 } else { 0.0 }) else {
        return Vec::new();
    };
    let Some(traits) = Dictionary(&[
        (kCTFontWeightTrait, weight.get()),
        (kCTFontSymbolicTrait, symbolic.get()),
    ]) else {
        return Vec::new();
    };
    let language = (!locale.is_empty()).then(|| StringRef(locale)).flatten();
    let languages = language
        .as_ref()
        .and_then(|language| Array(&[language.get()]));
    let mut attrs = vec![(key, value.get()), (kCTFontTraitsAttribute, traits.get())];
    if let Some(languages) = &languages {
        attrs.push((kCTFontLanguagesAttribute, languages.get()));
    }
    let Some(attrs) = Dictionary(&attrs) else {
        return Vec::new();
    };
    let Some(descriptor) = Owned::new(CTFontDescriptorCreateWithAttributes(attrs.get())) else {
        return Vec::new();
    };
    let Some(mandatory) = Owned::new(CFSetCreate(
        ptr::null(),
        &key,
        1,
        ptr::addr_of!(kCFTypeSetCallBacks).cast(),
    )) else {
        return Vec::new();
    };
    let Some(matches) = Owned::new(CTFontDescriptorCreateMatchingFontDescriptors(
        descriptor.get(),
        mandatory.get(),
    )) else {
        return Vec::new();
    };

    // font_matcher_mac.mm::BestStyleMatchForFamily/BetterChoiceCT: enumerate
    // only the mandatory family, prefer the requested italic trait, then apply
    // CSS's directional weight search. Return one selected descriptor so the
    // retained open stage cannot stop at a previously opened regular face.
    let mut selected: Option<MatchedFont> = None;
    for descriptor in ReadArray(matches.get()) {
        let Some(font) = Owned::new(CTFontCreateWithFontDescriptor(
            descriptor,
            12.0,
            ptr::null(),
        )) else {
            continue;
        };
        let Some(candidate) = Face(font) else {
            continue;
        };
        if key == kCTFontFamilyNameAttribute && !SameName(&candidate.family, requested_value) {
            continue;
        }
        if selected
            .as_ref()
            .is_none_or(|chosen| BetterFamilyChoice(desired_weight, italic, chosen, &candidate))
        {
            selected = Some(candidate);
        }
    }
    selected.into_iter().collect()
}

fn SameName(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

unsafe fn Unique(name: &str) -> Vec<MatchedFont> {
    let mut result = Vec::new();
    for key in [kCTFontNameAttribute, kCTFontDisplayNameAttribute] {
        for face in Matching(key, name, 400.0, false, "") {
            let full =
                Owned::new(CTFontCopyFullName(face.font())).and_then(|name| ReadString(name.get()));
            // CoreText can substitute an available font for an unknown name.
            // CSS local() must never accept that substitution.
            if (SameName(&face.unique_name, name) || full.is_some_and(|full| SameName(&full, name)))
                && !result.iter().any(|other: &MatchedFont| {
                    other.unique_name == face.unique_name && other.path == face.path
                })
            {
                result.push(face);
            }
        }
    }
    result
}

unsafe fn Generic(generic: &str, weight: f64, italic: bool, locale: &str) -> Vec<MatchedFont> {
    let generic = generic.to_ascii_lowercase();
    // These are the macOS browser preference defaults, not an enumerated or
    // eagerly opened catalog. Each request still asks the installed font manager.
    // Chromium: chrome/app/resources/locale_settings_mac.grd.
    let family = match generic.as_str() {
        "serif" | "ui-serif" => "Times",
        "sans-serif" => "Helvetica",
        "monospace" => "Menlo",
        "cursive" => "Apple Chancery",
        "fantasy" => "Papyrus",
        "emoji" => "Apple Color Emoji",
        "math" => "STIX Two Math",
        "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" | "ui-monospace" => {
            let language = StringRef(locale);
            let font = Owned::new(CTFontCreateUIFontForLanguage(
                if generic == "ui-monospace" {
                    1 /* UserFixedPitch */
                } else {
                    2 /* System */
                },
                12.0,
                language.as_ref().map_or(ptr::null(), Owned::get),
            ));
            let Some(font) = font else {
                return Vec::new();
            };
            let Some(base_face) = Face(font) else {
                return Vec::new();
            };
            if (base_face.weight - weight).abs() < 0.01 && base_face.italic == italic {
                return vec![base_face];
            }
            // Chromium keeps the descriptor returned for kCTFontUIFontSystem
            // and applies the requested traits to that descriptor. Looking up
            // the descriptor's family again enumerates the whole SF family and
            // also loses the system-font identity carried by CoreText.
            let Some(native_weight) = Number(Interpolate(weight, true)) else {
                return vec![base_face];
            };
            let Some(symbolic) = Number(if italic { 1.0 } else { 0.0 }) else {
                return vec![base_face];
            };
            let Some(traits) = Dictionary(&[
                (kCTFontWeightTrait, native_weight.get()),
                (kCTFontSymbolicTrait, symbolic.get()),
            ]) else {
                return vec![base_face];
            };
            let Some(attributes) = Dictionary(&[(kCTFontTraitsAttribute, traits.get())]) else {
                return vec![base_face];
            };
            let Some(descriptor) = Owned::new(CTFontCopyFontDescriptor(base_face.font())) else {
                return vec![base_face];
            };
            let Some(descriptor) = Owned::new(CTFontDescriptorCreateCopyWithAttributes(
                descriptor.get(),
                attributes.get(),
            )) else {
                return vec![base_face];
            };
            let Some(styled) = Owned::new(CTFontCreateWithFontDescriptor(
                descriptor.get(),
                12.0,
                ptr::null(),
            )) else {
                return vec![base_face];
            };
            return Face(styled).map_or_else(|| vec![base_face], |face| vec![face]);
        }
        _ => return Vec::new(),
    };
    Matching(kCTFontFamilyNameAttribute, family, weight, italic, locale)
}

unsafe fn Covers(font: Ref, character: char) -> bool {
    Owned::new(CTFontCopyCharacterSet(font))
        .is_some_and(|set| CFCharacterSetIsLongCharacterMember(set.get(), character as u32))
}

unsafe fn StyledFallback(
    face: MatchedFont,
    character: char,
    weight: f64,
    italic: bool,
    locale: &str,
) -> MatchedFont {
    if (face.weight - weight).abs() < 0.01 && face.italic == italic {
        return face;
    }
    // Blink's GetAlternateFontPlatformData retries the substitute family with
    // the requested traits and only accepts it if it still covers the character.
    let Some(family) = StringRef(&face.family) else {
        return face;
    };
    let Some(weight) = Number(Interpolate(weight, true)) else {
        return face;
    };
    let Some(symbolic) = Number(if italic { 1.0 } else { 0.0 }) else {
        return face;
    };
    let Some(traits) = Dictionary(&[
        (kCTFontWeightTrait, weight.get()),
        (kCTFontSymbolicTrait, symbolic.get()),
    ]) else {
        return face;
    };
    let language = (!locale.is_empty()).then(|| StringRef(locale)).flatten();
    let languages = language.as_ref().and_then(|value| Array(&[value.get()]));
    let mut attrs = vec![
        (kCTFontFamilyNameAttribute, family.get()),
        (kCTFontTraitsAttribute, traits.get()),
    ];
    if let Some(languages) = &languages {
        attrs.push((kCTFontLanguagesAttribute, languages.get()));
    }
    let Some(attrs) = Dictionary(&attrs) else {
        return face;
    };
    let Some(descriptor) = Owned::new(CTFontDescriptorCreateWithAttributes(attrs.get())) else {
        return face;
    };
    let Some(font) = Owned::new(CTFontCreateWithFontDescriptor(
        descriptor.get(),
        12.0,
        ptr::null(),
    )) else {
        return face;
    };
    if Covers(font.get(), character) {
        if let Some(styled) = Face(font) {
            if SameName(&styled.family, &face.family) {
                return styled;
            }
        }
    }
    face
}

// GetSubstituteFont queries one Unicode scalar. In particular, a Han
// character must not become a synthetic text-presentation sequence. The
// original cluster, including any real variation selectors, stays in shaping.
unsafe fn Substitute(base: Ref, character: char) -> Option<MatchedFont> {
    let mut units = [0; 2];
    let hint = character.encode_utf16(&mut units);
    let string = String16(hint)?;
    let range = Range {
        location: 0,
        length: hint.len() as isize,
    };
    let font = Owned::new(CTFontCreateForString(base, string.get(), range))?;
    Face(font)
}

unsafe fn Fallback(
    text: &[u16],
    weight: f64,
    italic: bool,
    locale: &str,
    presentation: FontPresentation,
    base: Option<&MatchedFont>,
) -> Vec<MatchedFont> {
    let Some(character) = presentation.FallbackCharacter(text) else {
        return Vec::new();
    };
    if presentation == FontPresentation::Emoji {
        for emoji in Generic("emoji", weight, italic, locale) {
            if emoji.color && Covers(emoji.font(), character) {
                return vec![emoji];
            }
        }
    }
    // FontPlatformData::CtFont() is the original selected font, including
    // the private system UI descriptor and its cascade. Reopening by URL
    // and PostScript name can lose that cascade or return a substitute.
    let standard;
    let font = if let Some(base) = base {
        base.font()
    } else {
        // font_cache_mac.mm:137-147, when a web font has no native base.
        let Some(times) = StringRef("Times") else {
            return Vec::new();
        };
        let Some(font) = Owned::new(CTFontCreateWithName(times.get(), 12.0, ptr::null())) else {
            return Vec::new();
        };
        standard = font;
        standard.get()
    };
    let Some(mut face) = Substitute(font, character) else {
        return Vec::new();
    };
    if presentation == FontPresentation::Text && face.color {
        // Apple Symbols keeps the color font's broader cascade for text emoji.
        let language = StringRef(locale);
        let languages = language.as_ref().and_then(|value| Array(&[value.get()]));
        let cascade = Owned::new(CTFontCopyDefaultCascadeListForLanguages(
            face.font(),
            languages.as_ref().map_or(ptr::null(), Owned::get),
        ));
        if let (Some(cascade), Some(name)) = (cascade, StringRef("Apple Symbols")) {
            let replacement = Dictionary(&[
                (kCTFontNameAttribute, name.get()),
                (kCTFontCascadeListAttribute, cascade.get()),
            ])
            .and_then(|attrs| Owned::new(CTFontDescriptorCreateWithAttributes(attrs.get())))
            .and_then(|desc| {
                Owned::new(CTFontCreateWithFontDescriptor(
                    desc.get(),
                    12.0,
                    ptr::null(),
                ))
            })
            .and_then(|mono| Substitute(mono.get(), character));
            if let Some(replacement) = replacement {
                face = replacement;
            }
        }
    }
    vec![StyledFallback(face, character, weight, italic, locale)]
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HostFaceKey {
    family: String,
    path: String,
    index: u32,
    weight: u64,
    italic: bool,
    locales: Vec<String>,
    color: bool,
    variations: Vec<(u32, u32)>,
    unique_name: String,
}

impl From<&HostFace> for HostFaceKey {
    fn from(face: &HostFace) -> Self {
        Self {
            family: face.family.clone(),
            path: face.path.clone(),
            index: face.index,
            weight: face.weight.to_bits(),
            italic: face.italic,
            locales: face.locales.clone(),
            color: face.color,
            variations: face
                .variations
                .iter()
                .map(|variation| (variation.tag, variation.value.to_bits()))
                .collect(),
            unique_name: face.unique_name.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum QueryCacheKey {
    MatchFamily {
        family: String,
        weight: u64,
        italic: bool,
        locale: String,
    },
    MatchUniqueName {
        name: String,
    },
    MatchGeneric {
        generic: String,
        weight: u64,
        italic: bool,
        locale: String,
    },
    Fallback {
        text: Vec<u16>,
        weight: u64,
        italic: bool,
        locale: String,
        presentation: u8,
        base: Option<HostFaceKey>,
    },
    OpenFace {
        id: String,
    },
}

impl QueryCacheKey {
    fn New(query: &SystemFontQuery, base: Option<&MatchedFont>) -> Self {
        match query {
            SystemFontQuery::MatchFamily {
                family,
                weight,
                italic,
                locale,
            } => Self::MatchFamily {
                family: family.clone(),
                weight: weight.to_bits(),
                italic: *italic,
                locale: locale.clone(),
            },
            SystemFontQuery::MatchUniqueName { name } => {
                Self::MatchUniqueName { name: name.clone() }
            }
            SystemFontQuery::MatchGeneric {
                generic,
                weight,
                italic,
                locale,
            } => Self::MatchGeneric {
                generic: generic.clone(),
                weight: weight.to_bits(),
                italic: *italic,
                locale: locale.clone(),
            },
            SystemFontQuery::Fallback {
                text,
                weight,
                italic,
                locale,
                presentation,
                ..
            } => Self::Fallback {
                text: text.clone(),
                weight: weight.to_bits(),
                italic: *italic,
                locale: locale.clone(),
                presentation: match presentation {
                    FontPresentation::Text => 0,
                    FontPresentation::Emoji => 1,
                },
                base: base.map(|font| HostFaceKey::from(&font.face)),
            },
            SystemFontQuery::OpenFace { id } => Self::OpenFace { id: id.0.clone() },
        }
    }
}

#[derive(Default)]
struct QueryCacheState {
    entries: HashMap<QueryCacheKey, Vec<MatchedFont>>,
    order: VecDeque<QueryCacheKey>,
}

fn QueryCache() -> &'static std::sync::Mutex<QueryCacheState> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<QueryCacheState>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn ClearQueryCache() {
    let mut cache = QueryCache().lock().expect("CoreText query cache poisoned");
    cache.entries.clear();
    cache.order.clear();
}

pub(super) fn Query(query: &SystemFontQuery, base: Option<&MatchedFont>) -> Vec<MatchedFont> {
    // Provider face ids are private to one Page. Cache the platform identity
    // instead: the normalized query plus the immutable native base descriptor.
    // Chromium's process FontCache likewise retains CoreText matches across
    // documents; each Page still registers its own typed face ids afterward.
    let key = QueryCacheKey::New(query, base);
    if let Some(faces) = QueryCache()
        .lock()
        .expect("CoreText query cache poisoned")
        .entries
        .get(&key)
    {
        return faces.clone();
    }

    // Cache the native match with its descriptor. A Page keeps its own reference.
    let faces = unsafe {
        match query {
            SystemFontQuery::MatchFamily {
                family,
                weight,
                italic,
                locale,
            } => Matching(kCTFontFamilyNameAttribute, family, *weight, *italic, locale),
            SystemFontQuery::MatchUniqueName { name } => Unique(name),
            SystemFontQuery::MatchGeneric {
                generic,
                weight,
                italic,
                locale,
            } => Generic(generic, *weight, *italic, locale),
            SystemFontQuery::Fallback {
                text,
                weight,
                italic,
                locale,
                presentation,
                ..
            } => Fallback(text, *weight, *italic, locale, *presentation, base),
            SystemFontQuery::OpenFace { .. } => Vec::new(),
        }
    };
    let mut cache = QueryCache().lock().expect("CoreText query cache poisoned");
    if let Some(cached) = cache.entries.get(&key) {
        return cached.clone();
    }
    const MAX_QUERY_CACHE_ENTRIES: usize = 1024;
    if cache.entries.len() == MAX_QUERY_CACHE_ENTRIES {
        if let Some(oldest) = cache.order.pop_front() {
            cache.entries.remove(&oldest);
        }
    }
    cache.order.push_back(key.clone());
    cache.entries.insert(key, faces.clone());
    faces
}

/// Resolve the selected PostScript face only after the host opens its file.
/// CoreText's public URL/name descriptors do not carry a documented TTC index.
/// Never guess index zero for a collection: compare the SFNT name records.
/// This is file identity parsing, not shaping or a FontEngine backend call.
#[cfg(target_vendor = "apple")]
pub(super) fn CollectionIndex(face: &MatchedFont, bytes: &[u8]) -> Option<u32> {
    IndexForName(&face.unique_name, bytes, |offsets| unsafe {
        MatchCollectionIndex(face, bytes, offsets)
    })
}

fn IndexForName(
    name: &str,
    bytes: &[u8],
    native: impl FnOnce(&[u8]) -> Option<u32>,
) -> Option<u32> {
    if bytes.get(..4)? != b"ttcf" {
        // A standalone SFNT has exactly one face. Its instantiated variable
        // PostScript name can differ from name ID 6; the descriptor URL plus
        // recorded variation coordinates already establish its identity.
        return matches!(bytes.get(..4)?, b"\0\x01\0\0" | b"OTTO" | b"true").then_some(0);
    }
    let count = ReadU32(bytes, 8)?;
    let offsets = bytes.get(12..12usize.checked_add((count as usize).checked_mul(4)?)?)?;
    let matched = offsets
        .chunks_exact(4)
        .enumerate()
        .find_map(|(index, offset)| {
            let offset = u32::from_be_bytes(offset.try_into().ok()?) as usize;
            HasPostScriptName(bytes, offset, name).then_some(index as u32)
        });
    if matched.is_some() {
        return matched;
    }
    // CoreText may synthesize a variable instance's PostScript name. At open
    // time only, compare that native face's unmodified identity tables against
    // the collection. Ambiguous or missing identity is rejected, never guessed.
    native(offsets)
}
#[cfg(target_vendor = "apple")]
unsafe fn MatchCollectionIndex(face: &MatchedFont, bytes: &[u8], offsets: &[u8]) -> Option<u32> {
    let mut tables = Vec::new();
    for tag in [*b"name", *b"head"] {
        let data = Owned::new(CTFontCopyTable(face.font(), u32::from_be_bytes(tag), 0))?;
        let length = usize::try_from(CFDataGetLength(data.get())).ok()?;
        let pointer = CFDataGetBytePtr(data.get());
        if length == 0 || pointer.is_null() {
            return None;
        }
        // The owned CFData remains alive until the comparison is finished.
        tables.push((tag, data, pointer, length));
    }
    let mut matches = offsets
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(index, offset)| {
            let offset = u32::from_be_bytes(offset.try_into().ok()?) as usize;
            tables
                .iter()
                .all(|(tag, _, pointer, length)| {
                    let native = std::slice::from_raw_parts(*pointer, *length);
                    SfntTable(bytes, offset, tag) == Some(native)
                })
                .then_some(index as u32)
        });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn SfntTable<'a>(bytes: &'a [u8], offset: usize, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let count = ReadU16(bytes, offset.checked_add(4)?)?;
    let start = offset.checked_add(12)?;
    let records = bytes.get(start..start.checked_add(usize::from(count) * 16)?)?;
    records.chunks_exact(16).find_map(|record| {
        if &record[..4] != tag {
            return None;
        }
        let start = ReadU32(record, 8)? as usize;
        let length = ReadU32(record, 12)? as usize;
        bytes.get(start..start.checked_add(length)?)
    })
}

fn ReadU16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn ReadU32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}
fn HasPostScriptName(bytes: &[u8], offset: usize, name: &str) -> bool {
    let Some(table) = SfntTable(bytes, offset, b"name") else {
        return false;
    };
    let Some(count) = ReadU16(table, 2) else {
        return false;
    };
    let Some(storage) = ReadU16(table, 4) else {
        return false;
    };
    let Some(records) = table.get(6..6 + usize::from(count) * 12) else {
        return false;
    };
    records.chunks_exact(12).any(|record| {
        if ReadU16(record, 6) != Some(6) {
            return false;
        }
        let platform = ReadU16(record, 0).unwrap();
        let encoding = ReadU16(record, 2).unwrap();
        let start = usize::from(storage) + usize::from(ReadU16(record, 10).unwrap());
        let end = start + usize::from(ReadU16(record, 8).unwrap());
        let Some(value) = table.get(start..end) else {
            return false;
        };
        if platform == 0 || (platform == 3 && matches!(encoding, 0 | 1 | 10)) {
            if value.len() % 2 != 0 {
                return false;
            }
            let chars: Vec<_> = value
                .chunks_exact(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect();
            String::from_utf16(&chars).is_ok_and(|value| value == name)
        } else if platform == 1 && encoding == 0 {
            // PostScript names use the ASCII subset of the Mac Roman encoding.
            value == name.as_bytes()
        } else {
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(name: &str, data: &[u8]) -> Option<u32> {
        IndexForName(name, data, |_| None)
    }

    fn Fixture(names: &[&str]) -> Vec<u8> {
        let mut bytes = vec![0; 12 + names.len() * 4];
        bytes[..4].copy_from_slice(b"ttcf");
        bytes[4..8].copy_from_slice(&0x00010000u32.to_be_bytes());
        bytes[8..12].copy_from_slice(&(names.len() as u32).to_be_bytes());
        for (i, name) in names.iter().enumerate() {
            let offset = bytes.len();
            bytes[12 + i * 4..16 + i * 4].copy_from_slice(&(offset as u32).to_be_bytes());
            bytes.extend_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
            bytes.extend_from_slice(b"name");
            bytes.extend_from_slice(&0u32.to_be_bytes());
            bytes.extend_from_slice(&((offset + 28) as u32).to_be_bytes());
            let name: Vec<_> = name.encode_utf16().flat_map(u16::to_be_bytes).collect();
            bytes.extend_from_slice(&((18 + name.len()) as u32).to_be_bytes());
            for value in [0u16, 1, 18, 3, 1, 0x409, 6, name.len() as u16, 0] {
                bytes.extend_from_slice(&value.to_be_bytes());
            }
            bytes.extend_from_slice(&name);
        }
        bytes
    }

    #[test]
    fn collection_open_preserves_nonzero_face_identity() {
        let bytes = Fixture(&["Fixture-Regular", "Fixture-Bold", "Fixture-Italic"]);
        assert_eq!(index("Fixture-Bold", &bytes), Some(1));
        assert_eq!(index("Fixture-Italic", &bytes), Some(2));
        assert_eq!(index("Missing", &bytes), None);
    }
    #[test]
    fn truncated_collection_does_not_substitute_face_zero() {
        let bytes = Fixture(&["Fixture-Regular", "Fixture-Bold"]);
        for end in 0..bytes.len() {
            assert_eq!(index("Fixture-Bold", &bytes[..end]), None);
        }
    }
    #[test]
    fn standalone_variable_instance_preserves_index_zero() {
        // Instantiated native names need not equal the base font's name ID 6.
        assert_eq!(index("Generated-Instance", b"OTTO"), Some(0));
        assert_eq!(index("Generated-Instance", b"bad!"), None);
    }
    #[test]
    fn invalid_collection_table_offsets_are_rejected() {
        let mut bytes = Fixture(&["Fixture-Regular"]);
        bytes[12..16].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(index("Fixture-Regular", &bytes), None);
    }
    #[test]
    fn character_fallback_keeps_han_and_surrogate_pairs_intact() {
        let hint = |text: &str, presentation: FontPresentation| {
            presentation.FallbackCharacter(&text.encode_utf16().collect::<Vec<_>>())
        };
        assert_eq!(hint("你", FontPresentation::Text), Some('你'));
        assert_eq!(hint("。好", FontPresentation::Text), Some('好'));
        assert_eq!(hint("𠀀", FontPresentation::Text), Some('𠀀'));
        assert_eq!(hint("👩‍💻", FontPresentation::Emoji), Some('👩'));
        assert_eq!(hint("❤︎", FontPresentation::Text), Some('❤'));
    }
    #[test]
    fn css_weight_uses_coretext_non_linear_scale() {
        assert_eq!(Interpolate(400.0, true), 0.0);
        assert_eq!(Interpolate(700.0, true), 0.4);
        for (css, native) in WEIGHTS {
            assert!((Interpolate(native, false) - css).abs() < 0.001);
        }
    }
    #[test]
    fn css_weight_matching_is_directional_around_400_and_500() {
        assert!(BetterWeightMatch(700, 400, 700));
        assert!(!BetterWeightMatch(700, 700, 400));
        assert!(BetterWeightMatch(300, 400, 300));
        assert!(BetterWeightMatch(450, 300, 500));
        assert!(!BetterWeightMatch(450, 500, 600));
        assert!(BetterWeightMatch(500, 400, 500));
    }
    #[cfg(target_vendor = "apple")]
    #[test]
    fn editable_font_fallback_opens_the_same_han_glyphs_as_core_text() {
        use super::super::{BrowserSystemFontProvider, CharactersToGlyphs};
        use font_engine::system::{SystemFontAnswer, SystemFontProvider, SystemFontRequest};
        extern "C" {
            fn CTFontGetGlyphsForCharacters(
                font: Ref,
                chars: *const u16,
                glyphs: *mut u16,
                count: isize,
            ) -> bool;
        }
        for (generic, weight) in [("system-ui", 400.), ("system-ui", 600.), ("sans-serif", 400.)] {
            let mut provider = BrowserSystemFontProvider::default();
            let context_version = provider.ContextVersion();
            let request = |id, query| SystemFontRequest {
                id,
                context_version,
                query,
            };
            let SystemFontAnswer::Faces(primary) = provider.Resolve(&request(
                1,
                SystemFontQuery::MatchGeneric {
                    generic: generic.into(),
                    weight,
                    italic: false,
                    locale: "en".into(),
                },
            )) else {
                panic!("no {generic} font")
            };
            let text: Vec<_> = "你好".encode_utf16().collect();
            let SystemFontAnswer::Faces(fallback) = provider.Resolve(&request(
                2,
                SystemFontQuery::Fallback {
                    text: text.clone(),
                    weight,
                    italic: false,
                    locale: "en".into(),
                    presentation: FontPresentation::Text,
                    base_face: Some(primary[0].id.clone()),
                },
            )) else {
                panic!("no {generic} fallback")
            };
            let id = fallback.first().expect("missing Han fallback").id.clone();
            let mut native = [0u16; 2];
            let font = &provider.faces[&id];
            assert!(unsafe {
                CTFontGetGlyphsForCharacters(font.font(), text.as_ptr(), native.as_mut_ptr(), 2)
            });
            assert!(!native.contains(&0));
            assert_ne!(native[0], native[1]);
            let SystemFontAnswer::Face(opened) =
                provider.Resolve(&request(3, SystemFontQuery::OpenFace { id }))
            else {
                panic!("cannot open {generic} fallback")
            };
            assert_eq!(CharactersToGlyphs(&opened, &['你', '好']).unwrap(), native);

            // A UI fallback can shape correctly from its collection bytes
            // but fail when Skia tries to reopen them for a tab caption.
            // Exercise both metrics and glyphs after the provider goes away.
            drop(provider);
            use font_engine::embedder::FontBackendFactory;
            let factory = raster::SkiaFontBackendFactory::new(
                super::super::PlatformFontRenderSettings(),
            );
            let backend = factory.Create(
                &opened.bytes,
                opened.face_index,
                &opened.variations,
                &opened.resolved_family,
                &opened.metrics_family,
                opened.weight,
                opened.italic,
            );
            drop(opened);
            for size in [16., 48.] {
                assert!(backend.Metrics(size, false, false).ascent > 0.);
                for glyph in native {
                    assert!(backend.GlyphMetrics(glyph, size, false, false).advance > 0.);
                }
            }
        }
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn unknown_unique_name_is_not_a_substitute() {
        assert!(Query(
            &SystemFontQuery::MatchUniqueName {
                name: "__Rechrom_missing_face_5fe8bfe1__".into()
            },
            None
        )
        .is_empty());
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn family_match_selects_one_directional_weight_and_rejects_substitution() {
        ClearQueryCache();
        let regular = Query(
            &SystemFontQuery::MatchFamily {
                family: "Georgia".into(),
                weight: 400.0,
                italic: false,
                locale: "en".into(),
            },
            None,
        );
        let bold = Query(
            &SystemFontQuery::MatchFamily {
                family: "Georgia".into(),
                weight: 700.0,
                italic: false,
                locale: "en".into(),
            },
            None,
        );
        assert_eq!(regular.len(), 1);
        assert_eq!(bold.len(), 1);
        assert!(regular[0].weight < 600.0, "{:?}", regular[0].weight);
        assert!(bold[0].weight >= 600.0, "{:?}", bold[0].weight);
        assert_ne!(regular[0].unique_name, bold[0].unique_name);
        assert!(Query(
            &SystemFontQuery::MatchFamily {
                family: "__Rechrom_missing_family_64f28aa7__".into(),
                weight: 700.0,
                italic: false,
                locale: "en".into(),
            },
            None,
        )
        .is_empty());
    }
}
