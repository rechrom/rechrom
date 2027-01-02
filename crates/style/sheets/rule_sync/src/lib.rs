// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::RuleSetForSheet (style_engine.cc:1025-1031) and
//! StyleSheetContents::EnsureRuleSet / ClearRuleSet (style_sheet_contents.cc:878-944).
//! The document retains this cache across updates and lends it to the
//! selected synchronizer. Only the document commits the media baseline.
#![allow(non_snake_case)]

mod engine;
pub use style_sheets::parsed_style_sheet::QuerySet as SheetMediaQuerySet;

pub use engine::{
    IRuleSetSynchronizationEngine, RuleSetCache, RuleSetSynchronizationContext,
    RuleSetSynchronizationEngine, RuleSetUpdateResult,
};
