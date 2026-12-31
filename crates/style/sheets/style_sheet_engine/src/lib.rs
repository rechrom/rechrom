// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::UpdateActiveStyleSheets (style_engine.cc:673-734)
//! and StyleSheetCollection::FinishUpdateActiveStyleSheets
//! (style_sheet_collection.cc:49-68). The document keeps the old RuleSets
//! live across both phases for ApplyRuleSetChanges.
#![allow(non_snake_case)]

use std::rc::Rc;

pub use style_active_sheets::{
    ActiveStyleSheetCandidate, ActiveStyleSheetsContext, ActiveStyleSheetsEngine,
    IActiveStyleSheetsEngine, PreparedStyleSheets, ScopeList, SheetList, StyleSheetError,
    StyleSheetRequest, UserAgentStyleSheetInput,
};
pub use style_rule_set_sync::{
    IRuleSetSynchronizationEngine, RuleSetCache, RuleSetSynchronizationContext,
    RuleSetSynchronizationEngine, RuleSetUpdateResult,
};

/// Prepare the active list, then synchronize its rules after the document
/// has retained the previous owners and established typed CSSOM provenance.
// Kept: StyleSheetCollection embedder service, default impl in style_sheet_engine.
pub trait IStyleSheetEngine {
    fn PrepareActiveStyleSheets<'a>(
        &self,
        request: StyleSheetRequest<'a>,
    ) -> Result<PreparedStyleSheets<'a>, StyleSheetError>;

    fn FinishActiveStyleSheets<'a>(
        &self,
        context: RuleSetSynchronizationContext<'a>,
    ) -> RuleSetUpdateResult<'a>;

    fn DidDetach(&self, _document: dom::Node) {}
}

pub struct StyleSheetEngine {
    collection: Rc<dyn IActiveStyleSheetsEngine>,
    rule_sets: Rc<dyn IRuleSetSynchronizationEngine>,
}

impl StyleSheetEngine {
    pub fn new(
        collection: Rc<dyn IActiveStyleSheetsEngine>,
        rule_sets: Rc<dyn IRuleSetSynchronizationEngine>,
    ) -> Self {
        Self {
            collection,
            rule_sets,
        }
    }
}

impl Default for StyleSheetEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(ActiveStyleSheetsEngine),
            Rc::new(RuleSetSynchronizationEngine),
        )
    }
}

impl IStyleSheetEngine for StyleSheetEngine {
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

    fn DidDetach(&self, document: dom::Node) {
        self.rule_sets.DidDetach(document);
        self.collection.DidDetach(document);
    }
}
