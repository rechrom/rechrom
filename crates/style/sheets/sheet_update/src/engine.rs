// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use super::*;
use std::rc::Rc;

/// Prepare the active list, then synchronize its rules after the document
/// has retained the previous owners and established typed CSSOM provenance.
// Kept: StyleSheetCollection embedder service, default impl in sheet_update.
pub trait IStyleSheetEngine {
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

    fn DidDetach(&self, document: style_contracts::Node) {
        self.rule_sets.DidDetach(document);
        self.collection.DidDetach(document);
    }
}
