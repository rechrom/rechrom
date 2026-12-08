// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! FontCache's platform half as `FontEngine` doors (R11).
//!
//! In Chromium FontCache reaches the platform synchronously
//! (third_party/blink/renderer/platform/fonts/font_cache.cc
//! FontCache::GetFontPlatformData, FontCache::FallbackFontForCharacter, and
//! the per-OS font_cache_{win,mac,linux}.cc lookups). Rechrom keeps the
//! engine free of OS calls: compute records pure misses in the bound
//! `FontQueryCollector` (or returns them in `FontPending`), and the embedding
//! completes them by lending its `SystemFontProvider` to these doors at the
//! call. The provider is the Page-level platform service; nothing here
//! retains it.
#![allow(non_snake_case)]
use super::*;
use crate::system_fonts::{FontCompletion, SystemFontProvider};

impl FontEngine {
    /// Complete the system-font misses recorded since the last completion
    /// (Style's CSSFontSelector and Layout's shaping push them into the bound
    /// collector), through `provider`.
    ///
    /// Discovery and exact-open are FontCache's two platform phases
    /// (FontCache::GetFontPlatformData -> CreateFontPlatformData): each query
    /// stops after an admitted open so a real shaping retry, not this door,
    /// decides whether the next contextual fallback candidate is needed.
    ///
    /// `changed` reports a canonical catalog or matching-revision change
    /// (FontCache::Invalidate's clients must reshape); `bindings_changed`
    /// reports that existing primary Font bindings must be rebuilt
    /// (StyleEngine::FontsNeedUpdate) rather than only reshaped.
    pub fn CompleteSystemQueries(
        &mut self,
        provider: &mut dyn SystemFontProvider,
    ) -> Result<FontCompletion, FontError> {
        let mut span = browser_tracing::span(trace::CATEGORY, "FontEngine.CompleteSystemQueries");
        let Some(collector) = self.queries.clone() else {
            span.set("queries", 0.0);
            return Ok(FontCompletion::default());
        };
        let previous_revision = collector.Revision();
        let previous_binding_revision = collector.BindingRevision();
        let queries = collector.Drain();
        span.set("queries", queries.len() as f64);
        // An ordinary update has no font-host work: no catalog is rebuilt or
        // compared on the hot lifecycle path.
        if queries.is_empty() {
            return Ok(FontCompletion::default());
        }
        let before = self.ResolvedFaces();
        let mut requests = 0usize;
        let mut opened_faces = 0usize;
        for query in queries {
            loop {
                let pending = self.PrepareSystemQuery(query.clone());
                if pending.system_queries.is_empty() {
                    break;
                }
                let opened = pending
                    .system_queries
                    .iter()
                    .any(|request| matches!(request.query, SystemFontQuery::OpenFace { .. }));
                let mut admitted = false;
                for request in pending.system_queries {
                    let answer = provider.Resolve(&request);
                    let face_opened = matches!(
                        &answer,
                        SystemFontAnswer::Face(face) if !face.bytes.is_empty()
                    );
                    admitted |= face_opened;
                    opened_faces += face_opened as usize;
                    requests += 1;
                    self.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                        request,
                        answer,
                    }))?;
                }
                if opened && admitted {
                    break;
                }
            }
        }
        // FontFaceId in shaped and paint output is the index in this
        // canonical catalog; comparing it once per completed batch tells the
        // caller whether shaped text must be redone.
        let after = self.ResolvedFaces();
        let catalog_changed = before != after;
        let revision_changed = collector.Revision() != previous_revision;
        let bindings_changed =
            catalog_changed || collector.BindingRevision() != previous_binding_revision;
        span.set("requests", requests as f64);
        span.set("opened_faces", opened_faces as f64);
        span.set("catalog_changed", catalog_changed as u8 as f64);
        span.set("revision_changed", revision_changed as u8 as f64);
        span.set("bindings_changed", bindings_changed as u8 as f64);
        Ok(FontCompletion {
            changed: catalog_changed || revision_changed,
            bindings_changed,
        })
    }

    /// CSSFontSelector::WillUseFontData (core/css/css_font_selector.cc) ->
    /// FontCache: record the system-font misses of a compute result in the
    /// bound collector, for the next `CompleteSystemQueries`. A pure record;
    /// no platform call.
    pub fn QueueSystemQueries(&mut self, pending: &FontPending) {
        let Some(collector) = &self.queries else {
            return;
        };
        for request in &pending.system_queries {
            collector.Push(request.query.clone());
        }
    }

    /// Complete one explicit `FontPending` a synchronous compute door
    /// returned (PlainTextPainter outside a Layout pass). Web font loads
    /// cannot complete synchronously: their FontFace owns the fetch
    /// (core/css/font_face.cc FontFace::Load), so a pending resource id is
    /// reported as no usable font.
    pub fn CompletePendingQueries(
        &mut self,
        pending: FontPending,
        provider: &mut dyn SystemFontProvider,
    ) -> Result<(), FontError> {
        if !pending.resource_ids.is_empty() {
            return Err(FontError::NoUsableFont {
                families: Vec::new(),
                locale: String::new(),
                script: None,
            });
        }
        for request in pending.system_queries {
            let answer = provider.Resolve(&request);
            self.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                request,
                answer,
            }))?;
        }
        Ok(())
    }

    /// FontCache::Invalidate (font_cache.cc): the platform font set changed.
    /// The engine and the provider advance to the next context version
    /// together, so answers to requests of the old context are rejected; the
    /// bound collector's matches are cleared with the cache.
    pub fn SystemFontEnvironmentChanged(
        &mut self,
        provider: &mut dyn SystemFontProvider,
    ) -> Result<LifecycleInvalidation, FontError> {
        let version = FontContextVersion(
            self.context_version
                .0
                .checked_add(1)
                .expect("font context version exhausted"),
        );
        provider.SetContextVersion(version);
        self.Apply(FontMutation::EnvironmentChanged(version))
    }
}
