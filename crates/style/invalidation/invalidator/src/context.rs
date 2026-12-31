// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Per-pass borrows, marks and the paths consumed by the recalc walk.
use super::*;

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
    pub(super) request: StyleInvalidationRequest<'a>,
    pub(super) dirty: HashSet<usize>,
    pub(super) incremental_style_candidates: HashSet<usize>,
    pub(super) animation_style_changes: HashSet<usize>,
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
