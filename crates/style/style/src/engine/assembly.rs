// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Instances selected by the embedder. Only the algorithms are shared across
//! frames. Pending changes and retained style data belong to each Document.
use super::*;
use font_engine::embedder::StyleFontComponents;

/// Use named fields to supply every instance without constructing defaults.
/// Matching is shared by resolution, invalidation and rule-only queries.
#[derive(Clone)]
pub struct StyleComponents {
    pub fonts: StyleFontComponents,
    pub style_sheets: Rc<dyn IStyleSheetEngine>,
    pub invalidation: Rc<dyn IStyleInvalidationEngine>,
    pub recalc: Rc<dyn IStyleRecalcEngine>,
    pub resolver: Rc<dyn IStyleResolverEngine>,
    pub container_query: Rc<dyn IContainerQueryEngine>,
    pub matching: Rc<dyn IStyleRuleMatchingEngine>,
}

impl Default for StyleComponents {
    fn default() -> Self {
        Self {
            fonts: StyleFontComponents::default(),
            style_sheets: Rc::new(StyleSheetEngine::default()),
            invalidation: Rc::new(StyleInvalidationEngine::default()),
            recalc: Rc::new(StyleRecalcEngine),
            resolver: Rc::new(StyleResolverEngine::default()),
            container_query: Rc::new(ContainerQueryEngine::default()),
            matching: Rc::new(StyleRuleMatchingEngine::default()),
        }
    }
}
