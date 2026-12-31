// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Compare retained sheet identities and build the precise media diff.
use crate::engine::RetainedRuleSet;
use cssom::css_style_sheet::CSSStyleSheet;
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use style_model::cascade_origin::CascadeOrigin;
use style_sheets::active_style_sheets::ActiveRuleSets;
use style_sheets::active_style_sheets::{LayerOrderChanged, SheetQueryMetadata};

pub(super) fn RuleSetDifference(old: &RetainedRuleSet, new: &RetainedRuleSet) -> RetainedRuleSet {
    use style_sheets::rule_set::{RuleSet, StyleRuleIdentitySet};

    let old_identities = old
        .AllRuleData()
        .map(|data| Rc::as_ptr(data.Rule()) as usize)
        .collect::<foundation::TrustedIdentityHashSet<_>>();
    let new_identities = new
        .AllRuleData()
        .map(|data| Rc::as_ptr(data.Rule()) as usize)
        .collect::<foundation::TrustedIdentityHashSet<_>>();
    let old_only = old
        .AllRuleData()
        .filter(|data| !new_identities.contains(&(Rc::as_ptr(data.Rule()) as usize)))
        .map(|data| data.Rule().clone())
        .collect::<StyleRuleIdentitySet>();
    let new_only = new
        .AllRuleData()
        .filter(|data| !old_identities.contains(&(Rc::as_ptr(data.Rule()) as usize)))
        .map(|data| data.Rule().clone())
        .collect::<StyleRuleIdentitySet>();
    let mut difference = RuleSet::new();
    difference.AddFilteredRulesFromOtherSet(old, &old_only);
    difference.AddFilteredRulesFromOtherSet(new, &new_only);
    // cpp: RuleSetDiff::CreateDiffRuleset. RuleMap's insertion indices are
    // bucket numbers until compaction; both the invalidation inventory and
    // ElementRuleCollector require contiguous, indexed selector buckets.
    difference.CompactRulesIfNeeded();
    Rc::new(difference)
}

pub(super) fn ChangedRuleSetSheetIdentities(
    old: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    new: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    old_rules: &[Option<RetainedRuleSet>],
    current_rules: ActiveRuleSets<'_>,
) -> Option<HashSet<(u64, u64)>> {
    use style_sheets::active_style_sheets::{
        ActiveStyleSheet, ChangedRuleSets, CompareActiveStyleSheets,
    };
    // Layer reordering retains the existing full invalidation boundary.
    if LayerOrderChanged(old, new) {
        return None;
    }
    if old_rules.len() != old.len() {
        return None;
    }
    let mut owners = HashMap::<(u64, u64, u8), (&CSSStyleSheet, Rc<SheetQueryMetadata>)>::new();
    let mut old_entries = Vec::with_capacity(old.len());
    let mut new_entries = Vec::with_capacity(new.len());
    // The two lists share an owner only for equal sheets at the same origin.
    // Borrow the input sheets and retain each RuleSet just once per entry.
    for (sheets, entries, previous) in [
        (old, &mut old_entries, true),
        (new, &mut new_entries, false),
    ] {
        for (index, (sheet, origin)) in sheets.iter().enumerate() {
            let id = (sheet.Identity(), sheet.Revision());
            let rules = if previous {
                old_rules.get(index)?.as_ref()?
            } else {
                current_rules.RuleSetForSheet(sheet)?
            };
            let key = (id.0, id.1, *origin as u8);
            let owner = match owners.get(&key) {
                Some((old, owner)) if *old == sheet.as_ref() => owner.clone(),
                _ => {
                    let metadata = Rc::new(SheetQueryMetadata {
                        queries: sheet.HasMediaQueries(),
                        unit_flags: rules.Features().media_query_result_flags.unit_flags,
                    });
                    owners.insert(key, (sheet, metadata.clone()));
                    metadata
                }
            };
            entries.push(ActiveStyleSheet::new(owner, Some(rules.clone())));
        }
    }
    let mut changed = ChangedRuleSets::default();
    CompareActiveStyleSheets(&old_entries, &new_entries, &mut changed);
    let mut identities = HashSet::new();
    for (sheets, entries) in [(old, old_entries), (new, new_entries)] {
        for ((sheet, _), entry) in sheets.iter().zip(entries) {
            if entry
                .rule_set
                .as_ref()
                .is_some_and(|rules| changed.Contains(rules))
            {
                identities.insert((sheet.Identity(), sheet.Revision()));
            }
        }
    }
    Some(identities)
}
