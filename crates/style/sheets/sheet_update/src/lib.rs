// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::UpdateActiveStyleSheets (style_engine.cc:673-734)
//! and StyleSheetCollection::FinishUpdateActiveStyleSheets
//! (style_sheet_collection.cc:49-68). The document keeps the old RuleSets
//! live across both phases for ApplyRuleSetChanges.
#![allow(non_snake_case)]

mod engine;

pub use active_sheets::{
    ActiveStyleSheetCandidate, ActiveStyleSheetsContext, ActiveStyleSheetsEngine,
    IActiveStyleSheetsEngine, PreparedStyleSheets, ScopeList, SheetList, StyleSheetError,
    StyleSheetRequest, UserAgentStyleSheetInput,
};
pub use rule_sync::{
    IRuleSetSynchronizationEngine, RuleSetCache, RuleSetSynchronizationContext,
    RuleSetSynchronizationEngine, RuleSetUpdateResult,
};

pub use engine::{IStyleSheetEngine, StyleSheetEngine};
