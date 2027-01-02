// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Persistent state for one document's resolver. The document chooses when
//! to invalidate or dispose. Only a request handled by StyleResolverEngine
//! needs the default resolver's caches.
use super::{
    StyleDocument, DocumentCSSOMSource, MatchedPropertiesCache, OnceCell, Rc, RefCell,
    SharedMatchedPropertiesCache, StyleResolverDeclarationCache, StyleResolverInputs,
};

struct ResolverCaches {
    matched: SharedMatchedPropertiesCache,
    declarations: Rc<StyleResolverDeclarationCache>,
}

/// cpp: style_resolver.h:415 and style_resolver.cc:645-653. One resolver
/// per document, even when several documents share the same engine.
pub struct DocumentResolverState {
    source: Rc<DocumentCSSOMSource>,
    caches: OnceCell<ResolverCaches>,
}

impl DocumentResolverState {
    pub fn new(source: Rc<DocumentCSSOMSource>) -> Self {
        Self {
            source,
            caches: OnceCell::new(),
        }
    }

    // No cache borrow crosses a selector, font or embedder callback.
    pub(super) fn Bind(&self, document: &StyleDocument, inputs: &mut StyleResolverInputs<'_>) {
        let caches = self.caches.get_or_init(|| {
            let allocator = &document.Query(document.Root()).DocumentInfo().caches.properties;
            ResolverCaches {
                matched: Rc::new(RefCell::new(MatchedPropertiesCache::new_in(
                    allocator.clone(),
                ))),
                declarations: Rc::new(StyleResolverDeclarationCache::new_in(
                    self.source.clone(),
                    allocator.child("PresentationAttributes"),
                )),
            }
        });
        inputs.matched_properties_cache = Some(caches.matched.clone());
        inputs.declarations = Some(caches.declarations.clone());
    }

    // cpp: style_resolver.cc:2753-2765. Notifications before first use
    // must leave the document without a matched-properties cache.
    pub fn InvalidateMatchedPropertiesCache(&self) {
        if let Some(caches) = self.caches.get() {
            caches.matched.borrow_mut().Clear();
        }
    }

    pub fn InvalidateMatchedPropertiesCacheForViewportUnits(&self) {
        if let Some(caches) = self.caches.get() {
            caches.matched.borrow_mut().ClearViewportDependent();
        }
    }

    // cpp: matched_properties_cache.cc:392-431.
    pub fn CleanAtWeakProcessingPoint(&self, owners_released: bool) {
        if let Some(caches) = self.caches.get() {
            caches
                .matched
                .borrow_mut()
                .CleanAtWeakProcessingPoint(owners_released);
        }
    }

    // cpp: style_engine.cc:1042-1055. Drop both owners even when the
    // detached document remains reachable through a Window or CSSOM.
    pub fn Dispose(&mut self) {
        self.caches.take();
    }
}
