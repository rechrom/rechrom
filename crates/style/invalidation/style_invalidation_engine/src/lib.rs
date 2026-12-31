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
    Document,
};
use foundation::{AtomicString, TrustedIdentityHashMap};
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use style_invalidation::{
    pending_invalidations::PendingInvalidations,
    tree::{AddSubtree, ConnectedElement, ConnectedElements, FlatTreeStyleParentElement},
};
use style_match::{
    selector_bucket::SelectorBucket, selector_checker::IStyleRuleMatchingEngine,
    selector_document::SelectorDocumentState,
};
use style_model::{
    cascade_origin::CascadeOrigin,
    css_registry::{CSSModule, CSS_REGISTRY},
    css_selector::PseudoType,
};
use style_invalidation::dirty_path_visit_set::DirtyPathVisitSet;
use style_match::retained_rule_signature::RetainedRuleSignature;
use style_sheets::active_style_sheets::ActiveRuleSets;
type RetainedRuleSet = Rc<style_sheets::rule_set::RuleSet>;

mod dependencies;
mod invalidate_style;
mod relations;

pub use dependencies::{ContainerDependencies, InteractionInvalidation, SelectorDependencies};
pub use style_invalidation_traversal::{
    IInvalidationTraversalEngine, InvalidationTraversalContext, InvalidationTraversalEngine,
};
pub use style_rule_set_invalidation::{
    IRuleSetInvalidationEngine, InvalidationRuleSets, RuleSetChanges, RuleSetInvalidationContext,
    RuleSetInvalidationEngine,
};

/// Select recalc subjects after active sheet synchronization. The document
/// builds the traversal paths and restricts an EnsureComputedStyle request to
/// its missing ancestors. A retry receives a fresh context for the same DOM.
// Kept: StyleEngine::InvalidateStyle embedder service, default impl in style_invalidation_engine.
pub trait IStyleInvalidationEngine {
    fn InvalidateStyle(&self, context: &mut StyleInvalidationContext<'_>);

    /// Release any document-specific entries. Other frames can still be live.
    fn DidDetach(&self, _document: dom::Node) {}
}

/// Blink StyleEngine::InvalidateStyle (style_engine.cc:2448-2454).
/// Selects the affected scopes, schedules each batch and collects its marks.
pub struct StyleInvalidationEngine {
    traversal: Box<dyn IInvalidationTraversalEngine>,
    rule_sets: Box<dyn IRuleSetInvalidationEngine>,
}

impl StyleInvalidationEngine {
    pub fn new(
        traversal: Box<dyn IInvalidationTraversalEngine>,
        rule_sets: Box<dyn IRuleSetInvalidationEngine>,
    ) -> Self {
        Self {
            traversal,
            rule_sets,
        }
    }
}

impl Default for StyleInvalidationEngine {
    fn default() -> Self {
        Self::new(
            Box::new(InvalidationTraversalEngine),
            Box::new(RuleSetInvalidationEngine),
        )
    }
}

/// Changes computed by UpdateActiveStyle. Recalc keeps access to the
/// environment and signature decisions after invalidation has finished.
pub struct InvalidationChanges {
    pub rules: RuleSetChanges,
    pub viewport_only_environment_change: bool,
    pub font_features_changed: bool,
    pub registry_changed: bool,
    pub conservative_scope_invalidation: bool,
    /// Elements whose subtree may have changed @scope activation (an
    /// attribute or pseudo-state change while every scope selector is free
    /// of structural features); InvalidateStyle recalcs these subtrees.
    pub scope_subtree_roots: Vec<usize>,
    pub environment_changed: bool,
    pub all_dirty: bool,
    pub signature_context_unchanged: bool,
    pub ordinary_signature_complete: bool,
    pub dependencies: SelectorDependencies,
}

/// Per-pass borrows. The document owns retained state across updates and retries.
pub struct StyleInvalidationRequest<'a> {
    pub document: &'a Document,
    pub active: &'a InvalidationChanges,
    pub ensure_target: Option<usize>,
    pub sheets: InvalidationRuleSets<'a>,
    pub selectors: &'a RefCell<SelectorDocumentState>,
    pub matching: &'a dyn IStyleRuleMatchingEngine,
    pub interaction: &'a mut InteractionInvalidation,
    pub matches: &'a mut TrustedIdentityHashMap<usize, RetainedRuleSignature>,
    pub viewport_dependent_elements: &'a mut HashSet<usize>,
    pub container_dependencies: &'a mut [ContainerDependencies],
}

/// The embedder can mark elements but cannot replace document-owned state.
pub struct StyleInvalidationContext<'a> {
    request: StyleInvalidationRequest<'a>,
    dirty: HashSet<usize>,
    incremental_style_candidates: HashSet<usize>,
    animation_style_changes: HashSet<usize>,
}

impl<'a> StyleInvalidationContext<'a> {
    pub fn new(request: StyleInvalidationRequest<'a>) -> Self {
        Self {
            request,
            dirty: HashSet::new(),
            incremental_style_candidates: HashSet::new(),
            animation_style_changes: HashSet::new(),
        }
    }

    /// Includes the pending DOM changes recorded in Document::StyleState.
    pub fn GetDocument(&self) -> &'a Document {
        self.request.document
    }

    pub fn EnsureTarget(&self) -> Option<dom::Element> {
        self.request
            .ensure_target
            .and_then(|index| self.request.document.ElementHandle(index))
    }

    pub fn NeedsFullRecalc(&self) -> bool {
        self.request.active.all_dirty
    }

    /// Non-DOM sources that a DOM-only implementation must handle or
    /// conservatively widen to the whole document.
    pub fn HasDependencyChanges(&self) -> bool {
        self.request.active.rules.rule_sets_changed
            || self.request.active.environment_changed
            || !self.request.active.scope_subtree_roots.is_empty()
            || !self.request.active.rules.changed_tree_scopes.is_empty()
            || !self.request.interaction.nodes.is_empty()
            || !self.request.interaction.subtrees.is_empty()
            || !self.request.interaction.roots.entries().is_empty()
            || self
                .request
                .container_dependencies
                .iter()
                .any(|d| !d.invalidated.is_empty())
    }

    /// An ordinary recalc overrides an incremental or animation-only hint.
    /// Handles from another Document and removed elements have no effect.
    pub fn SetNeedsStyleRecalc(&mut self, element: dom::Element) {
        if let Some(index) = element
            .Index(self.request.document)
            .filter(|&i| ConnectedElement(self.request.document, i))
        {
            self.dirty.insert(index);
            self.incremental_style_candidates.remove(&index);
            self.animation_style_changes.remove(&index);
        }
    }

    pub fn InvalidateAll(&mut self) {
        AddSubtree(
            self.request.document,
            self.request.document.Root(),
            &mut self.dirty,
        );
        self.incremental_style_candidates.clear();
        self.animation_style_changes.clear();
    }
}

/// InvalidateStyle's result: the elements needing recalc and the marked
/// ancestor paths of the recalc walk.
pub struct StyleInvalidation {
    pub dirty: HashSet<usize>,
    pub visit: DirtyPathVisitSet,
    pub ensure_path: HashSet<usize>,
    pub incremental_style_candidates: HashSet<usize>,
    /// The elements whose only style change is their animation sample
    /// (Element::SetNeedsAnimationStyleRecalc sets the AnimationStyleChange
    /// bit only when no other style change is pending, element.cc:7349-7366;
    /// any other Node::SetNeedsStyleRecalc clears it, node.cc:1712-1716).
    pub animation_style_changes: HashSet<usize>,
}

impl StyleInvalidationContext<'_> {
    // Element::EnsureComputedStyle (element.cc:10249-10346) restricts the
    // request even when the chosen implementation invalidated every element.
    // Build the ancestor paths exactly once for the final set of subjects.
    pub fn Finish(self) -> StyleInvalidation {
        let Self {
            request:
                StyleInvalidationRequest {
                    document,
                    ensure_target,
                    ..
                },
            mut dirty,
            incremental_style_candidates,
            mut animation_style_changes,
            ..
        } = self;
        let mut ensure_path = HashSet::new();
        if let Some(target) = ensure_target {
            let mut ancestor = Some(target);
            while let Some(index) = ancestor {
                if document.ResolvedStyleFor(index).is_some() {
                    break;
                }
                ensure_path.insert(index);
                ancestor = FlatTreeStyleParentElement(document, index);
            }
            dirty.clear();
            dirty.extend(ensure_path.iter().copied());
            animation_style_changes.clear();
        }
        // ChildNeedsStyleRecalc equivalent: enter only paths to dirty elements;
        // inherited differences can extend traversal during style resolution.
        let mut visit = DirtyPathVisitSet::new(document.NodeCount());
        for &index in &dirty {
            let mut ancestor = Some(index);
            while let Some(index) = ancestor {
                if !visit.insert(index) {
                    break;
                }
                ancestor = FlatTreeStyleParentElement(document, index);
            }
            // Inactive fallback and unassigned light-DOM roots intentionally
            // have no flat-tree parent, but the single retained traversal must
            // still enter their DOM/shadow carrier path to resolve them from
            // initial style. Assigned nodes are reached through their slot.
            let mut carrier = Some(index);
            while let Some(index) = carrier {
                visit.insert(index);
                carrier = document
                    .AssignedSlot(index)
                    .or_else(|| document.ParentOrShadowHostElement(index));
            }
        }
        browser_tracing::instant(
            "style_invalidation",
            "StyleInvalidationOutcome",
            &[
                ("dirty_elements", dirty.len() as f64),
                ("visit_elements", visit.len() as f64),
            ],
        );
        StyleInvalidation {
            dirty,
            visit,
            ensure_path,
            incremental_style_candidates,
            animation_style_changes,
        }
    }
}

impl StyleInvalidationEngine {
    // cpp: style_engine.cc:2448-2454, pending_invalidations.cc:21-128.
    // Scheduling can set local and subtree bits even when the map stays empty.
    // Each caller supplies a fresh batch. Unvisited sets expire with it.
    fn InvalidatePending(
        &self,
        document: &Document,
        mut pending: PendingInvalidations,
        candidates: &mut HashSet<usize>,
    ) {
        self.traversal
            .Invalidate(&mut InvalidationTraversalContext::new(
                document,
                &mut pending,
            ));
        document.TakeStyleChanges(|index, change| {
            if change == StyleChangeType::SubtreeStyleChange {
                AddSubtree(document, index, candidates);
            } else {
                candidates.insert(index);
            }
        });
    }

    // cpp: style_engine.cc:2823-2865. Preserve DOM marks even when a sheet
    // replacement in this update has already removed their rule owners.
    fn InvalidateForRuleSetChanges(
        &self,
        context: &mut StyleInvalidationRequest<'_>,
        dirty: &mut HashSet<usize>,
    ) {
        let changes = &context.active.rules;
        if !changes.DocumentRulesChanged() && changes.changed_tree_scopes.is_empty() {
            return;
        }
        self.rule_sets
            .InvalidateForRuleSetChanges(&mut RuleSetInvalidationContext::new(
                context.document,
                changes,
                &context.sheets,
                context.selectors,
                context.matching,
                context.matches,
                dirty,
            ));
    }
}
