// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::RuleSetForSheet (style_engine.cc:1025-1031) and
//! StyleSheetContents::EnsureRuleSet / ClearRuleSet (style_sheet_contents.cc:878-944).
//! The document retains this cache across updates and lends it to the
//! selected synchronizer. Only the document commits the media baseline.
#![allow(non_snake_case)]

use cssom::css_style_sheet::{CSSStyleSheet, CSSUserAgentStyleSheetRole};
use dom::Document;
use foundation::TrustedIdentityHashMap;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use style_model::cascade_origin::CascadeOrigin;
use style_parser::media_query_parser::ParseMediaQuerySet;
use style_sheets::active_style_sheets::{ActiveRuleSets, RuleSetsBySheet};
use style_sheets::media_queries::MediaValuesCachedData;
use style_sheets::parsed_style_sheet::{CachedMediaQueryEvaluator, ParsedStyleSheet, QuerySet};
use style_sheets::rule_set::RuleSet;

type SheetKey = (u64, u64);

/// One cache per document. The shared index must not keep contents or
/// rules alive when the last attachment and old/new comparison release them.
#[derive(Default)]
pub struct RuleSetCache {
    environment: Option<MediaValuesCachedData>,
    rules: RuleSetsBySheet,
    forced_rules: RuleSetsBySheet,
    shared: HashMap<(usize, bool), (Weak<ParsedStyleSheet>, Weak<RuleSet>)>,
}

impl RuleSetCache {
    pub fn Environment(&self) -> Option<&MediaValuesCachedData> {
        self.environment.as_ref()
    }

    /// Lend only the primary index to rule consumers. The borrow ends
    /// before the next synchronization can change its entries.
    #[inline]
    pub fn ActiveRules(&self) -> ActiveRuleSets<'_> {
        ActiveRuleSets::new(&self.rules)
    }

    /// A supplemental UA media-controls index. A forced-colors UA sheet's
    /// primary index is still reached through ActiveRules.
    pub fn ForcedMediaRuleSetForSheet(&self, sheet: &CSSStyleSheet) -> Option<&Rc<RuleSet>> {
        self.forced_rules.get(&(sheet.Identity(), sheet.Revision()))
    }

    pub fn BeginSynchronization<'a>(
        &'a mut self,
        document: &'a Document,
        sheets: &'a [(Rc<CSSStyleSheet>, CascadeOrigin)],
        media: &'a MediaValuesCachedData,
        viewport_only: bool,
        queries: &'a mut HashMap<String, Rc<QuerySet>>,
        typed: &'a TrustedIdentityHashMap<SheetKey, Rc<ParsedStyleSheet>>,
    ) -> RuleSetSynchronizationContext<'a> {
        RuleSetSynchronizationContext {
            document,
            sheets,
            media,
            viewport_only,
            evaluator: CachedMediaQueryEvaluator::FromCachedData(media),
            forced: CachedMediaQueryEvaluator::ForMediaType("ua-forced-colors", media),
            queries,
            cache: self,
            typed,
        }
    }

    /// The result carries the exact cache and medium borrowed at the start.
    /// Keep the baseline unchanged until the selected engine returns.
    pub fn CommitSynchronization(result: RuleSetUpdateResult<'_>) -> bool {
        if result.environment.as_ref() != Some(result.media) {
            *result.environment = Some(result.media.clone());
        }
        result.retained_viewport_environment
    }
}

/// Called on a change to the active lists, parser mode or media environment.
/// Consume the live request to produce the synchronized result. Implementations
/// can force fresh rules, or selectively evict entries before delegating.
// Kept: StyleSheetContents::EnsureRuleSet embedder service, default impl in style_rule_set_sync.
pub trait IRuleSetSynchronizationEngine {
    fn SynchronizeRuleSets<'a>(
        &self,
        context: RuleSetSynchronizationContext<'a>,
    ) -> RuleSetUpdateResult<'a>;

    fn DidDetach(&self, _document: dom::Node) {}
}

#[derive(Default)]
pub struct RuleSetSynchronizationEngine;

/// A completed update. Only populating the required RuleSets produces one.
pub struct RuleSetUpdateResult<'a> {
    environment: &'a mut Option<MediaValuesCachedData>,
    media: &'a MediaValuesCachedData,
    built: usize,
    retained_viewport_environment: bool,
}

impl RuleSetUpdateResult<'_> {
    /// Physical builds for this batch, excluding reused and shared owners.
    pub fn RuleSetsBuilt(&self) -> usize {
        self.built
    }
}

/// Only Style sees parsed contents, keys, medium-specific caches and owners.
pub struct RuleSetSynchronizationContext<'a> {
    document: &'a Document,
    sheets: &'a [(Rc<CSSStyleSheet>, CascadeOrigin)],
    media: &'a MediaValuesCachedData,
    viewport_only: bool,
    evaluator: CachedMediaQueryEvaluator,
    forced: CachedMediaQueryEvaluator,
    queries: &'a mut HashMap<String, Rc<QuerySet>>,
    cache: &'a mut RuleSetCache,
    typed: &'a TrustedIdentityHashMap<SheetKey, Rc<ParsedStyleSheet>>,
}

impl IRuleSetSynchronizationEngine for RuleSetSynchronizationEngine {
    fn SynchronizeRuleSets<'a>(
        &self,
        mut context: RuleSetSynchronizationContext<'a>,
    ) -> RuleSetUpdateResult<'a> {
        if context.cache.environment.as_ref() == Some(context.media) {
            return context.Populate(false);
        }
        if !context.viewport_only || !context.OwnerMediaUnchanged() {
            context.cache.rules.clear();
            context.cache.shared.clear();
            return context.Populate(false);
        }

        // A viewport change can leave every recorded result unchanged.
        // Check each cached result only once, retaining unaffected identities
        // for ApplyRuleSetChanges even when a sibling crosses a breakpoint.
        let mut retained = true;
        for (sheet, _) in context.sheets {
            let key = (sheet.Identity(), sheet.Revision());
            let Some(rules) = context.cache.rules.get(&key) else {
                retained = false;
                continue;
            };
            if rules.DidMediaQueryResultsChange(context.Medium(sheet)) {
                context.cache.rules.remove(&key);
                retained = false;
            }
        }
        retained &= context
            .cache
            .forced_rules
            .values()
            .all(|rules| !rules.DidMediaQueryResultsChange(&context.forced));
        if !retained {
            context.cache.shared.clear();
        }
        context.Populate(retained)
    }
}

impl<'a> RuleSetSynchronizationContext<'a> {
    pub fn GetDocument(&self) -> &'a Document {
        self.document
    }

    pub fn Sheets(&self) -> impl ExactSizeIterator<Item = &'a CSSStyleSheet> + 'a {
        self.sheets.iter().map(|(sheet, _)| sheet.as_ref())
    }

    pub fn ViewportOnlyChange(&self) -> bool {
        self.viewport_only
    }

    /// Request fresh rules for an active owner before running an incremental
    /// synchronizer. Never reuse an old weak entry for the same contents.
    pub fn Evict(&mut self, sheet: &CSSStyleSheet) {
        let key = (sheet.Identity(), sheet.Revision());
        self.cache.rules.remove(&key);
        self.cache.forced_rules.remove(&key);
        if let Some(typed) = self.typed.get(&key) {
            self.cache
                .shared
                .remove(&(Rc::as_ptr(typed) as usize, IsForced(sheet)));
        }
    }

    /// Rebuild this batch from the live typed owners, including the UA
    /// supplemental medium. Equal contents still share within the new batch.
    pub fn RebuildAll(self) -> RuleSetUpdateResult<'a> {
        self.cache.rules.clear();
        self.cache.forced_rules.clear();
        self.cache.shared.clear();
        self.Populate(false)
    }

    fn OwnerMediaUnchanged(&mut self) -> bool {
        let Some(previous) = self.cache.environment.as_ref() else {
            return false;
        };
        let previous = CachedMediaQueryEvaluator::FromCachedData(previous);
        self.sheets.iter().all(|(sheet, _)| {
            sheet.owner_media_conditions.iter().all(|condition| {
                let queries = self
                    .queries
                    .entry(condition.clone())
                    .or_insert_with(|| Rc::new(ParseMediaQuerySet(condition)));
                previous.EvalSet(queries.as_ref()) == self.evaluator.EvalSet(queries.as_ref())
            })
        })
    }

    fn Medium(&self, sheet: &CSSStyleSheet) -> &CachedMediaQueryEvaluator {
        if IsForced(sheet) {
            &self.forced
        } else {
            &self.evaluator
        }
    }

    fn Populate(self, retained_viewport_environment: bool) -> RuleSetUpdateResult<'a> {
        let mut built = 0;
        let sheets = self.sheets;
        let owners = self.document.StyleSheetAllocators();
        let active_keys = sheets
            .iter()
            .map(|(sheet, _)| (sheet.Identity(), sheet.Revision()))
            .filter(|(identity, _)| *identity != 0)
            .collect::<HashSet<_>>();
        self.cache.rules.retain(|key, _| active_keys.contains(key));
        self.cache.shared.retain(|_, (contents, rules)| {
            contents.strong_count() != 0 && rules.strong_count() != 0
        });
        self.cache
            .forced_rules
            .retain(|key, _| active_keys.contains(key));
        for (sheet, _) in sheets.iter().filter(|(sheet, _)| {
            sheet.UserAgentStyleSheetRole() == Some(CSSUserAgentStyleSheetRole::kMediaControls)
        }) {
            let key = (sheet.Identity(), sheet.Revision());
            let changed = self
                .cache
                .forced_rules
                .get(&key)
                .is_none_or(|rules| rules.DidMediaQueryResultsChange(&self.forced));
            if changed {
                if let Some(typed) = self.typed.get(&key) {
                    self.cache
                        .forced_rules
                        .insert(key, Rc::new(typed.BuildRuleSetIn(&self.forced, owners)));
                    built += 1;
                }
            }
        }
        for (sheet, _) in sheets {
            let key = (sheet.Identity(), sheet.Revision());
            if key.0 == 0 || self.cache.rules.contains_key(&key) {
                continue;
            }
            // A directly edited CSSOM clone intentionally drops its typed
            // provenance. Do not build a RuleSet from stale source. The
            // required typed resolver rejects that update.
            let Some(typed) = self.typed.get(&key) else {
                continue;
            };
            let contents_key = (Rc::as_ptr(typed) as usize, IsForced(sheet));
            if let Some(rules) = self
                .cache
                .shared
                .get(&contents_key)
                .and_then(|(_, rules)| rules.upgrade())
            {
                self.cache.rules.insert(key, rules);
                continue;
            }
            let medium = self.Medium(sheet);
            let rule_set = Rc::new(typed.BuildRuleSetIn(medium, owners));
            self.cache.shared.insert(
                contents_key,
                (Rc::downgrade(typed), Rc::downgrade(&rule_set)),
            );
            self.cache.rules.insert(key, rule_set);
            built += 1;
        }
        RuleSetUpdateResult {
            environment: &mut self.cache.environment,
            media: self.media,
            built,
            retained_viewport_environment,
        }
    }
}

fn IsForced(sheet: &CSSStyleSheet) -> bool {
    sheet.UserAgentStyleSheetRole() == Some(CSSUserAgentStyleSheetRole::kForcedColors)
}
