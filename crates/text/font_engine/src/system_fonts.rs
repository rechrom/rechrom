//! Host-only font discovery protocol. FontEngine never invokes this service:
//! its compute methods return requests, and the embedding completes them.
use crate::resolver::FontFace;
use crate::web_fonts::WebFontSearch;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontContextVersion(pub u64);

/// Opaque provider identity, valid only within its context version.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SystemFontFaceId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontPresentation {
    Text,
    Emoji,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SystemFontQuery {
    MatchFamily {
        family: String,
        weight: f64,
        italic: bool,
        locale: String,
    },
    MatchUniqueName {
        name: String,
    },
    MatchGeneric {
        generic: String,
        weight: f64,
        italic: bool,
        locale: String,
    },
    Fallback {
        text: Vec<u16>,
        weight: f64,
        italic: bool,
        locale: String,
        presentation: FontPresentation,
        /// CSS generic for last resort. Two descriptions can share a
        /// primary face while requiring different fallback families.
        generic_family: crate::description::GenericFamilyType,
        base_face: Option<SystemFontFaceId>,
    },
    OpenFace {
        id: SystemFontFaceId,
    },
}

// FontPlatformDataCache::GetOrCreateFontPlatformData
// (platform/fonts/font_platform_data_cache.cc:49-72). The embedder's
// discovery key precedes sizing and includes the locale and fallback
// context. Preserve exact query equality, including signed zero, and the
// original response order used to publish the face catalog.
impl SystemFontQuery {
    fn CacheHash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        let weight_bits = |w: f64| if w == 0.0 { 0 } else { w.to_bits() };
        std::mem::discriminant(self).hash(&mut hash);
        match self {
            Self::MatchFamily { family, weight, italic, locale }
            | Self::MatchGeneric { generic: family, weight, italic, locale } => {
                (family, weight_bits(*weight), italic, locale).hash(&mut hash);
            }
            Self::MatchUniqueName { name } => name.hash(&mut hash),
            Self::OpenFace { id } => id.hash(&mut hash),
            Self::Fallback {
                text, weight, italic, locale, presentation, generic_family, base_face,
            } => {
                (text, weight_bits(*weight), italic, locale, *presentation as u8,
                    *generic_family as u8, base_face).hash(&mut hash);
            }
        }
        hash.finish()
    }
}

pub(crate) struct SystemFontQueryCache<T> {
    entries: Vec<(SystemFontQuery, T)>,
    buckets: HashMap<u64, Vec<usize>>,
}

impl<T> Default for SystemFontQueryCache<T> {
    fn default() -> Self {
        Self { entries: Vec::new(), buckets: HashMap::new() }
    }
}

impl<T> SystemFontQueryCache<T> {
    fn Index(&self, query: &SystemFontQuery) -> Option<usize> {
        self.buckets.get(&query.CacheHash())?.iter().copied()
            .find(|&index| &self.entries[index].0 == query)
    }
    pub(crate) fn Get(&self, query: &SystemFontQuery) -> Option<&T> {
        Some(&self.entries[self.Index(query)?].1)
    }
    pub(crate) fn Append(&mut self, query: SystemFontQuery, value: T) {
        self.buckets.entry(query.CacheHash()).or_default().push(self.entries.len());
        self.entries.push((query, value));
    }
    pub(crate) fn iter(&self) -> impl Iterator<Item = &(SystemFontQuery, T)> {
        self.entries.iter()
    }
}

/// Metadata only: `face.bytes` must be empty until OpenFace is completed.
#[derive(Clone, Debug, PartialEq)]
pub struct SystemFontFace {
    pub id: SystemFontFaceId,
    pub face: FontFace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemFontRequest {
    pub id: u64,
    pub context_version: FontContextVersion,
    pub query: SystemFontQuery,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SystemFontAnswer {
    Faces(Vec<SystemFontFace>),
    Face(FontFace),
    Unavailable,
    /// A transient host/I/O failure. Unlike an unavailable match, this must
    /// not poison the context's negative cache.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemFontResponse {
    pub request: SystemFontRequest,
    pub answer: SystemFontAnswer,
}

/// Inject into the embedding, outside the pure compute engine. Implementations
/// may perform platform/file I/O here; callers feed responses via ApplyMutation.
// Kept: embedder service (platform font discovery: FontCache and
// FontUniqueNameLookup in Chromium), implemented by the browser.
pub trait SystemFontProvider {
    fn Resolve(&mut self, request: &SystemFontRequest) -> SystemFontAnswer;
    /// The embedding advances the provider and engine together. Stateless
    /// providers may keep the default implementation.
    fn SetContextVersion(&mut self, _version: FontContextVersion) {}
}

/// What `FontEngine::CompleteSystemQueries` changed. `changed`: the
/// canonical face catalog or the collector's matching revision moved, so
/// shaped text must be redone; `bindings_changed`: existing primary Font
/// bindings must be rebuilt (StyleEngine::FontsNeedUpdate,
/// core/css/style_engine.cc), not only reshaped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FontCompletion {
    pub changed: bool,
    pub bindings_changed: bool,
}

/// Per-layout-pass outbox. This is a pure cache-miss channel, never an OS
/// callback. The host drains it before publishing a provisional layout.
#[derive(Clone, Default)]
pub struct FontQueryCollector(std::sync::Arc<std::sync::Mutex<FontQueryState>>);
#[derive(Default)]
struct FontQueryState {
    revision: u64,
    /// Changes only when an existing ComputedStyle font binding must be
    /// rebuilt. Contextual fallback ranks are read live by ResolvedFontSource
    /// and therefore invalidate shaping, not every element's primary font.
    binding_revision: u64,
    web_fonts: crate::web_fonts::WebFontRegistry,
    queries: SystemFontQueryCache<()>,
    matches: SystemFontQueryCache<Vec<SystemFontFaceId>>,
    unavailable_faces: Vec<SystemFontFaceId>,
    fallback_failures: Vec<(SystemFontQuery, usize)>,
    // FontDataCache (font_data_cache.h:41-53,75-78): hash by retained
    // platform identity and compare the full face within that bucket.
    faces: HashMap<(font_contracts::resources::FontStorageId, u32), Vec<RegisteredFace>>,
}

struct RegisteredFace {
    bytes: crate::SharedFontBytes,
    variations: Vec<crate::FontVariation>,
    id: SystemFontFaceId,
}

impl FontQueryState {
    fn FaceId(&self, face: &FontFace) -> Option<&SystemFontFaceId> {
        self.faces
            .get(&(face.bytes.storage_identity(), face.face_index))?
            .iter()
            .find(|entry| {
                entry.variations == face.variations
                    && crate::SharedFontBytes::ptr_eq(&entry.bytes, &face.bytes)
            })
            .map(|entry| &entry.id)
    }
}

/// One ordered platform answer for the whole family or shaping cluster.
/// Drop this read guard before calling a matcher, a backend or the outbox.
pub(crate) struct FontMatches<'a> {
    state: std::sync::MutexGuard<'a, FontQueryState>,
    index: Option<usize>,
}

impl FontMatches<'_> {
    pub(crate) fn FaceId(&self, face: &FontFace) -> Option<&SystemFontFaceId> {
        self.state.FaceId(face)
    }
    pub(crate) fn Rank(&self, id: &SystemFontFaceId) -> Option<usize> {
        self.state.matches.entries[self.index?].1.iter().position(|candidate| candidate == id)
    }
}

impl FontQueryCollector {
    pub fn RegisterWebFonts(&self, faces: Vec<crate::WebFontFace>) {
        let mut state = self.0.lock().expect("font query outbox poisoned");
        if state.web_fonts.SetFaces(faces) {
            state.revision = state.revision.wrapping_add(1);
            state.binding_revision = state.binding_revision.wrapping_add(1);
        }
    }
    pub fn RequestWebFonts(
        &self,
        description: &crate::FontDescription,
        text: &[u16],
        fallback: bool,
    ) {
        let characters = char::decode_utf16(text.iter().copied())
            .map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER) as u32);
        let search = if fallback {
            WebFontSearch::Through(None)
        } else {
            WebFontSearch::Primary
        };
        self.RequestWebFontRanges(description, characters, search);
    }

    pub(crate) fn RequestWebFontRanges(
        &self,
        description: &crate::FontDescription,
        characters: impl Iterator<Item = u32> + Clone,
        search: WebFontSearch<'_>,
    ) {
        let mut state = self.0.lock().expect("font query outbox poisoned");
        let FontQueryState {
            web_fonts,
            matches,
            unavailable_faces,
            ..
        } = &mut *state;
        if web_fonts.IsEmpty() {
            return;
        }
        // FontFallbackList::GetFontData (platform/fonts/font_fallback_list.cc:
        // 148-178) asks FontCache before advancing to the next CSS family.
        // Only a completed miss can skip the family. An outstanding query
        // might still yield a system face for this weight, style and locale.
        let locale = std::cell::OnceCell::new();
        web_fonts.WillUse(description, characters, search, |name, weight, italic| {
            matches.iter().any(|(query, ids)| {
                let SystemFontQuery::MatchFamily {
                    family,
                    weight: requested,
                    italic: slant,
                    locale: language,
                } = query
                else {
                    return false;
                };
                *requested == weight
                    && *slant == italic
                    && font_contracts::matching::EqualFamilyName(&icu_text::UnicodeProvider, family, name)
                    && language == locale.get_or_init(|| description.LocaleOrDefault().Ascii())
                    && ids.iter().all(|id| unavailable_faces.contains(id))
            })
        });
    }
    /// Pure resource effects, drained by the document resource owner after
    /// Layout. No fetch or document callback occurs inside font computation.
    pub fn DrainWebFontRequests(&self) -> Vec<u64> {
        std::mem::take(
            &mut self
                .0
                .lock()
                .expect("font query outbox poisoned")
                .web_fonts
                .requests,
        )
    }
    pub fn Push(&self, query: SystemFontQuery) {
        let mut queries = self.0.lock().expect("font query outbox poisoned");
        if queries.queries.Get(&query).is_none() {
            crate::engine::trace::SystemQueryCollected(&query, 0.);
            queries.queries.Append(query, ());
        }
    }
    pub fn Drain(&self) -> Vec<SystemFontQuery> {
        let pending = std::mem::take(&mut self.0.lock().expect("font query outbox poisoned").queries);
        pending.entries.into_iter().map(|(query, ())| query).collect()
    }
    pub fn Clear(&self) {
        let mut state = self.0.lock().expect("font query outbox poisoned");
        let revision = state.revision.wrapping_add(1);
        let binding_revision = state.binding_revision.wrapping_add(1);
        *state = FontQueryState {
            revision,
            binding_revision,
            ..Default::default()
        };
    }
    /// Changes only when matching/identity semantics change, never when the
    /// pure request outbox is pushed or drained.
    pub fn Revision(&self) -> u64 {
        self.0.lock().expect("font query outbox poisoned").revision
    }
    pub fn BindingRevision(&self) -> u64 {
        self.0
            .lock()
            .expect("font query outbox poisoned")
            .binding_revision
    }
    pub fn RegisterFace(&self, face: &FontFace, id: SystemFontFaceId) {
        let mut state = self.0.lock().expect("font query outbox poisoned");
        if state.FaceId(face).is_none() {
            state.faces.entry((face.bytes.storage_identity(), face.face_index))
                .or_default()
                .push(RegisteredFace {
                    bytes: face.bytes.clone(),
                    variations: face.variations.clone(),
                    id,
                });
            state.revision = state.revision.wrapping_add(1);
            state.binding_revision = state.binding_revision.wrapping_add(1);
        }
    }
    pub(crate) fn RegisterMatches(&self, query: &SystemFontQuery, faces: &[SystemFontFace]) {
        if !matches!(
            query,
            SystemFontQuery::MatchFamily { .. }
                | SystemFontQuery::MatchGeneric { .. }
                | SystemFontQuery::Fallback { .. }
        ) || (faces.is_empty() && matches!(query, SystemFontQuery::MatchGeneric { .. }))
        {
            return;
        }
        let mut state = self.0.lock().expect("font query outbox poisoned");
        if state.matches.Get(query).is_none() {
            let changes_binding = matches!(
                query,
                SystemFontQuery::MatchFamily { .. } | SystemFontQuery::MatchGeneric { .. }
            );
            state.matches.Append(
                query.clone(),
                faces.iter().map(|face| face.id.clone()).collect(),
            );
            // A named-family miss may expose a later @font-face to the
            // next binding pass even when no platform face was added.
            if !faces.is_empty() || (changes_binding && !state.web_fonts.IsEmpty()) {
                state.revision = state.revision.wrapping_add(1);
                if changes_binding {
                    state.binding_revision = state.binding_revision.wrapping_add(1);
                }
            }
        }
    }
    pub(crate) fn RegisterUnavailableFace(&self, id: &SystemFontFaceId) {
        let mut state = self.0.lock().expect("font query outbox poisoned");
        if !state.unavailable_faces.contains(id) {
            state.unavailable_faces.push(id.clone());
            state.revision = state.revision.wrapping_add(1);
            // The face can belong to a primary family query. Keep this rare
            // path conservative; fallback matches that reuse an already-open
            // face avoid this branch entirely.
            state.binding_revision = state.binding_revision.wrapping_add(1);
        }
    }
    /// Only the opened prefix of the provider's ordered answer is eligible.
    /// A face admitted by another query must not jump ahead of an unopened
    /// candidate. Entry requests the first face; a shaping miss requests more.
    pub(crate) fn FallbackReadyLimit(&self, query: &SystemFontQuery, missing: bool) -> usize {
        let mut state = self.0.lock().expect("font query outbox poisoned");
        let mut ready = false;
        let (limit, needs_request) = match state.matches.Get(query) {
            Some(matches) => {
                let limit = matches
                    .iter()
                    .position(|id| {
                        if state.faces.values().flatten().any(|entry| &entry.id == id) {
                            ready = true;
                            false
                        } else {
                            !state.unavailable_faces.contains(id)
                        }
                    })
                    .unwrap_or(matches.len());
                (limit, limit < matches.len() && (missing || !ready))
            }
            None => (0, true),
        };
        if missing && limit != 0 {
            if let Some((_, previous)) = state
                .fallback_failures
                .iter_mut()
                .find(|(key, _)| key == query)
            {
                *previous = (*previous).max(limit);
            } else {
                state.fallback_failures.push((query.clone(), limit));
            }
        }
        if needs_request && state.queries.Get(query).is_none() {
            crate::engine::trace::SystemQueryCollected(query, 1.);
            state.queries.Append(query.clone(), ());
        }
        limit
    }
    pub(crate) fn FallbackFailedPrefix(&self, query: &SystemFontQuery) -> usize {
        self.0
            .lock()
            .expect("font query outbox poisoned")
            .fallback_failures
            .iter()
            .find(|(key, _)| key == query)
            .map_or(0, |(_, count)| *count)
    }
    /// Preserve the platform's exact family/style/locale answer after its
    /// immutable faces enter a shared catalog. Unrelated admitted aliases must
    /// not replace the face selected for this request.
    pub(crate) fn Matches(&self, query: Option<&SystemFontQuery>) -> FontMatches<'_> {
        let state = self.0.lock().expect("font query outbox poisoned");
        let index = query.and_then(|query| state.matches.Index(query));
        FontMatches { state, index }
    }
    pub fn FaceId(&self, face: &FontFace) -> Option<SystemFontFaceId> {
        self.0.lock().expect("font query outbox poisoned").FaceId(face).cloned()
    }
    pub fn ptr_eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}
impl PartialEq for FontQueryCollector {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}
impl Eq for FontQueryCollector {}
impl std::fmt::Debug for FontQueryCollector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontQueryCollector").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_identity_distinguishes_bytes_collection_face_and_variations() {
        let collector = FontQueryCollector::default();
        let regular = FontFace {
            bytes: vec![1, 2, 3].into(),
            variations: vec![crate::FontVariation {
                tag: u32::from_be_bytes(*b"wght"),
                value: 400.,
            }],
            ..Default::default()
        };
        let mut bold = regular.clone();
        bold.variations[0].value = 700.;
        let mut collection = regular.clone();
        collection.face_index = 1;
        for (face, id) in [
            (&regular, "regular"),
            (&bold, "bold"),
            (&collection, "ttc-1"),
        ] {
            collector.RegisterFace(face, SystemFontFaceId(id.into()));
            assert_eq!(collector.FaceId(face), Some(SystemFontFaceId(id.into())));
        }
        assert_eq!(
            collector.FaceId(&regular),
            Some(SystemFontFaceId("regular".into()))
        );
        let mut alias = bold.clone();
        alias.family = "system-ui".into();
        assert_eq!(
            collector.FaceId(&alias),
            Some(SystemFontFaceId("bold".into()))
        );
        let mut copied = regular.clone();
        copied.bytes = regular.bytes.to_vec().into();
        assert_eq!(
            collector.FaceId(&copied),
            None,
            "equal bytes are not the same provider-owned instance"
        );
    }

    #[test]
    fn matching_revision_changes_without_new_font_bytes_but_not_for_repeated_queries() {
        let collector = FontQueryCollector::default();
        let face = FontFace {
            bytes: vec![1, 2, 3].into(),
            ..Default::default()
        };
        let id = SystemFontFaceId("shared-face".into());
        collector.RegisterFace(&face, id.clone());
        let before = collector.Revision();
        let query = SystemFontQuery::MatchGeneric {
            generic: "sans-serif".into(),
            weight: 400.,
            italic: false,
            locale: "ja".into(),
        };
        let descriptors = [SystemFontFace {
            id: id.clone(),
            face: FontFace::default(),
        }];
        collector.RegisterMatches(&query, &descriptors);
        assert!(
            collector.Revision() > before,
            "a new query association invalidates selection even for existing bytes"
        );
        let matched = collector.Revision();
        collector.RegisterMatches(&query, &descriptors);
        collector.RegisterFace(&face, id);
        collector.Push(query);
        collector.Drain();
        collector.RegisterMatches(
            &SystemFontQuery::MatchFamily {
                family: "not-installed".into(),
                weight: 400.,
                italic: false,
                locale: "ja".into(),
            },
            &[],
        );
        assert_eq!(
            collector.Revision(),
            matched,
            "stable cache queries do not keep relayout spinning"
        );
        collector.Clear();
        assert!(collector.Revision() > matched);
    }

    #[test]
    fn contextual_answers_change_revision_once_and_negative_queries_settle() {
        let collector = FontQueryCollector::default();
        let face = FontFace {
            bytes: vec![1, 2, 3].into(),
            ..Default::default()
        };
        let id = SystemFontFaceId("shared".into());
        collector.RegisterFace(&face, id.clone());
        let query = SystemFontQuery::Fallback {
            text: vec![0x6f22],
            weight: 400.,
            italic: false,
            locale: "ja".into(),
            presentation: FontPresentation::Text,
            generic_family: crate::description::GenericFamilyType::kNoFamily,
            base_face: None,
        };
        assert_eq!(collector.FallbackReadyLimit(&query, false), 0);
        assert_eq!(collector.Drain(), vec![query.clone()]);
        let before = collector.Revision();
        let descriptors = [SystemFontFace {
            id,
            face: FontFace::default(),
        }];
        collector.RegisterMatches(&query, &descriptors);
        assert_eq!(collector.Revision(), before.wrapping_add(1));
        assert_eq!(collector.FallbackReadyLimit(&query, false), 1);
        assert!(collector.Drain().is_empty());
        collector.RegisterMatches(&query, &descriptors);
        assert_eq!(collector.Revision(), before.wrapping_add(1));
        let mut serif = query.clone();
        if let SystemFontQuery::Fallback { generic_family, .. } = &mut serif {
            *generic_family = crate::description::GenericFamilyType::kSerifFamily;
        }
        let face_id = collector.FaceId(&face).unwrap();
        assert_eq!(collector.Matches(Some(&serif)).Rank(&face_id), None);
        assert_eq!(collector.FallbackReadyLimit(&serif, false), 0);
        assert_eq!(collector.Drain(), vec![serif]);
        let mut negative = query.clone();
        if let SystemFontQuery::Fallback { locale, .. } = &mut negative {
            *locale = "zh".into();
        }
        assert_eq!(collector.FallbackReadyLimit(&negative, false), 0);
        assert_eq!(collector.Drain(), vec![negative.clone()]);
        collector.RegisterMatches(&negative, &[]);
        let settled = collector.Revision();
        assert_eq!(collector.FallbackReadyLimit(&negative, false), 0);
        assert_eq!(collector.FallbackReadyLimit(&negative, true), 0);
        assert!(collector.Drain().is_empty());
        assert_eq!(collector.Revision(), settled);
        assert_eq!(collector.Matches(Some(&negative)).Rank(&face_id), None);
        assert_eq!(collector.Matches(Some(&query)).Rank(&face_id), Some(0));
    }

    #[test]
    fn environment_change_clears_shared_queries_and_platform_identities() {
        let collector = FontQueryCollector::default();
        let face = FontFace {
            bytes: vec![1, 2, 3].into(),
            ..Default::default()
        };
        collector.RegisterFace(&face, SystemFontFaceId("old-context".into()));
        collector.Push(SystemFontQuery::MatchUniqueName {
            name: "old-query".into(),
        });
        let mut engine = crate::FontEngine::new(FontContextVersion(7), Default::default());
        engine.SetQueryCollector(Some(collector.clone()));
        engine
            .Apply(crate::mutation::FontMutation::EnvironmentChanged(FontContextVersion(
                8,
            )))
            .unwrap();
        assert!(collector.Drain().is_empty());
        assert_eq!(collector.FaceId(&face), None);
        collector.RegisterFace(&face, SystemFontFaceId("new-context".into()));
        assert_eq!(
            collector.FaceId(&face),
            Some(SystemFontFaceId("new-context".into()))
        );
    }
}
