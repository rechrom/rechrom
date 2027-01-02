// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use super::*;
use cssom::CSSStyleSheet;
use std::rc::Rc;
use style_contracts::style_document::StyleDocument;

/// Prepare the active list, then synchronize its rules after the document
/// has retained the previous owners and established typed CSSOM provenance.
// Kept: StyleSheetCollection embedder service, default impl in sheet_update.
pub trait IStyleSheetEngine {
    /// A typed-only host supplies parsed owners and never needs text parsing.
    fn Sources(&self) -> Option<&dyn IStyleSheetSourceEngine>;

    fn ParseMediaQuerySet(&self, condition: &str) -> SheetMediaQuerySet;

    /// Used for both ordinary recalc and EnsureComputedStyle.
    fn UserAgentStyleSheets(
        &self,
        document: &StyleDocument,
        mobile_controls: bool,
    ) -> &[Rc<CSSStyleSheet>];

    fn PrepareActiveStyleSheets<'a>(
        &self,
        request: StyleSheetRequest<'a>,
    ) -> Result<PreparedStyleSheets<'a>, StyleSheetError>;

    fn FinishActiveStyleSheets<'a>(
        &self,
        context: RuleSetSynchronizationContext<'a>,
    ) -> RuleSetUpdateResult<'a>;

    fn DidDetach(&self, _document: style_contracts::Node) {}
}

pub struct StyleSheetEngine {
    user_agent: Option<Rc<dyn IUserAgentStyleSheetEngine>>,
    sources: Option<Rc<dyn IStyleSheetSourceEngine>>,
    collection: Rc<dyn IActiveStyleSheetsEngine>,
    rule_sets: Rc<dyn IRuleSetSynchronizationEngine>,
}

impl StyleSheetEngine {
    /// A missing UA engine omits the browser prefix. A missing source engine
    /// requires current parsed backing. Source requests fail before commit.
    pub fn new(
        user_agent: Option<Rc<dyn IUserAgentStyleSheetEngine>>,
        sources: Option<Rc<dyn IStyleSheetSourceEngine>>,
        collection: Rc<dyn IActiveStyleSheetsEngine>,
        rule_sets: Rc<dyn IRuleSetSynchronizationEngine>,
    ) -> Self {
        Self {
            user_agent,
            sources,
            collection,
            rule_sets,
        }
    }
}

impl Default for StyleSheetEngine {
    fn default() -> Self {
        Self::new(
            Some(Rc::new(UserAgentStyleSheetEngine::default())),
            Some(Rc::new(StyleSheetSourceEngine)),
            Rc::new(ActiveStyleSheetsEngine),
            Rc::new(RuleSetSynchronizationEngine),
        )
    }
}

impl IStyleSheetEngine for StyleSheetEngine {
    fn Sources(&self) -> Option<&dyn IStyleSheetSourceEngine> {
        self.sources.as_deref()
    }

    fn ParseMediaQuerySet(&self, condition: &str) -> SheetMediaQuerySet {
        self.rule_sets.ParseMediaQuerySet(condition)
    }

    fn UserAgentStyleSheets(
        &self,
        document: &StyleDocument,
        mobile_controls: bool,
    ) -> &[Rc<CSSStyleSheet>] {
        match &self.user_agent {
            Some(engine) => engine.ForDocument(document, mobile_controls),
            None => &[],
        }
    }

    fn PrepareActiveStyleSheets<'a>(
        &self,
        request: StyleSheetRequest<'a>,
    ) -> Result<PreparedStyleSheets<'a>, StyleSheetError> {
        if let Some(cached) = request.Cached() {
            return Ok(cached);
        }
        request.Collect(self.collection.as_ref())
    }

    fn FinishActiveStyleSheets<'a>(
        &self,
        context: RuleSetSynchronizationContext<'a>,
    ) -> RuleSetUpdateResult<'a> {
        self.rule_sets.SynchronizeRuleSets(context)
    }

    fn DidDetach(&self, document: style_contracts::Node) {
        self.rule_sets.DidDetach(document);
        self.collection.DidDetach(document);
        if let Some(engine) = &self.sources {
            engine.DidDetach(document);
        }
        if let Some(engine) = &self.user_agent {
            engine.DidDetach(document);
        }
    }
}
