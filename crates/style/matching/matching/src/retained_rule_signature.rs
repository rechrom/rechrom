// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Retained match evidence produced by resolution and borrowed by invalidation.
use foundation::StableSort;
use std::{collections::HashSet, rc::Rc};

/// The identity of one matched style rule: its sheet and the rule owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatchedRuleIdentity {
    pub sheet_identity: u64,
    pub sheet_revision: u64,
    pub rule_identity: usize,
}

/// Equality-only invalidation metadata, never cascade ordering. Each value
/// carries the parser-owned StyleRule identity; origin, layers, rule revisions
/// and environment are guarded by the update context.
/// Preserve duplicates and specificity/proximity; incomplete channels always
/// require ordinary resolution instead of manufacturing a matching signature.
#[derive(Clone)]
pub struct RetainedRuleSignature {
    pub style_complete: bool,
    pub variable_dependencies: Option<Rc<RetainedVariableDependencies>>,
    pub base_len: usize,
    pub values: Vec<(MatchedRuleIdentity, u32, u32)>,
    pub complete: bool,
}

impl RetainedRuleSignature {
    pub fn new(values: Vec<(MatchedRuleIdentity, u32, u32)>, complete: bool) -> Self {
        let base_len = values.len();
        Self::with_base(values, base_len, complete)
    }
    pub fn with_base(
        mut values: Vec<(MatchedRuleIdentity, u32, u32)>,
        base_len: usize,
        complete: bool,
    ) -> Self {
        for (_, _, proximity) in &mut values {
            *proximity = crate::element_rule_collector::CanonicalMatchedRuleProximity(*proximity);
        }
        values[..base_len].stable_sort();
        values[base_len..].stable_sort();
        Self {
            style_complete: false,
            variable_dependencies: None,
            base_len,
            values,
            complete,
        }
    }
    pub fn Equivalent(&self, other: &Self) -> bool {
        self.complete
            && other.complete
            && self.base_len == other.base_len
            && self.values == other.values
    }
}

#[derive(Clone, Default)]
pub struct RetainedVariableDependencies {
    // Shared with the resolver output and its MatchedPropertiesCache entry;
    // copied only when a later pass adds a name (Rc::make_mut).
    pub referenced: Rc<HashSet<std::string::String>>,
    pub local: Rc<HashSet<std::string::String>>,
}
