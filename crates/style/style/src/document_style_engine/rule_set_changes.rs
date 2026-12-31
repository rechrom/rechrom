// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::InvalidateForRuleSetChanges (style_engine.cc:2823-2865)
//! and ApplyRuleSetInvalidationForTreeScope (2502-2578).
use super::*;

/// Add recalc subjects for one change of active rules. Include subjects that
/// lost a rule, even when a simultaneous DOM mutation changed its match.
// Kept: StyleEngine::InvalidateForRuleSetChanges embedder service, default impl in style.
pub trait IRuleSetInvalidationEngine {
    fn InvalidateForRuleSetChanges(&self, context: &mut RuleSetInvalidationContext<'_>);

    /// Only the named document is detaching. Other frames may remain live.
    fn DidDetach(&self, _document: dom::Node) {}
}

#[derive(Default)]
pub struct RuleSetInvalidationEngine;

/// A batch can contain document rules, shadow scopes or both. The old sheet
/// owners remain live until the document commits the new active list.
pub struct RuleSetInvalidationContext<'a> {
    document: &'a Document,
    active: &'a ActiveStyleUpdate,
    previous_sheets: &'a [(Rc<CSSStyleSheet>, CascadeOrigin)],
    previous_scopes: &'a [Option<usize>],
    translated_rule_sets: &'a TrustedIdentityHashMap<(u64, u64), RetainedRuleSet>,
    typed_sheets:
        &'a TrustedIdentityHashMap<(u64, u64), Rc<crate::parsed_style_sheet::ParsedStyleSheet>>,
    selectors: &'a RefCell<SelectorDocumentState>,
    matches: &'a mut TrustedIdentityHashMap<usize, RetainedRuleSignature>,
    dirty: &'a mut HashSet<usize>,
}

impl<'a> RuleSetInvalidationContext<'a> {
    pub fn GetDocument(&self) -> &'a Document {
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
    pub fn ChangedTreeScopes(&self) -> impl Iterator<Item = dom::Node> + '_ {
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
                self.previous_sheets
                    .get(position)
                    .map(|(sheet, _)| sheet.as_ref()),
                self.active
                    .active_sheets
                    .get(position)
                    .map(|(sheet, _)| sheet.as_ref()),
            )
        })
    }

    /// Only add subjects. Earlier DOM invalidations must survive this pass.
    pub fn SetNeedsStyleRecalc(&mut self, element: dom::Element) {
        if let Some(index) = element
            .Index(self.document)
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

impl ActiveStyleUpdate {
    fn DocumentRulesChanged(&self) -> bool {
        self.rule_sets_changed && self.document_sheets_changed
    }
}

impl StyleInvalidationEngine {
    pub(super) fn InvalidateForRuleSetChanges(
        &self,
        context: &mut StyleInvalidationContext<'_>,
        dirty: &mut HashSet<usize>,
    ) {
        if !context.active.DocumentRulesChanged() && context.active.changed_tree_scopes.is_empty() {
            return;
        }
        self.rule_sets
            .InvalidateForRuleSetChanges(&mut RuleSetInvalidationContext {
                document: context.document,
                active: context.active,
                previous_sheets: context.active_sheets,
                previous_scopes: context.active_sheet_scopes,
                translated_rule_sets: context.translated_rule_sets,
                typed_sheets: context.typed_sheets,
                selectors: context.selectors,
                matches: context.matches,
                dirty,
            });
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
        for (position, (sheet, _)) in context.previous_sheets.iter().enumerate() {
            if changed.contains(&(sheet.Identity(), sheet.Revision())) {
                let scope = context
                    .previous_scopes
                    .get(position)
                    .copied()
                    .flatten()
                    .unwrap_or_else(|| document.Root());
                let typed = sheet
                    .ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
                    .or_else(|| {
                        context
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
                    if let Some(current) = context.translated_rule_sets.get(&key) {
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
        for (position, (sheet, _)) in active.active_sheets.iter().enumerate() {
            let key = (sheet.Identity(), sheet.Revision());
            if changed.contains(&key) && !media_diff_sheets.contains(&key) {
                let scope = active
                    .active_sheet_scopes
                    .get(position)
                    .copied()
                    .flatten()
                    .unwrap_or_else(|| document.Root());
                let typed = context.typed_sheets.get(&key)?;
                if typed.HasFunctionsOrMixins() {
                    return None;
                }
                let ruleset = context.translated_rule_sets.get(&key)?;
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

    fn InvalidateDocumentRules(context: &mut RuleSetInvalidationContext<'_>) {
        let document = context.document;
        let active = context.active;
        let mut changed_sheets_trace =
            browser_tracing::span("style_invalidation", "StyleEngine.InvalidateChangedSheets");
        let precise_changes = active.old_rule_sets.as_ref().and_then(|old_rules| {
            ChangedRuleSetSheetIdentities(
                context.previous_sheets,
                &active.active_sheets,
                old_rules,
                context.translated_rule_sets,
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
                    let old_style = document.ResolvedStyleFor(index);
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
                        || !document.StyleState().changes.is_empty())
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
                browser_tracing::span("style_invalidation", "StyleEngine.InvalidateFallbackRules");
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
        browser_tracing::instant(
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
