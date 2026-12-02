// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleEngine's compiled WebVTT stylesheet clients (StyleEngine::
//! RuleSetForSheet for TextTrack sheets, read by StyleResolver::MatchVTTRules,
//! style_resolver.cc:814-860). The TextTrack retains the original
//! CSSStyleSheet/parsed backing; this cache owns its normal RuleSet
//! projection and consults the native media dependency checks before reuse.
#![allow(non_snake_case)]

use crate::media_queries::MediaValuesCachedData;
use crate::style_resolver::ActiveStyleSheetRuleSet;
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::{Rc, Weak},
};
use style_model::css_resource_fetch_restriction::ResourceFetchRestriction;
use style_sheets::production_style_sheet::{ProductionMediaQueryEvaluator, ProductionStyleSheet};
use style_sheets::rule_set::RuleSet;

struct Entry {
    parsed: Weak<ProductionStyleSheet>,
    rules: Rc<RuleSet>,
}

#[derive(Default)]
pub struct VTTStyleSheetRules {
    entries: RefCell<HashMap<(u64, u64), Entry>>,
}

impl VTTStyleSheetRules {
    pub fn Dispose(&self) {
        self.entries.borrow_mut().clear();
    }
    pub fn Prune(&self) {
        self.entries
            .borrow_mut()
            .retain(|_, e| e.parsed.strong_count() > 0);
    }
    pub fn RuleSetForSheet(
        &self,
        sheet: &cssom::CSSStyleSheet,
        media: &MediaValuesCachedData,
    ) -> Rc<RuleSet> {
        let key = (sheet.Identity(), sheet.Revision());
        let evaluator = ProductionMediaQueryEvaluator::FromCachedData(media);
        if let Some(existing) = self.entries.borrow().get(&key) {
            if existing.parsed.strong_count() > 0
                && !existing.rules.DidMediaQueryResultsChange(&evaluator)
            {
                return existing.rules.clone();
            }
        }
        let parsed = sheet
            .ParsedBacking::<ProductionStyleSheet>()
            .expect("VTT stylesheet retains its original compiled owner");
        assert_eq!(
            parsed.contents.ParserContext().ResourceFetchRestriction(),
            ResourceFetchRestriction::kOnlyDataUrls
        );
        let rules = Rc::new(parsed.BuildRuleSet(&evaluator));
        self.entries.borrow_mut().insert(
            key,
            Entry {
                parsed: Rc::downgrade(&parsed),
                rules: rules.clone(),
            },
        );
        rules
    }
    pub fn InputForRules(&self, rules: &Rc<RuleSet>) -> ActiveStyleSheetRuleSet {
        let entries = self.entries.borrow();
        let (&(sheet_identity, sheet_revision), _) = entries
            .iter()
            .find(|(_, e)| Rc::ptr_eq(&e.rules, rules))
            .expect("VTT MatchRequest retains the compiled sheet's RuleSet identity");
        ActiveStyleSheetRuleSet {
            rule_set: rules.clone(),
            implicit_scope_trigger: None,
            sheet_identity,
            sheet_revision,
            tree_scope_root: None,
        }
    }
    pub fn ClearRuleSet(&self, sheet: &cssom::CSSStyleSheet) {
        self.entries
            .borrow_mut()
            .remove(&(sheet.Identity(), sheet.Revision()));
    }
}
