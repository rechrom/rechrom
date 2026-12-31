// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::InvalidateForRuleSetChanges (style_engine.cc:2823-2865)
//! and ApplyRuleSetInvalidationForTreeScope (2502-2578).
#![allow(non_snake_case)]

mod diff;
mod engine;
mod rule_set_invalidation;

pub use engine::{
    IRuleSetInvalidationEngine, InvalidationRuleSets, RuleSetChanges, RuleSetInvalidationContext,
    RuleSetInvalidationEngine,
};
