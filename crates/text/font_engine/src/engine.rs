//! Pure, retained font computation. Platform discovery and byte acquisition are
//! explicit effects, completed by the embedding through `Apply`.
pub(crate) mod components;
pub(crate) mod defaults;
pub(crate) mod style;
pub(crate) mod typeface;
use components::FontComponents;
use crate::resolver::{
    EqualFamilyName, FontFace, FontFaceCatalog, FontPlatformDataCache, FontRequest, FontResolver,
    FontSmoothing,
};
use crate::system_fonts::*;
use crate::{
    Font, FontDescription, FontMetrics, FontVariation, HarfBuzzShaper,
    RunSegmenterRange, ShapeOptions, ShapeResult, SimpleFontData,
};
use foundation::{
    LifecycleInvalidation, Persistent, String as BlinkString, TextDirection as RunDirection,
};
use std::{
    cell::RefCell,
    ops::{Deref, Range},
    rc::Rc,
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq)]
pub enum FontFaceState {
    Loading { resource_id: u64 },
    Ready(FontFace),
    Failed,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FontRule {
    pub id: u64,
    pub family: String,
    pub state: FontFaceState,
}

/// Every outside input to `FontEngine::Apply`. Citations are Chromium
/// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
pub enum FontMutation {
    /// Decoded immutable faces supplied by the embedding, never encoded WOFF:
    /// the platform face set FontCache::GetFontPlatformData looks up
    /// (platform/fonts/font_cache.cc), handed over up front.
    SetFaces(Vec<FontFace>),
    /// The document's @font-face rules after an active style sheet update:
    /// StyleEngine::ClearFontFaceCacheAndAddUserFonts and the following
    /// FontFaceCache::Add calls (core/css/style_engine.cc,
    /// core/css/font_face_cache.cc).
    SetRules(Vec<FontRule>),
    /// FontFaceCache::Add for one CSS or FontFace-API face
    /// (core/css/font_face_cache.cc), then
    /// CSSFontSelector::FontFaceInvalidated.
    UpsertRule(FontRule),
    /// FontFaceCache::Remove (core/css/font_face_cache.cc), then
    /// CSSFontSelector::FontFaceInvalidated.
    RemoveRule(u64),
    /// FontFace::SetLoadStatus (core/css/font_face.cc), which reaches
    /// CSSFontSelector::FontFaceInvalidated when a load finishes or fails.
    SetFaceState {
        rule_id: u64,
        state: FontFaceState,
    },
    /// Completion of a host lookup Chromium runs synchronously inside
    /// FontCache::GetFontPlatformData / FontCache::FallbackFontForCharacter
    /// (platform/fonts/font_cache.cc).
    SystemFontResponse(SystemFontResponse),
    /// FontCache::Invalidate (platform/fonts/font_cache.cc): the platform
    /// font set changed; clients get FontCacheClient::FontCacheInvalidated.
    EnvironmentChanged(FontContextVersion),
    /// FontCache::SetDeviceScaleFactor (platform/fonts/font_cache.h): the
    /// scale metrics are sampled at changed.
    DeviceScaleFactorChanged(f32),
    /// Rechrom binding, no Blink call: the Page's shared collector of
    /// glyph-fallback misses (Chromium resolves fallback synchronously).
    BindQueryCollector(Option<FontQueryCollector>),
    /// cpp: WebViewImpl::UpdateFontRenderingFromRendererPrefs
    /// (web_view_impl.cc:3647-3668) calling WebFontRendering::SetMenuFontMetrics,
    /// SetSmallCaptionFontMetrics, SetStatusFontMetrics,
    /// SetAntialiasedTextEnabled and SetLCDTextEnabled (FontCache statics).
    SystemSettingsChanged(crate::fonts::font_cache_win::SystemFontSettings),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontError {
    StaleContext,
    InvalidRange,
    ShapingUnavailable,
    TypefaceUnavailable,
    /// No face can serve the request: the requested `font-family` list (in
    /// order, as FontDescription::Family() chains it), the content locale and,
    /// for shaping, the first segment's ICU UScriptCode (`None` when the
    /// request carried no analyzed segments or no text was shaped).
    NoUsableFont {
        families: Vec<String>,
        locale: String,
        script: Option<i32>,
    },
    InvalidResponse,
    UnknownRule,
    ProviderFailure(String),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontPending {
    pub system_queries: Vec<SystemFontRequest>,
    /// ResourceFetcher owns downloads and DecodeEngine owns decode. These IDs
    /// identify CSS face loads already registered by the document embedding.
    pub resource_ids: Vec<u64>,
}
pub enum FontCompute<T> {
    Ready(T),
    Pending(FontPending),
    Error(FontError),
}

/// UTF-16 offsets use the complete text as shaping context. Inline owns bidi
/// and may supply analyzed script/orientation/presentation ranges; an empty
/// ranges slice asks FontEngine's existing RunSegmenter to analyze the range.
pub struct FontShapeRequest<'a> {
    pub text: &'a [u16],
    pub range: Range<u32>,
    pub description: &'a FontDescription,
    pub direction: RunDirection,
    pub segments: &'a [RunSegmenterRange],
    pub context_version: FontContextVersion,
}
#[derive(Clone)]
pub struct RetainedShapeResult {
    result: Persistent<ShapeResult>,
    pub context_version: FontContextVersion,
}
impl RetainedShapeResult {
    pub(crate) fn ApplyPlainTextSpacing(
        &mut self,
        spacing: &mut crate::fonts::shaping::shape_result_spacing::ShapeResultSpacing,
        offset: i32,
    ) {
        unsafe { &mut *self.result.Get() }.ApplySpacing(spacing, offset);
    }
}
pub struct StyleTextMeasurement {
    pub width: Option<f32>,
    pub pending: FontPending,
}
impl Deref for RetainedShapeResult {
    type Target = ShapeResult;
    fn deref(&self) -> &Self::Target {
        unsafe { &*self.result.Get() }
    }
}

pub struct FontEngine {
    context_version: FontContextVersion,
    /// Platform-metric sampling scale. Layout coordinates remain CSS pixels;
    /// SimpleFontData dezooms the rounded strike metrics before publishing
    /// them to Style and Layout.
    device_scale_factor: f32,
    faces: Vec<FontFace>,
    rules: Vec<FontRule>,
    answers: Vec<SystemFontResponse>,
    pending: Vec<SystemFontRequest>,
    next_request: u64,
    components: FontComponents,
    resolver: Option<FontResolver>,
    /// Canonical face ordering published to Layout/Paint/Raster. Rebuilding
    /// this catalog is tied to font mutations, never to an ordinary layout
    /// pass. Clones share the same immutable allocation.
    resolved_faces: Option<FontFaceCatalog>,
    discover_system: bool,
    queries: Option<FontQueryCollector>,
    /// cpp: FontCache / FontFallbackList. Style repeatedly requests metrics
    /// for the same immutable FontDescription while cascading a large
    /// inherited subtree. Cache the resolved primary metrics at the retained
    /// font-engine boundary; every mutation that rebuilds the resolver's
    /// Font bindings revokes these entries.
    metrics_cache: MetricsCache,
    /// cpp: FontCache::font_platform_data_cache_ (font_cache.h,
    /// font_platform_data_cache.cc:49-72). The parsed face and platform
    /// typefaces of each catalog face, created once and shared by every
    /// resolver this engine builds: a font-set mutation rebuilds the
    /// resolver's Font bindings, not the typefaces. Only
    /// FontCache::Invalidate (`EnvironmentChanged`, font_cache.cc:265-276)
    /// clears it; faces a rebuilt catalog no longer lists are released.
    platform_data: Rc<FontPlatformDataCache>,
    /// cpp: FontCache's renderer-preference statics (font_cache.h:173-211),
    /// read by LayoutThemeFontProviderWin through Style's font resolver.
    system_font_settings: Arc<crate::fonts::font_cache_win::SystemFontSettings>,
}

/// Page-assembled handle to one retained font computation engine.
///
/// Style and Layout use this through their narrow adapter interfaces. The
/// handle carries no Document knowledge and is deliberately !Send: Chromium's
/// FontCache/HarfBuzz caches are likewise used on one renderer thread. Page's
/// lifecycle guarantees that Style and Layout scopes never overlap.
#[derive(Clone)]
pub struct FontEngineHandle {
    engine: Rc<RefCell<FontEngine>>,
}

impl FontEngineHandle {
    pub fn new(engine: FontEngine) -> Self {
        Self {
            engine: Rc::new(RefCell::new(engine)),
        }
    }

    pub fn with_mut<T>(&self, callback: impl FnOnce(&mut FontEngine) -> T) -> T {
        callback(&mut self.engine.borrow_mut())
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.engine, &other.engine)
    }

    /// Layout.s font resolver returns references retained by FontEngine, so
    /// its existing TLS scope cannot use a short `RefMut`. The caller must own
    /// the exclusive Style/Layout lifecycle scope for the returned reference.
    pub unsafe fn get_mut_for_exclusive_scope(&self) -> &mut FontEngine {
        unsafe { &mut *self.engine.as_ptr() }
    }
}

/// `FontEngine::Query()`: the borrowed read view over the live engine, for
/// answers that fill no cache. Lookups that fill FontCache-style caches
/// (`Shape`, `GetMetrics`, `ResolveFont`, `ResolvedFaces`) stay `&mut`
/// doors on `FontEngine`.
#[derive(Clone, Copy)]
pub struct FontEngineQuery<'a> {
    engine: &'a FontEngine,
}

impl<'a> FontEngineQuery<'a> {
    /// The platform font environment version requests must carry. Browser's
    /// font session, Style and Layout's adapters read it.
    pub fn ContextVersion(&self) -> FontContextVersion {
        self.engine.ContextVersion()
    }
    /// The system-font query outbox this FontCache records its misses into
    /// (`FontMutation::BindQueryCollector`); the frame's resource clients
    /// register their web fonts with the same collector.
    pub fn QueryCollector(&self) -> Option<FontQueryCollector> {
        self.engine.queries.clone()
    }
    /// The exact opened face a completed discovery query selected.
    /// LocalFontFaceSource (core/css/local_font_face_source.cc) reads it
    /// after its unique-name request completed.
    pub fn ResolvedSystemMatch(&self, query: &SystemFontQuery) -> Option<FontFace> {
        self.engine.ResolvedSystemMatch(query)
    }
    /// Index in `ResolvedFaces()` of a SimpleFontData a resolved Font
    /// returned (FontPlatformData's typeface identity). Paint and Raster
    /// read it.
    pub fn FaceIndex(&self, font: *const SimpleFontData) -> usize {
        self.engine.FaceIndex(font)
    }
    /// Variation axis values of a SimpleFontData's face. Paint and Raster
    /// read them.
    pub fn Variations(&self, font: *const SimpleFontData) -> &'a [FontVariation] {
        self.engine.Variations(font)
    }
}

impl FontEngine {
    pub fn new(
        context_version: FontContextVersion,
        components: FontComponents,
    ) -> Self {
        Self {
            context_version,
            device_scale_factor: 1.0,
            faces: vec![],
            rules: vec![],
            answers: vec![],
            pending: vec![],
            next_request: 1,
            components,
            resolver: None,
            resolved_faces: None,
            discover_system: true,
            queries: Some(FontQueryCollector::default()),
            metrics_cache: MetricsCache::default(),
            platform_data: Rc::default(),
            system_font_settings: Arc::default(),
        }
    }
    /// Use an already resolved face catalog without host discovery.
    pub fn FromFaces(faces: &[FontFace], components: FontComponents) -> Self {
        Self::FromFacesWithDeviceScaleFactor(faces, components, 1.0)
    }
    pub fn FromFacesWithDeviceScaleFactor(
        faces: &[FontFace],
        components: FontComponents,
        device_scale_factor: f32,
    ) -> Self {
        let mut engine = Self::new(FontContextVersion::default(), components);
        engine.SetDeviceScaleFactor(device_scale_factor);
        engine.faces = faces.to_vec();
        engine.resolved_faces = Some(faces.to_vec().into());
        engine.discover_system = false;
        engine.queries = None;
        engine
    }
    pub(crate) fn SetDeviceScaleFactor(&mut self, scale: f32) {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        if self.device_scale_factor.to_bits() == scale.to_bits() {
            return;
        }
        self.device_scale_factor = scale;
        self.resolver = None;
        self.metrics_cache.clear();
    }
    pub(crate) fn SetQueryCollector(&mut self, collector: Option<FontQueryCollector>) {
        let changed = match (&self.queries, &collector) {
            (Some(current), Some(next)) => !current.ptr_eq(next),
            (None, None) => false,
            _ => true,
        };
        self.queries = collector.clone();
        // Building the canonical catalog also publishes the cached host
        // match/face associations into a newly installed collector. Preserve
        // that behavior without disturbing the steady-state snapshot when
        // Page supplies the same collector on every layout transaction.
        if changed {
            self.resolved_faces = None;
        }
        if let Some(resolver) = &mut self.resolver {
            resolver.SetQueryCollector(collector);
        }
    }
    /// Resolve an effect emitted by the synchronous layout adapter. This only
    /// consults versioned answers and produces additional host requests.
    pub fn PrepareSystemQuery(&mut self, query: SystemFontQuery) -> FontPending {
        let mut pending = FontPending::default();
        self.OpenCandidates(query, &mut pending);
        pending
    }
    /// Read the exact opened candidate selected by the same discovery query.
    /// Used by LocalFontFaceSource after its unique-name provider request has
    /// completed; no family rematch or byte/index reconstruction occurs here.
    pub(crate) fn ResolvedSystemMatch(&self, query: &SystemFontQuery) -> Option<FontFace> {
        let response = self
            .answers
            .iter()
            .find(|answer| &answer.request.query == query)?;
        let SystemFontAnswer::Faces(candidates) = &response.answer else {
            return None;
        };
        candidates.iter().find_map(|candidate| self.OpenedFace(&candidate.id).cloned())
    }

    fn OpenedFace(&self, requested: &SystemFontFaceId) -> Option<&FontFace> {
        self.answers.iter().find_map(|answer| {
            match (&answer.request.query, &answer.answer) {
                (SystemFontQuery::OpenFace { id }, SystemFontAnswer::Face(face))
                    if id == requested => Some(face),
                _ => None,
            }
        })
    }

    /// A CSS alias and a contextual fallback can share an open typeface
    /// while contributing distinct families and roles to FontFallbackList.
    fn ResolvedDescriptor(&self, descriptor: &SystemFontFace) -> Option<FontFace> {
        let opened = self.OpenedFace(&descriptor.id)?;
        let mut face = descriptor.face.clone();
        face.bytes = opened.bytes.clone();
        face.face_index = opened.face_index;
        face.variations = opened.variations.clone();
        Some(face)
    }

    pub(crate) fn ContextVersion(&self) -> FontContextVersion {
        self.context_version
    }
    /// The borrowed read door: answers that need no cache fill.
    pub fn Query(&self) -> FontEngineQuery<'_> {
        FontEngineQuery { engine: self }
    }
    /// cpp: FontCache::MenuFontFamily / MenuFontHeight and friends
    /// (font_cache.h:173-211). The shared owner is handed out, never copied.
    pub fn SystemFontSettings(&self) -> &Arc<crate::fonts::font_cache_win::SystemFontSettings> {
        &self.system_font_settings
    }
    /// The input door. Every outside change reaches the engine here and
    /// reports the lifecycle phases it made dirty. A font set change is
    /// Blink's StyleEngine::FontsNeedUpdate (core/css/style_engine.cc), which
    /// marks every element for style recalc: `STYLE`. A fallback answer that
    /// leaves every primary Font binding intact only reshapes text: `LAYOUT`.
    /// An error leaves the engine unchanged.
    pub fn Apply(&mut self, mutation: FontMutation) -> Result<LifecycleInvalidation, FontError> {
        let mut invalidation = LifecycleInvalidation::STYLE;
        match mutation {
            FontMutation::DeviceScaleFactorChanged(scale) => {
                let before = self.device_scale_factor;
                self.SetDeviceScaleFactor(scale);
                return Ok(if self.device_scale_factor.to_bits() == before.to_bits() {
                    LifecycleInvalidation::NONE
                } else {
                    LifecycleInvalidation::STYLE
                });
            }
            FontMutation::BindQueryCollector(collector) => {
                self.SetQueryCollector(collector);
                return Ok(LifecycleInvalidation::NONE);
            }
            FontMutation::SetFaces(faces) => {
                self.faces = faces;
                self.resolver = None;
                self.resolved_faces = None;
            }
            FontMutation::SetRules(rules) => {
                self.rules = rules;
                self.resolver = None;
                self.resolved_faces = None;
            }
            FontMutation::UpsertRule(rule) => {
                if let Some(existing) = self
                    .rules
                    .iter_mut()
                    .find(|existing| existing.id == rule.id)
                {
                    *existing = rule;
                } else {
                    self.rules.push(rule);
                }
                self.resolver = None;
                self.resolved_faces = None;
            }
            FontMutation::RemoveRule(id) => {
                self.rules.retain(|rule| rule.id != id);
                self.resolver = None;
                self.resolved_faces = None;
            }
            FontMutation::SetFaceState { rule_id, state } => {
                self.rules
                    .iter_mut()
                    .find(|r| r.id == rule_id)
                    .ok_or(FontError::UnknownRule)?
                    .state = state;
                self.resolver = None;
                self.resolved_faces = None;
            }
            FontMutation::EnvironmentChanged(version) => {
                self.context_version = version;
                self.answers.clear();
                self.pending.clear();
                if let Some(collector) = &self.queries {
                    collector.Clear();
                }
                self.resolver = None;
                self.resolved_faces = None;
                // FontCache::Invalidate (font_cache.cc:265-268):
                // font_platform_data_cache_.Clear().
                self.platform_data.Clear();
            }
            FontMutation::SystemSettingsChanged(settings) => {
                // FontCache::Set*FontMetrics (font_cache_skia_win.cc:134-153)
                // and SetAntialiasedTextEnabled / SetLCDTextEnabled. Style
                // reads them on its next system-font longhand resolution.
                self.system_font_settings = Arc::new(settings.SetFontMetrics());
            }
            FontMutation::SystemFontResponse(response) => {
                // FontEngine.SystemQuery, response edge: pairs with the
                // FontEngine.SystemQuery.Pending instant by `request_id`.
                let mut trace_span = trace::SystemResponseSpan(&response);
                trace::Add(trace::Counter::SystemResponses, 1);
                if response.request.context_version != self.context_version {
                    trace::SystemResponseError(&mut trace_span, 1.);
                    return Err(FontError::StaleContext);
                }
                let Some(index) = self.pending.iter().position(|r| *r == response.request) else {
                    trace::SystemResponseError(&mut trace_span, 2.);
                    return Err(FontError::InvalidResponse);
                };
                if let SystemFontAnswer::Failed(message) = &response.answer {
                    // Leave this exact pending request retryable. A transport
                    // failure is not evidence that a font does not exist.
                    trace::SystemResponseError(&mut trace_span, 3.);
                    return Err(FontError::ProviderFailure(message.clone()));
                }
                let valid =
                    matches!(
                        (&response.request.query, &response.answer),
                        (_, SystemFontAnswer::Unavailable)
                            | (SystemFontQuery::OpenFace { .. }, SystemFontAnswer::Face(_))
                    ) || (!matches!(response.request.query, SystemFontQuery::OpenFace { .. })
                        && matches!(response.answer, SystemFontAnswer::Faces(_)));
                if !valid
                    || match &response.answer {
                        SystemFontAnswer::Faces(faces) => {
                            faces.iter().any(|f| f.face.bytes.has_face())
                        }
                        SystemFontAnswer::Face(face) => !face.bytes.has_face(),
                        SystemFontAnswer::Unavailable => false,
                        SystemFontAnswer::Failed(_) => unreachable!("failure handled above"),
                    }
                {
                    trace::SystemResponseError(&mut trace_span, 4.);
                    return Err(FontError::InvalidResponse);
                }
                let fallback_ranks_only =
                    matches!(&response.request.query, SystemFontQuery::Fallback { .. });
                // The bytes may already be resident under a different CSS
                // name. OpenCandidates will then skip OpenFace, so this is
                // the only opportunity to publish the new descriptor.
                let catalog_changed = match &response.answer {
                    SystemFontAnswer::Face(_) => true,
                    SystemFontAnswer::Faces(descriptors) => {
                        self.resolved_faces.as_ref().is_some_and(|catalog| {
                            descriptors.iter().any(|descriptor| {
                                self.ResolvedDescriptor(descriptor)
                                    .is_some_and(|face| !catalog.contains(&face))
                            })
                        })
                    }
                    _ => false,
                };
                if let (
                    Some(collector),
                    SystemFontQuery::OpenFace { id },
                    SystemFontAnswer::Face(face),
                ) = (&self.queries, &response.request.query, &response.answer)
                {
                    collector.RegisterFace(face, id.clone());
                }
                if let Some(collector) = &self.queries {
                    match (&response.request.query, &response.answer) {
                        (query, SystemFontAnswer::Faces(faces)) => {
                            collector.RegisterMatches(query, faces)
                        }
                        (SystemFontQuery::OpenFace { id }, SystemFontAnswer::Unavailable) => {
                            collector.RegisterUnavailableFace(id)
                        }
                        (query, SystemFontAnswer::Unavailable) => {
                            collector.RegisterMatches(query, &[])
                        }
                        _ => {}
                    }
                }
                self.pending.remove(index);
                self.answers.push(response);
                // ResolvedFontSource reads contextual fallback ranks from the
                // shared collector at shaping time. A rank change for an
                // existing descriptor only invalidates shaping. A new role
                // or family requires a new binding even for an open face.
                if !fallback_ranks_only || catalog_changed {
                    self.resolver = None;
                } else {
                    invalidation = LifecycleInvalidation::LAYOUT;
                }
                if catalog_changed {
                    self.resolved_faces = None;
                }
                if let Some(span) = &mut trace_span {
                    span.set("pending_left", self.pending.len() as f64);
                    span.set("catalog_changed", catalog_changed as u8 as f64);
                    span.set(
                        "resolver_reset",
                        (!fallback_ranks_only || catalog_changed) as u8 as f64,
                    );
                }
            }
        }
        // The cached primary metrics are those of the resolver's Font
        // bindings (FontFallbackList's primary SimpleFontData). They are
        // revoked exactly when those bindings are: a mutation that rebuilds
        // the resolver (font set, rules, family matches, opened faces,
        // FontCache::Invalidate). Fallback-rank answers and system font
        // settings leave every primary binding intact, as Blink's Font keeps
        // its FontFallbackList while only fallback fonts change, so their
        // metrics stay valid.
        if self.resolver.is_none() {
            self.metrics_cache.clear();
        }
        Ok(invalidation)
    }
    fn RequestSystemQuery(
        &mut self,
        query: SystemFontQuery,
        pending: &mut FontPending,
    ) -> Option<SystemFontAnswer> {
        if let Some(answer) = self.answers.iter().find(|a| a.request.query == query) {
            return Some(answer.answer.clone());
        }
        let request = if let Some(request) = self.pending.iter().find(|r| r.query == query) {
            request.clone()
        } else {
            let request = SystemFontRequest {
                id: self.next_request,
                context_version: self.context_version,
                query,
            };
            self.next_request += 1;
            trace::Add(trace::Counter::SystemQueries, 1);
            trace::SystemQueryPending(&request, self.pending.len());
            self.pending.push(request.clone());
            request
        };
        if !pending.system_queries.contains(&request) {
            pending.system_queries.push(request);
        }
        None
    }
    fn OpenCandidates(&mut self, query: SystemFontQuery, pending: &mut FontPending) {
        if let Some(SystemFontAnswer::Faces(candidates)) =
            self.RequestSystemQuery(query.clone(), pending)
        {
            // Match results are ordered by the platform. Admit one exact face
            // at a time. Another fallback query is emitted only after the real
            // shaper still has a missing cluster with the admitted face.
            let fallback = matches!(query, SystemFontQuery::Fallback { .. });
            let failed_prefix = self
                .queries
                .as_ref()
                .map_or(0, |collector| collector.FallbackFailedPrefix(&query));
            for (index, candidate) in candidates.into_iter().enumerate() {
                let open = SystemFontQuery::OpenFace { id: candidate.id };
                match self.answers.iter().find(|a| a.request.query == open) {
                    Some(answer)
                        if (!fallback || index >= failed_prefix)
                            && matches!(answer.answer, SystemFontAnswer::Face(_)) =>
                    {
                        break;
                    }
                    Some(_) => continue,
                    None => {
                        self.RequestSystemQuery(open, pending);
                        break;
                    }
                }
            }
        }
    }
    fn Families(description: &FontDescription) -> Vec<(String, bool)> {
        let mut families = vec![];
        let mut current = description.Family() as *const crate::FontFamily;
        while !current.is_null() {
            let family = unsafe { &*current };
            if !family.FamilyName().empty() {
                families.push((family.FamilyName().Utf8(), family.FamilyIsGeneric()));
            }
            current = family.Next();
        }
        families
    }
    fn Prepare(
        &mut self,
        description: &FontDescription,
        version: FontContextVersion,
    ) -> Result<FontPending, FontError> {
        if version != self.context_version {
            return Err(FontError::StaleContext);
        }
        if self.components.typefaces.is_none() {
            return Err(FontError::TypefaceUnavailable);
        }
        let families = Self::Families(description);
        let mut pending = FontPending::default();
        for rule in &self.rules {
            if families
                .iter()
                .any(|(name, _)| EqualFamilyName(name, &rule.family))
            {
                if let FontFaceState::Loading { resource_id } = rule.state {
                    pending.resource_ids.push(resource_id);
                }
            }
        }
        if self.discover_system {
            let locale = description.LocaleOrDefault().Ascii();
            let weight = description.Weight().ToFloat() as f64;
            let italic = description.Style().ToFloat() != 0.;
            // font_fallback_list.cc FontFallbackList::GetFontData: once every
            // family is scanned, the user's preferred standard font
            // (-webkit-standard) ends the font group, so it is resolved for
            // every description.
            let mut font_group_families = families.clone();
            if !font_group_families
                .iter()
                .any(|(name, _)| EqualFamilyName(name, crate::resolver::STANDARD_FONT_FAMILY))
            {
                font_group_families.push((crate::resolver::STANDARD_FONT_FAMILY.to_owned(), true));
            }
            for (family, generic) in &font_group_families {
                if self
                    .faces
                    .iter()
                    .any(|f| EqualFamilyName(&f.family, family))
                    || self.rules.iter().any(|r| {
                        EqualFamilyName(&r.family, family)
                            && matches!(r.state, FontFaceState::Ready(_))
                    })
                {
                    continue;
                }
                self.OpenCandidates(
                    if *generic {
                        SystemFontQuery::MatchGeneric {
                            generic: family.clone(),
                            weight,
                            italic,
                            locale: locale.clone(),
                        }
                    } else {
                        SystemFontQuery::MatchFamily {
                            family: family.clone(),
                            weight,
                            italic,
                            locale: locale.clone(),
                        }
                    },
                    &mut pending,
                );
            }
            // Last-resort primary metrics also require a concrete base face.
            if families.is_empty()
                || (pending.system_queries.is_empty() && !self.HasAvailableFaces())
            {
                self.OpenCandidates(
                    SystemFontQuery::MatchGeneric {
                        generic: "sans-serif".into(),
                        weight,
                        italic,
                        locale,
                    },
                    &mut pending,
                );
            }
        }
        Ok(pending)
    }
    pub fn ResolvedFaces(&mut self) -> FontFaceCatalog {
        if self.resolved_faces.is_none() {
            self.resolved_faces = Some(self.BuildAvailableFaces().into());
        }
        self.resolved_faces
            .as_ref()
            .expect("resolved face catalog")
            .clone()
    }
    fn HasAvailableFaces(&self) -> bool {
        if self.resolver.is_some()
            || !self.faces.is_empty()
            || self
                .rules
                .iter()
                .any(|rule| matches!(rule.state, FontFaceState::Ready(_)))
        {
            return true;
        }
        self.answers.iter().any(|response| {
            let SystemFontAnswer::Faces(descriptors) = &response.answer else {
                return false;
            };
            descriptors.iter().any(|descriptor| {
                self.answers.iter().any(|answer| {
                    matches!(
                        (&answer.request.query, &answer.answer),
                        (SystemFontQuery::OpenFace { id }, SystemFontAnswer::Face(_))
                            if *id == descriptor.id
                    )
                })
            })
        })
    }
    fn BuildAvailableFaces(&self) -> Vec<FontFace> {
        let mut faces = self.faces.clone();
        for rule in &self.rules {
            if let FontFaceState::Ready(face) = &rule.state {
                faces.push(face.clone());
            }
        }
        for response in &self.answers {
            if let Some(collector) = &self.queries {
                if let SystemFontAnswer::Unavailable = response.answer {
                    if let SystemFontQuery::OpenFace { id } = &response.request.query {
                        collector.RegisterUnavailableFace(id);
                    } else {
                        collector.RegisterMatches(&response.request.query, &[]);
                    }
                }
            }
            if let SystemFontAnswer::Faces(descriptors) = &response.answer {
                if let Some(collector) = &self.queries {
                    collector.RegisterMatches(&response.request.query, descriptors);
                }
                for descriptor in descriptors {
                    if let Some(face) = self.ResolvedDescriptor(descriptor) {
                        if let Some(collector) = &self.queries {
                            collector.RegisterFace(&face, descriptor.id.clone());
                        }
                        if !faces.contains(&face) {
                            faces.push(face);
                        }
                    }
                }
            }
        }
        faces
    }
    fn Resolver(&mut self) -> &mut FontResolver {
        if self.resolver.is_none() {
            let faces = self.ResolvedFaces();
            // The platform typefaces of faces the new catalog still lists
            // are reused (FontPlatformDataCache); faces it dropped release
            // their bytes.
            self.platform_data.RetainCatalogFaces(&faces);
            let mut resolver = FontResolver::new_with_platform_data_cache(
                &faces,
                self.components.clone(),
                self.device_scale_factor,
                self.platform_data.clone(),
            );
            resolver.SetQueryCollector(self.queries.clone());
            self.resolver = Some(resolver);
        }
        self.resolver.as_mut().unwrap()
    }
    pub fn ResolveFont(&mut self, request: &FontRequest<'_>) -> &mut Font {
        let _scope = foundation::LayoutHeapScope::new();
        self.Resolver().Resolve(request)
    }
    pub(crate) fn FaceIndex(&self, font: *const SimpleFontData) -> usize {
        self.resolver
            .as_ref()
            .expect("resolved font")
            .FaceIndex(font)
    }
    pub(crate) fn Variations(&self, font: *const SimpleFontData) -> &[FontVariation] {
        self.resolver
            .as_ref()
            .expect("resolved font")
            .Variations(font)
    }
    pub(crate) fn ResolveDescription(&mut self, description: &FontDescription) -> *const Font {
        let families: Vec<String> = Self::Families(description)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let language = description.LocaleOrDefault().Ascii();
        self.ResolveFont(&FontRequest {
            base_description: Some(description),
            size: description.ComputedSize() as f64,
            specified_size: description.SpecifiedSize() as f64,
            letter_spacing: description.LetterSpacing() as f64,
            word_spacing: description.WordSpacing() as f64,
            language: &language,
            families: &families,
            weight: description.Weight().ToFloat() as f64,
            italic: description.Style().ToFloat() != 0.,
            orientation: description.Orientation(),
            smoothing: FontSmoothing::kAuto,
        }) as *const Font
    }
    pub fn MeasureTextForStyle(
        &mut self,
        description: &FontDescription,
        text: &[u16],
        direction: RunDirection,
        directional_override: bool,
    ) -> Result<StyleTextMeasurement, FontError> {
        let _scope = foundation::LayoutHeapScope::new();
        if text.is_empty() {
            return Ok(StyleTextMeasurement {
                width: Some(0.),
                pending: FontPending::default(),
            });
        }
        if self.components.shaping.is_none() {
            return Err(FontError::ShapingUnavailable);
        }
        let pending = self.Prepare(description, self.context_version)?;
        if !self.HasAvailableFaces() {
            return Ok(StyleTextMeasurement {
                width: None,
                pending,
            });
        }
        let font = self.ResolveDescription(description);
        if unsafe { &*font }.PrimaryFont().is_null() {
            return Ok(StyleTextMeasurement {
                width: None,
                pending,
            });
        }
        let width = crate::plain_text_painter::PlainTextPainter::ComputeInlineSizeForFont(
            unsafe { &*font },
            text,
            direction,
            directional_override,
            None,
        );
        Ok(StyleTextMeasurement {
            width: Some(width),
            pending,
        })
    }
    pub fn GetMetrics(
        &mut self,
        description: &FontDescription,
        version: FontContextVersion,
    ) -> FontCompute<FontMetrics> {
        if version != self.context_version {
            return FontCompute::Error(FontError::StaleContext);
        }
        if let Some(metrics) = self.metrics_cache.find(description) {
            trace::Add(trace::Counter::MetricsCacheHits, 1);
            return FontCompute::Ready(metrics.clone());
        }
        trace::Add(trace::Counter::MetricsCacheMisses, 1);
        let metrics = match self.PrimaryMetric(description, version, |data| data.GetFontMetrics().clone()) {
            FontCompute::Ready(metrics) => metrics,
            FontCompute::Pending(pending) => return FontCompute::Pending(pending),
            FontCompute::Error(error) => return FontCompute::Error(error),
        };
        self.metrics_cache.insert(description.clone(), metrics.clone());
        FontCompute::Ready(metrics)
    }

    // Font::PrimaryFont for style queries. Keep primary data and face handles
    // within the cache's borrow, including when the caller needs MATH data.
    fn PrimaryMetric<T>(
        &mut self,
        description: &FontDescription,
        version: FontContextVersion,
        read: impl FnOnce(&SimpleFontData) -> T,
    ) -> FontCompute<T> {
        match self.Prepare(description, version) {
            Err(error) => return FontCompute::Error(error),
            Ok(pending)
                if !pending.system_queries.is_empty() || !pending.resource_ids.is_empty() =>
            {
                return FontCompute::Pending(pending);
            }
            _ => {}
        }
        if !self.HasAvailableFaces() {
            return FontCompute::Error(trace::NoUsableFont(description, None));
        }
        let font = self.ResolveDescription(description);
        let primary = unsafe { &*font }.PrimaryFont();
        if primary.is_null() {
            return FontCompute::Error(trace::NoUsableFont(description, None));
        }
        FontCompute::Ready(read(unsafe { &*primary }))
    }
    pub fn Shape(&mut self, request: &FontShapeRequest<'_>) -> FontCompute<RetainedShapeResult> {
        let _scope = foundation::LayoutHeapScope::new();
        if request.range.start > request.range.end
            || request.range.end as usize > request.text.len()
            || [request.range.start, request.range.end]
                .iter()
                .any(|&offset| {
                    offset > 0
                        && (offset as usize) < request.text.len()
                        && (0xdc00..=0xdfff).contains(&request.text[offset as usize])
                        && (0xd800..=0xdbff).contains(&request.text[offset as usize - 1])
                })
        {
            return FontCompute::Error(FontError::InvalidRange);
        }
        if !request.segments.is_empty() {
            let mut covered = request.range.start;
            let splits_pair = |offset: u32| {
                offset > 0
                    && (offset as usize) < request.text.len()
                    && (0xdc00..=0xdfff).contains(&request.text[offset as usize])
                    && (0xd800..=0xdbff).contains(&request.text[offset as usize - 1])
            };
            for segment in request.segments {
                if segment.start > segment.end
                    || segment.end as usize > request.text.len()
                    || splits_pair(segment.start)
                    || splits_pair(segment.end)
                {
                    return FontCompute::Error(FontError::InvalidRange);
                }
                let start = segment.start.max(request.range.start);
                let end = segment.end.min(request.range.end);
                if start >= end {
                    continue;
                }
                if start != covered {
                    return FontCompute::Error(FontError::InvalidRange);
                }
                covered = end;
            }
            if covered != request.range.end {
                return FontCompute::Error(FontError::InvalidRange);
            }
        }
        if self.components.shaping.is_none() {
            return FontCompute::Error(FontError::ShapingUnavailable);
        }
        match self.Prepare(request.description, request.context_version) {
            Err(error) => return FontCompute::Error(error),
            Ok(pending)
                if !pending.system_queries.is_empty() || !pending.resource_ids.is_empty() =>
            {
                return FontCompute::Pending(pending);
            }
            _ => {}
        }
        if !self.HasAvailableFaces() {
            return FontCompute::Error(trace::NoUsableFont(
                request.description,
                request.segments.first().map(|segment| segment.script),
            ));
        }
        if self.discover_system {
            if let Some(collector) = &self.queries {
                collector.Drain();
            }
        }
        let font = self.ResolveDescription(request.description);
        let shaper = HarfBuzzShaper::new(BlinkString::from_utf16(request.text));
        let result = if request.segments.is_empty() {
            shaper.ShapeRangeWithSegmentation(
                font,
                request.direction,
                request.range.start,
                request.range.end,
            )
        } else {
            shaper.ShapeWithRanges(
                font,
                request.direction,
                request.range.start,
                request.range.end,
                request.segments,
                ShapeOptions::default(),
            )
        };
        let retained = RetainedShapeResult {
            result: Persistent::from_ptr(result),
            context_version: self.context_version,
        };
        if self.discover_system {
            let mut pending = FontPending::default();
            // Use the same miss channel as production inline shaping. It
            // retains VS/presentation failures even when the final fallback
            // pass produces a nonzero base glyph, and applies the iterator's
            // PUA/noncharacter/default-ignorable suppression exactly once.
            let queries = self
                .queries
                .as_ref()
                .map(|collector| collector.Drain())
                .unwrap_or_default();
            for query in queries {
                self.OpenCandidates(query, &mut pending);
            }
            if !pending.system_queries.is_empty() {
                return FontCompute::Pending(pending);
            }
        }
        FontCompute::Ready(retained)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundation::AtomicString;
    fn description() -> FontDescription {
        let mut description = FontDescription::default();
        description.SetComputedSize(16.);
        description.SetSpecifiedSize(16.);
        description.SetAdjustedSize(16.);
        description.SetWeight(crate::FontSelectionValue::from_int(400));
        description.SetFamily(&crate::FontFamily::new(
            AtomicString::FromUtf8(b"test-face"),
            crate::FontFamilyType::kFamilyName,
            None,
        ));
        description
    }
    fn face() -> FontFace {
        FontFace {
            family: "test-face".into(),
            bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
                .as_slice()
                .into(),
            ..Default::default()
        }
    }
    fn pending<T>(result: FontCompute<T>) -> FontPending {
        match result {
            FontCompute::Pending(pending) => pending,
            _ => panic!("expected pending"),
        }
    }
    #[test]
    fn unicode_family_matching_is_shared_by_loading_and_discovery() {
        let version = FontContextVersion(0);
        let mut engine = FontEngine::new(version, Default::default());
        let mut platform_face = face();
        platform_face.family = "Straße Σ".into();
        engine
            .Apply(FontMutation::SetFaces(vec![platform_face]))
            .unwrap();
        let mut description = description();
        description.SetFamily(&crate::FontFamily::new(
            AtomicString::FromUtf8("STRASSE ς".as_bytes()),
            crate::FontFamilyType::kFamilyName,
            None,
        ));
        resolve_standard_family(&mut engine, &description);
        let ready = engine.Prepare(&description, version).unwrap();
        assert!(ready.system_queries.is_empty());
        assert!(ready.resource_ids.is_empty());
        engine
            .Apply(FontMutation::SetRules(vec![FontRule {
                id: 1,
                family: "Straße Σ".into(),
                state: FontFaceState::Loading { resource_id: 91 },
            }]))
            .unwrap();
        let waiting = engine.Prepare(&description, version).unwrap();
        assert_eq!(waiting.resource_ids, vec![91]);
        assert!(waiting.system_queries.is_empty());
    }

    #[test]
    fn repeated_metrics_reuse_the_retained_description_entry() {
        let version = FontContextVersion(0);
        let mut engine = FontEngine::FromFaces(&[face()], Default::default());
        let description = description();
        assert!(matches!(
            engine.GetMetrics(&description, version),
            FontCompute::Ready(_)
        ));
        assert_eq!(engine.metrics_cache.len(), 1);
        assert!(matches!(
            engine.GetMetrics(&description, version),
            FontCompute::Ready(_)
        ));
        assert_eq!(engine.metrics_cache.len(), 1);

        engine
            .Apply(FontMutation::SetFaces(vec![face()]))
            .unwrap();
        assert!(engine.metrics_cache.is_empty());
    }

    fn cjk_face(family: &str) -> FontFace {
        let bytes = crate::tests::MinimalFontBytes('漢');
        FontFace {
            family: family.into(),
            bytes: bytes.into(),
            fallback_role: crate::FontFallbackRole::kText,
            ..Default::default()
        }
    }
    fn reply(engine: &mut FontEngine, request: SystemFontRequest, answer: SystemFontAnswer) {
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer,
            }))
            .unwrap();
    }
    // FontFallbackList also looks up the standard family for each locale.
    // Resolve that query before testing per-character fallback.
    fn resolve_standard_family(engine: &mut FontEngine, description: &FontDescription) {
        let pending = engine.Prepare(description, engine.context_version).unwrap();
        let [request] = pending.system_queries.as_slice() else {
            panic!("expected only the standard family lookup");
        };
        assert!(matches!(&request.query, SystemFontQuery::MatchGeneric { generic, .. }
            if generic == crate::resolver::STANDARD_FONT_FAMILY));
        reply(engine, request.clone(), SystemFontAnswer::Unavailable);
    }
    fn descriptor(id: &str, face: &FontFace) -> SystemFontFace {
        let mut metadata = face.clone();
        metadata.bytes = Default::default();
        SystemFontFace {
            id: SystemFontFaceId(id.into()),
            face: metadata,
        }
    }
    fn shape_request<'a>(
        description: &'a FontDescription,
        text: &'a [u16],
    ) -> FontShapeRequest<'a> {
        FontShapeRequest {
            text,
            range: 0..text.len() as u32,
            description,
            direction: RunDirection::kLtr,
            segments: &[],
            context_version: FontContextVersion(0),
        }
    }
    fn selected_id(engine: &mut FontEngine, request: &FontShapeRequest<'_>) -> SystemFontFaceId {
        let FontCompute::Ready(result) = engine.Shape(request) else {
            panic!("expected ready shape")
        };
        assert_eq!(result.NumGlyphs(), 1);
        let font = unsafe { &*result.runs_[0].Get() }.font_data_.Get();
        let face = &engine.ResolvedFaces()[engine.FaceIndex(font)];
        engine.queries.as_ref().unwrap().FaceId(face).unwrap()
    }

    #[test]
    fn contextual_fallback_does_not_reuse_another_locales_nominal_coverage() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        engine
            .Apply(FontMutation::SetFaces(vec![face()]))
            .unwrap();
        let japanese = cjk_face("japanese");
        let chinese = cjk_face("chinese");
        let descriptors = vec![
            descriptor("ja-face", &japanese),
            descriptor("zh-face", &chinese),
        ];
        let text = [0x6f22];
        let mut description = description();
        description.SetLocale(crate::LayoutLocale::GetShared(&AtomicString::FromUtf8(
            b"ja",
        )));
        resolve_standard_family(&mut engine, &description);
        let request = shape_request(&description, &text);
        let query = pending(engine.Shape(&request)).system_queries.remove(0);
        assert!(
            matches!(&query.query, SystemFontQuery::Fallback { text, locale, weight, italic, presentation: FontPresentation::Text, base_face: None, .. } if text == &[0x6f22] && locale == "ja" && *weight == 400. && !italic)
        );
        reply(
            &mut engine,
            query,
            SystemFontAnswer::Faces(descriptors.clone()),
        );
        let open = pending(engine.Shape(&request)).system_queries.remove(0);
        assert!(matches!(&open.query, SystemFontQuery::OpenFace { id } if id.0 == "ja-face"));
        reply(&mut engine, open, SystemFontAnswer::Face(japanese));
        assert_eq!(selected_id(&mut engine, &request).0, "ja-face");
        assert_eq!(selected_id(&mut engine, &request).0, "ja-face");
        assert!(
            engine.pending.is_empty(),
            "success must not open the remaining candidate"
        );

        description.SetLocale(crate::LayoutLocale::GetShared(&AtomicString::FromUtf8(
            b"ja-JP",
        )));
        resolve_standard_family(&mut engine, &description);
        let request = shape_request(&description, &text);
        let query = pending(engine.Shape(&request)).system_queries.remove(0);
        reply(
            &mut engine,
            query,
            SystemFontAnswer::Faces(descriptors.clone()),
        );
        assert_eq!(selected_id(&mut engine, &request).0, "ja-face");
        assert!(
            engine.pending.is_empty(),
            "new query reusing the first opened candidate must not open the next face before shaping"
        );

        description.SetLocale(crate::LayoutLocale::GetShared(&AtomicString::FromUtf8(
            b"zh-CN",
        )));
        resolve_standard_family(&mut engine, &description);
        let request = shape_request(&description, &text);
        let query = pending(engine.Shape(&request)).system_queries.remove(0);
        assert!(
            matches!(&query.query, SystemFontQuery::Fallback { locale, text, .. } if locale == "zh-CN" && text == &[0x6f22])
        );
        let reversed = vec![descriptors[1].clone(), descriptors[0].clone()];
        reply(
            &mut engine,
            query,
            SystemFontAnswer::Faces(reversed.clone()),
        );
        let open = pending(engine.Shape(&request)).system_queries.remove(0);
        assert!(
            matches!(&open.query, SystemFontQuery::OpenFace { id } if id.0 == "zh-face"),
            "already opened Japanese face must not skip the provider's first Chinese candidate"
        );
        reply(&mut engine, open, SystemFontAnswer::Face(chinese));
        assert_eq!(selected_id(&mut engine, &request).0, "zh-face");
        assert_eq!(selected_id(&mut engine, &request).0, "zh-face");
        assert!(engine.pending.is_empty());

        description.SetLocale(crate::LayoutLocale::GetShared(&AtomicString::FromUtf8(
            b"ko",
        )));
        resolve_standard_family(&mut engine, &description);
        let request = shape_request(&description, &text);
        let query = pending(engine.Shape(&request)).system_queries.remove(0);
        reply(&mut engine, query, SystemFontAnswer::Faces(reversed));
        assert_eq!(
            selected_id(&mut engine, &request).0,
            "zh-face",
            "provider order wins over shared catalog insertion order even when both faces are open"
        );
        assert!(engine.pending.is_empty());
    }

    #[test]
    fn successful_explicit_family_does_not_request_system_fallback() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        engine
            .Apply(FontMutation::SetFaces(vec![face()]))
            .unwrap();
        let description = description();
        resolve_standard_family(&mut engine, &description);
        let text: Vec<_> = "office".encode_utf16().collect();
        assert!(matches!(
            engine.Shape(&shape_request(&description, &text)),
            FontCompute::Ready(_)
        ));
        assert!(engine.pending.is_empty());
        assert!(engine.queries.as_ref().unwrap().Drain().is_empty());
    }

    #[test]
    fn fallback_only_opens_next_candidate_after_actual_shaping_failure() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        engine
            .Apply(FontMutation::SetFaces(vec![face()]))
            .unwrap();
        let description = description();
        resolve_standard_family(&mut engine, &description);
        let text = [0x6f22];
        let request = shape_request(&description, &text);
        let mut wrong = face();
        wrong.family = "wrong-coverage".into();
        wrong.fallback_role = crate::FontFallbackRole::kText;
        let correct = cjk_face("correct");
        let query = pending(engine.Shape(&request)).system_queries.remove(0);
        reply(
            &mut engine,
            query,
            SystemFontAnswer::Faces(vec![
                descriptor("wrong", &wrong),
                descriptor("correct", &correct),
            ]),
        );
        let open = pending(engine.Shape(&request)).system_queries.remove(0);
        assert!(matches!(&open.query, SystemFontQuery::OpenFace { id } if id.0 == "wrong"));
        reply(&mut engine, open, SystemFontAnswer::Face(wrong));
        let open = pending(engine.Shape(&request)).system_queries.remove(0);
        assert!(matches!(&open.query, SystemFontQuery::OpenFace { id } if id.0 == "correct"));
        reply(&mut engine, open, SystemFontAnswer::Face(correct));
        assert_eq!(selected_id(&mut engine, &request).0, "correct");
        assert!(engine.pending.is_empty());
    }

    #[test]
    fn discovery_is_two_stage_pure_and_resumes_real_shaping() {
        let mut engine = FontEngine::new(FontContextVersion(7), Default::default());
        let description = description();
        let text: Vec<u16> = "office".encode_utf16().collect();
        let request = FontShapeRequest {
            text: &text,
            range: 0..6,
            description: &description,
            direction: RunDirection::kLtr,
            segments: &[],
            context_version: FontContextVersion(7),
        };
        let first = pending(engine.Shape(&request));
        let [query, standard] = first.system_queries.as_slice() else {
            panic!("expected the named and standard family lookups");
        };
        assert!(matches!(&query.query, SystemFontQuery::MatchFamily { family, .. }
            if family == "test-face"));
        assert!(matches!(&standard.query, SystemFontQuery::MatchGeneric { generic, .. }
            if generic == crate::resolver::STANDARD_FONT_FAMILY));
        assert_eq!(
            pending(engine.Shape(&request)),
            first,
            "retry deduplicates cache misses"
        );
        reply(&mut engine, standard.clone(), SystemFontAnswer::Unavailable);
        let mut descriptor = face();
        descriptor.bytes = Default::default();
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request: query.clone(),
                answer: SystemFontAnswer::Faces(vec![SystemFontFace {
                    id: SystemFontFaceId("exact-file#0".into()),
                    face: descriptor,
                }]),
            }))
            .unwrap();
        let second = pending(engine.Shape(&request));
        assert!(matches!(
            second.system_queries[0].query,
            SystemFontQuery::OpenFace { .. }
        ));
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request: second.system_queries[0].clone(),
                answer: SystemFontAnswer::Face(face()),
            }))
            .unwrap();
        let retained = match engine.Shape(&request) {
            FontCompute::Ready(shape) => shape,
            _ => panic!("expected shaped font"),
        };
        assert_eq!(retained.NumCharacters(), 6);
        assert!(retained.NumGlyphs() > 0);
        assert!(matches!(
            engine.GetMetrics(&description, FontContextVersion(7)),
            FontCompute::Ready(_)
        ));
        engine
            .Apply(FontMutation::EnvironmentChanged(FontContextVersion(8)))
            .unwrap();
        assert_eq!(
            retained.NumCharacters(),
            6,
            "retained result outlives resolver invalidation"
        );
        assert!(matches!(
            engine.Shape(&request),
            FontCompute::Error(FontError::StaleContext)
        ));
    }
    #[test]
    fn stale_and_unsolicited_answers_cannot_poison_context() {
        let mut engine = FontEngine::new(FontContextVersion(1), Default::default());
        let description = description();
        let request = pending(engine.GetMetrics(&description, FontContextVersion(1)))
            .system_queries
            .remove(0);
        engine
            .Apply(FontMutation::EnvironmentChanged(FontContextVersion(2)))
            .unwrap();
        assert_eq!(
            engine.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer: SystemFontAnswer::Unavailable
            })),
            Err(FontError::StaleContext)
        );
        let unknown = SystemFontRequest {
            id: 99,
            context_version: FontContextVersion(2),
            query: SystemFontQuery::MatchUniqueName {
                name: "unknown".into(),
            },
        };
        assert_eq!(
            engine.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request: unknown,
                answer: SystemFontAnswer::Unavailable
            })),
            Err(FontError::InvalidResponse)
        );
    }
    #[test]
    fn analyzed_segments_must_cover_the_requested_utf16_range_once() {
        let mut engine = FontEngine::FromFaces(&[face()], Default::default());
        let description = description();
        let text: Vec<_> = "office".encode_utf16().collect();
        let segment = |start, end| RunSegmenterRange {
            start,
            end,
            ..Default::default()
        };
        for segments in [
            vec![segment(0, 2), segment(3, 6)],
            vec![segment(0, 4), segment(3, 6)],
            vec![segment(0, 7)],
            vec![segment(3, 2)],
        ] {
            let mut request = shape_request(&description, &text);
            request.segments = &segments;
            assert!(matches!(
                engine.Shape(&request),
                FontCompute::Error(FontError::InvalidRange)
            ));
        }
        let segments = [segment(0, 3), segment(3, 6)];
        let mut request = shape_request(&description, &text);
        request.range = 1..5;
        request.segments = &segments;
        let FontCompute::Ready(result) = engine.Shape(&request) else {
            panic!("valid clipped coverage")
        };
        assert_eq!(result.NumCharacters(), 4);
        let text: Vec<_> = "😀".encode_utf16().collect();
        let segments = [segment(0, 1), segment(1, 2)];
        let mut request = shape_request(&description, &text);
        request.segments = &segments;
        assert!(matches!(
            engine.Shape(&request),
            FontCompute::Error(FontError::InvalidRange)
        ));
    }

    #[test]
    fn loaded_rule_and_metrics_share_resolver_and_utf16_bounds_are_checked() {
        let mut engine = FontEngine::FromFaces(&[face()], Default::default());
        let description = description();
        engine
            .Apply(FontMutation::SetRules(vec![FontRule {
                id: 4,
                family: "test-face".into(),
                state: FontFaceState::Loading { resource_id: 9 },
            }]))
            .unwrap();
        assert_eq!(
            pending(engine.GetMetrics(&description, FontContextVersion(0))).resource_ids,
            vec![9]
        );
        engine
            .Apply(FontMutation::SetFaceState {
                rule_id: 4,
                state: FontFaceState::Ready(face()),
            })
            .unwrap();
        assert!(matches!(
            engine.GetMetrics(&description, FontContextVersion(0)),
            FontCompute::Ready(_)
        ));
        let text: Vec<u16> = "😀".encode_utf16().collect();
        let request = FontShapeRequest {
            text: &text,
            range: 1..2,
            description: &description,
            direction: RunDirection::kLtr,
            segments: &[],
            context_version: FontContextVersion(0),
        };
        assert!(matches!(
            engine.Shape(&request),
            FontCompute::Error(FontError::InvalidRange)
        ));
    }
    #[test]
    fn facade_uses_same_variation_miss_channel_as_inline() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        engine
            .Apply(FontMutation::SetFaces(vec![face()]))
            .unwrap();
        let description = description();
        resolve_standard_family(&mut engine, &description);
        let text = vec![0x30, 0xfe00];
        let request = FontShapeRequest {
            text: &text,
            range: 0..2,
            description: &description,
            direction: RunDirection::kLtr,
            segments: &[],
            context_version: FontContextVersion(0),
        };
        let pending = pending(engine.Shape(&request));
        assert!(pending.system_queries.iter().any(|q| matches!(&q.query, SystemFontQuery::Fallback { text, .. } if text == &[0x30, 0xfe00])));
        for request in pending.system_queries {
            engine
                .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                    request,
                    answer: SystemFontAnswer::Unavailable,
                }))
                .unwrap();
        }
        assert!(
            matches!(engine.Shape(&request), FontCompute::Ready(_)),
            "a terminal negative answer permits base-glyph second pass"
        );
    }
    #[test]
    fn cached_match_associations_survive_collector_replacement() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        let query = SystemFontQuery::MatchGeneric {
            generic: "sans-serif".into(),
            weight: 400.,
            italic: false,
            locale: "ja".into(),
        };
        let id = SystemFontFaceId("japanese-system-face".into());
        let request = engine
            .PrepareSystemQuery(query.clone())
            .system_queries
            .remove(0);
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer: SystemFontAnswer::Faces(vec![SystemFontFace {
                    id: id.clone(),
                    face: FontFace {
                        family: "sans-serif".into(),
                        ..Default::default()
                    },
                }]),
            }))
            .unwrap();
        let request = engine
            .PrepareSystemQuery(query.clone())
            .system_queries
            .remove(0);
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer: SystemFontAnswer::Face(face()),
            }))
            .unwrap();
        let replacement = FontQueryCollector::default();
        engine.SetQueryCollector(Some(replacement.clone()));
        let resolved = engine.ResolvedFaces();
        assert_eq!(resolved[0].family, "sans-serif");
        assert_eq!(replacement.FaceId(&resolved[0]), Some(id));
        assert_eq!(replacement.MatchRank(&query, &resolved[0]), Some(0));
    }

    #[test]
    fn an_open_generic_can_become_a_contextual_fallback_without_reopening() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        let generic = SystemFontQuery::MatchGeneric {
            generic: "system-ui".into(),
            weight: 400.,
            italic: false,
            locale: "en".into(),
        };
        let mut alias = face();
        alias.family = "system-ui".into();
        let request = engine.PrepareSystemQuery(generic.clone()).system_queries.remove(0);
        reply(&mut engine, request, SystemFontAnswer::Faces(vec![descriptor("shared", &alias)]));
        let open = engine.PrepareSystemQuery(generic).system_queries.remove(0);
        reply(&mut engine, open, SystemFontAnswer::Face(face()));
        let initial = engine.ResolvedFaces();
        let mut fallback = face();
        fallback.fallback_role = crate::FontFallbackRole::kText;
        for ch in ['A', 'B'] {
            let query = SystemFontQuery::Fallback {
                text: vec![ch as u16],
                weight: 400.,
                italic: false,
                locale: "hi".into(),
                presentation: FontPresentation::Text,
                generic_family: crate::description::GenericFamilyType::kNoFamily,
                base_face: None,
            };
            let before = engine.ResolvedFaces();
            let request = engine.PrepareSystemQuery(query.clone()).system_queries.remove(0);
            reply(&mut engine, request, SystemFontAnswer::Faces(vec![descriptor("shared", &fallback)]));
            assert!(engine.PrepareSystemQuery(query).system_queries.is_empty());
            let after = engine.ResolvedFaces();
            assert_eq!(before.ptr_eq(&after), ch == 'B', "only a new descriptor changes the catalog");
            assert_eq!(after.len(), 2);
            assert_eq!(after[1].fallback_role, crate::FontFallbackRole::kText);
            assert!(crate::SharedFontBytes::ptr_eq(&after[0].bytes, &after[1].bytes));
        }
        assert_eq!(initial.len(), 1, "existing fragments retain their catalog");
    }

    #[test]
    fn canonical_face_catalog_is_retained_until_a_font_mutation() {
        let mut engine = FontEngine::FromFaces(&[face()], Default::default());
        let first = engine.ResolvedFaces();
        let second = engine.ResolvedFaces();
        assert!(first.ptr_eq(&second));

        let mut replacement = face();
        replacement.family = "replacement".into();
        engine
            .Apply(FontMutation::SetFaces(vec![replacement]))
            .unwrap();
        let third = engine.ResolvedFaces();
        assert!(!first.ptr_eq(&third));
        assert_eq!(third[0].family, "replacement");
    }

    #[test]
    fn transient_provider_failure_keeps_exact_request_retryable() {
        let mut engine = FontEngine::new(FontContextVersion(5), Default::default());
        let query = SystemFontQuery::MatchUniqueName {
            name: "retry-face".into(),
        };
        let request = engine
            .PrepareSystemQuery(query.clone())
            .system_queries
            .remove(0);
        assert_eq!(
            engine.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request: request.clone(),
                answer: SystemFontAnswer::Failed("temporary read failure".into()),
            })),
            Err(FontError::ProviderFailure("temporary read failure".into()))
        );
        assert_eq!(
            engine.PrepareSystemQuery(query.clone()).system_queries,
            vec![request.clone()]
        );
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer: SystemFontAnswer::Faces(vec![]),
            }))
            .unwrap();
        assert!(engine.PrepareSystemQuery(query).system_queries.is_empty());
    }

    #[test]
    fn unavailable_open_advances_to_next_metadata_candidate() {
        let mut engine = FontEngine::new(FontContextVersion(0), Default::default());
        let query = SystemFontQuery::MatchUniqueName {
            name: "local-face".into(),
        };
        let request = engine
            .PrepareSystemQuery(query.clone())
            .system_queries
            .remove(0);
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer: SystemFontAnswer::Faces(vec![
                    SystemFontFace {
                        id: SystemFontFaceId("gone".into()),
                        face: FontFace::default(),
                    },
                    SystemFontFace {
                        id: SystemFontFaceId("present".into()),
                        face: FontFace::default(),
                    },
                ]),
            }))
            .unwrap();
        let first = engine
            .PrepareSystemQuery(query.clone())
            .system_queries
            .remove(0);
        assert!(matches!(&first.query, SystemFontQuery::OpenFace { id } if id.0 == "gone"));
        engine
            .Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request: first,
                answer: SystemFontAnswer::Unavailable,
            }))
            .unwrap();
        let second = engine.PrepareSystemQuery(query).system_queries.remove(0);
        assert!(matches!(&second.query, SystemFontQuery::OpenFace { id } if id.0 == "present"));
    }
}

/// Primary-font metrics by FontDescription. Buckets by
/// FontDescription::bucket_key so a lookup compares only descriptions of the
/// same sizes; viewport-relative font sizes add a description per resize
/// step, so the full comparison over a growing list became a hot path.
/// Bounded like Chromium's purgeable FontCache: a full cache is dropped and
/// refilled on demand.
#[derive(Default)]
struct MetricsCache {
    buckets: std::collections::HashMap<u64, Vec<(FontDescription, FontMetrics)>>,
    len: usize,
}

impl MetricsCache {
    const CAPACITY: usize = 4096;

    fn find(&self, description: &FontDescription) -> Option<&FontMetrics> {
        self.buckets
            .get(&description.bucket_key())?
            .iter()
            .find(|(cached, _)| cached == description)
            .map(|(_, metrics)| metrics)
    }

    fn insert(&mut self, description: FontDescription, metrics: FontMetrics) {
        if self.len >= Self::CAPACITY {
            self.clear();
        }
        self.buckets
            .entry(description.bucket_key())
            .or_default()
            .push((description, metrics));
        self.len += 1;
    }

    fn clear(&mut self) {
        self.buckets.clear();
        self.len = 0;
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl std::fmt::Display for FontError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleContext => f.write_str("font request from a stale font context version"),
            Self::InvalidRange => f.write_str("font request range splits a surrogate pair or exceeds the text"),
            Self::TypefaceUnavailable => f.write_str("no typeface engine installed"),
            Self::ShapingUnavailable => f.write_str("no font shaping engine installed"),
            Self::NoUsableFont {
                families,
                locale,
                script,
            } => {
                write!(f, "no usable font for families [{}]", families.join(", "))?;
                write!(f, " locale {locale:?}")?;
                if let Some(script) = script {
                    write!(f, " script {script}")?;
                }
                Ok(())
            }
            Self::InvalidResponse => f.write_str("system font response does not match a pending request"),
            Self::UnknownRule => f.write_str("unknown @font-face rule"),
            Self::ProviderFailure(message) => write!(f, "system font provider failure: {message}"),
        }
    }
}
impl std::error::Error for FontError {}

/// Typed per-frame font engine counters (AGENTS.md 1.3), the font analogue of
/// `paint_artifact::PaintReuseMetrics`. FontEngine and its translated caches
/// share one renderer thread (Chromium's FontCache, NGShapeCache and
/// HarfBuzzShaper are main-thread objects), so the counters accumulate on
/// that thread and `FontEngine::TakeMetrics` drains them once per frame.
/// Collection never changes a font decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontEngineMetrics {
    /// HarfBuzzShaper::ShapeRange runs: real shaping work, every entry point.
    pub shape_calls: u64,
    /// UTF-16 code units handed to those ShapeRange calls.
    pub shaped_code_units: u64,
    /// ShapeResultRuns those calls committed.
    pub shaped_runs: u64,
    /// NGShapeCache::GetOrCreate (ng_shape_cache.h:150-209) outcomes: a
    /// retained result, a shaped and offered result, and lookups that shape
    /// without the cache (text over kMaxTextLengthOfEntries or a full map).
    pub shape_cache_hits: u64,
    pub shape_cache_misses: u64,
    pub shape_cache_bypasses: u64,
    /// FontEngine primary-metrics cache (GetMetrics).
    pub metrics_cache_hits: u64,
    pub metrics_cache_misses: u64,
    /// FontResolver::Resolve calls, and those served by a retained Font.
    pub resolve_font_calls: u64,
    pub resolve_font_cache_hits: u64,
    /// Faces FontFallbackIterator handed to the shaper (one per fallback
    /// cycle), and missing-glyph reports sent to system fallback.
    pub fallback_candidates: u64,
    pub missing_glyph_reports: u64,
    /// System font requests issued to the embedding, responses applied, and
    /// responses rejected (stale, unknown, failed or invalid).
    pub system_queries: u64,
    pub system_responses: u64,
    pub system_response_errors: u64,
}

impl FontEngine {
    /// Drains this thread's FontEngineMetrics accumulated since the previous
    /// call. The Page calls it once per frame for its performance report; a
    /// recording also receives the values as `FontEngine.Metrics.*` instants.
    pub fn TakeMetrics(&mut self) -> FontEngineMetrics {
        let metrics = trace::Take();
        trace::EmitMetrics(&metrics);
        metrics
    }
}

/// FontCache's platform half: completion of recorded system-font misses
/// through the embedding's provider (R11).
mod system_completion;

/// Trace category `font_engine` (AGENTS.md 1.3): the `FontEngine.*` spans and
/// the per-frame counters behind `FontEngineMetrics`.
///
/// Every span is opened through `Span`, which is one `browser_tracing::enabled`
/// load while no recording is active: no clock read, allocation or string
/// formatting happens on the shaping hot path. Text payloads (family lists,
/// chosen faces, missing code points) are formatted only inside an enabled
/// check.
pub(crate) mod trace {
    use super::{FontEngine, FontEngineMetrics, FontError};
    use crate::system_fonts::{SystemFontAnswer, SystemFontQuery, SystemFontRequest, SystemFontResponse};
    use crate::fonts::font_description::FontDescription;
    use std::cell::Cell;

    pub(crate) const CATEGORY: &str = "font_engine";

    #[derive(Clone, Copy)]
    pub(crate) enum Counter {
        ShapeCalls,
        ShapedCodeUnits,
        ShapedRuns,
        ShapeCacheHits,
        ShapeCacheMisses,
        ShapeCacheBypasses,
        MetricsCacheHits,
        MetricsCacheMisses,
        ResolveFontCalls,
        ResolveFontCacheHits,
        FallbackCandidates,
        MissingGlyphReports,
        SystemQueries,
        SystemResponses,
        SystemResponseErrors,
    }
    const COUNTERS_LEN: usize = Counter::SystemResponseErrors as usize + 1;

    thread_local! {
        // Const-initialized, no destructor: an increment is a plain TLS add.
        static COUNTERS: [Cell<u64>; COUNTERS_LEN] = const {
            const ZERO: Cell<u64> = Cell::new(0);
            [ZERO; COUNTERS_LEN]
        };
    }

    #[inline(always)]
    pub(crate) fn Add(counter: Counter, amount: u64) {
        COUNTERS.with(|counters| {
            let cell = &counters[counter as usize];
            cell.set(cell.get().wrapping_add(amount));
        });
    }

    /// The running per-frame value, for span fields.
    #[inline]
    pub(crate) fn Get(counter: Counter) -> u64 {
        COUNTERS.with(|counters| counters[counter as usize].get())
    }

    pub(crate) fn Take() -> FontEngineMetrics {
        COUNTERS.with(|counters| {
            let take = |counter: Counter| counters[counter as usize].take();
            FontEngineMetrics {
                shape_calls: take(Counter::ShapeCalls),
                shaped_code_units: take(Counter::ShapedCodeUnits),
                shaped_runs: take(Counter::ShapedRuns),
                shape_cache_hits: take(Counter::ShapeCacheHits),
                shape_cache_misses: take(Counter::ShapeCacheMisses),
                shape_cache_bypasses: take(Counter::ShapeCacheBypasses),
                metrics_cache_hits: take(Counter::MetricsCacheHits),
                metrics_cache_misses: take(Counter::MetricsCacheMisses),
                resolve_font_calls: take(Counter::ResolveFontCalls),
                resolve_font_cache_hits: take(Counter::ResolveFontCacheHits),
                fallback_candidates: take(Counter::FallbackCandidates),
                missing_glyph_reports: take(Counter::MissingGlyphReports),
                system_queries: take(Counter::SystemQueries),
                system_responses: take(Counter::SystemResponses),
                system_response_errors: take(Counter::SystemResponseErrors),
            }
        })
    }

    /// One `enabled()` load when tracing is off; the span otherwise.
    #[inline(always)]
    pub(crate) fn Span(name: &'static str) -> Option<browser_tracing::Span> {
        if browser_tracing::enabled() {
            Some(browser_tracing::span(CATEGORY, name))
        } else {
            None
        }
    }

    /// An instant whose text is built only while a recording is active.
    #[inline]
    pub(crate) fn Text(
        name: &'static str,
        text: impl FnOnce() -> String,
        fields: &[(&'static str, f64)],
    ) {
        if browser_tracing::enabled() {
            browser_tracing::instant_with_text(CATEGORY, name, &text(), fields);
        }
    }

    /// The FontDescription::Family() chain, in cascade order.
    pub(crate) fn Families(description: &FontDescription) -> Vec<String> {
        FontEngine::Families(description)
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    pub(crate) fn FamilyList(description: &FontDescription) -> String {
        Families(description).join(", ")
    }

    /// `U+XXXX` for each scalar of a UTF-16 slice.
    pub(crate) fn CodePoints(text: &[u16]) -> String {
        char::decode_utf16(text.iter().copied())
            .map(|scalar| {
                format!(
                    "U+{:04X}",
                    scalar.map_or(0xFFFD, |scalar| scalar as u32)
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// A face's family and PostScript names plus its cache identity.
    pub(crate) fn FaceName(candidate: *const crate::fonts::simple_font_data::SimpleFontData) -> String {
        if candidate.is_null() {
            return "<none>".into();
        }
        let platform = unsafe { &*candidate }.PlatformData();
        let postscript = platform.GetPostScriptName();
        if postscript.is_empty() {
            // No typeface: FontFamilyName would read an empty cache key.
            return format!("<face id {}>", platform.UniqueID());
        }
        format!(
            "{} ({postscript}, id {})",
            platform.FontFamilyName(),
            platform.UniqueID()
        )
    }

    /// FontEngine.FallbackChain.Candidate: the face FontFallbackIterator
    /// (font_fallback_iterator.cc Next) hands the shaper for one pending
    /// slice. Stages: 0 font-family list, 1 fallback priority (emoji), 2 system
    /// fallback, 3 last resort, 4 first candidate for .notdef.
    #[inline(never)]
    pub(crate) fn FallbackCandidate(
        font: &crate::fonts::font::Font,
        candidate: *const crate::fonts::simple_font_data::SimpleFontData,
        text: &[u16],
        stage: f64,
        family_index: usize,
    ) {
        Text(
            "FontEngine.FallbackChain.Candidate",
            || {
                format!(
                    "requested=[{}] chosen={} text={}",
                    FamilyList(font.GetFontDescription()),
                    FaceName(candidate),
                    CodePoints(text),
                )
            },
            &[
                ("stage", stage),
                ("family_index", family_index as f64),
                ("text_length", text.len() as f64),
            ],
        );
    }

    /// FontEngine.FallbackChain.MissingGlyphs: the last face in the chain
    /// still left these clusters as .notdef, so system fallback is asked for
    /// them (Font::ReportMissing).
    #[inline(never)]
    pub(crate) fn MissingGlyphs(
        font: &crate::fonts::font::Font,
        last: *const crate::fonts::simple_font_data::SimpleFontData,
        text: &[u16],
        priority: f64,
    ) {
        Text(
            "FontEngine.FallbackChain.MissingGlyphs",
            || {
                format!(
                    "requested=[{}] locale={} last={} missing={}",
                    FamilyList(font.GetFontDescription()),
                    font.GetFontDescription().LocaleOrDefault().Ascii(),
                    FaceName(last),
                    CodePoints(text),
                )
            },
            &[("text_length", text.len() as f64), ("priority", priority)],
        );
    }

    /// FontError::NoUsableFont with its request context, also reported to a
    /// recording so a missing-face failure is visible next to its frame.
    #[cold]
    pub(crate) fn NoUsableFont(description: &FontDescription, script: Option<i32>) -> FontError {
        let families = Families(description);
        let locale = description.LocaleOrDefault().Ascii();
        Text(
            "FontEngine.NoUsableFont",
            || format!("families=[{}] locale={locale}", families.join(", ")),
            &[("script", script.map_or(-1., |script| script as f64))],
        );
        FontError::NoUsableFont {
            families,
            locale,
            script,
        }
    }

    fn QueryKind(query: &SystemFontQuery) -> f64 {
        match query {
            SystemFontQuery::MatchFamily { .. } => 0.,
            SystemFontQuery::MatchUniqueName { .. } => 1.,
            SystemFontQuery::MatchGeneric { .. } => 2.,
            SystemFontQuery::Fallback { .. } => 3.,
            SystemFontQuery::OpenFace { .. } => 4.,
        }
    }

    fn QueryText(query: &SystemFontQuery) -> String {
        match query {
            SystemFontQuery::MatchFamily {
                family,
                weight,
                italic,
                locale,
            } => format!("MatchFamily family={family} weight={weight} italic={italic} locale={locale}"),
            SystemFontQuery::MatchUniqueName { name } => format!("MatchUniqueName name={name}"),
            SystemFontQuery::MatchGeneric {
                generic,
                weight,
                italic,
                locale,
            } => format!("MatchGeneric generic={generic} weight={weight} italic={italic} locale={locale}"),
            SystemFontQuery::Fallback {
                text,
                weight,
                italic,
                locale,
                presentation,
                generic_family,
                base_face,
            } => format!(
                "Fallback text={} weight={weight} italic={italic} locale={locale} presentation={presentation:?} generic={generic_family:?} base_face={:?}",
                CodePoints(text),
                base_face.as_ref().map(|id| id.0.as_str()),
            ),
            SystemFontQuery::OpenFace { id } => format!("OpenFace id={}", id.0),
        }
    }

    /// FontEngine.SystemQuery, pending edge: a cache miss became a host
    /// request. Query kinds: 0 family, 1 unique name, 2 generic, 3 fallback,
    /// 4 open face.
    #[inline]
    pub(crate) fn SystemQueryPending(request: &SystemFontRequest, already_pending: usize) {
        if !browser_tracing::enabled() {
            return;
        }
        Text(
            "FontEngine.SystemQuery.Pending",
            || QueryText(&request.query),
            &[
                ("request_id", request.id as f64),
                ("query_kind", QueryKind(&request.query)),
                ("context_version", request.context_version.0 as f64),
                ("already_pending", already_pending as f64),
            ],
        );
    }

    /// FontEngine.SystemQuery.Collect: a synchronous Layout/Style lookup
    /// missed and left this query in the FontQueryCollector outbox; the Page
    /// turns it into a pending request after the pass. Sources: 0 family
    /// binding, 1 shaping fallback.
    #[inline]
    pub(crate) fn SystemQueryCollected(query: &SystemFontQuery, source: f64) {
        if !browser_tracing::enabled() {
            return;
        }
        Text(
            "FontEngine.SystemQuery.Collect",
            || QueryText(query),
            &[("query_kind", QueryKind(query)), ("source", source)],
        );
    }

    /// FontEngine.SystemQuery, response edge. Answer kinds: 0 faces, 1 face,
    /// 2 unavailable, 3 failed.
    #[inline]
    pub(crate) fn SystemResponseSpan(response: &SystemFontResponse) -> Option<browser_tracing::Span> {
        let mut span = Span("FontEngine.SystemQuery")?;
        span.set("request_id", response.request.id as f64);
        span.set("query_kind", QueryKind(&response.request.query));
        let (answer, candidates) = match &response.answer {
            SystemFontAnswer::Faces(faces) => (0., faces.len()),
            SystemFontAnswer::Face(_) => (1., 1),
            SystemFontAnswer::Unavailable => (2., 0),
            SystemFontAnswer::Failed(_) => (3., 0),
        };
        span.set("answer_kind", answer);
        span.set("candidates", candidates as f64);
        Some(span)
    }

    /// Rejected response. Error codes: 1 stale context, 2 not pending,
    /// 3 provider failure, 4 answer does not fit the query.
    #[cold]
    pub(crate) fn SystemResponseError(span: &mut Option<browser_tracing::Span>, code: f64) {
        Add(Counter::SystemResponseErrors, 1);
        if let Some(span) = span {
            span.set("error", code);
        }
    }

    /// `FontEngine.Metrics.*` instants carrying one frame's counters.
    pub(crate) fn EmitMetrics(metrics: &FontEngineMetrics) {
        if !browser_tracing::enabled() {
            return;
        }
        browser_tracing::instant(
            CATEGORY,
            "FontEngine.Metrics.Shape",
            &[
                ("shape_calls", metrics.shape_calls as f64),
                ("shaped_code_units", metrics.shaped_code_units as f64),
                ("shaped_runs", metrics.shaped_runs as f64),
                ("shape_cache_hits", metrics.shape_cache_hits as f64),
                ("shape_cache_misses", metrics.shape_cache_misses as f64),
                ("shape_cache_bypasses", metrics.shape_cache_bypasses as f64),
                ("fallback_candidates", metrics.fallback_candidates as f64),
                ("missing_glyph_reports", metrics.missing_glyph_reports as f64),
            ],
        );
        browser_tracing::instant(
            CATEGORY,
            "FontEngine.Metrics.Fonts",
            &[
                ("metrics_cache_hits", metrics.metrics_cache_hits as f64),
                ("metrics_cache_misses", metrics.metrics_cache_misses as f64),
                ("resolve_font_calls", metrics.resolve_font_calls as f64),
                ("resolve_font_cache_hits", metrics.resolve_font_cache_hits as f64),
                ("system_queries", metrics.system_queries as f64),
                ("system_responses", metrics.system_responses as f64),
                ("system_response_errors", metrics.system_response_errors as f64),
            ],
        );
    }
}
