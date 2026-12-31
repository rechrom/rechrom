// Copyright 2016 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// cpp: third_party/blink/renderer/core/css/active_style_sheets.h:16-37
// cpp: third_party/blink/renderer/core/css/active_style_sheets.cc:22-345

use foundation::StableSort;
use crate::media_value_change::MediaValueChange;
use crate::rule_set::RuleSet;
use foundation::{TrustedIdentityHashMap, TrustedIdentityHashSet};
use std::rc::Rc;
use style_model::cascade_origin::CascadeOrigin;
use cssom::css_style_sheet::CSSStyleSheet;

/// The primary rule index is keyed by both CSSOM identity and revision.
/// The synchronizer owns and mutates the map. Readers borrow its entries.
pub type RuleSetsBySheet = TrustedIdentityHashMap<(u64, u64), Rc<RuleSet>>;

/// Rules in effect after sheet synchronization. The document separately
/// retains old owners until invalidation has compared both generations.
/// No media evaluators, supplemental UA rules or weak cache entries here.
#[derive(Clone, Copy)]
pub struct ActiveRuleSets<'a> {
    rules: &'a RuleSetsBySheet,
}

impl<'a> ActiveRuleSets<'a> {
    pub fn new(rules: &'a RuleSetsBySheet) -> Self {
        Self { rules }
    }

    // cpp: style_engine.cc:1025-1031. A missing owner stays missing.
    #[inline]
    pub fn RuleSetForSheet(self, sheet: &CSSStyleSheet) -> Option<&'a Rc<RuleSet>> {
        self.rules.get(&(sheet.Identity(), sheet.Revision()))
    }

    pub fn RuleSets(self) -> impl Iterator<Item = &'a RuleSet> {
        self.rules.values().map(Rc::as_ref)
    }
}

/// A change of layer order invalidates comparisons based on sheet slots alone.
pub fn LayerOrderChanged(
    old: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    new: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
) -> bool {
    fn layers(
        sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    ) -> impl Iterator<Item = (&CascadeOrigin, &std::string::String)> {
        sheets.iter().flat_map(|(s, o)| s.layer_order.iter().map(move |n| (o, n)))
    }
    layers(old).ne(layers(new))
}

// The media-query facts of an active sheet that ActiveStyleSheets reads
// (CSSStyleSheet::HasMediaQueryResults / HasMediaQueries /
// HasDynamicViewportDependentMediaQueries, css_style_sheet.h:180-185;
// HasMediaQueries is StyleSheetContents, style_sheet_contents.h:248). The
// document style engine records them per sheet owner.
pub struct SheetQueryMetadata {
    pub queries: bool,
    pub unit_flags: u32,
}
impl SheetQueryMetadata {
    pub fn HasMediaQueryResults(&self) -> bool {
        self.queries
    }
    pub fn HasMediaQueries(&self) -> bool {
        self.queries
    }
    pub fn HasDynamicViewportDependentMediaQueries(&self) -> bool {
        self.unit_flags
            & crate::media_queries::media_query_exp::MediaQueryExpValue::<()>::kDynamicViewport
            != 0
    }
}

// cpp: active_style_sheets.h:16 ActiveStyleSheet = pair<CSSStyleSheet,
// RuleSet>. The sheet half is whatever identity its owner keeps: the facade's
// SheetQueryMetadata for active-sheet comparison, `()` for RuleSet-only lists.
pub struct ActiveStyleSheet<S> {
    pub style_sheet: Rc<S>,
    pub rule_set: Option<Rc<RuleSet>>,
}

impl<S> Clone for ActiveStyleSheet<S> {
    fn clone(&self) -> Self {
        Self {
            style_sheet: self.style_sheet.clone(),
            rule_set: self.rule_set.clone(),
        }
    }
}

impl<S> ActiveStyleSheet<S> {
    pub fn new(style_sheet: Rc<S>, rule_set: Option<Rc<RuleSet>>) -> Self {
        Self {
            style_sheet,
            rule_set,
        }
    }

    fn key(&self) -> (usize, usize) {
        (
            Rc::as_ptr(&self.style_sheet) as usize,
            self.rule_set.as_ref().map_or(0, |r| Rc::as_ptr(r) as usize),
        )
    }
}

impl<S> PartialEq for ActiveStyleSheet<S> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.style_sheet, &other.style_sheet)
            && match (&self.rule_set, &other.rule_set) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}
impl<S> Eq for ActiveStyleSheet<S> {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveSheetsChange {
    kNoActiveSheetsChanged,
    kActiveSheetsChanged,
    kActiveSheetsAppended,
}

#[derive(Default)]
pub struct ChangedRuleSets {
    // Keep the owners alive for the entire lifetime of the identity index.
    identities_: TrustedIdentityHashSet<usize>,
    values_: Vec<Rc<RuleSet>>,
}

impl ChangedRuleSets {
    pub fn Insert(&mut self, value: Rc<RuleSet>) {
        if self.identities_.insert(Rc::as_ptr(&value) as usize) {
            self.values_.push(value);
        }
    }
    pub fn Contains(&self, value: &Rc<RuleSet>) -> bool {
        self.identities_.contains(&(Rc::as_ptr(value) as usize))
    }
    pub fn IsEmpty(&self) -> bool {
        self.values_.is_empty()
    }
    pub fn Values(&self) -> &[Rc<RuleSet>] {
        &self.values_
    }
}

// cpp: active_style_sheets.cc:27-45
fn CommonEntriesAreSubsequence<S>(
    candidate: &[ActiveStyleSheet<S>],
    sequence: &[ActiveStyleSheet<S>],
    sequence_sorted: &[&ActiveStyleSheet<S>],
) -> bool {
    let mut sequence_index = 0;
    for entry in candidate {
        if sequence_sorted
            .binary_search_by_key(&entry.key(), |item| item.key())
            .is_err()
        {
            continue;
        }
        while sequence_index < sequence.len() && sequence[sequence_index] != *entry {
            sequence_index += 1;
        }
        if sequence_index == sequence.len() {
            return false;
        }
        sequence_index += 1;
    }
    true
}

// cpp: active_style_sheets.cc:52-72
fn CommonEntriesMayHaveBeenReordered<S>(
    old_middle: &[ActiveStyleSheet<S>],
    new_middle: &[ActiveStyleSheet<S>],
    old_sorted: &[&ActiveStyleSheet<S>],
    new_sorted: &[&ActiveStyleSheet<S>],
    removed_duplicate_entry: bool,
    added_duplicate_entry: bool,
) -> bool {
    if !removed_duplicate_entry {
        return !CommonEntriesAreSubsequence(old_middle, new_middle, new_sorted);
    }
    if !added_duplicate_entry {
        return !CommonEntriesAreSubsequence(new_middle, old_middle, old_sorted);
    }
    true
}

// cpp: active_style_sheets.cc:77-274
pub fn CompareActiveStyleSheets(
    old_style_sheets: &[ActiveStyleSheet<SheetQueryMetadata>],
    new_style_sheets: &[ActiveStyleSheet<SheetQueryMetadata>],
    changed_rule_sets: &mut ChangedRuleSets,
) -> ActiveSheetsChange {
    let mut trace = browser_tracing::span("style_rules", "ActiveStyleSheets.Compare");
    let old_count = old_style_sheets.len();
    let new_count = new_style_sheets.len();
    trace.set("old_sheets", old_count as f64);
    trace.set("new_sheets", new_count as f64);
    let mut index = 0;
    let min_count = old_count.min(new_count);

    while index < min_count
        && Rc::ptr_eq(
            &new_style_sheets[index].style_sheet,
            &old_style_sheets[index].style_sheet,
        )
    {
        let new_rules = &new_style_sheets[index].rule_set;
        let old_rules = &old_style_sheets[index].rule_set;
        let same_rules = match (new_rules, old_rules) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same_rules {
            // cpp: active_style_sheets.cc:108-131 first asks the sheets'
            // RuleSetDiffs for a diff RuleSet. No CSSOM mutation publishes a
            // RuleSetDiff to this comparison yet (StyleSheetContents keeps its
            // own), so the source's complete old/new RuleSet branch runs.
            if let Some(new) = new_rules {
                changed_rule_sets.Insert(new.clone());
            }
            if let Some(old) = old_rules {
                changed_rule_sets.Insert(old.clone());
            }
        }
        index += 1;
    }

    let mut adds_non_matching_mq = false;
    if index == old_count {
        let changed_in_prefix = !changed_rule_sets.IsEmpty();
        while index < new_count {
            let entry = &new_style_sheets[index];
            if let Some(rules) = &entry.rule_set {
                changed_rule_sets.Insert(rules.clone());
            } else if entry.style_sheet.HasMediaQueryResults() {
                adds_non_matching_mq = true;
            }
            index += 1;
        }
        if changed_in_prefix {
            return ActiveSheetsChange::kActiveSheetsChanged;
        }
        if changed_rule_sets.IsEmpty() && !adds_non_matching_mq {
            return ActiveSheetsChange::kNoActiveSheetsChanged;
        }
        return ActiveSheetsChange::kActiveSheetsAppended;
    }

    if index == new_count {
        while index < old_count {
            let entry = &old_style_sheets[index];
            if let Some(rules) = &entry.rule_set {
                changed_rule_sets.Insert(rules.clone());
            } else if entry.style_sheet.HasMediaQueryResults() {
                adds_non_matching_mq = true;
            }
            index += 1;
        }
        return if changed_rule_sets.IsEmpty() && !adds_non_matching_mq {
            ActiveSheetsChange::kNoActiveSheetsChanged
        } else {
            ActiveSheetsChange::kActiveSheetsChanged
        };
    }

    let mut common_suffix_length = 0;
    while common_suffix_length < min_count - index
        && old_style_sheets[old_count - 1 - common_suffix_length]
            == new_style_sheets[new_count - 1 - common_suffix_length]
    {
        common_suffix_length += 1;
    }
    let old_middle = &old_style_sheets[index..old_count - common_suffix_length];
    let new_middle = &new_style_sheets[index..new_count - common_suffix_length];
    // Equal keys have the same sheet and RuleSet owners. Their relative
    // order is immaterial, but their multiplicity matters for the diff.
    fn sorted_entries<S>(entries: &[ActiveStyleSheet<S>]) -> Vec<&ActiveStyleSheet<S>> {
        let mut sorted: Vec<_> = entries.iter().collect();
        sorted.stable_sort_by_key(|entry| entry.key());
        sorted
    }
    let old_sorted = sorted_entries(old_middle);
    let new_sorted = sorted_entries(new_middle);

    let mut removed_duplicate = false;
    let mut added_duplicate = false;
    let mut last_matched: Option<(usize, usize)> = None;
    let mut old_i = 0;
    let mut new_i = 0;
    let add_changed = |entry: &ActiveStyleSheet<SheetQueryMetadata>,
                       duplicate: &mut bool,
                       changed: &mut ChangedRuleSets,
                       non_matching: &mut bool,
                       last_matched: Option<(usize, usize)>| {
        if last_matched == Some(entry.key()) {
            *duplicate = true;
        }
        if let Some(rules) = &entry.rule_set {
            changed.Insert(rules.clone());
        } else if entry.style_sheet.HasMediaQueryResults() {
            *non_matching = true;
        }
    };
    while old_i < old_sorted.len() && new_i < new_sorted.len() {
        let old_key = old_sorted[old_i].key();
        let new_key = new_sorted[new_i].key();
        if old_key == new_key {
            last_matched = Some(old_key);
            old_i += 1;
            new_i += 1;
        } else if old_key < new_key {
            add_changed(
                old_sorted[old_i],
                &mut removed_duplicate,
                changed_rule_sets,
                &mut adds_non_matching_mq,
                last_matched,
            );
            old_i += 1;
        } else {
            add_changed(
                new_sorted[new_i],
                &mut added_duplicate,
                changed_rule_sets,
                &mut adds_non_matching_mq,
                last_matched,
            );
            new_i += 1;
        }
    }
    for entry in &old_sorted[old_i..] {
        add_changed(
            entry,
            &mut removed_duplicate,
            changed_rule_sets,
            &mut adds_non_matching_mq,
            last_matched,
        );
    }
    for entry in &new_sorted[new_i..] {
        add_changed(
            entry,
            &mut added_duplicate,
            changed_rule_sets,
            &mut adds_non_matching_mq,
            last_matched,
        );
    }

    if CommonEntriesMayHaveBeenReordered(
        old_middle,
        new_middle,
        &old_sorted,
        &new_sorted,
        removed_duplicate,
        added_duplicate,
    ) {
        for entry in old_middle {
            if let Some(rules) = &entry.rule_set {
                changed_rule_sets.Insert(rules.clone());
            }
        }
    }
    if changed_rule_sets.IsEmpty() && !adds_non_matching_mq {
        ActiveSheetsChange::kNoActiveSheetsChanged
    } else {
        ActiveSheetsChange::kActiveSheetsChanged
    }
}

// cpp: active_style_sheets.cc:280-345
pub fn AffectedByMediaValueChange(
    active_sheets: &[ActiveStyleSheet<SheetQueryMetadata>],
    change: MediaValueChange,
) -> bool {
    match change {
        MediaValueChange::kSize => active_sheets
            .iter()
            .any(|entry| entry.style_sheet.HasMediaQueryResults()),
        MediaValueChange::kDynamicViewport => active_sheets
            .iter()
            .any(|entry| entry.style_sheet.HasDynamicViewportDependentMediaQueries()),
        MediaValueChange::kOther => active_sheets
            .iter()
            .any(|entry| entry.style_sheet.HasMediaQueries()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(queries: bool, dynamic: bool) -> Rc<SheetQueryMetadata> {
        Rc::new(SheetQueryMetadata {
            queries,
            unit_flags: if dynamic {
                crate::media_queries::media_query_exp::MediaQueryExpValue::<()>::kDynamicViewport
            } else {
                0
            },
        })
    }
    fn entry(
        sheet: &Rc<SheetQueryMetadata>,
        rule: &Rc<RuleSet>,
    ) -> ActiveStyleSheet<SheetQueryMetadata> {
        ActiveStyleSheet::new(sheet.clone(), Some(rule.clone()))
    }

    #[test]
    fn append_reorder_and_media_changes_follow_source_classification() {
        let a = sheet(false, false);
        let b = sheet(true, true);
        let ar = Rc::new(RuleSet::new());
        let br = Rc::new(RuleSet::new());
        let old = vec![entry(&a, &ar)];
        let appended = vec![entry(&a, &ar), entry(&b, &br)];
        let mut changed = ChangedRuleSets::default();
        assert_eq!(
            CompareActiveStyleSheets(&old, &appended, &mut changed),
            ActiveSheetsChange::kActiveSheetsAppended
        );
        assert_eq!(changed.Values().len(), 1);

        let mut changed = ChangedRuleSets::default();
        assert_eq!(
            CompareActiveStyleSheets(
                &appended,
                &[entry(&b, &br), entry(&a, &ar)],
                &mut changed
            ),
            ActiveSheetsChange::kActiveSheetsChanged
        );
        assert_eq!(changed.Values().len(), 2);
        assert!(AffectedByMediaValueChange(
            &appended,
            MediaValueChange::kSize
        ));
        assert!(AffectedByMediaValueChange(
            &appended,
            MediaValueChange::kDynamicViewport
        ));
        assert!(AffectedByMediaValueChange(
            &appended,
            MediaValueChange::kOther
        ));
    }
}
