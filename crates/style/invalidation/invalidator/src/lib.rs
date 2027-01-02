// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::InvalidateStyle (style_engine.cc:2448-2454) with the pending
//! invalidations the DOM recorded (StyleInvalidator, PendingInvalidations):
//! turns this update's DOM, pseudo-state, sheet, container and environment
//! changes into the elements RecalcStyle must resolve and the
//! ChildNeedsStyleRecalc paths it must enter.
#![allow(non_snake_case)]
use cssom::css_style_sheet::CSSStyleSheet;
use dom::{
    persistent_document::{CompatibilityMode, DOMNodeType, StyleChangeType},
    style_state::StyleChange,
    style_document::StyleDocument,
};
use foundation::{AtomicString, TrustedIdentityHashMap};
use matching::retained_rule_signature::RetainedRuleSignature;
use matching::{
    selector_bucket::SelectorBucket, selector_checker::IStyleRuleMatchingEngine,
    selector_document::SelectorDocumentState,
};
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use style_invalidation::style_recalc_root::StyleRecalcRoot;
use style_invalidation::{
    pending_invalidations::PendingInvalidations,
    tree::{AddSubtree, ConnectedElement, ConnectedElements, FlatTreeStyleParentElement},
};
use style_model::{
    cascade_origin::CascadeOrigin,
    css_registry::{CSSModule, CSS_REGISTRY},
    css_selector::PseudoType,
};
use style_sheets::active_style_sheets::ActiveRuleSets;
type RetainedRuleSet = Rc<style_sheets::rule_set::RuleSet>;

mod context;
mod dependencies;
mod engine;
mod relations;

pub use context::{
    InvalidationChanges, StyleInvalidation, StyleInvalidationContext, StyleInvalidationRequest,
};
pub use dependencies::{ContainerDependencies, InteractionInvalidation, SelectorDependencies};
pub use engine::{IStyleInvalidationEngine, StyleInvalidationEngine};
pub use rule_changes::{
    IRuleSetInvalidationEngine, InvalidationRuleSets, RuleSetChanges, RuleSetInvalidationContext,
    RuleSetInvalidationEngine,
};
pub use traversal::{
    IInvalidationTraversalEngine, InvalidationTraversalContext, InvalidationTraversalEngine,
};
