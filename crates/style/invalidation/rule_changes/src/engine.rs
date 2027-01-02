// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use style_contracts::style_document::StyleRelation;
use cssom::css_style_sheet::CSSStyleSheet;
use style_contracts::style_document::StyleDocument;
use foundation::TrustedIdentityHashMap;
use layout_style::style::computed_style_constants::PseudoIdFlags;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};
use style_invalidation::tree::{AddSubtree, ConnectedElement, ConnectedElements};
use matching::retained_rule_signature::RetainedRuleSignature;
use matching::{
    selector_checker::IStyleRuleMatchingEngine, selector_document::SelectorDocumentState,
};
use style_model::{cascade_origin::CascadeOrigin, css_selector::GetPseudoId};
use style_sheets::active_style_sheets::ActiveRuleSets;
use style_sheets::{parsed_style_sheet::ParsedStyleSheet, rule_set::RuleSet};

use crate::diff::{ChangedRuleSetSheetIdentities, RuleSetDifference};
pub(crate) type RetainedRuleSet = Rc<RuleSet>;

/// Decision of UpdateActiveStyle. Old RuleSets survive cache synchronization.
pub struct RuleSetChanges {
    pub ua_unchanged: bool,
    pub old_rule_sets: Option<Vec<Option<Rc<RuleSet>>>>,
    pub sheet_changes: Vec<usize>,
    pub media_rule_sets_changed: bool,
    pub rule_sets_changed: bool,
    pub changed_tree_scopes: HashSet<usize>,
    pub document_sheets_changed: bool,
    pub rule_set_invalidation_context_unchanged: bool,
    pub signature_non_rule_context_unchanged: bool,
}

/// Borrow the old and proposed lists together. A DOM mutation in the same
/// batch can depend on both generations of a sheet.
pub struct InvalidationRuleSets<'a> {
    pub previous_sheets: &'a [(Rc<CSSStyleSheet>, CascadeOrigin)],
    pub previous_scopes: &'a [Option<usize>],
    pub active_sheets: &'a [(Rc<CSSStyleSheet>, CascadeOrigin)],
    pub active_sheet_scopes: &'a [Option<usize>],
    pub rules: ActiveRuleSets<'a>,
    pub typed_sheets: &'a TrustedIdentityHashMap<(u64, u64), Rc<ParsedStyleSheet>>,
}

/// Add recalc subjects for one change of active rules. Include subjects that
/// lost a rule, even when a simultaneous DOM mutation changed its match.
// Kept: StyleEngine::InvalidateForRuleSetChanges embedder service, default impl in rule_changes.
pub trait IRuleSetInvalidationEngine {
    fn InvalidateForRuleSetChanges(&self, context: &mut RuleSetInvalidationContext<'_>);

    /// Only the named document is detaching. Other frames may remain live.
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

#[derive(Default)]
pub struct RuleSetInvalidationEngine;

/// A batch can contain document rules, shadow scopes or both. The old sheet
/// owners remain live until the document commits the new active list.
pub struct RuleSetInvalidationContext<'a> {
    document: &'a StyleDocument,
    active: &'a RuleSetChanges,
    sheets: &'a InvalidationRuleSets<'a>,
    selectors: &'a RefCell<SelectorDocumentState>,
    matching: &'a dyn IStyleRuleMatchingEngine,
    matches: &'a mut TrustedIdentityHashMap<usize, RetainedRuleSignature>,
    dirty: &'a mut HashSet<usize>,
}

impl<'a> RuleSetInvalidationContext<'a> {
    pub fn new(
        document: &'a StyleDocument,
        active: &'a RuleSetChanges,
        sheets: &'a InvalidationRuleSets<'a>,
        selectors: &'a RefCell<SelectorDocumentState>,
        matching: &'a dyn IStyleRuleMatchingEngine,
        matches: &'a mut TrustedIdentityHashMap<usize, RetainedRuleSignature>,
        dirty: &'a mut HashSet<usize>,
    ) -> Self {
        Self {
            document,
            active,
            sheets,
            selectors,
            matching,
            matches,
            dirty,
        }
    }

    pub fn GetDocument(&self) -> &'a StyleDocument {
        self.document
    }

    /// Includes changes to UA rules and media query results.
    pub fn DocumentRulesChanged(&self) -> bool {
        self.active.DocumentRulesChanged()
    }

    pub fn MediaRulesChanged(&self) -> bool {
        self.active.media_rule_sets_changed
    }

    /// Scopes whose active sheet lists changed, in unspecified order.
    /// A media-only change can leave these lists unchanged.
    pub fn ChangedTreeScopes(&self) -> impl Iterator<Item = style_contracts::Node> + '_ {
        self.active
            .changed_tree_scopes
            .iter()
            .map(|&root| self.document.NodeHandle(root))
    }

    /// Previous and current CSSOM owners by changed position. Inserting or
    /// removing a sheet can shift later slots. Media and scope changes need
    /// not change a slot, so check those inputs independently.
    pub fn ChangedSheetSlots(
        &self,
    ) -> impl Iterator<Item = (Option<&CSSStyleSheet>, Option<&CSSStyleSheet>)> + '_ {
        self.active.sheet_changes.iter().map(|&position| {
            (
                self.sheets
                    .previous_sheets
                    .get(position)
                    .map(|(sheet, _)| sheet.as_ref()),
                self.sheets
                    .active_sheets
                    .get(position)
                    .map(|(sheet, _)| sheet.as_ref()),
            )
        })
    }

    /// Only add subjects. Earlier DOM invalidations must survive this pass.
    pub fn SetNeedsStyleRecalc(&mut self, element: style_contracts::Element) {
        if let Some(index) = element
            .StyleIndex(self.document)
            .filter(|&i| ConnectedElement(self.document, i))
        {
            self.dirty.insert(index);
        }
    }

    /// Fall back when the changed rules cannot be evaluated precisely.
    pub fn InvalidateAll(&mut self) {
        AddSubtree(self.document, self.document.Root(), self.dirty);
        self.matches.clear();
    }
}

impl RuleSetChanges {
    pub fn DocumentRulesChanged(&self) -> bool {
        self.rule_sets_changed && self.document_sheets_changed
    }
}

impl IRuleSetInvalidationEngine for RuleSetInvalidationEngine {
    fn InvalidateForRuleSetChanges(&self, context: &mut RuleSetInvalidationContext<'_>) {
        if context.DocumentRulesChanged() {
            Self::InvalidateDocumentRules(context);
        }
        // cpp: style_engine.cc:3225-3231. Include the host, slotted subjects
        // and descendant scopes exposed through ::part, even for a change
        // confined to a shadow stylesheet.
        InvalidateChangedTreeScopes(
            context.document,
            &context.active.changed_tree_scopes,
            context.dirty,
        );
    }
}

struct ChangedRules {
    rules: Vec<(usize, RetainedRuleSet)>,
    old_sheets_changed: bool,
    old_highlight_pseudos: PseudoIdFlags,
}

impl RuleSetInvalidationEngine {
    fn CollectChangedRules(
        context: &RuleSetInvalidationContext<'_>,
        changed: &HashSet<(u64, u64)>,
    ) -> Option<ChangedRules> {
        let document = context.document;
        let active = context.active;
        if !active.rule_set_invalidation_context_unchanged || !active.ua_unchanged {
            return None;
        }
        let mut old_sheets_changed = false;
        let mut old_highlight_pseudos = PseudoIdFlags::default();
        let mut rules = Vec::new();
        let mut media_diff_sheets = HashSet::new();
        for (position, (sheet, _)) in context.sheets.previous_sheets.iter().enumerate() {
            if changed.contains(&(sheet.Identity(), sheet.Revision())) {
                let scope = context
                    .sheets
                    .previous_scopes
                    .get(position)
                    .copied()
                    .flatten()
                    .unwrap_or_else(|| document.Root());
                let typed = sheet.ParsedBacking::<ParsedStyleSheet>().or_else(|| {
                    context
                        .sheets
                        .typed_sheets
                        .get(&(sheet.Identity(), sheet.Revision()))
                        .cloned()
                })?;
                if typed.HasFunctionsOrMixins() {
                    return None;
                }
                let old = active.old_rule_sets.as_ref()?.get(position)?.as_ref()?;
                old_sheets_changed = true;
                // Highlights contribute originating-style metadata,
                // not ordinary transferred declarations/signatures.
                // Preserve that positive old-match evidence too.
                for data in old.AllRuleData() {
                    for selector in data.Selector().SimpleSelectors() {
                        let pseudo = GetPseudoId(selector.GetPseudoType());
                        if layout_style::style::computed_style_constants::IsHighlightPseudoElement(
                            pseudo,
                        ) {
                            old_highlight_pseudos.Set(pseudo);
                        }
                    }
                }
                let key = (sheet.Identity(), sheet.Revision());
                if active.media_rule_sets_changed {
                    if let Some(current) = context.sheets.rules.RuleSetForSheet(sheet) {
                        // cpp: RuleSetDiff::CreateDiffRuleset. A
                        // media change invalidates selectors that
                        // entered or left the active RuleSet, not
                        // every selector in the owning sheet.
                        let difference = RuleSetDifference(old, current);
                        // The media attribute on <style>/<link> is
                        // owner metadata, outside StyleSheetContents.
                        // Its truth-value can change while the
                        // retained RuleSet remains byte-for-byte
                        // identical. Chromium toggles that complete
                        // ActiveStyleSheet entry; use the owning
                        // RuleSet when the inner diff is empty.
                        rules.push((
                            scope,
                            if difference.RuleCount() == 0 {
                                old.clone()
                            } else {
                                difference
                            },
                        ));
                        media_diff_sheets.insert(key);
                        continue;
                    }
                }
                rules.push((scope, old.clone()));
            }
        }
        for (position, (sheet, _)) in context.sheets.active_sheets.iter().enumerate() {
            let key = (sheet.Identity(), sheet.Revision());
            if changed.contains(&key) && !media_diff_sheets.contains(&key) {
                let scope = context
                    .sheets
                    .active_sheet_scopes
                    .get(position)
                    .copied()
                    .flatten()
                    .unwrap_or_else(|| document.Root());
                let typed = context.sheets.typed_sheets.get(&key)?;
                if typed.HasFunctionsOrMixins() {
                    return None;
                }
                let ruleset = context.sheets.rules.RuleSetForSheet(sheet)?;
                if !rules
                    .iter()
                    .any(|(old_scope, old)| *old_scope == scope && Rc::ptr_eq(old, ruleset))
                {
                    rules.push((scope, ruleset.clone()));
                }
            }
        }
        Some(ChangedRules {
            rules,
            old_sheets_changed,
            old_highlight_pseudos,
        })
    }

    // CounterStyleMap::AddCounterStyles / StyleEngine::UpdateCounterStyles.
    // Include removed definitions and previously unresolved names even when
    // none of the selectors affecting the element changed.
    fn InvalidateCounterStyles(
        context: &mut RuleSetInvalidationContext<'_>,
        changed: &HashSet<(u64, u64)>,
        elements: &[usize],
    ) {
        let Some(old) = context.active.old_rule_sets.as_ref() else { return };
        let previous = context.sheets.previous_sheets.iter().zip(old)
            .filter_map(|((sheet, _), rules)| Some((sheet, rules.as_ref()?)));
        let current = context.sheets.active_sheets.iter()
            .filter_map(|(sheet, _)| Some((sheet, context.sheets.rules.RuleSetForSheet(sheet)?)));
        let sheets = previous.chain(current);
        let mut names: HashSet<_> = sheets.clone()
            .filter(|(sheet, _)| changed.contains(&(sheet.Identity(), sheet.Revision())))
            .flat_map(|(_, rules)| rules.CounterStyleRules())
            .map(|entry| &entry.value.name)
            .collect();
        if names.is_empty() { return; }

        // CounterStyleMap::MarkAllDirtyCounterStyles. Rules in unchanged
        // sheets can extend or fall back to a changed name, including one
        // that previously had no definition. Follow both generations.
        let mut dependents = HashMap::new();
        for (_, rules) in sheets {
            for entry in rules.CounterStyleRules() {
                let rule = &entry.value;
                for target in [rule.ExtendsName(), rule.FallbackName()].into_iter().flatten() {
                    dependents.entry(target).or_insert_with(Vec::new).push(&rule.name);
                }
            }
        }
        let mut pending = names.iter().copied().collect::<Vec<_>>();
        while let Some(target) = pending.pop() {
            if let Some(users) = dependents.remove(target) {
                for name in users {
                    if names.insert(name) {
                        pending.push(name);
                    }
                }
            }
        }
        for &index in elements {
            let Some(style) = context.document.Query(index).style
                .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() })
            else { continue };
            if let Some(kind) = unsafe { style.ListStyleType().Get().as_ref() } {
                if kind.IsCounterStyle() && names.contains(kind.GetCounterStyleName()) {
                    context.dirty.insert(index);
                }
            }
        }
    }

    fn InvalidateDocumentRules(context: &mut RuleSetInvalidationContext<'_>) {
        let document = context.document;
        let active = context.active;
        let mut changed_sheets_trace =
            trace_event::span("style_invalidation", "StyleEngine.InvalidateChangedSheets");
        let precise_changes = active.old_rule_sets.as_ref().and_then(|old_rules| {
            ChangedRuleSetSheetIdentities(
                context.sheets.previous_sheets,
                context.sheets.active_sheets,
                old_rules,
                context.sheets.rules,
            )
        });
        changed_sheets_trace.set("old_rule_sets", active.old_rule_sets.is_some() as u8 as f64);
        changed_sheets_trace.set("precise_changes", precise_changes.is_some() as u8 as f64);
        changed_sheets_trace.set(
            "changed_rule_sets",
            precise_changes.as_ref().map_or(0, HashSet::len) as f64,
        );
        changed_sheets_trace.set(
            "signature_context",
            active.signature_non_rule_context_unchanged as u8 as f64,
        );
        changed_sheets_trace.set(
            "rule_set_context",
            active.rule_set_invalidation_context_unchanged as u8 as f64,
        );
        changed_sheets_trace.set("ua_unchanged", active.ua_unchanged as u8 as f64);
        let changed_rules = precise_changes
            .as_ref()
            .and_then(|changed| Self::CollectChangedRules(context, changed));
        changed_sheets_trace.set("changed_rules", changed_rules.is_some() as u8 as f64);
        changed_sheets_trace.set(
            "rule_sets",
            changed_rules
                .as_ref()
                .map_or(0, |change| change.rules.len()) as f64,
        );
        let dirty_before_changed_sheets = context.dirty.len();
        let mut invalidated_count = 0usize;
        let mut missing_old_match_count = 0usize;
        // Blink runs ApplyRuleSetInvalidationForTreeScope in element
        // traversal order and keeps SelectorFilter's ancestor stack in
        // step with that walk. Preserve the same order here; iterating
        // a HashSet rebuilds the ancestor filter for almost every node.
        let elements = ConnectedElements(document).collect::<Vec<_>>();
        if let Some(changed) = &precise_changes {
            Self::InvalidateCounterStyles(context, changed, &elements);
        }
        let invalidated = changed_rules.and_then(|change| {
            let rules = &change.rules;
            // ApplyRuleSetChanges is scoped. A shadow sheet containing
            // :host, ::slotted or another tree-scope selector cannot be
            // checked by the document-scope invalidator, but it also
            // cannot justify invalidating the entire document. Keep the
            // precise production matcher for document rules and confine
            // the compatibility fallback to each changed shadow scope.
            let document_root = document.Root();
            let document_rules = rules
                .iter()
                .filter(|(scope, _)| *scope == document_root)
                .map(|(_, rules)| rules.clone())
                .collect::<Vec<_>>();
            let shadow_scopes = rules
                .iter()
                .filter_map(|(scope, _)| (*scope != document_root).then_some(*scope))
                .collect::<HashSet<_>>();
            changed_sheets_trace.set("shadow_fallback_scopes", shadow_scopes.len() as f64);
            let mut invalidated = if document_rules.is_empty() {
                HashSet::new()
            } else {
                crate::rule_set_invalidation::InvalidateRuleSets(
                    context.matching,
                    &document_rules,
                    document,
                    &mut context.selectors.borrow_mut(),
                    &elements
                        .iter()
                        .copied()
                        .filter(|index| !context.dirty.contains(index))
                        .collect::<Vec<_>>(),
                )?
            };
            InvalidateChangedTreeScopes(document, &shadow_scopes, &mut invalidated);
            Some((invalidated, change))
        });
        if let Some((invalidated, change)) = invalidated {
            invalidated_count = invalidated.len();
            context.dirty.extend(invalidated);
            if change.old_sheets_changed {
                for &index in &elements {
                    if context.dirty.contains(&index) {
                        continue;
                    }
                    // The DOM adapter batches mutation facts. Losing a
                    // current selector match cannot revoke a committed
                    // old match, as mutation-time pending invalidation
                    // already protects it in Blink. Missing provenance
                    // must conservatively recalc; stable node IDs alone
                    // never prove that an old rule did not apply.
                    // An element with no committed ComputedStyle has
                    // no old rule effects to retain. Chromium still
                    // tests the changed RuleSets on that element, but
                    // does not manufacture a recalc for missing style.
                    let old_style = document.Query(index).style;
                    // A pure viewport media change has no selector-state
                    // mutation to preserve. The diff RuleSet above
                    // tested both the entering and leaving rules against
                    // every connected element, matching Blink's
                    // ApplyRuleSetChanges path. A missing Rechrom
                    // equality sidecar is therefore not evidence for a
                    // recalc. Keep the conservative old-match fallback
                    // only when DOM changes were batched with the rule
                    // change and the current tree cannot prove the old
                    // selector state by itself.
                    let missing_old_match = (!active.media_rule_sets_changed
                        || document.GetDirtyTraverser().HasNodeChanges())
                        && old_style.is_some()
                        && !context.matches.contains_key(&index);
                    let old_highlight = old_style
                        .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() })
                        .is_some_and(|style| {
                            style.HasAnyOfPseudoElementStyles(change.old_highlight_pseudos)
                        });
                    if missing_old_match || old_highlight {
                        missing_old_match_count += usize::from(context.dirty.insert(index));
                    }
                }
            }
        } else {
            let mut fallback_trace =
                trace_event::span("style_invalidation", "StyleEngine.InvalidateFallbackRules");
            fallback_trace.set("elements", elements.len() as f64);
            // Production RuleSet invalidation is the only retained
            // selector-feature proof. If it cannot represent this
            // sheet change, schedule one conservative scope recalc.
            // A second complete old/new selector match before that
            // recalc has no Chromium counterpart and doubles the hot
            // path on late stylesheet arrival.
            fallback_trace.set("full_scope", 1.0);
            context.InvalidateAll();
        }
        changed_sheets_trace.set(
            "dirty_before_changed_sheets",
            dirty_before_changed_sheets as f64,
        );
        changed_sheets_trace.set("invalidated", invalidated_count as f64);
        changed_sheets_trace.set(
            "missing_old_match_invalidated",
            missing_old_match_count as f64,
        );
        changed_sheets_trace.set("dirty_after_changed_sheets", context.dirty.len() as f64);
        trace_event::instant(
            "style_invalidation",
            "StyleChangedSheetInvalidationOutcome",
            &[
                ("dirty_before", dirty_before_changed_sheets as f64),
                ("invalidated", invalidated_count as f64),
                (
                    "missing_old_match_invalidated",
                    missing_old_match_count as f64,
                ),
                ("dirty_after", context.dirty.len() as f64),
            ],
        );
    }
}

// cpp: StyleEngine::ApplyRuleSetChanges(TreeScope&, ...). A changed shadow
// scope affects its own subtree and host/slotted subjects. Ancestor ::part
// rules can also reach nested scopes, so descendants of a changed scope are
// visited without widening the fallback to unrelated document elements.
fn InvalidateChangedTreeScopes(
    document: &StyleDocument,
    changed_scopes: &HashSet<usize>,
    targets: &mut HashSet<usize>,
) {
    if changed_scopes.is_empty() {
        return;
    }
    // StyleEngine::InvalidateSlottedElements (style_engine.cc) visits each
    // slot's flattened assigned nodes, never the whole document per scope.
    // The same subjects, gathered once for this batch: every connected
    // element under the tree scope of each slot it is (transitively)
    // assigned to.
    let mut slotted_by_scope: Option<HashMap<usize, Vec<usize>>> = None;
    for &scope in document.Traverse(document.Root(), StyleRelation::ActiveTreeScopes).AsSlice() {
        if scope == document.Root() {
            continue;
        }
        let mut ancestor_scope = Some(scope);
        let exposed_to_change = loop {
            let Some(candidate) = ancestor_scope else {
                break false;
            };
            if changed_scopes.contains(&candidate) {
                break true;
            }
            ancestor_scope = document
                .Traverse(candidate, StyleRelation::ShadowHost).First()
                .map(|host| document.TreeScopeRoot(host));
        };
        if !exposed_to_change {
            continue;
        }
        AddSubtree(document, scope, targets);
        if changed_scopes.contains(&scope) {
            if let Some(host) = document.Traverse(scope, StyleRelation::ShadowHost).First() {
                targets.insert(host);
            }
            let slotted = slotted_by_scope.get_or_insert_with(|| {
                let mut map: HashMap<usize, Vec<usize>> = HashMap::new();
                for candidate in ConnectedElements(document) {
                    let mut slot = document.Traverse(candidate, StyleRelation::AssignedSlot).First();
                    while let Some(current) = slot {
                        let scopes = map.entry(document.TreeScopeRoot(current)).or_default();
                        if scopes.last() != Some(&candidate) {
                            scopes.push(candidate);
                        }
                        slot = document.Traverse(current, StyleRelation::AssignedSlot).First();
                    }
                }
                map
            });
            if let Some(candidates) = slotted.get(&scope) {
                targets.extend(candidates.iter().copied());
            }
        }
    }
}
