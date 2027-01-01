//! Fontconfig host requests, following SkFontConfigInterfaceDirect family matching and
//! Chromium ui/gfx/font_fallback_linux.cc contextual fallback. Only platform
//! metadata is queried here; files are opened separately by OpenFace.

mod font_fallback_linux;
mod font_render_params_linux;
mod fontconfig_matching;

pub use font_render_params_linux::ApplyFontRenderParams;
mod generic_font_family_settings;

use platform::font::HostFace;
use font_engine::{description::FontVariation, system::SystemFontQuery};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::OnceLock;

type Pattern = *mut c_void;
type Config = *mut c_void;
#[repr(C)]
struct FontSet {
    count: c_int,
    capacity: c_int,
    fonts: *mut Pattern,
}
// Runtime loading retains the existing Linux runtime dependency on Fontconfig
// without requiring development headers or an unversioned linker symlink.
struct Api {
    config_new: unsafe extern "C" fn() -> Config,
    config_destroy: unsafe extern "C" fn(Config),
    pattern_new: unsafe extern "C" fn() -> Pattern,
    pattern_destroy: unsafe extern "C" fn(Pattern),
    pattern_duplicate: unsafe extern "C" fn(Pattern) -> Pattern,
    pattern_del: unsafe extern "C" fn(Pattern, *const c_char) -> c_int,
    add_string: unsafe extern "C" fn(Pattern, *const c_char, *const u8) -> c_int,
    add_integer: unsafe extern "C" fn(Pattern, *const c_char, c_int) -> c_int,
    add_double: unsafe extern "C" fn(Pattern, *const c_char, f64) -> c_int,
    add_bool: unsafe extern "C" fn(Pattern, *const c_char, c_int) -> c_int,
    get_string: unsafe extern "C" fn(Pattern, *const c_char, c_int, *mut *mut u8) -> c_int,
    get_integer: unsafe extern "C" fn(Pattern, *const c_char, c_int, *mut c_int) -> c_int,
    get_double: unsafe extern "C" fn(Pattern, *const c_char, c_int, *mut f64) -> c_int,
    get_bool: unsafe extern "C" fn(Pattern, *const c_char, c_int, *mut c_int) -> c_int,
    get_charset: unsafe extern "C" fn(Pattern, *const c_char, c_int, *mut *mut c_void) -> c_int,
    charset_has: unsafe extern "C" fn(*const c_void, u32) -> c_int,
    substitute: unsafe extern "C" fn(Config, Pattern, c_int) -> c_int,
    substitute_with_pattern: unsafe extern "C" fn(Config, Pattern, Pattern, c_int) -> c_int,
    defaults: unsafe extern "C" fn(Pattern),
    font_list: unsafe extern "C" fn(Config, Pattern, *mut c_void) -> *mut FontSet,
    font_match: unsafe extern "C" fn(Config, Pattern, *mut c_int) -> Pattern,
    font_sort:
        unsafe extern "C" fn(Config, Pattern, c_int, *mut *mut c_void, *mut c_int) -> *mut FontSet,
    font_set_destroy: unsafe extern "C" fn(*mut FontSet),
}

impl Api {
    fn Get() -> Option<&'static Self> {
        static API: OnceLock<Option<Api>> = OnceLock::new();
        API.get_or_init(|| unsafe { Self::Load() }).as_ref()
    }

    unsafe fn Load() -> Option<Self> {
        #[link(name = "dl")]
        unsafe extern "C" {
            fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
            fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        }
        let handle = dlopen(c"libfontconfig.so.1".as_ptr(), 2); // RTLD_NOW
        if handle.is_null() {
            return None;
        }
        unsafe fn Symbol<T: Copy>(handle: *mut c_void, name: &CStr) -> Option<T> {
            let symbol = dlsym(handle, name.as_ptr());
            if symbol.is_null() {
                return None;
            }
            // Every T below is the exact documented C function-pointer type.
            assert_eq!(std::mem::size_of::<T>(), std::mem::size_of_val(&symbol));
            Some(std::mem::transmute_copy(&symbol))
        }
        // The library stays loaded for the lifetime of these function pointers.
        Some(Self {
            config_new: Symbol(handle, c"FcInitLoadConfigAndFonts")?,
            config_destroy: Symbol(handle, c"FcConfigDestroy")?,
            pattern_new: Symbol(handle, c"FcPatternCreate")?,
            pattern_destroy: Symbol(handle, c"FcPatternDestroy")?,
            pattern_duplicate: Symbol(handle, c"FcPatternDuplicate")?,
            pattern_del: Symbol(handle, c"FcPatternDel")?,
            add_string: Symbol(handle, c"FcPatternAddString")?,
            add_integer: Symbol(handle, c"FcPatternAddInteger")?,
            add_double: Symbol(handle, c"FcPatternAddDouble")?,
            add_bool: Symbol(handle, c"FcPatternAddBool")?,
            get_string: Symbol(handle, c"FcPatternGetString")?,
            get_integer: Symbol(handle, c"FcPatternGetInteger")?,
            get_double: Symbol(handle, c"FcPatternGetDouble")?,
            get_bool: Symbol(handle, c"FcPatternGetBool")?,
            get_charset: Symbol(handle, c"FcPatternGetCharSet")?,
            charset_has: Symbol(handle, c"FcCharSetHasChar")?,
            substitute: Symbol(handle, c"FcConfigSubstitute")?,
            substitute_with_pattern: Symbol(handle, c"FcConfigSubstituteWithPat")?,
            defaults: Symbol(handle, c"FcDefaultSubstitute")?,
            font_list: Symbol(handle, c"FcFontList")?,
            font_match: Symbol(handle, c"FcFontMatch")?,
            font_sort: Symbol(handle, c"FcFontSort")?,
            font_set_destroy: Symbol(handle, c"FcFontSetDestroy")?,
        })
    }

    unsafe fn String(&self, pattern: Pattern, object: &CStr, index: c_int) -> Option<String> {
        let mut value = std::ptr::null_mut();
        if (self.get_string)(pattern, object.as_ptr(), index, &mut value) != 0 || value.is_null() {
            return None;
        }
        Some(CStr::from_ptr(value.cast()).to_str().ok()?.to_owned())
    }
    unsafe fn Integer(&self, pattern: Pattern, object: &CStr, default: c_int) -> c_int {
        let mut value = default;
        if (self.get_integer)(pattern, object.as_ptr(), 0, &mut value) == 0 {
            value
        } else {
            default
        }
    }
    unsafe fn Double(&self, pattern: Pattern, object: &CStr, default: f64) -> f64 {
        let mut value = default;
        if (self.get_double)(pattern, object.as_ptr(), 0, &mut value) == 0 {
            value
        } else {
            default
        }
    }
    unsafe fn Bool(&self, pattern: Pattern, object: &CStr) -> bool {
        let mut value = 0;
        (self.get_bool)(pattern, object.as_ptr(), 0, &mut value) == 0 && value != 0
    }
    unsafe fn AddString(&self, pattern: Pattern, object: &CStr, value: &str) -> bool {
        let Ok(value) = CString::new(value) else {
            return false;
        };
        (self.add_string)(pattern, object.as_ptr(), value.as_ptr().cast()) != 0
    }
    // FC_FONT_WRAPPER is a ranking preference. Even a family lookup
    // requesting SFNT can select a web container after alias substitution.
    unsafe fn HasNativeWrapper(&self, pattern: Pattern) -> bool {
        !matches!(
            self.String(pattern, c"fontwrapper", 0).as_deref(),
            Some("WOFF" | "WOFF2")
        )
    }
    unsafe fn HasGlyph(&self, pattern: Pattern, character: u32) -> bool {
        let mut charset = std::ptr::null_mut();
        (self.get_charset)(pattern, c"charset".as_ptr(), 0, &mut charset) == 0
            && !charset.is_null()
            && (self.charset_has)(charset, character) != 0
    }
    unsafe fn Face(&self, pattern: Pattern) -> Option<HostFace> {
        if !self.Bool(pattern, c"scalable") {
            return None;
        }
        let format = self.String(pattern, c"fontformat", 0)?;
        if !matches!(format.as_str(), "TrueType" | "CFF") {
            return None;
        }
        let path = self.String(pattern, c"file", 0)?;
        if path.is_empty() {
            return None;
        }
        let index = u32::try_from(self.Integer(pattern, c"index", 0)).ok()?;
        let family = self.String(pattern, c"family", 0)?;
        let variations = self
            .String(pattern, c"fontvariations", 0)
            .map(|v| ParseVariations(&v))
            .unwrap_or_default();
        Some(HostFace {
            family,
            path,
            index,
            weight: OpenTypeWeight(self.Double(pattern, c"weight", 80.0)),
            italic: self.Integer(pattern, c"slant", 0) != 0,
            locales: Vec::new(), // Locale preference is applied by the query, not guessed from coverage.
            color: self.Bool(pattern, c"color"),
            variations,
            unique_name: self
                .String(pattern, c"postscriptname", 0)
                .unwrap_or_default(),
        })
    }
}

struct OwnedPattern<'a> {
    api: &'a Api,
    raw: Pattern,
}
impl Drop for OwnedPattern<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.pattern_destroy)(self.raw);
        }
    }
}
struct OwnedFontSet<'a> {
    api: &'a Api,
    raw: *mut FontSet,
}
impl Drop for OwnedFontSet<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.font_set_destroy)(self.raw);
        }
    }
}
#[derive(Default)]
pub struct LinuxFontHost {
    config: Option<(&'static Api, Config)>,
    font_sets: HashMap<String, OwnedFontSet<'static>>,
}
impl Drop for LinuxFontHost {
    fn drop(&mut self) {
        self.font_sets.clear();
        if let Some((api, config)) = self.config {
            unsafe {
                (api.config_destroy)(config);
            }
        }
    }
}

impl LinuxFontHost {
    pub fn Query(
        &mut self,
        query: &SystemFontQuery,
        base: Option<&HostFace>,
    ) -> Vec<HostFace> {
        let Some(api) = Api::Get() else {
            return Vec::new();
        };
        // SAFETY: The host owns its config and cached font sets. Borrowed
        // strings and charsets stay inside their pattern or set's lifetime.
        // Returned HostFaces contain only copied Rust values.
        unsafe {
            let config = if let Some((_, config)) = self.config {
                config
            } else {
                let config = (api.config_new)();
                if config.is_null() {
                    return Vec::new();
                }
                self.config = Some((api, config));
                config
            };
            let face = match query {
                SystemFontQuery::MatchUniqueName { name } => return MatchUnique(api, config, name),
                SystemFontQuery::MatchFamily { family, weight, italic, .. } => {
                    fontconfig_matching::MatchFamily(api, config, family, *weight, *italic, None)
                }
                SystemFontQuery::MatchGeneric { generic, weight, italic, locale } => {
                    let lookup = |name: &str| {
                        let system_family;
                        let family = if name.eq_ignore_ascii_case("system-ui") {
                            system_family = fontconfig_matching::SystemFontFamily(api, config);
                            system_family.as_deref().unwrap_or("sans")
                        } else {
                            name
                        };
                        fontconfig_matching::MatchFamily(api, config, family, *weight, *italic, None)
                    };
                    // Blink tries configured preferences before the CSS generic.
                    generic_font_family_settings::PreferredFamilies(generic, locale)
                        .iter()
                        .find_map(|family| lookup(family))
                        .or_else(|| lookup(Generic(generic)))
                }
                SystemFontQuery::Fallback { .. } => {
                    return self.Fallback(api, config, query, base);
                }
                SystemFontQuery::OpenFace { .. } => None,
            };
            face.into_iter().collect()
        }
    }
}

// components/services/font/fontconfig_matching.cc:18-71. FcFontMatch ranks
// families and can return the default face for a PostScript name. FcFontList
// filters the installed faces by the requested name, without substitutions.
unsafe fn MatchUnique(api: &Api, config: Config, name: &str) -> Vec<HostFace> {
    if name.is_empty() {
        return Vec::new();
    }
    for object in [c"postscriptname", c"fullname"] {
        let raw = (api.pattern_new)();
        if raw.is_null() {
            continue;
        }
        let pattern = OwnedPattern { api, raw };
        if !api.AddString(pattern.raw, object, name) {
            return Vec::new();
        }
        if (api.add_bool)(pattern.raw, c"scalable".as_ptr(), 1) == 0 {
            return Vec::new();
        }
        // Request all properties of matching faces so Face can copy the same
        // metadata as a family query. The set owns each returned pattern.
        let raw = (api.font_list)(config, pattern.raw, std::ptr::null_mut());
        if raw.is_null() {
            continue;
        }
        let set = OwnedFontSet { api, raw };
        if (*set.raw).count > 0 {
            if let Some(face) = api.Face(*(*set.raw).fonts) {
                return vec![face];
            }
        }
    }
    Vec::new()
}

fn Generic(name: &str) -> &str {
    match name {
        "ui-serif" => "serif",
        "ui-sans-serif" => "sans-serif",
        "ui-monospace" => "monospace",
        "-apple-system" | "BlinkMacSystemFont" => "system-ui",
        _ => name,
    }
}
const WEIGHTS: &[(f64, f64)] = &[
    (0., 100.),
    (40., 200.),
    (50., 300.),
    (55., 350.),
    (75., 380.),
    (80., 400.),
    (100., 500.),
    (180., 600.),
    (200., 700.),
    (205., 800.),
    (210., 900.),
    (215., 1000.),
];
fn OpenTypeWeight(weight: f64) -> f64 {
    Interpolate(weight, false)
}
fn FontconfigWeight(weight: f64) -> f64 {
    Interpolate(weight, true)
}
fn Interpolate(value: f64, reverse: bool) -> f64 {
    for pair in WEIGHTS.windows(2) {
        let ((from, from_to), (to, to_to)) = if reverse {
            ((pair[0].1, pair[0].0), (pair[1].1, pair[1].0))
        } else {
            (pair[0], pair[1])
        };
        if value <= to {
            return from_to + (value.max(from) - from) / (to - from) * (to_to - from_to);
        }
    }
    if reverse {
        215.
    } else {
        1000.
    }
}
fn ParseVariations(value: &str) -> Vec<FontVariation> {
    value
        .split(',')
        .filter_map(|item| {
            let (tag, value) = item.trim().split_once('=')?;
            let tag: [u8; 4] = tag.trim().as_bytes().try_into().ok()?;
            let value: f32 = value.trim().parse().ok()?;
            value.is_finite().then_some(FontVariation {
                tag: u32::from_be_bytes(tag),
                value,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use font_engine::system::FontPresentation;

    #[test]
    fn weight_roundtrips_and_variations_are_typed() {
        for css in [100., 300., 400., 450., 600., 700., 900., 1000.] {
            assert!((OpenTypeWeight(FontconfigWeight(css)) - css).abs() < 0.001);
        }
        let axes = ParseVariations("wght=625,wdth=87.5,invalid=3,opsz=NaN");
        assert_eq!(axes.len(), 2);
        assert_eq!(axes[0].value, 625.);
        assert_eq!(axes[1].tag, u32::from_be_bytes(*b"wdth"));
    }

    #[test]
    fn installed_fontconfig_queries_preserve_style_unique_name_and_context() {
        let mut host = LinuxFontHost::default();
        if Api::Get().is_none() {
            return;
        }
        let regular = host.Query(
            &SystemFontQuery::MatchGeneric {
                generic: "sans-serif".into(),
                weight: 400.,
                italic: false,
                locale: "en".into(),
            },
            None,
        );
        let Some(regular) = regular.first() else {
            return;
        }; // Fontless hosts remain supported.
        assert!(!regular.path.is_empty());
        // A bare Fontconfig "sans-serif" can select a different face and
        // change line breaks when a web font lacks a Greek glyph.
        let arial = host.Query(
            &SystemFontQuery::MatchFamily {
                family: "Arial".into(),
                weight: 400.,
                italic: false,
                locale: "en".into(),
            },
            None,
        );
        if let Some(preferred) = arial.first() {
            assert_eq!((&regular.path, regular.index), (&preferred.path, preferred.index));
        }
        assert!(host.Query(
            &SystemFontQuery::MatchFamily {
                family: "RechromDefinitelyMissingFamily_78e262".into(),
                weight: 400.,
                italic: false,
                locale: "ja".into(),
            },
            None,
        ).is_empty());
        let bold = host.Query(
            &SystemFontQuery::MatchFamily {
                family: regular.family.clone(),
                weight: 700.,
                italic: false,
                locale: "en".into(),
            },
            None,
        );
        assert!(!bold.is_empty());
        if !regular.unique_name.is_empty() {
            let unique = host.Query(
                &SystemFontQuery::MatchUniqueName {
                    name: regular.unique_name.clone(),
                },
                None,
            );
            assert_eq!(unique.len(), 1);
            assert_eq!(unique[0].path, regular.path);
            assert_eq!(unique[0].index, regular.index);
        }
        assert!(host
            .Query(
                &SystemFontQuery::MatchUniqueName {
                    name: "RechromDefinitelyMissingUniqueFont_78e262".into()
                },
                None
            )
            .is_empty());
        let fallback = host.Query(
            &SystemFontQuery::Fallback {
                text: "水😀".encode_utf16().collect(),
                weight: 400.,
                italic: false,
                locale: "zh-Hant".into(),
                presentation: FontPresentation::Emoji,
                generic_family: font_engine::description::GenericFamilyType::kNoFamily,
                base_face: None,
            },
            Some(regular),
        );
        for face in &fallback {
            assert_eq!(face.locales, ["zh-Hant"]);
            assert!(!face.path.is_empty());
        }
        // This is an installed-font smoke test, not a fixed-font/CJK assumption.
        println!(
            "host regular={} bold={} contextual_candidates={}",
            regular.family,
            bold[0].family,
            fallback.len()
        );
    }
}
