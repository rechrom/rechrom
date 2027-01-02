// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Instances selected by the embedder. Only the algorithms are shared across
//! frames. Pending changes and retained style data belong to each Document.
use super::*;

/// Use named fields to supply every instance without constructing defaults.
/// Matching is shared by resolution, invalidation and rule-only queries.
#[derive(Clone)]
pub struct StyleComponents {
    pub style_sheets: Rc<dyn IStyleSheetEngine>,
    pub invalidation: Rc<dyn IStyleInvalidationEngine>,
    pub recalc: Rc<dyn IStyleRecalcEngine>,
    pub resolver: Rc<dyn IStyleResolverEngine>,
    pub container_query: Rc<dyn IContainerQueryEngine>,
    pub matching: Rc<dyn IStyleRuleMatchingEngine>,
}

impl StyleComponents {
    pub fn new(
        style_sheets: Rc<dyn IStyleSheetEngine>,
        invalidation: Rc<dyn IStyleInvalidationEngine>,
        recalc: Rc<dyn IStyleRecalcEngine>,
        resolver: Rc<dyn IStyleResolverEngine>,
        container_query: Rc<dyn IContainerQueryEngine>,
        matching: Rc<dyn IStyleRuleMatchingEngine>,
    ) -> Self {
        Self {
            style_sheets,
            invalidation,
            recalc,
            resolver,
            container_query,
            matching,
        }
    }
}

impl Default for StyleComponents {
    fn default() -> Self {
        Self::new(
            Rc::new(StyleSheetEngine::default()),
            Rc::new(StyleInvalidationEngine::default()),
            Rc::new(StyleRecalcEngine),
            Rc::new(StyleResolverEngine::default()),
            Rc::new(ContainerQueryEngine::default()),
            Rc::new(StyleRuleMatchingEngine::default()),
        )
    }
}
