//! NGShapeCache key and hit behaviour (Chromium
//! third_party/blink/renderer/platform/fonts/shaping/ng_shape_cache.h:56-214
//! and its unit test file ng_shape_cache_test.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). The cache is what lets inline
//! layout skip reshaping short repeated texts, so a key that misses a field
//! returns another font's or direction's glyphs.

use super::*;
use crate::fonts::shaping::font_features::{FontFeatureRange, FontFeatureTag};
use crate::fonts::shaping::ng_shape_cache::{NGShapeCache, ShapeCacheKey, ShaperResult};
use foundation::{AtomicString, LayoutHeapScope};
use std::cell::Cell;
use std::hash::{Hash, Hasher};

fn Key(text: &str, direction: TextDirection) -> ShapeCacheKey {
    KeyWith(text, 0, text.encode_utf16().count() as u32, "en", &[], direction, 0)
}

fn KeyWith(
    text: &str,
    start: u32,
    end: u32,
    locale: &str,
    features: &[FontFeatureRange],
    direction: TextDirection,
    fallback_revision: u64,
) -> ShapeCacheKey {
    ShapeCacheKey::new(
        &Text(text),
        start,
        end,
        &AtomicString::FromUtf8(locale.as_bytes()),
        features,
        direction,
        fallback_revision,
    )
}

fn Liga(value: u32) -> FontFeatureRange {
    FontFeatureRange::new(FontFeatureTag::from_chars(b'l', b'i', b'g', b'a'), value)
}

fn StdHash(key: &ShapeCacheKey) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// A shape callback that counts its calls, as Chromium's tests count
/// HarfBuzzShaper invocations behind NGShapeCache::GetOrCreate.
struct Shaper<'a> {
    font: &'a Font,
    text: &'a str,
    direction: TextDirection,
    can_cache: bool,
    calls: Cell<u32>,
}

impl<'a> Shaper<'a> {
    fn new(font: &'a Font, text: &'a str, direction: TextDirection) -> Self {
        Self {
            font,
            text,
            direction,
            can_cache: true,
            calls: Cell::new(0),
        }
    }
    fn Run(&self) -> ShaperResult {
        self.calls.set(self.calls.get() + 1);
        ShaperResult {
            shape_result: HarfBuzzShaper::new(Text(self.text))
                .Shape(self.font, self.direction)
                .cast_const(),
            can_cache: self.can_cache,
        }
    }
    fn GetOrCreate(&self, cache: &mut NGShapeCache, key: &ShapeCacheKey) -> *const ShapeResult {
        cache.GetOrCreate(key, &|| self.Run())
    }
}

// cpp: NGShapeCache::GetOrCreate (ng_shape_cache.h:150-209): an equal key
// returns the retained result without shaping again.
#[test]
fn GetOrCreateReturnsRetainedResultForEqualKey() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let font = FontWith(&[roboto]);
    let mut cache = NGShapeCache::new(roboto);
    let shaper = Shaper::new(&font, "word", TextDirection::kLtr);

    let first = shaper.GetOrCreate(&mut cache, &Key("word", TextDirection::kLtr));
    assert_eq!(shaper.calls.get(), 1);
    assert_eq!(unsafe { &*first }.NumCharacters(), 4);
    let second = shaper.GetOrCreate(&mut cache, &Key("word", TextDirection::kLtr));
    assert_eq!(shaper.calls.get(), 1, "an equal key must hit");
    assert_eq!(first, second);
}

// cpp: ShapeCacheKey operator== and GetHash (ng_shape_cache.h:91-107): every
// field that changes the shaped glyphs is part of the key.
#[test]
fn KeyDistinguishesEveryShapingInput() {
    let base = KeyWith("word", 0, 4, "en", &[], TextDirection::kLtr, 0);
    let same = KeyWith("word", 0, 4, "en", &[], TextDirection::kLtr, 0);
    assert!(base == same);
    assert_eq!(base.GetHash(), same.GetHash());
    assert_eq!(StdHash(&base), StdHash(&same));

    let variants = [
        KeyWith("ward", 0, 4, "en", &[], TextDirection::kLtr, 0),
        KeyWith("word", 1, 4, "en", &[], TextDirection::kLtr, 0),
        KeyWith("word", 0, 3, "en", &[], TextDirection::kLtr, 0),
        KeyWith("word", 0, 4, "tr", &[], TextDirection::kLtr, 0),
        KeyWith("word", 0, 4, "en", &[Liga(0)], TextDirection::kLtr, 0),
        KeyWith("word", 0, 4, "en", &[], TextDirection::kRtl, 0),
        KeyWith("word", 0, 4, "en", &[], TextDirection::kLtr, 1),
    ];
    for (index, variant) in variants.iter().enumerate() {
        assert!(base != *variant, "variant {index} must not equal the base key");
    }
    assert!(
        KeyWith("word", 0, 4, "en", &[Liga(0)], TextDirection::kLtr, 0)
            != KeyWith("word", 0, 4, "en", &[Liga(1)], TextDirection::kLtr, 0),
        "feature values are part of the key"
    );
}

// cpp: NGShapeCache::GetOrCreate: a different direction or fallback revision
// is a miss with its own entry, and both entries stay retained.
#[test]
fn DifferentKeysAreSeparateEntries() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let font = FontWith(&[roboto]);
    let mut cache = NGShapeCache::new(roboto);
    let ltr = Shaper::new(&font, "word", TextDirection::kLtr);
    let rtl = Shaper::new(&font, "word", TextDirection::kRtl);

    let ltr_key = Key("word", TextDirection::kLtr);
    let rtl_key = Key("word", TextDirection::kRtl);
    let ltr_result = ltr.GetOrCreate(&mut cache, &ltr_key);
    let rtl_result = rtl.GetOrCreate(&mut cache, &rtl_key);
    assert_eq!((ltr.calls.get(), rtl.calls.get()), (1, 1));
    assert_ne!(ltr_result, rtl_result);
    assert!(unsafe { &*rtl_result }.IsRtl());

    assert_eq!(ltr.GetOrCreate(&mut cache, &ltr_key), ltr_result);
    assert_eq!(rtl.GetOrCreate(&mut cache, &rtl_key), rtl_result);
    assert_eq!((ltr.calls.get(), rtl.calls.get()), (1, 1));

    let revised = KeyWith("word", 0, 4, "en", &[], TextDirection::kLtr, 1);
    ltr.GetOrCreate(&mut cache, &revised);
    assert_eq!(ltr.calls.get(), 2, "a new fallback revision must reshape");
}

// cpp: NGShapeCache::kMaxTextLengthOfEntries (ng_shape_cache.h:155-157):
// longer texts are shaped on every call and never stored.
#[test]
fn TextLongerThanMaxLengthBypassesCache() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let font = FontWith(&[roboto]);
    let mut cache = NGShapeCache::new(roboto);
    let long_text = "a".repeat(NGShapeCache::kMaxTextLengthOfEntries as usize + 1);
    let shaper = Shaper::new(&font, &long_text, TextDirection::kLtr);
    let key = Key(&long_text, TextDirection::kLtr);

    shaper.GetOrCreate(&mut cache, &key);
    shaper.GetOrCreate(&mut cache, &key);
    assert_eq!(shaper.calls.get(), 2);

    let limit_text = "a".repeat(NGShapeCache::kMaxTextLengthOfEntries as usize);
    let at_limit = Shaper::new(&font, &limit_text, TextDirection::kLtr);
    let key = Key(&limit_text, TextDirection::kLtr);
    at_limit.GetOrCreate(&mut cache, &key);
    at_limit.GetOrCreate(&mut cache, &key);
    assert_eq!(at_limit.calls.get(), 1, "a text at the limit is cached");
}

// cpp: NGShapeCache::GetOrCreateImpl (ng_shape_cache.h:207-209): a result
// the caller marks uncacheable is returned but not stored.
#[test]
fn UncacheableResultIsNotRetained() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let font = FontWith(&[roboto]);
    let mut cache = NGShapeCache::new(roboto);
    let mut shaper = Shaper::new(&font, "word", TextDirection::kLtr);
    shaper.can_cache = false;
    let key = Key("word", TextDirection::kLtr);

    shaper.GetOrCreate(&mut cache, &key);
    shaper.GetOrCreate(&mut cache, &key);
    assert_eq!(shaper.calls.get(), 2);
}

// cpp: NGShapeCache::GetOrCreateImpl (ng_shape_cache.h:207-209): a result
// that used a fallback font is not stored, so a later font load cannot be
// hidden behind a cached fallback shape.
#[test]
fn ResultWithFallbackFontIsNotRetained() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let hebrew = Minimal('Z');
    let font = FontWith(&[roboto, hebrew]);
    let mut cache = NGShapeCache::new(roboto);
    let text: String = [kAlef; 2].iter().collect();
    let shaper = Shaper::new(&font, &text, TextDirection::kRtl);
    let key = Key(&text, TextDirection::kRtl);

    let result = shaper.GetOrCreate(&mut cache, &key);
    assert!(unsafe { &*result }.HasFallbackFonts(roboto));
    shaper.GetOrCreate(&mut cache, &key);
    assert_eq!(shaper.calls.get(), 2);
}

// cpp: NGShapeCache::OnReleaseMemory (ng_shape_cache.h:143-146) drops every
// entry.
#[test]
fn OnReleaseMemoryDropsEntries() {
    let _heap = LayoutHeapScope::new();
    let roboto = Roboto();
    let font = FontWith(&[roboto]);
    let mut cache = NGShapeCache::new(roboto);
    let shaper = Shaper::new(&font, "word", TextDirection::kLtr);
    let key = Key("word", TextDirection::kLtr);

    shaper.GetOrCreate(&mut cache, &key);
    cache.OnReleaseMemory();
    shaper.GetOrCreate(&mut cache, &key);
    assert_eq!(shaper.calls.get(), 2);
    assert_eq!(cache.PrimaryFont(), roboto);
}

// font_fallback_list.cc:226-262. The cache key omits settings that
// only become known after picking a face and splitting by case.
#[test]
fn RunDependentFeaturesBypassTheSimpleShapeCache() {
    use crate::fonts::font_description::FontVariantCaps;
    let _heap = LayoutHeapScope::new();
    let normal = FontWith(&[Roboto()]);
    assert!(normal.HasSimpleFontFeatures());
    let mut caps = normal.GetFontDescription().clone();
    caps.SetVariantCaps(FontVariantCaps::kSmallCaps);
    let variant = normal.CloneWithDescription(caps);
    assert_eq!(normal.GetFontFeatures(), variant.GetFontFeatures());
    assert!(!variant.HasSimpleFontFeatures());
    assert!(variant.CloneWithDescription(FontDescription::default()).HasSimpleFontFeatures());
}
