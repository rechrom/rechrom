//! Platform-neutral catalog selection and resolved font caching.
//!
//! The caller supplies immutable font bytes and an optional platform backend.
//! Catalog registration validates metadata only; font files and platform faces
//! are opened when a request actually selects them.

use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::description::{
    FontSelectionRange, FontSynthesisWeight, kBoldThreshold, kNormalWeightValue,
};
use crate::engine::components::FontComponents;
use crate::system_fonts::{FontPresentation, FontQueryCollector, SystemFontQuery};
use crate::{
    Font, FontBackend, IFontRasterEngine, FontDescription, FontFallbackMetadata, FontFallbackRole,
    FontFamilyType, FontOrientation, FontPlatformData, FontSelectionValue, FontSmoothingMode,
    FontVariation, LayoutLocale, ResolvedFontFeatures,
    SharedFontFamily, SimpleFontData,
};
use foundation::{AtomicString, MakeGarbageCollected, Persistent};
use foundation::{Length};

pub use foundation::FontSmoothing;

// cpp: layoutng/internal/layout_input.h:1018-1023
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FontUnicodeRange {
    pub start: u32,
    pub end: u32,
}
impl Default for FontUnicodeRange {
    fn default() -> Self {
        Self {
            start: 0,
            end: 0x10ffff,
        }
    }
}

// cpp: layoutng/internal/layout_input.h:1031-1052
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    pub family: String,
    pub resolved_family: String,
    pub metrics_family: String,
    pub weight: f64,
    /// Explicit @font-face weight, including a single declared value.
    /// For auto or an omitted descriptor the font supplies the design bounds.
    /// The scalar weight remains the nominal match weight of catalog faces.
    pub weight_range: Option<FontSelectionRange>,
    pub italic: bool,
    // Shared immutable bytes: aliases and layout snapshots must not copy font files.
    pub bytes: crate::SharedFontBytes,
    pub face_index: u32,
    pub variations: Vec<FontVariation>,
    /// Feature defaults from the selected `@font-face` descriptor. Element
    /// `font-feature-settings` and `font-variant-*` values retain precedence.
    pub font_feature_settings: ResolvedFontFeatures,
    pub unicode_ranges: Vec<FontUnicodeRange>,
    /// Platform-catalog classification consumed by FontEngine's fallback
    /// iterator. This does not affect an explicitly requested family.
    pub fallback_role: FontFallbackRole,
    /// BCP-47 locales for which the platform catalog prefers this face.
    pub fallback_locales: Vec<String>,
}

/// Immutable font-resource catalog passed between engine boundaries.
///
/// Cloning this value retains the same catalog allocation. Hosts may still
/// mutate a private snapshot through `DerefMut`; `Arc::make_mut` then performs
/// copy-on-write, so the retained Layout/Paint snapshots remain immutable.
#[derive(Clone, Debug, Default)]
pub struct FontFaceCatalog(Arc<Vec<FontFace>>);

impl FontFaceCatalog {
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<Vec<FontFace>> for FontFaceCatalog {
    fn from(faces: Vec<FontFace>) -> Self {
        Self(Arc::new(faces))
    }
}

impl std::ops::Deref for FontFaceCatalog {
    type Target = Vec<FontFace>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for FontFaceCatalog {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

impl<'a> IntoIterator for &'a FontFaceCatalog {
    type Item = &'a FontFace;
    type IntoIter = std::slice::Iter<'a, FontFace>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a mut FontFaceCatalog {
    type Item = &'a mut FontFace;
    type IntoIter = std::slice::IterMut<'a, FontFace>;

    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).iter_mut()
    }
}

impl PartialEq for FontFaceCatalog {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other) || self.0 == other.0
    }
}
impl Default for FontFace {
    fn default() -> Self {
        Self {
            family: String::new(),
            resolved_family: String::new(),
            metrics_family: String::new(),
            weight: 400.0,
            weight_range: None,
            italic: false,
            bytes: crate::SharedFontBytes::default(),
            face_index: 0,
            variations: Vec::new(),
            font_feature_settings: Vec::new(),
            unicode_ranges: Vec::new(),
            fallback_role: FontFallbackRole::kFamilyOnly,
            fallback_locales: Vec::new(),
        }
    }
}

// cpp: layoutng/internal/layout_font_resolver.h:18-31
pub struct FontRequest<'a> {
    /// The immutable computed description produced by Style. Layout only
    /// rebinds it to the FontCache's resolved faces; it must not rebuild
    /// the description from the smaller face-selection key.
    pub base_description: Option<&'a FontDescription>,
    pub size: f64,
    pub specified_size: f64,
    pub letter_spacing: f64,
    pub word_spacing: f64,
    pub language: &'a str,
    pub families: &'a [String],
    pub weight: f64,
    pub italic: bool,
    pub orientation: FontOrientation,
    pub smoothing: FontSmoothing,
}

impl<'a> FontRequest<'a> {
    // cpp: layoutng/internal/layout_font_resolver.h:30-30
    pub fn new_auto(
        size: f64,
        letter_spacing: f64,
        word_spacing: f64,
        language: &'a str,
        families: &'a [String],
        weight: f64,
        italic: bool,
        orientation: FontOrientation,
    ) -> Self {
        Self {
            base_description: None,
            size,
            specified_size: size,
            letter_spacing,
            word_spacing,
            language,
            families,
            weight,
            italic,
            orientation,
            smoothing: FontSmoothing::kAuto,
        }
    }

    pub fn WithBaseDescription(mut self, description: &'a FontDescription) -> Self {
        self.base_description = Some(description);
        self.specified_size = description.SpecifiedSize() as f64;
        self.smoothing = match description.FontSmoothing() {
            crate::FontSmoothingMode::kNoSmoothing => FontSmoothing::kNone,
            crate::FontSmoothingMode::kAntialiased => FontSmoothing::kAntialiased,
            crate::FontSmoothingMode::kSubpixelAntialiased => FontSmoothing::kSubpixelAntialiased,
            crate::FontSmoothingMode::kAutoSmoothing => FontSmoothing::kAuto,
        };
        self
    }
}

/// FontFallbackList::GetFontData appends the user's standard family after
/// the CSS list. Keep this internal generic separate from an explicit serif
/// request: the configured script preferences can differ.
pub(crate) const STANDARD_FONT_FAMILY: &str = "-webkit-standard";

// CSS family matching uses Unicode default case folding, like the Style-owned
// feature-values registry. Keep the common ASCII comparison allocation-free.
pub fn EqualFamilyName(left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    // String's char* constructor is Latin-1; the host boundary here is UTF-8.
    foundation::String::FromUtf8(left.as_bytes()).FoldCase()
        == foundation::String::FromUtf8(right.as_bytes()).FoldCase()
}

/// FontFaceCache::SegmentedFacesByFamily (core/css/font_face_cache.h:141-171,
/// font_face_cache.cc:55-64,194-214). Both catalog owners replace their
/// whole list on registration. Keep indices in declaration order within
/// each family so selection and unicode-range precedence stay with the owner.
#[derive(Default)]
pub(crate) struct SegmentedFacesByFamily(HashMap<String, Vec<usize>>);

impl SegmentedFacesByFamily {
    fn Key(family: &str) -> String {
        if family.is_ascii() {
            family.to_ascii_lowercase()
        } else {
            foundation::String::FromUtf8(family.as_bytes()).FoldCase().Utf8()
        }
    }

    pub(crate) fn new<'a>(families: impl Iterator<Item = &'a str>) -> Self {
        let mut result = Self::default();
        for (index, family) in families.enumerate() {
            result.0.entry(Self::Key(family)).or_default().push(index);
        }
        result
    }

    pub(crate) fn Find(&self, family: &str) -> &[usize] {
        self.0.get(&Self::Key(family)).map_or(&[], Vec::as_slice)
    }
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:153-175
fn ValidateFontFace(face: &FontFace) {
    // The public Rust family strings are valid UTF-8 by construction.
    if !face.weight.is_finite() || face.weight < 1.0 || face.weight > 1000.0 {
        panic!("FontFace.weight must be within 1..1000");
    }
    if let Some(range) = face.weight_range {
        assert!(
            range.IsValid()
                && range.minimum >= crate::description::kMinWeightValue
                && range.maximum <= crate::description::kMaxWeightValue,
            "FontFace weight range must be within 1..1000"
        );
    }
    for range in &face.unicode_ranges {
        if range.start > range.end || range.end > 0x10ffff {
            panic!("FontFace unicode range is invalid");
        }
    }
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:376-405
struct InputFontFace {
    family: String,
    weight: f64,
    italic: bool,
    source: FontFace,
    prepared: OnceCell<PreparedFontFace>,
    unicode_ranges: Vec<(u32, u32)>,
    variations: Vec<FontVariation>,
    fallback_role: FontFallbackRole,
    fallback_locales: Vec<String>,
}

/// The size-independent half of a catalog face's FontPlatformData: the
/// parsed OpenType face and its platform typeface (FontPlatformData's
/// sk_sp<SkTypeface>), plus one typeface per resolved axis coordinate set.
/// Clones share every owner, so the FontEngine's FontPlatformDataCache and
/// each resolver's catalog hold the same typefaces.
#[derive(Clone)]
struct PreparedFontFace {
    font: Arc<dyn crate::embedder::ITypeface>,
    backend: Option<Arc<dyn FontBackend>>,
    supports_optical_size: bool,
    supports_weight: bool,
    weight_axis: Option<FontSelectionRange>,
    /// Variation instances of `backend`, keyed by the resolved (sorted) axis
    /// coordinates. A typeface is size-independent: every font size of the
    /// same face and coordinates shares one instance, as FontPlatformData
    /// shares its SkTypeface across text sizes (font_platform_data.h).
    instances: Rc<RefCell<Vec<(Vec<FontVariation>, Arc<dyn FontBackend>)>>>,
}

impl PreparedFontFace {
    /// Bound on the variation instances kept per face. `opsz` follows the
    /// specified size, so a page with many sizes of an optical-size font adds
    /// one instance per size; the oldest instance is dropped first (its
    /// SimpleFontData owners keep it alive).
    const MAX_INSTANCES: usize = 64;

    /// FontPlatformData's typeface for `variations`: the face's own typeface
    /// when no axis is set, else the variation instance created once for
    /// these coordinates (FontPlatformDataCache::GetOrCreateFontPlatformData,
    /// font_platform_data_cache.cc:49-72, returns the cached FontPlatformData
    /// and its SkTypeface for a repeated FontCacheKey instead of creating a
    /// typeface again).
    fn BackendWithVariations(&self, variations: &[FontVariation]) -> Option<Arc<dyn FontBackend>> {
        let backend = self.backend.as_ref()?;
        if variations.is_empty() {
            return Some(backend.clone());
        }
        let mut instances = self.instances.borrow_mut();
        if let Some((_, instance)) = instances
            .iter()
            .find(|(coordinates, _)| coordinates.as_slice() == variations)
        {
            return Some(instance.clone());
        }
        let instance = backend.WithVariations(variations);
        if instances.len() >= Self::MAX_INSTANCES {
            instances.remove(0);
        }
        instances.push((variations.to_vec(), instance.clone()));
        Some(instance)
    }
}

/// FontCache's FontPlatformDataCache (font_platform_data_cache.cc:49-72) for
/// the size-independent platform face: one `PreparedFontFace` per catalog
/// face, created on first use and shared by every resolver the FontEngine
/// builds afterwards. A font-set change (an @font-face load, a new system
/// face) rebuilds the resolver and its Font bindings, but, as in Blink, the
/// platform typefaces of faces that are still in the catalog survive it;
/// only FontCache::Invalidate (font_cache.cc:265-276) clears the cache.
#[derive(Default)]
pub(crate) struct FontPlatformDataCache {
    faces: RefCell<std::collections::HashMap<u64, Vec<(FontFace, PreparedFontFace)>>>,
}

/// The same catalog face: every FontFace field, with the bytes compared by
/// identity (a cache entry retains its bytes, so the same storage cannot be
/// reused for other contents while it is cached). Two catalog entries share
/// one prepared face, and so one face identity (FontPlatformData::UniqueID),
/// only when they are the same face in every respect, so the fallback
/// iterator's per-face deduplication sees no new merges.
fn SamePlatformFace(left: &FontFace, right: &FontFace) -> bool {
    crate::SharedFontBytes::ptr_eq(&left.bytes, &right.bytes)
        && left.face_index == right.face_index
        && left.variations == right.variations
        && left.weight.to_bits() == right.weight.to_bits()
        && left.weight_range == right.weight_range
        && left.italic == right.italic
        && left.family == right.family
        && left.resolved_family == right.resolved_family
        && left.metrics_family == right.metrics_family
        && left.unicode_ranges == right.unicode_ranges
        && left.font_feature_settings == right.font_feature_settings
        && left.fallback_role == right.fallback_role
        && left.fallback_locales == right.fallback_locales
}

fn PlatformFaceHash(face: &FontFace) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    face.bytes.storage_identity().hash(&mut hasher);
    face.bytes.len().hash(&mut hasher);
    face.face_index.hash(&mut hasher);
    hasher.finish()
}

impl FontPlatformDataCache {
    fn GetOrCreate(
        &self,
        face: &FontFace,
        components: &FontComponents,
    ) -> PreparedFontFace {
        let key = PlatformFaceHash(face);
        if let Some((_, prepared)) = self
            .faces
            .borrow()
            .get(&key)
            .and_then(|bucket| bucket.iter().find(|(cached, _)| SamePlatformFace(cached, face)))
        {
            return prepared.clone();
        }
        let prepared = PrepareFontFace(face, components);
        self.faces
            .borrow_mut()
            .entry(key)
            .or_default()
            .push((face.clone(), prepared.clone()));
        prepared
    }

    /// Drop the platform faces a rebuilt catalog no longer lists (a removed
    /// @font-face, a replaced face set), so the cache retains no font bytes
    /// the FontEngine has released.
    pub(crate) fn RetainCatalogFaces(&self, faces: &[FontFace]) {
        let mut cached = self.faces.borrow_mut();
        if cached.is_empty() {
            return;
        }
        let mut catalog: std::collections::HashMap<u64, Vec<&FontFace>> =
            std::collections::HashMap::with_capacity(faces.len());
        for face in faces {
            catalog.entry(PlatformFaceHash(face)).or_default().push(face);
        }
        cached.retain(|key, bucket| {
            let Some(listed) = catalog.get(key) else {
                return false;
            };
            bucket.retain(|(cached_face, _)| {
                listed.iter().any(|face| SamePlatformFace(cached_face, face))
            });
            !bucket.is_empty()
        });
    }

    /// FontCache::Invalidate (font_cache.cc:265-276):
    /// `font_platform_data_cache_.Clear()`.
    pub(crate) fn Clear(&self) {
        self.faces.borrow_mut().clear();
    }
}

impl InputFontFace {
    fn Prepare(
        &self,
        components: &FontComponents,
        platform_data: &FontPlatformDataCache,
    ) -> &PreparedFontFace {
        self.prepared
            .get_or_init(|| platform_data.GetOrCreate(&self.source, components))
    }
}

fn PrepareFontFace(face: &FontFace, components: &FontComponents) -> PreparedFontFace {
    let font = components.typefaces.as_deref()
        .expect("face resolution requires a typeface engine")
        .Open(face);
    let factory = components.raster.as_deref();
    let weight_axis = font.VariationAxisRange(WEIGHT_TAG);
    PreparedFontFace {
        // FontPlatformDataFromNSFont applies registered CSS axes to
        // system-ui too. In particular, font-optical-sizing:auto uses
        // the specified CSS size before explicit variation settings.
        supports_optical_size: face
            .variations
            .iter()
            .any(|axis| axis.tag == OPTICAL_SIZE_TAG)
            || font.HasVariationAxis(OPTICAL_SIZE_TAG),
        weight_axis,
        supports_weight: weight_axis.is_some()
            || face.variations.iter().any(|axis| axis.tag == WEIGHT_TAG)
            || font.HasVariationAxis(WEIGHT_TAG),
        font,
        backend: factory.filter(|f| f.Supports(&face.bytes)).map(|f| f.Create(face)),
        instances: Rc::default(),
    }
}

struct InputFontEntry {
    description: FontDescription,
    size: f64,
    specified_size: f64,
    letter_spacing: f64,
    word_spacing: f64,
    orientation: FontOrientation,
    language: String,
    families: Vec<String>,
    weight: f64,
    italic: bool,
    smoothing: FontSmoothing,
    font: Persistent<Font>,
}

struct FontCatalog {
    faces: Vec<InputFontFace>,
    segmented_faces: SegmentedFacesByFamily,
    components: FontComponents,
    /// The FontEngine's FontPlatformDataCache, shared by every catalog it
    /// builds until FontCache::Invalidate.
    platform_data: Rc<FontPlatformDataCache>,
}

struct ResolvedFontData {
    font: Persistent<SimpleFontData>,
}

// The catalog and initialized data remain owned by the resolved Font even
// when the caller replaces its resolver/catalog. No callback borrows Layout.
// This is the Font's FontFallbackList (platform/fonts/font_fallback_list.h):
// FontEngine-owned, request-specific lazy resolution of catalog faces. It
// retains every returned face for at least its own lifetime.
pub(crate) struct ResolvedFontSource {
    catalog: Rc<FontCatalog>,
    description: FontDescription,
    specified_size: f64,
    weight: f64,
    italic: bool,
    orientation: FontOrientation,
    device_scale_factor: f32,
    selections: Vec<FontFaceSelection>,
    fonts: Vec<OnceCell<ResolvedFontData>>,
    queries: Rc<RefCell<Option<FontQueryCollector>>>,
    #[cfg(test)]
    reported_missing: RefCell<Vec<Vec<u16>>>,
}

impl ResolvedFontSource {
    /// A source whose only face is the already resolved `primary`, with no
    /// query outbox. Shaper tests read the texts `ReportMissing` received.
    #[cfg(test)]
    pub(crate) fn ForTesting(primary: *const SimpleFontData, face_count: usize) -> Rc<Self> {
        let fonts = (0..face_count)
            .map(|_| {
                let cell = OnceCell::new();
                let _ = cell.set(ResolvedFontData {
                    font: Persistent::from_ptr(primary.cast_mut()),
                });
                cell
            })
            .collect();
        Rc::new(Self {
            catalog: Rc::new(FontCatalog {
                faces: Vec::new(),
                segmented_faces: Default::default(),
                components: Default::default(),
                platform_data: Rc::default(),
            }),
            description: FontDescription::default(),
            specified_size: 16.0,
            weight: 400.0,
            italic: false,
            orientation: FontOrientation::kHorizontal,
            device_scale_factor: 1.0,
            selections: Vec::new(),
            fonts,
            queries: Rc::new(RefCell::new(None)),
            reported_missing: RefCell::new(Vec::new()),
        })
    }

    #[cfg(test)]
    pub(crate) fn ReportedMissingForTesting(&self) -> Vec<Vec<u16>> {
        self.reported_missing.borrow().clone()
    }

    pub(crate) fn WillUseFontData(&self, text: &[u16]) {
        if let Some(queries) = self.queries.borrow().as_ref() {
            queries.RequestWebFonts(&self.description, text, false);
        }
    }

    // FontFallbackList::GetFontData, font_fallback_list.cc:148-187. The
    // ordered catalog contains ready faces only. Consult the CSS families
    // up to the next candidate before it can satisfy the missing clusters.
    pub(crate) fn WillUseFallbackFontData(&self, index: usize, hints: &[u32]) {
        let family = |i: usize| self.selections.get(i)?.requested_family.as_ref();
        let next = family(index);
        if index == 0 || family(index - 1) == next {
            return;
        }
        if let Some(queries) = self.queries.borrow().as_ref() {
            queries.RequestWebFontRanges(
                &self.description,
                hints.iter().copied(),
                crate::web_fonts::WebFontSearch::Through(next),
            );
        }
    }

    pub(crate) fn FontDataAt(&self, position: usize) -> *const SimpleFontData {
        self.fonts[position]
            .get_or_init(|| {
                let selection = &self.selections[position];
                let index = selection.face_index;
                let face = &self.catalog.faces[index];
                let prepared = face.Prepare(
                    &self.catalog.components,
                    &self.catalog.platform_data,
                );
                let description = &self.description;
                let effective_size = description.EffectiveFontSize();
                // cpp: core/css/css_segmented_font_face.cc:116-119 and
                // platform/fonts/font_custom_platform_data.cc:133-153.
                // Match the CSS capabilities first. Only auto takes the
                // variable font's design range. Explicit variation settings
                // still override the coordinate in ResolveFontVariations.
                let requested = FontSelectionValue::from_double(self.weight);
                let descriptor = face.source.weight_range;
                let weight = descriptor.or(prepared.weight_axis)
                    .map_or(self.weight, |range| range.clampToRange(requested).ToFloat() as f64);
                let synthetic_bold = requested >= kBoldThreshold
                    && matches!(
                        description.GetFontSynthesisWeight(),
                        FontSynthesisWeight::kAutoFontSynthesisWeight
                    )
                    && match (descriptor, prepared.weight_axis) {
                        (Some(range), _) => range.maximum < kBoldThreshold,
                        (None, Some(axis)) => face.weight < kBoldThreshold.ToFloat() as f64
                            && axis.maximum <= kNormalWeightValue,
                        (None, None) => face.weight < kBoldThreshold.ToFloat() as f64
                            && !prepared.supports_weight,
                    };
                let variations = ResolveFontVariations(
                    &face.variations,
                    prepared.supports_optical_size
                        && description.FontOpticalSizing()
                            == crate::fonts::font_optical_sizing::OpticalSizing::kAutoOpticalSizing,
                    prepared.supports_weight,
                    // Optical sizing uses the specified CSS size, not the zoomed
                    // or font-size-adjusted effective size.
                    self.specified_size,
                    weight,
                    description,
                );
                let typeface = prepared.font.Instance(
                    effective_size as f64,
                    self.specified_size,
                    &variations,
                );
                // The typeface is shared by every size of this face and axis
                // coordinate set (FontPlatformDataCache, see
                // PreparedFontFace::BackendWithVariations); only the
                // size-dependent FontPlatformData below is per request.
                let backend = prepared.BackendWithVariations(&variations);
                let platform = MakeGarbageCollected(FontPlatformData::new(
                    self.catalog.components.shaping.clone(),
                    typeface,
                    backend,
                    effective_size,
                    synthetic_bold,
                    self.italic && !face.italic,
                    description.TextRendering(),
                    ResolvedFeaturesForSelection(
                        description,
                        selection,
                        &face.source.font_feature_settings,
                    ),
                    self.orientation,
                    face.unicode_ranges.clone(),
                ));
                let data = unsafe { &mut *platform };
                data.SetResourceFaceIndex(index as u32);
                data.SetDeviceScaleFactor(self.device_scale_factor);
                let simple = SimpleFontData::Create(platform);
                ResolvedFontData {
                    font: Persistent::from_ptr(simple),
                }
            })
            .font
            .Get()
    }

    pub(crate) fn ReportMissing(&self, text: &[u16], priority: crate::FontFallbackPriority) {
        #[cfg(test)]
        self.reported_missing.borrow_mut().push(text.to_vec());
        if let Some(queries) = self.queries.borrow().as_ref() {
            if let Some(query) = self.FallbackQuery(text, priority, queries) {
                queries.FallbackReadyLimit(&query, true);
            }
        }
    }

    /// Generation of the live fallback answer set used by shaping. Chromium
    /// normally changes Font/SimpleFontData identity when FontCache answers
    /// change. This source updates contextual ranks in place, so it exposes
    /// the equivalent generation and a provisional .notdef result cannot
    /// survive in NGShapeCache after the host answer arrives.
    pub(crate) fn ShapeCacheRevision(&self) -> u64 {
        self.queries
            .borrow()
            .as_ref()
            .map_or(0, FontQueryCollector::Revision)
    }

    /// Query-specific ranks without platform I/O. None uses the caller's
    /// static catalog; a missing rank excludes a host face from this query.
    /// usize::MAX keeps caller-owned fallback eligible under metadata ranking.
    pub(crate) fn SystemFallbackRanks(
        &self,
        text: &[u16],
        priority: crate::FontFallbackPriority,
    ) -> Option<Vec<Option<usize>>> {
        let queries = self.queries.borrow();
        let queries = queries.as_ref()?;
        let query = self.FallbackQuery(text, priority, queries);
        let limit = query
            .as_ref()
            .map_or(0, |query| queries.FallbackReadyLimit(query, false));
        let system = queries.Matches(query.as_ref());
        Some(
            self.selections
                .iter()
                .map(|selection| {
                    let face = &self.catalog.faces[selection.face_index].source;
                    match system.FaceId(face) {
                        None => Some(usize::MAX),
                        Some(id) => system.Rank(id).filter(|&rank| rank < limit),
                    }
                })
                .collect(),
        )
    }
}

impl ResolvedFontSource {
    fn FallbackQuery(
        &self,
        text: &[u16],
        priority: crate::FontFallbackPriority,
        queries: &FontQueryCollector,
    ) -> Option<SystemFontQuery> {
        use text_break::character::Character;
        let mut meaningful = false;
        for character in char::decode_utf16(text.iter().copied()) {
            let character = character.unwrap_or(char::REPLACEMENT_CHARACTER) as i32;
            if Character::IsPrivateUse(character) || Character::IsNonCharacter(character) {
                return None;
            }
            meaningful |= !Character::IsDefaultIgnorable(character);
        }
        meaningful.then(|| SystemFontQuery::Fallback {
            text: text.to_vec(),
            weight: self.weight,
            italic: self.italic,
            locale: self.description.LocaleOrDefault().Ascii(),
            presentation: if crate::fonts::font_fallback_priority::IsEmojiPresentationEmoji(
                priority,
            ) {
                FontPresentation::Emoji
            } else {
                FontPresentation::Text
            },
            generic_family: self.description.GenericFamily(),
            base_face: self
                .selections
                .get(PrimaryFontPosition(&self.catalog.faces, &self.selections))
                .and_then(|selection| {
                    queries.FaceId(&self.catalog.faces[selection.face_index].source)
                }),
        })
    }
}

/// Owns catalog matching, platform face admission, and resolved request caches.
///
/// Construction never parses catalog bytes. Resolution admits the primary
/// face; ordered fallback faces are admitted only when Font's iterator selects
/// them for a shaping request.
pub struct FontResolver {
    catalog: Rc<FontCatalog>,
    fonts_: Vec<InputFontEntry>,
    /// Hash of each entry's request key to its positions in `fonts_`, so a
    /// lookup compares full descriptions only within one bucket (Blink's
    /// FontCache is a hash map keyed by the font description).
    fonts_index: std::collections::HashMap<u64, Vec<usize>>,
    sources: Vec<Rc<ResolvedFontSource>>,
    queries: Rc<RefCell<Option<FontQueryCollector>>>,
    device_scale_factor: f32,
}

// cpp: third_party/blink/renderer/core/css/font_size_functions.cc:132-168
fn FontAspectValue(
    font_data: &SimpleFontData,
    metric: crate::fonts::font_size_adjust::Metric,
) -> Option<f32> {
    use crate::fonts::font_size_adjust::Metric;

    let font_size = font_data.PlatformData().size();
    if font_size == 0.0 {
        return None;
    }
    let metrics = font_data.GetFontMetrics();
    let value = match metric {
        Metric::kCapHeight if metrics.CapHeight() > 0.0 => metrics.CapHeight() / font_size,
        Metric::kChWidth if metrics.HasZeroWidth() => metrics.ZeroWidth() / font_size,
        Metric::kIcWidth => font_data
            .IdeographicAdvanceWidth()
            .map_or(1.0, |value| value / font_size),
        Metric::kIcHeight => font_data
            .IdeographicAdvanceHeight()
            .map_or(1.0, |value| value / font_size),
        Metric::kExHeight if metrics.HasXHeight() => metrics.XHeight() / font_size,
        // CSS Fonts specifies a fallback multiplier of 1 for unavailable
        // metrics; Chromium's AspectValue follows that rule.
        _ => 1.0,
    };
    Some(value)
}

impl FontResolver {
    // cpp: layoutng/internal/boundary/layout_boundary.cc:146-200
    pub fn new(faces: &[FontFace], backend_factory: Option<Arc<dyn IFontRasterEngine>>) -> Self {
        Self::new_with_device_scale_factor(faces, backend_factory, 1.0)
    }

    pub fn new_with_device_scale_factor(
        faces: &[FontFace],
        backend_factory: Option<Arc<dyn IFontRasterEngine>>,
        device_scale_factor: f32,
    ) -> Self {
        Self::new_with_platform_data_cache(
            faces,
            FontComponents { raster: backend_factory, ..Default::default() },
            device_scale_factor,
            Rc::default(),
        )
    }

    /// A resolver over the FontEngine's FontPlatformDataCache: faces the
    /// cache already prepared reuse their parsed face and platform typefaces
    /// (FontCache::GetFontPlatformData, font_cache.cc:155-170). The cache
    /// must belong to the same backend factory.
    pub(crate) fn new_with_platform_data_cache(
        faces: &[FontFace],
        components: FontComponents,
        device_scale_factor: f32,
        platform_data: Rc<FontPlatformDataCache>,
    ) -> Self {
        assert!(
            !faces.is_empty(),
            "font catalog must contain an OpenType face"
        );
        let device_scale_factor = if device_scale_factor.is_finite() && device_scale_factor > 0.0 {
            device_scale_factor
        } else {
            1.0
        };
        let faces_ = faces
            .iter()
            .map(|face| {
                ValidateFontFace(face);
                InputFontFace {
                    family: face.family.clone(),
                    weight: face.weight,
                    italic: face.italic,
                    source: face.clone(),
                    prepared: OnceCell::new(),
                    unicode_ranges: face
                        .unicode_ranges
                        .iter()
                        .map(|range| (range.start, range.end))
                        .collect(),
                    variations: face.variations.clone(),
                    fallback_role: face.fallback_role,
                    fallback_locales: face.fallback_locales.clone(),
                }
            })
            .collect();
        Self {
            catalog: Rc::new(FontCatalog {
                faces: faces_,
                segmented_faces: SegmentedFacesByFamily::new(
                    faces.iter().map(|face| face.family.as_str()),
                ),
                components,
                platform_data,
            }),
            fonts_: Vec::new(),
            fonts_index: std::collections::HashMap::new(),
            sources: Vec::new(),
            queries: Rc::new(RefCell::new(None)),
            device_scale_factor,
        }
    }

    /// Install a pure host-query outbox. No host callback is invoked during
    /// matching or shaping. Existing resolved sources share this outbox.
    pub fn SetQueryCollector(&mut self, collector: Option<FontQueryCollector>) {
        *self.queries.borrow_mut() = collector;
    }

    // cpp: layoutng/internal/boundary/layout_boundary.cc:202-217
    fn CachedFont(
        &self,
        request: &FontRequest<'_>,
        description: &FontDescription,
    ) -> Option<*mut Font> {
        if !request.weight.is_finite() || request.weight < 1.0 || request.weight > 1000.0 {
            panic!("font request weight must be within 1..1000");
        }
        let positions = self.fonts_index.get(&FontRequestKey(request))?;
        let entry = positions.iter().map(|&index| &self.fonts_[index]).find(|entry| {
            entry.description == *description
                && entry.size == request.size
                && entry.specified_size == request.specified_size
                && entry.letter_spacing == request.letter_spacing
                && entry.word_spacing == request.word_spacing
                && entry.orientation == request.orientation
                && entry.language == request.language
                && entry.weight == request.weight
                && entry.italic == request.italic
                && entry.smoothing == request.smoothing
                && entry.families.as_slice() == request.families
        })?;
        Some(entry.font.Get())
    }

    // FontBuilder::UpdateAdjustedSize resolves primary metrics before creating
    // the adjusted instance. Keep both sources alive for stable paint identity.
    fn BuildResolvedFonts(
        &mut self,
        request: &FontRequest<'_>,
        description: &FontDescription,
        order: &[FontFaceSelection],
    ) -> Rc<ResolvedFontSource> {
        let source = Rc::new(ResolvedFontSource {
            catalog: self.catalog.clone(),
            description: description.clone(),
            specified_size: request.specified_size,
            weight: request.weight,
            italic: request.italic,
            orientation: request.orientation,
            device_scale_factor: self.device_scale_factor,
            selections: order.to_vec(),
            fonts: order.iter().map(|_| OnceCell::new()).collect(),
            queries: self.queries.clone(),
            #[cfg(test)]
            reported_missing: RefCell::new(Vec::new()),
        });
        self.sources.push(source.clone());
        source
    }

    fn FaceIndexFor(&self, font: *const SimpleFontData) -> usize {
        assert!(!font.is_null(), "font face index");
        unsafe { &*font }.PlatformData().ResourceFaceIndex() as usize
    }

    fn VariationsFor(&self, font: *const SimpleFontData) -> &[FontVariation] {
        assert!(!font.is_null(), "font variations");
        unsafe { &*font }.PlatformData().ResourceVariations()
    }
}

impl FontResolver {
    // cpp: layoutng/internal/boundary/layout_boundary.cc:202-361
    pub fn Resolve(&mut self, request: &FontRequest<'_>) -> &mut Font {
        use crate::engine::trace;
        // FontEngine.ResolveFont: one CSS font binding (FontBuilder +
        // FontCache::GetFont); `cache_hit` marks a retained Font.
        let mut trace_span = trace::Span("FontEngine.ResolveFont");
        trace::Add(trace::Counter::ResolveFontCalls, 1);
        if let Some(span) = &mut trace_span {
            span.set("families", request.families.len() as f64);
            span.set("size", request.size);
            span.set("weight", request.weight);
        }
        // Preserve the complete computed description produced by Style. The
        // old reconstruction from `default()` silently discarded translated
        // properties such as font-size-adjust and OpenType feature controls.
        let has_base_description = request.base_description.is_some();
        let mut description = request.base_description.cloned().unwrap_or_default();
        description.SetSpecifiedSize(request.specified_size as f32);
        description.SetComputedSize(request.size as f32);
        description.SetAdjustedSize(request.size as f32);
        description.SetLetterSpacing(&Length::Fixed(request.letter_spacing));
        description.SetWordSpacing(&Length::Fixed(request.word_spacing));
        description.SetOrientation(request.orientation);
        if !has_base_description {
            description.SetWeight(FontSelectionValue::from_double(request.weight));
            description.SetStyle(FontSelectionValue::from_int(if request.italic {
                14
            } else {
                0
            }));
        }
        description.SetFontSmoothing(match request.smoothing {
            FontSmoothing::kNone => FontSmoothingMode::kNoSmoothing,
            FontSmoothing::kAntialiased => FontSmoothingMode::kAntialiased,
            FontSmoothing::kSubpixelAntialiased => FontSmoothingMode::kSubpixelAntialiased,
            FontSmoothing::kAuto => FontSmoothingMode::kAutoSmoothing,
        });
        if !request.language.is_empty() {
            let locale = AtomicString::FromUtf8(request.language.as_bytes());
            description.SetLocale(LayoutLocale::GetShared(&locale));
        }
        if !request.families.is_empty() {
            let mut family_chain: Option<Arc<SharedFontFamily>> = None;
            for family in request.families.iter().rev() {
                let name = AtomicString::FromUtf8(family.as_bytes());
                family_chain = Some(SharedFontFamily::Create(
                    name,
                    FontFamilyType::kFamilyName,
                    family_chain,
                ));
            }
            description.SetFamily(family_chain.as_ref().expect("nonempty font family"));
        }
        if let Some(queries) = self.queries.borrow().as_ref() {
            for family in request.families {
                let indices = self.catalog.segmented_faces.Find(family);
                if !indices.is_empty() && {
                    let system = queries.Matches(None);
                    indices.iter().any(|&index| system.FaceId(&self.catalog.faces[index].source).is_none())
                } {
                    continue;
                }
                queries.Push(FamilyQuery(
                    family,
                    request,
                    &description.LocaleOrDefault().Ascii(),
                ));
            }
            // FontFallbackList::DeterminePrimarySimpleFontData
            // (font_fallback_list.cc): the primary font is the first family's
            // face for the space character, and a web font face covering it
            // that is not loaded yet begins loading
            // (CustomFontData::BeginLoadIfNeeded) even when no text is
            // shaped with it: line height, the strut and baselines read the
            // primary font. Loaded or failed faces emit nothing.
            queries.RequestWebFonts(&description, &[0x20], false);
        }
        let cache_description = description.clone();
        if let Some(font) = self.CachedFont(request, &cache_description) {
            trace::Add(trace::Counter::ResolveFontCacheHits, 1);
            if let Some(span) = &mut trace_span {
                span.set("cache_hit", 1.);
            }
            return unsafe { &mut *font };
        }
        let order = OrderFontFaces(
            &self.catalog,
            request,
            self.queries.borrow().as_ref(),
            &description.LocaleOrDefault().Ascii(),
        );
        let primary_position = PrimaryFontPosition(&self.catalog.faces, &order.selections);
        let mut ordered_fonts = self.BuildResolvedFonts(request, &description, &order.selections);
        let mut primary_font = ordered_fonts.FontDataAt(primary_position);
        if description.HasSizeAdjust() && description.ComputedSize() != 0.0 {
            let adjust = description.SizeAdjust();
            let aspect = FontAspectValue(unsafe { &*primary_font }, adjust.GetMetric());
            if adjust.IsFromFont()
                && adjust.Value()
                    == crate::fonts::font_size_adjust::FontSizeAdjust::kFontSizeAdjustNone
            {
                description.SetSizeAdjust(
                    &crate::fonts::font_size_adjust::FontSizeAdjust::with_metric_and_type(
                        aspect.unwrap_or(
                            crate::fonts::font_size_adjust::FontSizeAdjust::kFontSizeAdjustNone,
                        ),
                        adjust.GetMetric(),
                        crate::fonts::font_size_adjust::ValueType::kFromFont,
                    ),
                );
            }
            let adjust = description.SizeAdjust();
            if adjust.Value() != crate::fonts::font_size_adjust::FontSizeAdjust::kFontSizeAdjustNone
            {
                if let Some(aspect) = aspect.filter(|value| *value != 0.0) {
                    let adjusted = (adjust.Value() / aspect) * description.ComputedSize();
                    if adjusted.is_finite() && adjusted > 0.0 {
                        description.SetAdjustedSize(adjusted);
                        ordered_fonts =
                            self.BuildResolvedFonts(request, &description, &order.selections);
                        primary_font = ordered_fonts.FontDataAt(primary_position);
                    }
                }
            }
        }
        if let Some(span) = &mut trace_span {
            // The binding a font bug usually needs: which face became primary
            // for the requested family list, and why (weight, italic, size
            // adjustment, variations). Formatted only while recording.
            span.set("cache_hit", 0.);
            span.set("faces", order.selections.len() as f64);
            span.set("font_group_length", order.font_group_length as f64);
            span.set("primary_position", primary_position as f64);
            let face = &self.catalog.faces[order.selections[primary_position].face_index];
            let variations = self.VariationsFor(primary_font);
            trace::Text(
                "FontEngine.ResolveFont.Binding",
                || {
                    format!(
                        "families={:?} locale={} requested_weight={} italic={} size={} primary={} ({}) face_weight={} face_italic={} size_adjust={:?} variations={:?}",
                        request.families,
                        request.language,
                        request.weight,
                        request.italic,
                        request.size,
                        face.family,
                        trace::FaceName(primary_font),
                        face.weight,
                        face.italic,
                        description.SizeAdjust(),
                        variations,
                    )
                },
                &[("faces", order.selections.len() as f64)],
            );
        }
        let fallback_metadata: Vec<FontFallbackMetadata> = order
            .selections
            .iter()
            .map(|selection| {
                let face = &self.catalog.faces[selection.face_index];
                FontFallbackMetadata {
                    role: face.fallback_role,
                    locales: face.fallback_locales.clone(),
                    weight: face.weight as f32,
                    italic: face.italic,
                }
            })
            .collect();
        let font = MakeGarbageCollected(Font::new_with_lazy_fallbacks(
            description,
            ordered_fonts,
            primary_font,
            &fallback_metadata,
            order.font_group_length,
        ));
        self.fonts_index
            .entry(FontRequestKey(request))
            .or_default()
            .push(self.fonts_.len());
        self.fonts_.push(InputFontEntry {
            description: cache_description,
            size: request.size,
            specified_size: request.specified_size,
            letter_spacing: request.letter_spacing,
            word_spacing: request.word_spacing,
            orientation: request.orientation,
            language: request.language.to_owned(),
            families: request.families.to_vec(),
            weight: request.weight,
            italic: request.italic,
            smoothing: request.smoothing,
            font: Persistent::from_ptr(font),
        });
        unsafe { &mut *font }
    }

    pub fn FaceIndex(&self, font_data: *const SimpleFontData) -> usize {
        self.FaceIndexFor(font_data)
    }

    pub fn Variations(&self, font_data: *const SimpleFontData) -> &[FontVariation] {
        self.VariationsFor(font_data)
    }
}

// cpp: platform/fonts/font_selection_algorithm.cc:98-135, WeightDistance.
// Inside a range the distance is zero. Outside it the directional search
// compares the near endpoint, using the same ordering as a single weight.
pub fn FontWeightRangeRank(range: FontSelectionRange, requested: f64) -> (u8, f64) {
    let request = FontSelectionValue::from_double(requested);
    FontWeightRank(range.clampToRange(request).ToFloat() as f64, request.ToFloat() as f64)
}

// Blink FontSelectionAlgorithm / CSS Fonts weight matching is directional.
// Above 500, prefer a heavier face before searching lighter weights; between
// 400 and 500, first search upward through 500, then downward, then above 500.
pub fn FontWeightRank(candidate: f64, requested: f64) -> (u8, f64) {
    if requested < 400.0 {
        if candidate <= requested {
            (0, requested - candidate)
        } else {
            (1, candidate - requested)
        }
    } else if requested <= 500.0 {
        if candidate >= requested && candidate <= 500.0 {
            (0, candidate - requested)
        } else if candidate < requested {
            (1, requested - candidate)
        } else {
            (2, candidate - requested)
        }
    } else if candidate >= requested {
        (0, candidate - requested)
    } else {
        (1, requested - candidate)
    }
}

// CSSFontSelector resolves named alternates for the requested CSS family,
// before selecting an actual web/system face. Retain that identity across
// aliases and unicode-range segmentation. Character/platform fallback has no
// requested family and must not acquire aliases from its internal face name.
#[derive(Clone)]
struct FontFaceSelection {
    face_index: usize,
    requested_family: Option<AtomicString>,
}

fn ResolvedFeaturesForSelection(
    description: &FontDescription,
    selection: &FontFaceSelection,
    descriptor_features: &[crate::FontFeatureValue],
) -> ResolvedFontFeatures {
    let mut resolved = if let Some(family) = &selection.requested_family {
        if let Some((_, features)) =
            description
                .ResolvedFontFeaturesForFamilies()
                .iter()
                .find(|(requested, _)| {
                    requested == family || EqualFamilyName(&requested.Utf8(), &family.Utf8())
                })
        {
            features.clone()
        } else {
            description.FontVariantAlternatesValue().map_or_else(
                ResolvedFontFeatures::default,
                |alternates| {
                    let no_lookup = |_: &AtomicString| Vec::new();
                    alternates
                        .Resolve(
                            no_lookup, no_lookup, no_lookup, no_lookup, no_lookup, no_lookup,
                        )
                        .GetResolvedFontFeatures()
                        .clone()
                },
            )
        }
    } else {
        // No table still requires resolution for historical-forms. Do not carry
        // named features from another requested family into platform fallback.
        description.FontVariantAlternatesValue().map_or_else(
            ResolvedFontFeatures::default,
            |alternates| {
                let no_lookup = |_: &AtomicString| Vec::new();
                alternates
                    .Resolve(
                        no_lookup, no_lookup, no_lookup, no_lookup, no_lookup, no_lookup,
                    )
                    .GetResolvedFontFeatures()
                    .clone()
            },
        )
    };
    // cpp: platform/fonts/resolved_font_features.cc:14-42. CSS properties
    // override the @font-face descriptor, and font-variant-alternates has the
    // same higher priority when it resolves to the same OpenType tag.
    let property_settings = description.FeatureSettings();
    for feature in descriptor_features {
        let property_has_tag = property_settings
            .is_some_and(|settings| settings.iter().any(|setting| setting.Tag() == feature.tag));
        if !property_has_tag && !resolved.iter().any(|existing| existing.tag == feature.tag) {
            resolved.push(*feature);
        }
    }
    resolved
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:259-292
struct FontFaceOrder {
    selections: Vec<FontFaceSelection>,
    font_group_length: usize,
}

// FontFamily::InferredTypeFor (platform/fonts/font_family.cc:63-74
// at 6c1d401f). Names such as ui-sans-serif must go through family
// matching so an unavailable face falls through to the next CSS family.
fn FamilyQuery(family: &str, request: &FontRequest<'_>, locale: &str) -> SystemFontQuery {
    if matches!(
        family.to_ascii_lowercase().as_str(),
        "serif"
            | "sans-serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "math"
    ) {
        SystemFontQuery::MatchGeneric {
            generic: family.to_owned(),
            weight: request.weight,
            italic: request.italic,
            locale: locale.to_owned(),
        }
    } else {
        SystemFontQuery::MatchFamily {
            family: family.to_owned(),
            weight: request.weight,
            italic: request.italic,
            locale: locale.to_owned(),
        }
    }
}

fn OrderFontFaces(
    catalog: &FontCatalog,
    request: &FontRequest<'_>,
    queries: Option<&FontQueryCollector>,
    locale: &str,
) -> FontFaceOrder {
    let matcher = catalog.components.matching.as_deref();
    let faces = &catalog.faces;
    let mut order = Vec::with_capacity(faces.len());
    let mut selected = vec![false; faces.len()];
    let append_best_face = |family: &str,
                            requested_family: Option<&str>,
                            order: &mut Vec<FontFaceSelection>,
                            selected: &mut [bool]| {
        if family.is_empty() {
            return;
        }
        let indices = catalog.segmented_faces.Find(family);
        if indices.is_empty() {
            return;
        }
        let query = if requested_family.is_none() && family == STANDARD_FONT_FAMILY {
            SystemFontQuery::MatchGeneric {
                generic: family.to_owned(),
                weight: request.weight,
                italic: request.italic,
                locale: locale.to_owned(),
            }
        } else {
            FamilyQuery(family, request, locale)
        };
        // FontFallbackList advances to the next CSS family after the
        // selected platform face. Other locales and styles can share this
        // alias in the catalog, but are not extra faces of this CSS family.
        // Retain caller-owned unicode-range segments and provisional matches
        // until the host has answered this exact query.
        let mut candidates = Vec::with_capacity(indices.len());
        {
            let system = queries.map(|queries| queries.Matches(Some(&query)));
            for &index in indices {
                if selected[index] {
                    continue;
                }
                let face = &faces[index].source;
                let rank = match &system {
                    Some(matches) => match matches.FaceId(face) {
                        Some(id) => matches.Rank(id).map_or((2, 0), |rank| (1, rank)),
                        None => (0, 0),
                    },
                    None => (0, 0),
                };
                candidates.push((index, rank));
            }
        }
        if candidates.iter().any(|(_, rank)| rank.0 == 1) {
            candidates.retain(|(_, rank)| rank.0 != 2);
        }
        candidates.sort_by(|&(left, a), &(right, b)| {
            a.cmp(&b).then_with(|| matcher.map_or(std::cmp::Ordering::Equal, |matcher| {
                matcher.Compare(request, &faces[left].source, &faces[right].source)
            }))
        });
        for (index, _) in candidates {
            selected[index] = true;
            order.push(FontFaceSelection {
                face_index: index,
                requested_family: requested_family.map(|name| AtomicString::FromUtf8(name.as_bytes())),
            });
        }
    };
    for family in request.families {
        append_best_face(family, Some(family), &mut order, &mut selected);
    }
    // cpp: font_fallback_list.cc FontFallbackList::GetFontData. Once every
    // family is scanned the user's preferred standard font
    // (-webkit-standard) is the next font of the group: the primary font when
    // no listed family matched, and the first fallback otherwise.
    if !request.families.is_empty() {
        let standard = if queries.is_none() && catalog.segmented_faces.Find(STANDARD_FONT_FAMILY).is_empty() {
            // Static catalogs receive Style's initial serif directly.
            "serif"
        } else {
            STANDARD_FONT_FAMILY
        };
        append_best_face(standard, None, &mut order, &mut selected);
    }
    if request.families.is_empty() && !faces[0].family.is_empty() {
        append_best_face(&faces[0].family, None, &mut order, &mut selected);
    }
    if order.is_empty()
        && !faces
            .iter()
            .any(|face| face.fallback_role != FontFallbackRole::kFamilyOnly)
    {
        // Small embedders often provide one unclassified face. Preserve that
        // face as the family/.notdef candidate without publishing it as a
        // general platform fallback font.
        selected[0] = true;
        order.push(FontFaceSelection {
            face_index: 0,
            requested_family: None,
        });
    }
    let font_group_length = order.len();
    for (index, face) in faces.iter().enumerate() {
        if !selected[index]
            && !matches!(
                face.fallback_role,
                FontFallbackRole::kFamilyOnly | FontFallbackRole::kLastResort
            )
        {
            order.push(FontFaceSelection {
                face_index: index,
                requested_family: None,
            });
        }
    }
    for (index, face) in faces.iter().enumerate() {
        if !selected[index] && face.fallback_role == FontFallbackRole::kLastResort {
            order.push(FontFaceSelection {
                face_index: index,
                requested_family: None,
            });
        }
    }
    FontFaceOrder {
        selections: order,
        font_group_length,
    }
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:296-315
const OPTICAL_SIZE_TAG: u32 = u32::from_be_bytes(*b"opsz");
const WEIGHT_TAG: u32 = u32::from_be_bytes(*b"wght");

fn ResolveFontVariations(
    face_variations: &[FontVariation],
    apply_optical_size: bool,
    supports_weight: bool,
    specified_size: f64,
    request_weight: f64,
    description: &FontDescription,
) -> Vec<FontVariation> {
    let mut variations = face_variations.to_vec();
    let mut set_variation = |tag, value: f64| {
        if let Some(setting) = variations.iter_mut().find(|setting| setting.tag == tag) {
            setting.value = value as f32;
        } else {
            variations.push(FontVariation {
                tag,
                value: value as f32,
            });
        }
    };
    if apply_optical_size {
        set_variation(OPTICAL_SIZE_TAG, specified_size);
    }
    if supports_weight {
        set_variation(WEIGHT_TAG, request_weight);
    }
    // cpp: font_platform_data_mac.mm:157-180. Registered-axis values derived
    // from high-level CSS properties are installed first. Explicit
    // font-variation-settings are applied last and therefore win, including
    // an explicit `opsz` overriding font-optical-sizing:auto. The face vector
    // contains catalog/@font-face defaults and remains the lowest priority.
    if let Some(settings) = description.VariationSettings() {
        for setting in settings.iter() {
            set_variation(setting.Tag(), setting.Value() as f64);
        }
    }
    variations.sort_unstable_by_key(|setting| setting.tag);
    variations
}

// cpp: layoutng/internal/boundary/layout_boundary.cc:338-349
fn PrimaryFontPosition(faces: &[InputFontFace], order: &[FontFaceSelection]) -> usize {
    for (position, selection) in order.iter().enumerate() {
        let ranges = &faces[selection.face_index].unicode_ranges;
        if ranges.is_empty()
            || ranges
                .iter()
                .any(|range| range.0 <= 0x20 && 0x20 <= range.1)
        {
            return position;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FontBackendGlyphMetrics, FontBackendMetrics};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingFactory(Arc<AtomicUsize>);
    struct TestBackend;
    struct DeviceMetricFactory;
    struct DeviceMetricBackend;

    impl IFontRasterEngine for CountingFactory {
        fn Create(&self, _face: &FontFace) -> Arc<dyn FontBackend> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Arc::new(TestBackend)
        }
    }

    impl FontBackend for TestBackend {
        fn Metrics(&self, size: f32, _bold: bool, _italic: bool) -> FontBackendMetrics {
            FontBackendMetrics {
                ascent: size * 0.8,
                descent: size * 0.2,
                x_height: size * 0.5,
                cap_height: size * 0.7,
                ..Default::default()
            }
        }
        fn GlyphMetrics(
            &self,
            _glyph: u16,
            size: f32,
            _bold: bool,
            _italic: bool,
        ) -> FontBackendGlyphMetrics {
            FontBackendGlyphMetrics {
                advance: size * 0.6,
                ..Default::default()
            }
        }
        fn WithVariations(&self, _variations: &[FontVariation]) -> Arc<dyn FontBackend> {
            Arc::new(Self)
        }
    }

    impl IFontRasterEngine for DeviceMetricFactory {
        fn Create(&self, _face: &FontFace) -> Arc<dyn FontBackend> {
            Arc::new(DeviceMetricBackend)
        }
    }

    impl FontBackend for DeviceMetricBackend {
        fn Metrics(&self, size: f32, _bold: bool, _italic: bool) -> FontBackendMetrics {
            FontBackendMetrics {
                ascent: size * 0.75,
                descent: size * 0.25,
                leading: size * 0.15,
                x_height: size * 0.5,
                cap_height: size * 0.7,
                ..Default::default()
            }
        }

        fn GlyphMetrics(
            &self,
            _glyph: u16,
            size: f32,
            _bold: bool,
            _italic: bool,
        ) -> FontBackendGlyphMetrics {
            FontBackendGlyphMetrics {
                advance: size * 0.6,
                ..Default::default()
            }
        }

        fn WithVariations(&self, _variations: &[FontVariation]) -> Arc<dyn FontBackend> {
            Arc::new(Self)
        }
    }

    fn face(family: &str, character: u32, role: FontFallbackRole) -> FontFace {
        FontFace {
            family: family.to_owned(),
            bytes: crate::minimal_font::Build(false, 0, character, false, false).into(),
            fallback_role: role,
            ..Default::default()
        }
    }

    fn request(families: &[String]) -> FontRequest<'_> {
        FontRequest::new_auto(
            16.0,
            0.0,
            0.0,
            "en",
            families,
            400.0,
            false,
            FontOrientation::kHorizontal,
        )
    }

    fn feature(tag: &[u8; 4], value: u32) -> crate::FontFeatureValue {
        crate::FontFeatureValue {
            tag: u32::from_be_bytes(*tag),
            value,
        }
    }

    #[test]
    fn device_scaled_metric_rounding_is_dezoomed_to_css_pixels() {
        let _heap = foundation::LayoutHeapScope::new();
        let fixture = face("Metric Probe", 'A' as u32, FontFallbackRole::kFamilyOnly);
        let families = vec!["Metric Probe".to_owned()];

        let mut css_resolver = FontResolver::new_with_device_scale_factor(
            std::slice::from_ref(&fixture),
            Some(Arc::new(DeviceMetricFactory)),
            1.0,
        );
        let css_font = css_resolver.Resolve(&request(&families));
        assert_eq!(
            unsafe { &*css_font.PrimaryFont() }
                .GetFontMetrics()
                .FixedLineSpacing()
                .ToDouble(),
            18.0
        );

        let mut device_resolver = FontResolver::new_with_device_scale_factor(
            std::slice::from_ref(&fixture),
            Some(Arc::new(DeviceMetricFactory)),
            2.0,
        );
        let device_font = device_resolver.Resolve(&request(&families));
        let device_data = unsafe { &*device_font.PrimaryFont() };
        assert_eq!(device_data.PlatformData().DeviceScaleFactor(), 2.0);
        assert_eq!(
            device_data.GetFontMetrics().FixedLineSpacing().ToDouble(),
            18.5
        );
    }

    fn alternates_description(families: &[(&str, &[u8; 4])]) -> FontDescription {
        let mut description = FontDescription::default();
        description.SetSpecifiedSize(16.0);
        let mut alternates = crate::description::FontVariantAlternates::Create();
        alternates.SetStyleset(vec![AtomicString::FromUtf8(b"readable")]);
        alternates.SetHistoricalForms();
        description.SetFontVariantAlternates(Some(Arc::new(alternates)));
        description.SetResolvedFontFeaturesForFamilies(
            families
                .iter()
                .map(|(family, tag)| {
                    (
                        AtomicString::FromUtf8(family.as_bytes()),
                        vec![feature(tag, 1), feature(b"hist", 1)],
                    )
                })
                .collect::<Vec<_>>()
                .into(),
        );
        description
    }

    fn resolved_features(font: &Font, position: usize) -> &[crate::FontFeatureValue] {
        unsafe { &*font.FontDataAt(position) }
            .PlatformData()
            .ResolvedFeatures()
    }

    #[test]
    fn face_descriptor_features_merge_below_element_feature_settings() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut fixture = face("Family", 'A' as u32, FontFallbackRole::kFamilyOnly);
        fixture.font_feature_settings = vec![feature(b"kern", 0), feature(b"liga", 0)];
        let mut resolver = FontResolver::new(&[fixture], None);
        let families = vec!["Family".into()];

        let mut descriptor_only = FontDescription::default();
        descriptor_only.SetSpecifiedSize(16.0);
        let font = resolver
            .Resolve(&request(&families).WithBaseDescription(&descriptor_only))
            .clone();
        assert_eq!(
            resolved_features(&font, 0),
            &[feature(b"kern", 0), feature(b"liga", 0)]
        );

        let mut element_override = descriptor_only.clone();
        let mut settings = crate::description::FontSettings::default();
        settings.Append(crate::description::FontFeature::new(u32::from_be_bytes(*b"liga"), 1));
        element_override.SetFeatureSettings(Some(Arc::new(settings)));
        let font = resolver
            .Resolve(&request(&families).WithBaseDescription(&element_override))
            .clone();
        assert_eq!(resolved_features(&font, 0), &[feature(b"kern", 0)]);

        let named_override = alternates_description(&[("Family", b"liga")]);
        let font = resolver
            .Resolve(&request(&families).WithBaseDescription(&named_override))
            .clone();
        assert_eq!(
            resolved_features(&font, 0),
            &[
                feature(b"liga", 1),
                feature(b"hist", 1),
                feature(b"kern", 0)
            ]
        );
    }

    #[test]
    fn named_alternates_follow_each_requested_family_and_unicode_range_face() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut first_range = face("First", 'A' as u32, FontFallbackRole::kFamilyOnly);
        first_range.unicode_ranges = vec![FontUnicodeRange {
            start: 0x20,
            end: 0x41,
        }];
        let mut second_range = face("First", 'B' as u32, FontFallbackRole::kFamilyOnly);
        second_range.unicode_ranges = vec![FontUnicodeRange {
            start: 0x42,
            end: 0x42,
        }];
        let mut second_family = face("Second", 'C' as u32, FontFallbackRole::kFamilyOnly);
        second_family.resolved_family = "Internal resolved family".into();
        second_family.metrics_family = "Different metrics family".into();
        let faces = [
            first_range,
            second_range,
            second_family,
            face("Platform", 'D' as u32, FontFallbackRole::kText),
        ];
        let mut resolver = FontResolver::new(&faces, None);
        let description = alternates_description(&[
            ("FIRST", b"ss02"),
            ("Second", b"ss03"),
            ("Platform", b"ss04"),
            ("Internal resolved family", b"ss05"),
        ]);
        let families = vec!["missing".into(), "FIRST".into(), "Second".into()];
        let font = resolver
            .Resolve(&request(&families).WithBaseDescription(&description))
            .clone();
        assert_eq!(font.FontGroupLength(), 3);
        for position in [0, 1] {
            assert_eq!(
                resolved_features(&font, position),
                &[feature(b"ss02", 1), feature(b"hist", 1)]
            );
        }
        assert_eq!(
            resolved_features(&font, 2),
            &[feature(b"ss03", 1), feature(b"hist", 1)]
        );
        assert_eq!(
            resolved_features(&font, 3),
            &[feature(b"hist", 1)],
            "platform fallback must not use its internal family's named table"
        );
        let shaped = crate::HarfBuzzShaper::new(foundation::String::from_utf16(&['B' as u16]))
            .Shape(&font, foundation::TextDirection::kLtr);
        let run = unsafe { &*(&*shaped).RunsOrParts()[0].Get() };
        assert_eq!(
            run.font_data_.Get().cast_const(),
            font.FontDataAt(1),
            "unicode-range fallback keeps the requested family"
        );
    }

    #[test]
    fn unicode_family_matching_preserves_named_features_without_host_discovery() {
        let _heap = foundation::LayoutHeapScope::new();
        let faces = [
            face("unrelated", 'A' as u32, FontFallbackRole::kFamilyOnly),
            face("Straße Σ", 'B' as u32, FontFallbackRole::kFamilyOnly),
        ];
        let mut resolver = FontResolver::new(&faces, None);
        let queries = FontQueryCollector::default();
        resolver.SetQueryCollector(Some(queries.clone()));
        let families = vec!["STRASSE ς".into()];
        let description = alternates_description(&[("strasse σ", b"ss02")]);
        let font = resolver
            .Resolve(&request(&families).WithBaseDescription(&description))
            .clone();
        assert_eq!(resolver.FaceIndex(font.PrimaryFont()), 1);
        assert_eq!(
            resolved_features(&font, 0),
            &[feature(b"ss02", 1), feature(b"hist", 1)]
        );
        assert!(queries.Drain().is_empty());
        assert!(EqualFamilyName("ﬃ", "FFI"));
        assert!(EqualFamilyName("𐐀", "𐐨"));
        assert!(
            !EqualFamilyName("İ", "i"),
            "default case folding does not use Turkish locale rules"
        );
    }

    #[test]
    fn explicit_generic_has_aliases_but_default_catalog_face_has_no_css_identity() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut generic = face("serif", 'A' as u32, FontFallbackRole::kFamilyOnly);
        generic.resolved_family = "Resolved Default".into();
        let mut resolver = FontResolver::new(&[generic], None);
        let description =
            alternates_description(&[("serif", b"ss02"), ("Resolved Default", b"ss03")]);
        let explicit = resolver
            .Resolve(&request(&["serif".into()]).WithBaseDescription(&description))
            .clone();
        assert_eq!(
            resolved_features(&explicit, 0),
            &[feature(b"ss02", 1), feature(b"hist", 1)]
        );
        let default = resolver.Resolve(&request(&[]).WithBaseDescription(&description));
        assert_eq!(
            resolved_features(default, 0),
            &[feature(b"hist", 1)],
            "an unspecified default must not infer a CSS table from the physical face"
        );
    }

    #[test]
    fn later_explicit_family_and_platform_alias_keep_requested_identity() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut platform_face = face("CSS Alias", 'A' as u32, FontFallbackRole::kFamilyOnly);
        platform_face.resolved_family = "Resolved Name".into();
        platform_face.metrics_family = "Metrics Name".into();
        let mut resolver = FontResolver::new(&[platform_face], None);
        let families = vec!["Missing".into(), "CSS Alias".into()];
        let description = alternates_description(&[
            ("Missing", b"ss02"),
            ("CSS Alias", b"ss03"),
            ("Resolved Name", b"ss04"),
        ]);
        let font = resolver.Resolve(&request(&families).WithBaseDescription(&description));
        assert_eq!(
            resolved_features(font, 0),
            &[feature(b"ss03", 1), feature(b"hist", 1)]
        );
    }

    #[test]
    fn semantically_equal_snapshots_reuse_cache_but_alias_changes_preserve_old_fonts() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut resolver = FontResolver::new(
            &[face("Family", 'A' as u32, FontFallbackRole::kFamilyOnly)],
            None,
        );
        let families = vec!["Family".into()];
        let first_description = alternates_description(&[("Family", b"ss02")]);
        let same_description = alternates_description(&[("Family", b"ss02")]);
        assert!(first_description == same_description);
        let first = resolver.Resolve(&request(&families).WithBaseDescription(&first_description))
            as *mut Font;
        let same = resolver.Resolve(&request(&families).WithBaseDescription(&same_description))
            as *mut Font;
        assert_eq!(
            first, same,
            "separately allocated but semantically equal snapshots share the cache"
        );
        let retained = unsafe { &*first }.clone();
        let changed_description = alternates_description(&[("Family", b"ss03")]);
        let changed = resolver
            .Resolve(&request(&families).WithBaseDescription(&changed_description))
            as *mut Font;
        assert_ne!(first, changed);
        assert_eq!(
            resolved_features(unsafe { &*changed }, 0),
            &[feature(b"ss03", 1), feature(b"hist", 1)]
        );
        drop(resolver);
        assert_eq!(
            resolved_features(&retained, 0),
            &[feature(b"ss02", 1), feature(b"hist", 1)]
        );
        assert_eq!(
            retained
                .GetFontDescription()
                .ResolvedFontFeaturesForFamilies(),
            first_description.ResolvedFontFeaturesForFamilies()
        );
    }

    // A hermetic GSUB single-substitution fixture: ss02 maps the existing
    // rectangle glyph (advance 700) to the zero glyph (advance 600).
    fn font_with_styleset() -> crate::SharedFontBytes {
        use crate::minimal_font::{Build, Checksum, Put16, Put32, Tag};
        let original = Build(false, 0, 'A' as u32, false, false);
        let count = u16::from_be_bytes(original[4..6].try_into().unwrap()) as usize;
        let mut tables = std::collections::BTreeMap::new();
        for record in original[12..12 + count * 16].chunks_exact(16) {
            let tag = u32::from_be_bytes(record[..4].try_into().unwrap());
            let start = u32::from_be_bytes(record[8..12].try_into().unwrap()) as usize;
            let length = u32::from_be_bytes(record[12..16].try_into().unwrap()) as usize;
            tables.insert(tag, original[start..start + length].to_vec());
        }
        Put32(tables.get_mut(&Tag(b"head")).unwrap(), 8, 0);
        let mut gsub = vec![0; 70];
        Put32(&mut gsub, 0, 0x10000);
        for (offset, value) in [
            (4, 10),
            (6, 30),
            (8, 44), // Header list offsets.
            (10, 1),
            (16, 8), // One default script.
            (18, 4),
            (24, 0xffff),
            (26, 1), // Default language, one feature.
            (30, 1),
            (36, 8),
            (40, 1), // One feature, one lookup.
            (44, 1),
            (46, 4), // One lookup.
            (48, 1),
            (52, 1),
            (54, 8), // Single substitution, one subtable.
            (56, 2),
            (58, 8),
            (60, 1),
            (62, 2), // Substitute glyph 2.
            (64, 1),
            (66, 1),
            (68, 3), // Coverage contains glyph 3.
        ] {
            Put16(&mut gsub, offset, value);
        }
        Put32(&mut gsub, 12, Tag(b"DFLT"));
        Put32(&mut gsub, 32, Tag(b"ss02"));
        tables.insert(Tag(b"GSUB"), gsub);
        let mut bytes = vec![0; 12 + tables.len() * 16];
        Put32(&mut bytes, 0, 0x10000);
        Put16(&mut bytes, 4, tables.len() as i32);
        let power = 1usize << tables.len().ilog2();
        Put16(&mut bytes, 6, (power * 16) as i32);
        Put16(&mut bytes, 8, power.ilog2() as i32);
        Put16(&mut bytes, 10, ((tables.len() - power) * 16) as i32);
        let mut head = 0;
        for (index, (tag, table)) in tables.into_iter().enumerate() {
            let record = 12 + index * 16;
            Put32(&mut bytes, record, tag);
            Put32(&mut bytes, record + 4, Checksum(&table));
            let start = bytes.len();
            Put32(&mut bytes, record + 8, start as u32);
            Put32(&mut bytes, record + 12, table.len() as u32);
            if tag == Tag(b"head") {
                head = start;
            }
            bytes.extend_from_slice(&table);
            bytes.resize((bytes.len() + 3) & !3, 0);
        }
        let adjustment = 0xb1b0afbAu32.wrapping_sub(Checksum(&bytes));
        Put32(&mut bytes, head + 8, adjustment);
        bytes.into()
    }

    #[test]
    fn explicit_features_override_named_alternates_and_old_shapes_retain_geometry() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut fixture = face("Family", 'A' as u32, FontFallbackRole::kFamilyOnly);
        fixture.bytes = font_with_styleset();
        let mut resolver = FontResolver::new(&[fixture], None);
        let families = vec!["Family".into()];
        let named_description = alternates_description(&[("Family", b"ss02")]);
        let named = resolver
            .Resolve(&request(&families).WithBaseDescription(&named_description))
            .clone();
        let mut explicit_description = FontDescription::default();
        explicit_description.SetSpecifiedSize(16.0);
        let mut settings = crate::description::FontSettings::default();
        settings.Append(crate::description::FontFeature::new(u32::from_be_bytes(*b"ss02"), 1));
        explicit_description.SetFeatureSettings(Some(Arc::new(settings)));
        let explicit = resolver
            .Resolve(&request(&families).WithBaseDescription(&explicit_description))
            .clone();
        let mut disabled_description = named_description.clone();
        let mut settings = crate::description::FontSettings::default();
        settings.Append(crate::description::FontFeature::new(u32::from_be_bytes(*b"ss02"), 0));
        disabled_description.SetFeatureSettings(Some(Arc::new(settings)));
        let disabled = resolver
            .Resolve(&request(&families).WithBaseDescription(&disabled_description))
            .clone();
        let shaper = crate::HarfBuzzShaper::new(foundation::String::from_utf16(&['A' as u16]));
        let named_shape =
            Persistent::from_ptr(shaper.Shape(&named, foundation::TextDirection::kLtr));
        let explicit_shape = unsafe { &*shaper.Shape(&explicit, foundation::TextDirection::kLtr) };
        let disabled_shape = unsafe { &*shaper.Shape(&disabled, foundation::TextDirection::kLtr) };
        let signature = |shape: &crate::ShapeResult| {
            let run = unsafe { &*shape.RunsOrParts()[0].Get() };
            (run.glyph_data_[0].glyph(), shape.Width())
        };
        let named_signature = signature(unsafe { &*named_shape.Get() });
        assert_eq!(named_signature.0, 2);
        assert_eq!(named_signature, signature(explicit_shape));
        assert_eq!(signature(disabled_shape).0, 3);
        assert!(disabled_shape.Width() > named_signature.1);
        let changed_description = alternates_description(&[("Family", b"ss03")]);
        let changed = resolver
            .Resolve(&request(&families).WithBaseDescription(&changed_description))
            .clone();
        let changed_shape = unsafe { &*shaper.Shape(&changed, foundation::TextDirection::kLtr) };
        assert_eq!(signature(changed_shape), signature(disabled_shape));
        drop(resolver);
        assert_eq!(signature(unsafe { &*named_shape.Get() }), named_signature);
        let reshaped = unsafe { &*shaper.Shape(&named, foundation::TextDirection::kLtr) };
        assert_eq!(signature(reshaped), named_signature);
    }

    #[test]
    fn historical_forms_resolve_without_family_tables_or_requested_family() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut resolver = FontResolver::new(
            &[face("Default", 'A' as u32, FontFallbackRole::kFamilyOnly)],
            None,
        );
        let description = alternates_description(&[]);
        let font = resolver.Resolve(&request(&[]).WithBaseDescription(&description));
        assert_eq!(resolved_features(font, 0), &[feature(b"hist", 1)]);
    }

    #[test]
    fn registering_catalog_never_reads_font_bytes_or_creates_platform_faces() {
        let calls = Arc::new(AtomicUsize::new(0));
        let faces: Vec<FontFace> = (0..256)
            .map(|index| FontFace {
                family: format!("unopened-{index}"),
                // Intentionally not an OpenType file: registration must not parse.
                bytes: vec![0xde, 0xad].into(),
                fallback_role: FontFallbackRole::kText,
                ..Default::default()
            })
            .collect();
        let resolver = FontResolver::new(&faces, Some(Arc::new(CountingFactory(calls.clone()))));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(resolver
            .catalog
            .faces
            .iter()
            .all(|face| face.prepared.get().is_none()));
    }

    #[test]
    fn resolving_primary_is_lazy_cached_and_keeps_original_paint_index() {
        let _heap = foundation::LayoutHeapScope::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let faces = vec![
            FontFace {
                family: "unrelated".to_owned(),
                bytes: vec![0xde].into(),
                ..Default::default()
            },
            face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly),
            FontFace {
                family: "unopened-system".to_owned(),
                bytes: vec![0xad].into(),
                fallback_role: FontFallbackRole::kText,
                ..Default::default()
            },
        ];
        let mut resolver =
            FontResolver::new(&faces, Some(Arc::new(CountingFactory(calls.clone()))));
        let families = vec!["REQUESTED".to_owned()];
        let request = request(&families);
        let resolved = resolver.Resolve(&request) as *mut Font;
        let primary = unsafe { &*resolved }.PrimaryFont();
        assert_eq!(resolver.FaceIndex(primary), 1);
        assert!(resolver.Variations(primary).is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(resolver.Resolve(&request) as *mut Font, resolved);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(resolver.catalog.faces[0].prepared.get().is_none());
        assert!(resolver.catalog.faces[2].prepared.get().is_none());
        assert_eq!(
            resolver.sources[0]
                .fonts
                .iter()
                .filter(|entry| entry.get().is_some())
                .count(),
            1
        );
    }

    #[test]
    fn fallback_is_initialized_once_on_demand_and_survives_resolver() {
        let _heap = foundation::LayoutHeapScope::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let faces = vec![
            face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly),
            face("fallback", 'B' as u32, FontFallbackRole::kText),
        ];
        let mut resolver =
            FontResolver::new(&faces, Some(Arc::new(CountingFactory(calls.clone()))));
        let families = vec!["requested".to_owned()];
        let resolved = resolver.Resolve(&request(&families)).clone();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let fallback = resolved.FontDataAt(1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(resolved.FontDataAt(1), fallback);
        assert_eq!(resolver.FaceIndex(fallback), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let retained = resolved.CloneWithDescription(resolved.GetFontDescription().clone());
        drop(resolver);
        drop(faces);
        assert_eq!(retained.FontDataAt(1), fallback);
        assert_ne!(unsafe { &*fallback }.GlyphForCharacter('B' as u32), 0);
    }

    #[test]
    fn full_description_and_explicit_variations_remain_in_resolved_cache_key() {
        let _heap = foundation::LayoutHeapScope::new();
        let faces = vec![face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly)];
        let mut resolver = FontResolver::new(&faces, None);
        let families = vec!["requested".to_owned()];
        let mut description = FontDescription::default();
        description.SetSpecifiedSize(16.0);
        let mut settings = crate::description::FontSettings::default();
        settings.Append(crate::description::FontVariationAxis::new(OPTICAL_SIZE_TAG, 27.0));
        settings.Append(crate::description::FontVariationAxis::new(WEIGHT_TAG, 650.0));
        description.SetVariationSettings(Some(Arc::new(settings)));
        description.SetFontSmoothing(FontSmoothingMode::kAntialiased);
        let first =
            resolver.Resolve(&request(&families).WithBaseDescription(&description)) as *mut Font;
        let primary = unsafe { &*first }.PrimaryFont();
        assert_eq!(
            unsafe { &*first }.GetFontDescription().VariationSettings(),
            description.VariationSettings()
        );
        assert_eq!(
            resolver.Variations(primary),
            &[
                FontVariation {
                    tag: OPTICAL_SIZE_TAG,
                    value: 27.0
                },
                FontVariation {
                    tag: WEIGHT_TAG,
                    value: 650.0
                },
            ]
        );
        let mut features = crate::description::FontSettings::default();
        features.Append(crate::description::FontFeature::new(u32::from_be_bytes(*b"liga"), 0));
        description.SetFeatureSettings(Some(Arc::new(features)));
        let second =
            resolver.Resolve(&request(&families).WithBaseDescription(&description)) as *mut Font;
        assert_ne!(first, second);
        assert_eq!(
            unsafe { &*second }.GetFontDescription().FeatureSettings(),
            description.FeatureSettings()
        );
    }

    #[test]
    fn matching_uses_css_directional_weight_before_catalog_order() {
        assert!(FontWeightRank(500.0, 400.0) < FontWeightRank(300.0, 400.0));
        assert!(FontWeightRank(500.0, 450.0) < FontWeightRank(400.0, 450.0));
        assert!(FontWeightRank(800.0, 600.0) < FontWeightRank(500.0, 600.0));
        assert!(FontWeightRank(200.0, 300.0) < FontWeightRank(400.0, 300.0));
    }

    #[test]
    fn css_weight_range_precedes_synthesis_and_explicit_variations() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut declared = face("heading", 'A' as u32, FontFallbackRole::kFamilyOnly);
        declared.weight = 350.;
        declared.weight_range = Some(FontSelectionRange::with_type(
            FontSelectionValue::from_int(350),
            FontSelectionValue::from_int(525),
            crate::description::RangeType::kSetExplicitly,
        ));
        declared.variations.push(FontVariation { tag: WEIGHT_TAG, value: 400. });
        let mut resolver = FontResolver::new(&[declared], None);
        let families = ["heading".to_string()];
        let mut description = FontDescription::default();
        description.SetSpecifiedSize(16.);
        description.SetWeight(FontSelectionValue::from_int(700));
        let mut resolve = |description: &FontDescription| {
            let mut req = request(&families).WithBaseDescription(description);
            req.weight = 700.;
            let primary = resolver.Resolve(&req).PrimaryFont();
            let bold = unsafe { &*primary }.PlatformData().SyntheticBold();
            (resolver.Variations(primary)[0].value, bold)
        };
        assert_eq!(resolve(&description), (525., true));
        description.SetFontSynthesisWeight(FontSynthesisWeight::kNoneFontSynthesisWeight);
        assert_eq!(resolve(&description), (525., false));
        let mut settings = crate::description::FontSettings::default();
        settings.Append(crate::description::FontVariationAxis::new(WEIGHT_TAG, 730.));
        description.SetVariationSettings(Some(Arc::new(settings)));
        assert_eq!(resolve(&description), (730., false));
    }

    #[test]
    fn explicit_axes_override_css_and_catalog_defaults() {
        let mut description = FontDescription::default();
        let mut settings = crate::description::FontSettings::default();
        settings.Append(crate::description::FontVariationAxis::new(OPTICAL_SIZE_TAG, 31.0));
        settings.Append(crate::description::FontVariationAxis::new(WEIGHT_TAG, 720.0));
        description.SetVariationSettings(Some(Arc::new(settings)));
        let resolved = ResolveFontVariations(
            &[FontVariation {
                tag: OPTICAL_SIZE_TAG,
                value: 12.0,
            }],
            true,
            true,
            18.0,
            500.0,
            &description,
        );
        assert_eq!(
            resolved,
            vec![
                FontVariation {
                    tag: OPTICAL_SIZE_TAG,
                    value: 31.0
                },
                FontVariation {
                    tag: WEIGHT_TAG,
                    value: 720.0
                },
            ]
        );
    }

    #[test]
    fn size_adjust_reads_only_primary_and_reuses_admitted_platform_face() {
        let _heap = foundation::LayoutHeapScope::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let faces = vec![
            face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly),
            FontFace {
                family: "unopened".to_owned(),
                bytes: vec![0xde].into(),
                fallback_role: FontFallbackRole::kText,
                ..Default::default()
            },
        ];
        let mut resolver =
            FontResolver::new(&faces, Some(Arc::new(CountingFactory(calls.clone()))));
        let families = vec!["requested".to_owned()];
        let mut description = FontDescription::default();
        description.SetSpecifiedSize(16.0);
        description.SetSizeAdjust(&crate::description::FontSizeAdjust::new(0.75));
        let font = resolver.Resolve(&request(&families).WithBaseDescription(&description));
        assert_eq!(font.GetFontDescription().AdjustedSize(), 24.0);
        assert_eq!(unsafe { &*font.PrimaryFont() }.PlatformData().size(), 24.0);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(resolver.catalog.faces[1].prepared.get().is_none());
    }

    #[test]
    fn missing_family_and_cluster_emit_only_pure_host_queries() {
        let _heap = foundation::LayoutHeapScope::new();
        let faces = vec![face("bootstrap", 'A' as u32, FontFallbackRole::kFamilyOnly)];
        let mut resolver = FontResolver::new(&faces, None);
        let queries = FontQueryCollector::default();
        resolver.SetQueryCollector(Some(queries.clone()));
        let families = vec!["missing-family".to_owned(), "sans-serif".to_owned()];
        let mut description = FontDescription::default();
        description.SetGenericFamily(crate::description::GenericFamilyType::kSansSerifFamily);
        let font = resolver
            .Resolve(&request(&families).WithBaseDescription(&description))
            .clone();
        let family_queries = queries.Drain();
        assert_eq!(family_queries.len(), 2);
        assert!(
            matches!(&family_queries[0], SystemFontQuery::MatchFamily { family, .. } if family == "missing-family")
        );
        assert!(
            matches!(&family_queries[1], SystemFontQuery::MatchGeneric { generic, .. } if generic == "sans-serif")
        );
        let replacement = FontQueryCollector::default();
        resolver.SetQueryCollector(Some(replacement.clone()));
        font.ReportMissing(
            &[0xd83d, 0xde00, 0x200d, 0xd83d, 0xde80],
            crate::FontFallbackPriority::kEmojiEmoji,
        );
        assert!(queries.Drain().is_empty());
        assert_eq!(
            replacement.Drain(),
            vec![SystemFontQuery::Fallback {
                text: vec![0xd83d, 0xde00, 0x200d, 0xd83d, 0xde80],
                weight: 400.0,
                italic: false,
                locale: "en".to_owned(),
                presentation: FontPresentation::Emoji,
                generic_family: crate::description::GenericFamilyType::kSansSerifFamily,
                base_face: None,
            }]
        );
    }

    #[test]
    fn admitted_family_still_requests_new_weight_style_and_locale() {
        let _heap = foundation::LayoutHeapScope::new();
        let platform_face = face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly);
        let queries = FontQueryCollector::default();
        queries.RegisterFace(
            &platform_face,
            crate::SystemFontFaceId("system-regular".into()),
        );
        let mut resolver = FontResolver::new(&[platform_face], None);
        resolver.SetQueryCollector(Some(queries.clone()));
        let families = vec!["requested".to_owned()];
        resolver.Resolve(&request(&families));
        assert!(matches!(
            queries.Drain().as_slice(),
            [SystemFontQuery::MatchFamily {
                weight: 400.0,
                italic: false,
                ..
            }]
        ));
        let mut bold = request(&families);
        bold.weight = 700.;
        bold.italic = true;
        bold.language = "ja";
        resolver.Resolve(&bold);
        assert_eq!(
            queries.Drain(),
            vec![SystemFontQuery::MatchFamily {
                family: "requested".into(),
                weight: 700.,
                italic: true,
                locale: "ja".into(),
            }]
        );
        let owned = face("owned-web-face", 'A' as u32, FontFallbackRole::kFamilyOnly);
        let mut resolver = FontResolver::new(&[owned], None);
        resolver.SetQueryCollector(Some(queries.clone()));
        resolver.Resolve(&request(&["owned-web-face".to_owned()]));
        assert!(
            queries.Drain().is_empty(),
            "a CSS-owned family does not discover an unrelated platform alias"
        );
    }

    #[test]
    fn exact_locale_match_wins_shared_alias_without_overriding_css_faces() {
        let _heap = foundation::LayoutHeapScope::new();
        let en = face("sans-serif", 'A' as u32, FontFallbackRole::kFamilyOnly);
        let ja = face("sans-serif", 'B' as u32, FontFallbackRole::kFamilyOnly);
        let queries = FontQueryCollector::default();
        for (platform_face, locale) in [(&en, "en"), (&ja, "ja")] {
            let id = crate::SystemFontFaceId(locale.into());
            queries.RegisterFace(platform_face, id.clone());
            queries.RegisterMatches(
                &SystemFontQuery::MatchGeneric {
                    generic: "sans-serif".into(),
                    weight: 400.,
                    italic: false,
                    locale: locale.into(),
                },
                &[crate::SystemFontFace {
                    id,
                    face: FontFace::default(),
                }],
            );
        }
        let mut resolver = FontResolver::new(&[en.clone(), ja.clone()], None);
        resolver.SetQueryCollector(Some(queries.clone()));
        let families = vec!["sans-serif".to_owned()];
        for (locale, index) in [("ja", 1), ("en", 0)] {
            let mut request = request(&families);
            request.language = locale;
            let font = resolver.Resolve(&request);
            assert_eq!(font.FontGroupLength(), 1, "another locale is not a fallback");
            let primary = font.PrimaryFont();
            assert_eq!(resolver.FaceIndex(primary), index, "the exact locale wins");
        }
        let css = face("sans-serif", 'C' as u32, FontFallbackRole::kFamilyOnly);
        let mut resolver = FontResolver::new(&[en, ja, css], None);
        resolver.SetQueryCollector(Some(queries));
        let mut request = request(&families);
        request.language = "ja";
        let primary = resolver.Resolve(&request).PrimaryFont();
        assert_eq!(
            resolver.FaceIndex(primary),
            2,
            "CSS-owned faces retain priority"
        );
    }

    #[test]
    fn missing_clusters_activate_a_web_family_before_an_available_later_face() {
        let _heap = foundation::LayoutHeapScope::new();
        let faces = [
            face("First", 'A' as u32, FontFallbackRole::kFamilyOnly),
            face("Last", 'B' as u32, FontFallbackRole::kFamilyOnly),
        ];
        let mut resolver = FontResolver::new(&faces, None);
        let queries = FontQueryCollector::default();
        resolver.SetQueryCollector(Some(queries.clone()));
        let web = |id: u64, family: &str, ch: char| crate::WebFontFace {
            rule_id: id,
            family: family.into(),
            weight: FontSelectionRange::single(FontSelectionValue::from_int(400)),
            italic: false,
            unicode_ranges: vec![FontUnicodeRange { start: ch as u32, end: ch as u32 }],
            loaded: false,
            failed: false,
        };
        queries.RegisterWebFonts(vec![
            web(1, "Middle", 'B'),
            web(2, "Middle", 'C'),
            web(3, "After", 'B'),
            web(4, "Middle", 'A'),
            web(5, "After", 'C'),
        ]);
        let shape = |font: &Font, text: &str| {
            let shaper = crate::HarfBuzzShaper::new(foundation::String::from_utf16(
                &text.encode_utf16().collect::<Vec<_>>(),
            ));
            let result = shaper.Shape(font, foundation::TextDirection::kLtr);
            assert_eq!(unsafe { &*result }.NumGlyphs(), text.len() as u32);
            queries.DrainWebFontRequests()
        };
        let families = ["First", "Middle", "Last", "After"].map(str::to_owned);
        let font = resolver.Resolve(&request(&families));
        assert!(shape(font, "A").is_empty());
        assert_eq!(shape(font, "B"), vec![1]);
        // A separates two missing ranges within a single Latin run.
        assert_eq!(shape(font, "BAC"), vec![1, 2]);

        let families = ["First", "Last", "Middle", "After"].map(str::to_owned);
        let font = resolver.Resolve(&request(&families));
        assert!(shape(font, "B").is_empty());
    }

    #[test]
    fn shaping_admits_only_the_used_primary_and_fallback_faces() {
        let _heap = foundation::LayoutHeapScope::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let faces = vec![
            face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly),
            face("fallback", 'B' as u32, FontFallbackRole::kText),
            FontFace {
                family: "unused-system".to_owned(),
                bytes: vec![0xde].into(),
                fallback_role: FontFallbackRole::kText,
                ..Default::default()
            },
        ];
        let mut resolver =
            FontResolver::new(&faces, Some(Arc::new(CountingFactory(calls.clone()))));
        let families = vec!["requested".to_owned()];
        let font = resolver.Resolve(&request(&families)) as *const Font;
        let shaper = crate::HarfBuzzShaper::new(foundation::String::from_utf16(&['A' as u16]));
        let result = shaper.Shape(font, foundation::TextDirection::kLtr);
        assert_eq!(unsafe { &*result }.NumGlyphs(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(resolver.catalog.faces[1].prepared.get().is_none());
        assert!(resolver.catalog.faces[2].prepared.get().is_none());
        let shaper = crate::HarfBuzzShaper::new(foundation::String::from_utf16(&['B' as u16]));
        let result = shaper.Shape(font, foundation::TextDirection::kLtr);
        let result = unsafe { &*result };
        assert_eq!(result.NumGlyphs(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let run = unsafe { &*result.RunsOrParts()[0].Get() };
        assert_ne!(run.glyph_data_[0].glyph(), 0);
        assert_eq!(resolver.FaceIndex(run.font_data_.Get()), 1);
        assert!(resolver.catalog.faces[2].prepared.get().is_none());
    }

    #[test]
    fn shape_cache_key_tracks_live_fallback_answers() {
        use crate::fonts::shaping::ng_shape_cache::{ShapeCacheKey, ShaperResult};

        let _heap = foundation::LayoutHeapScope::new();
        let requested = face("requested", 'A' as u32, FontFallbackRole::kFamilyOnly);
        let fallback = face("fallback", 'B' as u32, FontFallbackRole::kText);
        let queries = FontQueryCollector::default();
        let fallback_id = crate::SystemFontFaceId("fallback-b".into());
        queries.RegisterFace(&fallback, fallback_id.clone());

        let mut resolver = FontResolver::new(&[requested, fallback], None);
        resolver.SetQueryCollector(Some(queries.clone()));
        let families = vec!["requested".to_owned()];
        let font = resolver.Resolve(&request(&families)) as *const Font;
        let text = foundation::String::from_utf16(&['B' as u16]);
        let locale = foundation::AtomicString::default();
        let shape = || unsafe {
            &*crate::HarfBuzzShaper::new(text.clone()).Shape(font, foundation::TextDirection::kLtr)
        };
        let all_glyphs_present = |result: &crate::ShapeResult| {
            result.RunsOrParts().iter().all(|run| {
                unsafe { &*run.Get() }
                    .glyph_data_
                    .data_
                    .iter()
                    .all(|glyph| glyph.glyph() != 0)
            })
        };

        let primary = unsafe { &*font }.PrimaryFont();
        let cache = unsafe { &mut *(&*primary).GetShapeCachePtrForInline() };
        let key = ShapeCacheKey::new(
            &text,
            0,
            1,
            &locale,
            &[],
            foundation::TextDirection::kLtr,
            unsafe { &*font }.ShapeCacheRevision(),
        );
        let provisional = cache.GetOrCreate(&key, &|| ShaperResult {
            shape_result: shape(),
            can_cache: true,
        });
        assert!(!all_glyphs_present(unsafe { &*provisional }));

        let pending = queries.Drain();
        assert_eq!(pending.len(), 1);
        queries.RegisterMatches(
            &pending[0],
            &[crate::SystemFontFace {
                id: fallback_id,
                face: FontFace::default(),
            }],
        );
        let settled_key = ShapeCacheKey::new(
            &text,
            0,
            1,
            &locale,
            &[],
            foundation::TextDirection::kLtr,
            unsafe { &*font }.ShapeCacheRevision(),
        );
        assert_ne!(key.GetHash(), settled_key.GetHash());
        let settled = cache.GetOrCreate(&settled_key, &|| ShaperResult {
            shape_result: shape(),
            can_cache: true,
        });
        assert!(all_glyphs_present(unsafe { &*settled }));
    }
}

/// Hash of the scalar request fields that CachedFont compares. Equal requests
/// always hash equally; the full description comparison stays in CachedFont.
fn FontRequestKey(request: &FontRequest<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    request.size.to_bits().hash(&mut hasher);
    request.specified_size.to_bits().hash(&mut hasher);
    request.letter_spacing.to_bits().hash(&mut hasher);
    request.word_spacing.to_bits().hash(&mut hasher);
    request.weight.to_bits().hash(&mut hasher);
    request.italic.hash(&mut hasher);
    request.language.hash(&mut hasher);
    request.families.hash(&mut hasher);
    hasher.finish()
}
