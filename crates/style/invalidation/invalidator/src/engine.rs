// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::InvalidateStyle (style_engine.cc:2448-2454).
use style_contracts::style_document::StyleNodeState;
use super::relations::{
    AddSubjectAndDescendants, InvalidateSlotAssignmentForChildren, InvalidateSlotAssignmentForNode,
};
use super::*;
use style_contracts::style_document::{StyleDirtyNode, StyleRelation};

/// Select recalc subjects after active sheet synchronization. The document
/// builds the traversal paths and restricts an EnsureComputedStyle request to
/// its missing ancestors. A retry receives a fresh context for the same DOM.
// Kept: StyleEngine::InvalidateStyle embedder service, default impl in invalidator.
pub trait IStyleInvalidationEngine {
    /// The document owns the per-sheet cache and merge order. Only a cache
    /// miss needs a scan. In quirks mode or after a CSSOM edit the selector
    /// text must be interpreted in this document's mode.
    fn SelectorDependencies(
        &self,
        document: &StyleDocument,
        owner: &(Rc<CSSStyleSheet>, CascadeOrigin),
        parsed: Option<&style_sheets::parsed_style_sheet::ParsedStyleSheet>,
    ) -> SelectorDependencies {
        match parsed {
            Some(parsed) => SelectorDependencies::ForParsedSheet(parsed),
            None => SelectorDependencies::ForSheets(document, std::slice::from_ref(owner)),
        }
    }

    fn InvalidateStyle(&self, context: &mut StyleInvalidationContext<'_>);

    /// Release any document-specific entries. Other frames can still be live.
    fn DidDetach(&self, _document: style_contracts::Node) {}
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

impl StyleInvalidationEngine {
    // cpp: style_engine.cc:2448-2454, pending_invalidations.cc:21-128.
    // Scheduling can set local and subtree bits even when the map stays empty.
    // Each caller supplies a fresh batch. Unvisited sets expire with it.
    fn InvalidatePending(
        &self,
        document: &StyleDocument,
        mut pending: PendingInvalidations,
        candidates: &mut HashSet<usize>,
    ) {
        self.traversal
            .Invalidate(&mut InvalidationTraversalContext::new(
                document,
                &mut pending,
            ));
        for (index, change) in document.GetDirtyTraverser().DrainStyleChanges() {
            if change == StyleChangeType::SubtreeStyleChange {
                AddSubtree(document, index, candidates);
            } else {
                candidates.insert(index);
            }
        }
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

impl InteractionInvalidation {
    // Element::CheckForEmptyStyleChange (element.cc:8029-8042) schedules
    // kPseudoEmpty on the parent. The compiled sets decide whether the
    // parent itself, its descendants or following siblings need recalc.
    fn ScheduleEmptyStateChange(&mut self, parent: usize) {
        let pseudo = PseudoType::kPseudoEmpty;
        self.roots
            .get_or_insert_with(pseudo, HashSet::new)
            .insert(parent);
    }
}

impl IStyleInvalidationEngine for StyleInvalidationEngine {
    fn DidDetach(&self, document: style_contracts::Node) {
        self.traversal.DidDetach(document);
        self.rule_sets.DidDetach(document);
    }

    fn InvalidateStyle(&self, pass: &mut StyleInvalidationContext<'_>) {
        let context = &mut pass.request;
        let document = context.document;
        let active = context.active;
        let active_sheets = context.sheets.active_sheets;
        let RuleSetChanges {
            old_rule_sets,
            sheet_changes,
            ..
        } = &active.rules;
        let &InvalidationChanges {
            viewport_only_environment_change,
            font_features_changed,
            registry_changed,
            conservative_scope_invalidation,
            ref scope_subtree_roots,
            environment_changed,
            all_dirty,
            signature_context_unchanged,
            ordinary_signature_complete,
            ref dependencies,
            ..
        } = active;
        // DOM invalidations were recorded while the previous active RuleSets
        // still owned their feature data. Keep those owners through this
        // batch, just as mutation-time PendingInvalidations do in Blink; sheet
        // synchronization may already have pruned their old revision keys.
        // New rules participate too when sheet and DOM changes are batched.
        // Only attribute/inline-style invalidation consults them, so collect
        // them when such a change is scheduled rather than on every update.
        let attribute_invalidation_rules = std::cell::OnceCell::new();
        let mut dirty = HashSet::new();
        let mut inline_dirty = HashSet::new();
        // Animation samples, kept apart until every other source has marked
        // its subjects (as inline_dirty is): an element no other source
        // dirtied is an animation style change.
        let mut animation_dirty = HashSet::new();
        let mut candidates = HashSet::new();
        let mut candidate_checks = 0;
        let mut incomplete_candidates = 0;
        let state = document.GetDirtyTraverser().ForRecalc(all_dirty);
        if !all_dirty {
            if viewport_only_environment_change {
                // LocalFrameView::ViewportSizeChanged marks only styles which
                // consumed viewport units. Media queries whose truth value did
                // not change keep their RuleSet and unrelated ComputedStyles.
                // Layout still receives the new containing-block constraint.
                context
                    .viewport_dependent_elements
                    .retain(|&index| ConnectedElement(document, index));
                dirty.extend(context.viewport_dependent_elements.iter().copied());
            }
            dirty.extend(state.DetachParentRecalcRoots().iter().copied());
            for &root in state.SubtreeStyleRecalcRoots() {
                AddSubtree(document, root, &mut dirty);
            }
            // @scope activation below an attribute / pseudo-state change
            // (UpdateActiveStyle's scope_subtree_roots).
            for &root in scope_subtree_roots {
                if document.Query(root).Has(StyleNodeState::Connected) {
                    AddSubtree(document, root, &mut dirty);
                }
            }
        }
        {
            let mut dom_invalidation =
                trace_event::span("style_invalidation", "StyleEngine.InvalidateDOMChanges");
            // Direct candidates by change kind, before the shared traversal: Children,
            // FinishedParsingChildren, AttributeValue, InlineStyle, Node /
            // ExportParts, EmptyState, other.
            let mut candidates_by_kind = [0usize; 7];
            // :empty roots scheduled and candidates added by nth (forward/backward)
            // ranges, first/last child, adjacent ranges, parent-subtree
            // fallback, :has().
            let mut children_sources = [0usize; 6];
            // Elements sent straight to recalc by :has() insertion/removal
            // invalidation and by the deferred FinishedParsingChildren
            // structural checks, and the :has() document-wide fallback
            // candidates (trace counters).
            let mut has_dirty = 0usize;
            let mut has_fallback = 0usize;
            let mut finished_parsing_dirty = 0usize;
            // Blink keeps one pending_invalidations_ map across DOM changes
            // (style_engine.cc:1535-1542,1797,1874,1928,1978,2448-2454).
            // Schedule before traversing so repeated anchors share their sets.
            // A scheduled batch can have local or subtree marks but no map entries.
            let mut pending = None;
            for target in state {
                let change = match target {
                    StyleDirtyNode::Recalc(index) => {
                        dirty.insert(index);
                        continue;
                    }
                    StyleDirtyNode::Change(change) => change,
                };
                let index = match *change {
                    StyleChange::PlaceholderShown(index)
                    | StyleChange::EmptyState(index)
                    | StyleChange::Directionality(index)
                    | StyleChange::PseudoSelection(index)
                    | StyleChange::Defined(index)
                    | StyleChange::Node(index)
                    | StyleChange::AttributeValue(index)
                    | StyleChange::ControlPseudo(index, _)
                    | StyleChange::UserAction(index, _)
                    | StyleChange::Dragged(index, _)
                    | StyleChange::ExportParts(index)
                    | StyleChange::InlineStyle(index)
                    | StyleChange::Animation(index)
                    | StyleChange::Resource(index)
                    | StyleChange::SubtreeStyleChange(index)
                    | StyleChange::Children(index)
                    | StyleChange::FinishedParsingChildren(index) => index,
                };
                // cpp: StyleEngine::ShouldSkipInvalidationFor. Removed nodes
                // cannot affect the active tree; their former parent's child
                // change remains independently recorded. Reinsertion supplies
                // its own inserted subtree invalidation.
                if !document.Query(index).Has(StyleNodeState::Connected) {
                    continue;
                }
                let candidates_before = candidates.len();
                let dirty_before = dirty.len();
                if {
                    static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    *ENV_SWITCH
                        .get_or_init(|| std::env::var_os("RECHROM_DEBUG_STYLE_RESOLVER").is_some())
                } {
                    let index = match *change {
                        StyleChange::PlaceholderShown(index)
                        | StyleChange::EmptyState(index)
                        | StyleChange::Directionality(index)
                        | StyleChange::PseudoSelection(index)
                        | StyleChange::Defined(index)
                        | StyleChange::Node(index)
                        | StyleChange::AttributeValue(index)
                        | StyleChange::ControlPseudo(index, _)
                        | StyleChange::UserAction(index, _)
                        | StyleChange::Dragged(index, _)
                        | StyleChange::ExportParts(index)
                        | StyleChange::InlineStyle(index)
                        | StyleChange::Animation(index)
                        | StyleChange::Resource(index)
                        | StyleChange::SubtreeStyleChange(index)
                        | StyleChange::Children(index)
                        | StyleChange::FinishedParsingChildren(index) => index,
                    };
                    let node = document.Query(index).node;
                    eprintln!(
                        "style invalidation {change:?} node_id={} tag={} id={} class={} connected={}",
                        node.Id(),
                        node.Name(),
                        node.FindAttribute("id").map_or("", |a| &a.value),
                        node.FindAttribute("class").map_or("", |a| &a.value),
                        document.Query(index).Has(StyleNodeState::Connected)
                    );
                }
                match *change {
                    StyleChange::PseudoSelection(index) => {
                        // LayoutSelection requests a local recalc as well as
                        // Element::PseudoStateChanged(kPseudoSelection). Keep
                        // all compiled descendant/sibling/relational feature
                        // data on the existing pseudo-invalidation path below.
                        dirty.insert(index);
                        context.interaction.PseudoStateChangedForElement(
                            document,
                            document.Query(index).node.Id(),
                            PseudoType::kPseudoSelection,
                        );
                    }
                    StyleChange::Directionality(index) => {
                        dirty.insert(index);
                        context.interaction.nodes.insert(document.Query(index).node.Id());
                        context
                            .interaction
                            .roots
                            .get_or_insert_with(PseudoType::kPseudoDir, HashSet::new)
                            .insert(index);
                    }
                    StyleChange::Defined(index) => {
                        dirty.insert(index);
                        context.interaction.nodes.insert(document.Query(index).node.Id());
                        context
                            .interaction
                            .roots
                            .get_or_insert_with(PseudoType::kPseudoDefined, HashSet::new)
                            .insert(index);
                    }
                    StyleChange::Dragged(index, has_layout) => {
                        // Element::SetDragged cc:8660-8674: when :-webkit-drag
                        // removed layout, clearing the flag must still restore
                        // style. Setting it on an already unlaid-out node does
                        // not force attachment.
                        if !has_layout {
                            if document.Query(index).Has(StyleNodeState::Dragged) {
                                continue;
                            }
                            let relational = context.selectors.borrow().ElementHasInvalidationFlag(
                                index, matching::selector_checker::ElementInvalidationFlag::ChildrenOrSiblingsAffectedByDrag,
                            );
                            if !relational {
                                context.interaction.nodes.insert(document.Query(index).node.Id());
                                continue;
                            }
                        }
                        context.interaction.RecordUserActionChange(
                            context.selectors,
                            context.sheets.rules,
                            document,
                            document.Query(index).node.Id(),
                            PseudoType::kPseudoDrag,
                        );
                    }
                    StyleChange::UserAction(index, state) => {
                        let pseudo = match state {
                            style_contracts::style_state::UserActionPseudoState::Hover => {
                                PseudoType::kPseudoHover
                            }
                            style_contracts::style_state::UserActionPseudoState::Active => {
                                PseudoType::kPseudoActive
                            }
                            style_contracts::style_state::UserActionPseudoState::Focus => {
                                PseudoType::kPseudoFocus
                            }
                            style_contracts::style_state::UserActionPseudoState::FocusVisible => {
                                PseudoType::kPseudoFocusVisible
                            }
                            style_contracts::style_state::UserActionPseudoState::FocusWithin => {
                                PseudoType::kPseudoFocusWithin
                            }
                        };
                        context.interaction.RecordUserActionChange(
                            context.selectors,
                            context.sheets.rules,
                            document,
                            document.Query(index).node.Id(),
                            pseudo,
                        );
                    }
                    StyleChange::ControlPseudo(index, state) => {
                        use style_contracts::style_state::ControlPseudoState;
                        let pseudo = match state {
                            ControlPseudoState::State => PseudoType::kPseudoState,
                            ControlPseudoState::Valid => PseudoType::kPseudoValid,
                            ControlPseudoState::Invalid => PseudoType::kPseudoInvalid,
                            ControlPseudoState::UserValid => PseudoType::kPseudoUserValid,
                            ControlPseudoState::UserInvalid => PseudoType::kPseudoUserInvalid,
                            ControlPseudoState::InRange => PseudoType::kPseudoInRange,
                            ControlPseudoState::OutOfRange => PseudoType::kPseudoOutOfRange,
                            ControlPseudoState::Paused => PseudoType::kPseudoPaused,
                            ControlPseudoState::Playing => PseudoType::kPseudoPlaying,
                            ControlPseudoState::Buffering => PseudoType::kPseudoBuffering,
                            ControlPseudoState::Stalled => PseudoType::kPseudoStalled,
                            ControlPseudoState::Muted => PseudoType::kPseudoMuted,
                            ControlPseudoState::Seeking => PseudoType::kPseudoSeeking,
                            ControlPseudoState::Default => PseudoType::kPseudoDefault,
                            ControlPseudoState::Open => PseudoType::kPseudoOpen,
                            ControlPseudoState::ActiveOption => PseudoType::kPseudoActiveOption,
                            ControlPseudoState::Filtered => PseudoType::kPseudoFiltered,
                            ControlPseudoState::HasDatalist => PseudoType::kPseudoHasDatalist,
                            ControlPseudoState::Indeterminate => PseudoType::kPseudoIndeterminate,
                            ControlPseudoState::TargetCurrent => PseudoType::kPseudoTargetCurrent,
                            ControlPseudoState::TargetBefore => PseudoType::kPseudoTargetBefore,
                            ControlPseudoState::TargetAfter => PseudoType::kPseudoTargetAfter,
                        };
                        // A ::scroll-marker's own state change restyles the
                        // PseudoElement, which Element::RecalcOwnStyle's
                        // UpdatePseudoElement reaches from its originating
                        // element (element.cc:5406-5407); Rechrom resolves
                        // the pseudo there.
                        let mut index = index;
                        while let Some(facts) = document.Query(index).PseudoElementFacts() {
                            index = facts.originating_element;
                        }
                        dirty.insert(index);
                        context.interaction.nodes.insert(document.Query(index).node.Id());
                        context
                            .interaction
                            .roots
                            .get_or_insert_with(pseudo, HashSet::new)
                            .insert(index);
                    }
                    StyleChange::PlaceholderShown(index) => {
                        dirty.insert(index);
                        context.interaction.nodes.insert(document.Query(index).node.Id());
                        context
                            .interaction
                            .roots
                            .get_or_insert_with(PseudoType::kPseudoPlaceholderShown, HashSet::new)
                            .insert(index);
                    }
                    StyleChange::EmptyState(parent) => {
                        use matching::selector_checker::ElementInvalidationFlag as E;
                        let empty = context
                            .selectors
                            .borrow()
                            .ElementHasInvalidationFlag(parent, E::StyleAffectedByEmpty);
                        if empty {
                            context.interaction.ScheduleEmptyStateChange(parent);
                            if dependencies.has {
                                let step = dirty.len();
                                let fallback_step = candidates.len();
                                Self::InvalidateHasAncestors(
                                    &mut pending,
                                    context,
                                    parent,
                                    false,
                                    &mut dirty,
                                    &mut candidates,
                                );
                                has_dirty += dirty.len() - step;
                                has_fallback += candidates.len() - fallback_step;
                            }
                        }
                    }
                    StyleChange::AttributeValue(index) => {
                        if Self::UnobservedAttributeChange(document, index, dependencies) {
                            continue;
                        }
                        dirty.insert(index);
                        if document.Query(index).node.IsHTMLElement("body")
                            && document
                                .GetDirtyTraverser()
                                .AttributeChanges()
                                .get(&index)
                                .is_some_and(|change| {
                                    change.names.iter().any(|name| {
                                        matches!(name.as_str(), "link" | "vlink" | "alink")
                                    })
                                })
                        {
                            // HTMLBodyElement::ParseAttribute updates the
                            // document TextLinkColors owner and schedules a
                            // subtree recalc because every anchor may change.
                            AddSubtree(document, index, &mut dirty);
                        }
                        if document.Query(index).node.IsHTMLElement("table")
                            && document
                                .GetDirtyTraverser()
                                .AttributeChanges()
                                .get(&index)
                                .is_some_and(|change| {
                                    change.names.iter().any(|name| {
                                        matches!(
                                            name.as_str(),
                                            "cellpadding"
                                                | "border"
                                                | "bordercolor"
                                                | "rules"
                                                | "frame"
                                        )
                                    })
                                })
                        {
                            // HTMLTableElement::SetNeedsTableStyleRecalc:
                            // shared cell presentation style changed.
                            AddSubtree(document, index, &mut dirty);
                        }
                        InvalidateSlotAssignmentForNode(document, index, &mut dirty);
                        // HTML href changes also change link pseudo states,
                        // independently of CSS [href] attribute dependencies.
                        if document
                            .GetDirtyTraverser()
                            .AttributeChanges()
                            .get(&index)
                            .is_some_and(|change| change.names.contains("href"))
                            && matches!(document.Query(index).node.Name(), "a" | "area" | "link")
                        {
                            context.interaction.nodes.insert(document.Query(index).node.Id());
                            for pseudo in [
                                PseudoType::kPseudoAnyLink,
                                PseudoType::kPseudoWebkitAnyLink,
                                PseudoType::kPseudoLink,
                                PseudoType::kPseudoVisited,
                            ] {
                                context
                                    .interaction
                                    .roots
                                    .get_or_insert_with(pseudo, HashSet::new)
                                    .insert(index);
                            }
                        }
                        if !Self::ScheduleAttributeInvalidations(
                            &mut pending,
                            document,
                            index,
                            attribute_invalidation_rules
                                .get_or_init(|| {
                                    AttributeInvalidationRuleSets(
                                        context.sheets.rules,
                                        active_sheets,
                                        old_rule_sets.as_deref(),
                                    )
                                })
                                .as_deref(),
                        ) {
                            Self::InvalidateRelations(
                                &mut pending,
                                context,
                                index,
                                dependencies,
                                &mut candidates,
                            );
                        } else if dependencies.has
                            && Self::NeedsHasInvalidationForChange(
                                document,
                                index,
                                false,
                                attribute_invalidation_rules
                                    .get()
                                    .and_then(|r| r.as_deref()),
                            )
                        {
                            Self::InvalidateHasForAttribute(
                                &mut pending,
                                context,
                                index,
                                &mut candidates,
                            );
                        }
                    }
                    StyleChange::Node(index) => {
                        dirty.insert(index);
                        InvalidateSlotAssignmentForNode(document, index, &mut dirty);
                        Self::InvalidateRelations(
                            &mut pending,
                            context,
                            index,
                            dependencies,
                            &mut candidates,
                        );
                    }
                    StyleChange::ExportParts(index) => {
                        dirty.insert(index);
                        Self::InvalidateRelations(
                            &mut pending,
                            context,
                            index,
                            dependencies,
                            &mut candidates,
                        );
                        // cpp: style_engine.cc:2041-2056. Blink schedules the
                        // global part invalidation set on the host. In this
                        // retained owner, that is the attached shadow subtree
                        // whose elements can be forwarded through this map.
                        if dependencies.part {
                            if let Some(shadow_root) = document.Traverse(index, StyleRelation::ShadowRoot).First() {
                                AddSubtree(document, shadow_root, &mut dirty);
                            }
                        }
                    }
                    StyleChange::InlineStyle(index) => {
                        if state.IndependentInlineStyles().contains(&index) {
                            inline_dirty.insert(index);
                        } else {
                            dirty.insert(index);
                        }
                        if dependencies.inline_selector {
                            // Attribute selectors can upgrade this subject to a
                            // full recalc; compare their retained signature too.
                            candidates.insert(index);
                            if !Self::ScheduleAttributeInvalidations(
                                &mut pending,
                                document,
                                index,
                                attribute_invalidation_rules
                                    .get_or_init(|| {
                                        AttributeInvalidationRuleSets(
                                            context.sheets.rules,
                                            active_sheets,
                                            old_rule_sets.as_deref(),
                                        )
                                    })
                                    .as_deref(),
                            ) {
                                Self::InvalidateRelations(
                                    &mut pending,
                                    context,
                                    index,
                                    dependencies,
                                    &mut candidates,
                                );
                            } else if dependencies.has
                                && Self::NeedsHasInvalidationForChange(
                                    document,
                                    index,
                                    true,
                                    attribute_invalidation_rules
                                        .get()
                                        .and_then(|r| r.as_deref()),
                                )
                            {
                                // The style attribute reaches :has() as any
                                // attribute does (StyleEngine::
                                // AttributeChangedForElement ->
                                // InvalidateAncestorsOrSiblingsAffectedByHas),
                                // gated by
                                // RuleInvalidationData::NeedsHasInvalidationForAttribute.
                                Self::InvalidateHasForAttribute(
                                    &mut pending,
                                    context,
                                    index,
                                    &mut candidates,
                                );
                            }
                        }
                    }
                    StyleChange::Animation(index) => {
                        animation_dirty.insert(index);
                    }
                    // Chromium's StyleFetchedImage observes its mutable
                    // ImageResourceContent in place. Rechrom publishes an
                    // immutable fetched-image snapshot across this package
                    // boundary, so replace only the affected paint client when
                    // the resource owner publishes its id, geometry or error.
                    StyleChange::Resource(index) => {
                        dirty.insert(index);
                    }
                    // The subtree itself is marked from subtree_style_recalc_roots.
                    StyleChange::SubtreeStyleChange(index) => {
                        dirty.insert(index);
                    }
                    StyleChange::FinishedParsingChildren(parent) => {
                        // cpp: Element::DidFinishParsingChildren ->
                        // ContainerNode::CheckForSiblingStyleChanges(
                        // kFinishedParsingChildren, nullptr, lastChild(),
                        // nullptr) (container_node.cc:1664-1730). With no
                        // element after the change only the backward
                        // positional (ScheduleNthPseudoInvalidations) and
                        // :last-child / :only-child checks apply; they were
                        // false while the parent was still parsing
                        // (selector_checker.cc:2356-2496).
                        use matching::selector_checker::ContainerInvalidationFlag as C;
                        let selectors = context.selectors.borrow();
                        let affected = |flag| selectors.ContainerHasInvalidationFlag(parent, flag);
                        let backward = affected(C::ChildrenAffectedByBackwardPositionalRules);
                        let last = affected(C::ChildrenAffectedByLastChildRules);
                        drop(selectors);
                        let children = document.Traverse(parent, StyleRelation::Children);
                        let children = children.AsSlice();
                        if backward {
                            // The nth invalidation set reaches every child
                            // whose reverse index the parse completed. The
                            // set marks those children for recalc
                            // (SetNeedsStyleRecalc); their
                            // descendants, which Chromium reaches only through
                            // the set's descendant features, stay candidates.
                            for &child in children {
                                if document.Query(child).node.Type() == DOMNodeType::kElement {
                                    finished_parsing_dirty += AddSubjectAndDescendants(
                                        document,
                                        child,
                                        &mut dirty,
                                        &mut candidates,
                                    );
                                }
                            }
                        } else if last {
                            // CheckForSiblingStyleChanges: only a last child
                            // that is AffectedByLastChildRules.
                            if let Some(&last_element) = children
                                .iter()
                                .rev()
                                .find(|&&child| document.Query(child).node.Type() == DOMNodeType::kElement)
                                .filter(|&&last_element| {
                                    context.selectors.borrow().ElementHasInvalidationFlag(
                                        last_element,
                                        matching::selector_checker::ElementInvalidationFlag::AffectedByLastChildRules,
                                    )
                                })
                            {
                                // PseudoStateChanged(kPseudoLastChild) marks
                                // the element itself for recalc.
                                finished_parsing_dirty += AddSubjectAndDescendants(
                                    document,
                                    last_element,
                                    &mut dirty,
                                    &mut candidates,
                                );
                            }
                        }
                    }
                    StyleChange::Children(parent) => {
                        use matching::selector_checker::{
                            ContainerInvalidationFlag as C, ElementInvalidationFlag as E,
                        };
                        let selectors = context.selectors.borrow();
                        let affected = |flag| selectors.ContainerHasInvalidationFlag(parent, flag);
                        let forward = affected(C::ChildrenAffectedByForwardPositionalRules);
                        let backward = affected(C::ChildrenAffectedByBackwardPositionalRules);
                        let first = affected(C::ChildrenAffectedByFirstChildRules);
                        let last = affected(C::ChildrenAffectedByLastChildRules);
                        let adjacent = affected(C::ChildrenAffectedByDirectAdjacentRules)
                            || affected(C::ChildrenAffectedByIndirectAdjacentRules);
                        let empty =
                            selectors.ElementHasInvalidationFlag(parent, E::StyleAffectedByEmpty);
                        drop(selectors);
                        if empty {
                            context.interaction.ScheduleEmptyStateChange(parent);
                            children_sources[0] += 1;
                        }
                        InvalidateSlotAssignmentForChildren(document, parent, &mut dirty);
                        let element_flag = |element, flag| {
                            context
                                .selectors
                                .borrow()
                                .ElementHasInvalidationFlag(element, flag)
                        };
                        // The new first / last children whose
                        // Element::PseudoStateChanged(kPseudoFirstChild /
                        // kPseudoLastChild, kPseudoOnlyChild) runs below.
                        let mut child_position_changes = Vec::new();
                        // cpp: ContainerNode::CheckForSiblingStyleChanges.
                        // End insertion/removal has no succeeding sibling, so
                        // forward positional and adjacent rules cannot change
                        // existing siblings. Preserve that boundary fact.
                        if let Some(Some(boundaries)) = state.ChildChangeBoundaries().get(&parent) {
                            for boundary in boundaries {
                                let siblings = document.Traverse(parent, StyleRelation::Children);
                                let siblings = siblings.AsSlice();
                                // cpp: StyleEngine::ScheduleNthPseudoInvalidations.
                                // Visit only the sibling range whose index or
                                // reverse index changed. A positional ancestor
                                // may affect descendants, so each range root is
                                // traversed without widening to the parent.
                                let step = candidates.len();
                                if forward {
                                    if let Some(after) = boundary.after {
                                        if let Some(position) =
                                            siblings.iter().position(|&index| index == after)
                                        {
                                            for &sibling in &siblings[position..] {
                                                AddSubtree(document, sibling, &mut candidates);
                                            }
                                        }
                                    }
                                }
                                if backward {
                                    if let Some(before) = boundary.before {
                                        if let Some(position) =
                                            siblings.iter().position(|&index| index == before)
                                        {
                                            for &sibling in &siblings[..=position] {
                                                AddSubtree(document, sibling, &mut candidates);
                                            }
                                        }
                                    }
                                }
                                children_sources[1] += candidates.len() - step;
                                let step = candidates.len();
                                // cpp: ContainerNode::CheckForSiblingStyleChanges
                                // (container_node.cc:1696-1709) reaches the new
                                // first / last child only when that element
                                // itself is AffectedByFirstChildRules /
                                // AffectedByLastChildRules, and calls
                                // Element::PseudoStateChanged on it: its
                                // :first-child / :last-child / :only-child
                                // invalidation sets are scheduled on it
                                // (StyleEngine::PseudoStateChangedForElement,
                                // style_engine.cc:1982-2021), not its whole
                                // subtree.
                                if first && boundary.before.is_none() {
                                    if let Some(after) = boundary.after.filter(|&after| {
                                        element_flag(after, E::AffectedByFirstChildRules)
                                    }) {
                                        child_position_changes
                                            .push((after, PseudoType::kPseudoFirstChild));
                                    }
                                }
                                if last && boundary.after.is_none() {
                                    if let Some(before) = boundary.before.filter(|&before| {
                                        element_flag(before, E::AffectedByLastChildRules)
                                    }) {
                                        child_position_changes
                                            .push((before, PseudoType::kPseudoLastChild));
                                    }
                                }
                                children_sources[2] += candidates.len() - step;
                                let step = candidates.len();
                                if adjacent {
                                    if let Some(after) = boundary.after {
                                        if let Some(position) =
                                            siblings.iter().position(|&i| i == after)
                                        {
                                            for &sibling in &siblings[position..] {
                                                AddSubtree(document, sibling, &mut candidates);
                                            }
                                        }
                                    }
                                }
                                children_sources[3] += candidates.len() - step;
                            }
                        } else if forward || backward || first || last || adjacent {
                            // Only a slot's flat-tree child change records no
                            // boundary (RecordNonAppendChildrenChange(slot,
                            // None)); every DOM insertion/removal carries one.
                            let step = candidates.len();
                            AddSubtree(document, parent, &mut candidates);
                            children_sources[4] += candidates.len() - step;
                        }
                        // Element::PseudoStateChanged(kPseudoFirstChild /
                        // kPseudoLastChild) and (kPseudoOnlyChild): the element
                        // recalcs, and the interaction pass below schedules
                        // the pseudo's descendant and sibling invalidation
                        // sets on it, as for any other pseudo-state change.
                        for (element, pseudo) in child_position_changes {
                            let id = document.Query(element).node.Id();
                            context.interaction.nodes.insert(id);
                            for pseudo in [pseudo, PseudoType::kPseudoOnlyChild] {
                                context
                                    .interaction
                                    .roots
                                    .get_or_insert_with(pseudo, HashSet::new)
                                    .insert(element);
                            }
                        }
                        if trace_event::enabled() {
                            trace_event::instant(
                                "style_invalidation",
                                "StyleChildrenInvalidation",
                                &[
                                    ("parent_id", document.Query(parent).node.Id() as f64),
                                    ("forward", forward as u8 as f64),
                                    ("backward", backward as u8 as f64),
                                    ("first", first as u8 as f64),
                                    ("last", last as u8 as f64),
                                    ("adjacent", adjacent as u8 as f64),
                                    ("empty", empty as u8 as f64),
                                    ("candidates", candidates.len() as f64),
                                ],
                            );
                        }
                        // cpp: ScheduleInvalidationsForHasPseudoAffectedByInsertion
                        // marks the affected :has() elements for recalc
                        // (SetNeedsStyleRecalc via the :has() invalidation),
                        // without re-matching them first: they go straight
                        // to dirty. The document-wide fallback is counted
                        // apart (has_fallback).
                        if dependencies.has {
                            let step = dirty.len();
                            let fallback_step = candidates.len();
                            // An inserted or removed element whose subtree
                            // names no :has() argument feature leaves the
                            // :has() anchors alone, or reaches only the
                            // AffectedByPseudoInHas ones
                            // (style_engine.cc:2304-2423). A parent whose
                            // :empty state is read keeps the ordinary walk:
                            // Element::CheckForEmptyStyleChange reports its
                            // PseudoStateChanged(kPseudoEmpty) to the :has()
                            // anchors too (element.cc, style_engine.cc:
                            // 1982-2009).
                            let pseudo_only = if empty {
                                Some(false)
                            } else {
                                self.HasInvalidationForChildrenChange(
                                    context,
                                    parent,
                                    state.HasChangedChildren().get(&parent),
                                    attribute_invalidation_rules
                                        .get_or_init(|| {
                                            AttributeInvalidationRuleSets(
                                                context.sheets.rules,
                                                active_sheets,
                                                old_rule_sets.as_deref(),
                                            )
                                        })
                                        .as_deref(),
                                )
                            };
                            if let Some(pseudo_only) = pseudo_only {
                                Self::InvalidateHasAncestors(
                                    &mut pending,
                                    context,
                                    parent,
                                    pseudo_only,
                                    &mut dirty,
                                    &mut candidates,
                                );
                            }
                            has_dirty += dirty.len() - step;
                            has_fallback += candidates.len() - fallback_step;
                            children_sources[5] += candidates.len() - fallback_step;
                        }
                    }
                }
                candidates_by_kind[match *change {
                    StyleChange::Children(_) => 0,
                    StyleChange::FinishedParsingChildren(_) => 1,
                    StyleChange::AttributeValue(_) => 2,
                    StyleChange::InlineStyle(_) => 3,
                    StyleChange::Node(_) | StyleChange::ExportParts(_) => 4,
                    StyleChange::EmptyState(_) => 5,
                    _ => 6,
                }] += candidates.len().saturating_sub(candidates_before);
                if trace_event::enabled()
                    && (candidates.len() != candidates_before || dirty.len() != dirty_before)
                {
                    let index = match *change {
                        StyleChange::PlaceholderShown(index)
                        | StyleChange::EmptyState(index)
                        | StyleChange::Directionality(index)
                        | StyleChange::PseudoSelection(index)
                        | StyleChange::Defined(index)
                        | StyleChange::Node(index)
                        | StyleChange::AttributeValue(index)
                        | StyleChange::ControlPseudo(index, _)
                        | StyleChange::UserAction(index, _)
                        | StyleChange::Dragged(index, _)
                        | StyleChange::ExportParts(index)
                        | StyleChange::InlineStyle(index)
                        | StyleChange::Animation(index)
                        | StyleChange::Resource(index)
                        | StyleChange::SubtreeStyleChange(index)
                        | StyleChange::Children(index)
                        | StyleChange::FinishedParsingChildren(index) => index,
                    };
                    let node = document.Query(index).node;
                    let attributes = state.AttributeChanges().get(&index);
                    trace_event::instant_with_text(
                        "style_invalidation",
                        "StyleChangeInvalidation",
                        &format!(
                            "{change:?} tag={} id={} attrs={:?}",
                            node.Name(),
                            node.FindAttribute("id").map_or("", |a| &a.value),
                            attributes.map(|a| &a.names)
                        ),
                        &[
                            ("node_id", node.Id() as f64),
                            ("candidates_before", candidates_before as f64),
                            ("candidates_after", candidates.len() as f64),
                            (
                                "candidates_added",
                                candidates.len().saturating_sub(candidates_before) as f64,
                            ),
                            (
                                "dirty_added",
                                dirty.len().saturating_sub(dirty_before) as f64,
                            ),
                        ],
                    );
                }
            }
            if let Some(mut pending) = pending {
                let sources = pending.GetPendingInvalidationMap().len();
                let before = candidates.len();
                self.InvalidatePending(document, pending, &mut candidates);
                trace_event::instant(
                    "style_invalidation",
                    "StyleDOMInvalidationBatch",
                    &[
                        ("pending_nodes", sources as f64),
                        ("candidates_added", (candidates.len() - before) as f64),
                    ],
                );
            }
            // A span or instant records at most eight fields.
            dom_invalidation.set("changes", state.Notifications().len() as f64);
            dom_invalidation.set("dirty", dirty.len() as f64);
            for (name, count) in [
                "candidates_children",
                "candidates_finished_parsing",
                "candidates_attribute",
                "candidates_inline_style",
                "candidates_node",
                "candidates_other",
            ]
            .into_iter()
            .zip([
                candidates_by_kind[0],
                candidates_by_kind[1],
                candidates_by_kind[2],
                candidates_by_kind[3],
                candidates_by_kind[4],
                candidates_by_kind[5] + candidates_by_kind[6],
            ]) {
                dom_invalidation.set(name, count as f64);
            }
            trace_event::instant(
                "style_invalidation",
                "StyleChildrenCandidateSources",
                &[
                    ("empty_roots", children_sources[0] as f64),
                    ("nth_ranges", children_sources[1] as f64),
                    ("first_last", children_sources[2] as f64),
                    ("adjacent_ranges", children_sources[3] as f64),
                    ("parent_fallback", children_sources[4] as f64),
                    ("has_fallback", children_sources[5] as f64),
                ],
            );
            trace_event::instant(
                "style_invalidation",
                "StyleDirectRecalcSources",
                &[
                    ("has_dirty", has_dirty as f64),
                    ("has_fallback_candidates", has_fallback as f64),
                    ("finished_parsing_dirty", finished_parsing_dirty as f64),
                ],
            );
        }
        if !all_dirty {
            for &index in state.InsertedStyleSubtrees() {
                AddSubtree(document, index, &mut dirty);
            }
            // Run after DOM invalidation so a simultaneous sheet replacement
            // cannot discard targets selected using the previous RuleSets.
            self.InvalidateForRuleSetChanges(context, &mut dirty);
            for id in &context.interaction.subtrees {
                if let Some(node) = document
                    .FindNodeById(*id)
                    .filter(|&node| ConnectedElement(document, node))
                {
                    AddSubtree(document, node, &mut dirty);
                }
            }
            // A relational pseudo can invalidate only siblings, with no
            // local style change on the element whose state changed.
            if !context.interaction.nodes.is_empty()
                || !context.interaction.roots.entries().is_empty()
            {
                // RuleSet's compiled features select relational subjects.
                // Local user-action state was compared through the production
                // selector backend above; unrelated elements keep their style
                // even when a sheet cannot certify a complete match signature.
                let candidates_before_interaction = candidates.len();
                let mut buckets = Vec::new();
                let mut whole_scope = false;
                let mut pending =
                    style_invalidation::pending_invalidations::PendingInvalidations::default();
                for (sheet, _) in active_sheets.iter() {
                    let Some(rules) = context.sheets.rules.RuleSetForSheet(sheet) else {
                        whole_scope = true;
                        continue;
                    };
                    for (pseudo, roots) in context.interaction.roots.entries() {
                        let Some(set) = rules.Features().pseudo_state_invalidation.get(pseudo)
                        else {
                            continue;
                        };
                        let unscoped_descendants =
                            !rules.Features().scope_pseudo_states.contains(pseudo)
                                && !rules
                                    .Features()
                                    .non_descendant_pseudo_states
                                    .contains(pseudo);
                        if unscoped_descendants {
                            assert!(
                                set.borrow().IsDescendantInvalidationSet()
                                    && !set.borrow().InvalidatesNth()
                            );
                            // cpp: StyleEngine::PseudoStateChangedForElement
                            // (style_engine.cc:1982-2021) ->
                            // RuleFeatureSet::CollectInvalidationSetsForPseudoClass
                            // -> PendingInvalidations::ScheduleInvalidationSetsForNode:
                            // the descendant and sibling sets are scheduled on
                            // the changed element. WholeSubtreeInvalid belongs to
                            // this changed element, never to the complete
                            // document.
                            let lists = style_invalidation::invalidation_set::InvalidationLists {
                                descendants: vec![set.clone()],
                                siblings: rules
                                    .Features()
                                    .pseudo_sibling_invalidation
                                    .get(pseudo)
                                    .cloned()
                                    .into_iter()
                                    .collect(),
                            };
                            for &root in roots {
                                pending.ScheduleInvalidationSetsForNode(&lists, root, document);
                            }
                            continue;
                        }
                        let set = set.borrow();
                        // A relational selector (e.g. :has(:empty)) can
                        // require a subject scan for the same pseudo that
                        // another rule uses locally. The scan's buckets do
                        // not represent InvalidatesSelf (pending_invalidations.cc).
                        if set.InvalidatesSelf() {
                            candidates.extend(roots.iter().copied());
                        }
                        whole_scope |= set.WholeSubtreeInvalid();
                        buckets.extend(set.Ids().into_iter().map(|s| SelectorBucket::Id(s.Utf8())));
                        buckets.extend(
                            set.Classes()
                                .into_iter()
                                .map(|s| SelectorBucket::Class(s.Utf8())),
                        );
                        buckets.extend(
                            set.Attributes()
                                .into_iter()
                                .map(|s| SelectorBucket::Attribute(s.Utf8())),
                        );
                        buckets.extend(
                            set.TagNames()
                                .into_iter()
                                .map(|s| SelectorBucket::Tag(s.Utf8())),
                        );
                        buckets.extend(
                            set.CustomPseudoNames()
                                .into_iter()
                                .map(|s| SelectorBucket::CustomPseudo(s.Utf8())),
                        );
                    }
                }
                self.InvalidatePending(document, pending, &mut candidates);
                let set_candidates = candidates.len() - candidates_before_interaction;
                // Only a sheet without a RuleSet, a scoped pseudo-class or a
                // selector neither set reaches (shadow part/slot, :has(),
                // nth, a nested sibling combinator) keeps the conservative
                // subject-feature scan; every other pseudo change stays on the
                // set-based route above and never walks the document.
                if whole_scope || !buckets.is_empty() {
                    let quirks = document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks;
                    for index in ConnectedElements(document) {
                        if whole_scope
                            || buckets
                                .iter()
                                .any(|bucket| bucket.Matches(document, index, quirks))
                        {
                            candidates.insert(index);
                        }
                    }
                }
                // Element's own computed style/control state must be refreshed
                // even when its ordinary matched-rule signature is equal.
                for &id in &context.interaction.nodes {
                    if let Some(index) = document
                        .FindNodeById(id)
                        .filter(|&index| ConnectedElement(document, index))
                    {
                        dirty.insert(index);
                    }
                }
                if trace_event::enabled() {
                    // Attribute only this pass's own candidates: the running
                    // total also holds the DOM, sheet and :has candidates.
                    let mut pseudos = String::new();
                    for (pseudo, _) in context.interaction.roots.entries() {
                        if !pseudos.is_empty() {
                            pseudos.push(',');
                        }
                        pseudos.push_str(&format!("{pseudo:?}"));
                    }
                    trace_event::instant_with_text(
                        "style_invalidation",
                        "StyleInteractionInvalidation",
                        &pseudos,
                        &[
                            ("whole_scope", whole_scope as u8 as f64),
                            ("buckets", buckets.len() as f64),
                            ("candidates_before", candidates_before_interaction as f64),
                            ("set_candidates", set_candidates as f64),
                            (
                                "scan_candidates",
                                (candidates.len() - candidates_before_interaction - set_candidates)
                                    as f64,
                            ),
                            ("candidates", candidates.len() as f64),
                            ("nodes", context.interaction.nodes.len() as f64),
                        ],
                    );
                }
            }
            let mut candidates_trace =
                trace_event::span("style_invalidation", "StyleEngine.InvalidateCandidates");
            candidates_trace.set("candidates", candidates.len() as f64);
            let mut skipped_dirty = 0usize;
            let mut skipped_disconnected = 0usize;
            let dirty_before_candidates = dirty.len();
            // cpp: StyleInvalidator::Invalidate marks every element an
            // invalidation reaches with SetNeedsStyleRecalc; StyleRecalc then
            // resolves it once. Rechrom used to re-match each candidate
            // first (CandidateRequiresRecalc's retained-signature prepass), but
            // on real pages that prepass reported a change for every element
            // it ran on (r35 trace: prepass_changed == prepass over ~2900
            // elements, ~460 rules each) and only doubled rule matching.
            // Candidates now go straight to recalc; the resolver's
            // MatchedPropertiesCache and the style difference keep unchanged
            // styles cheap and invisible downstream.
            for index in candidates {
                // StyleInvalidator::CheckInvalidationSetsAgainstElement skips
                // an element already marked for recalc
                // (Element::NeedsStyleRecalc); a removed node never reaches it
                // (StyleEngine::ShouldSkipInvalidationFor).
                if dirty.contains(&index) {
                    skipped_dirty += 1;
                    continue;
                }
                if !ConnectedElement(document, index) {
                    skipped_disconnected += 1;
                    continue;
                }
                candidate_checks += 1;
                incomplete_candidates += usize::from(
                    context
                        .matches
                        .get(&index)
                        .is_some_and(|signature| !signature.complete),
                );
                dirty.insert(index);
            }
            candidates_trace.set("candidate_checks", candidate_checks as f64);
            candidates_trace.set(
                "recalc_from_candidates",
                dirty.len().saturating_sub(dirty_before_candidates) as f64,
            );
            candidates_trace.set("skipped_dirty", skipped_dirty as f64);
            candidates_trace.set("skipped_disconnected", skipped_disconnected as f64);
        }
        // cpp: StyleRecalcChange::RecalcContainerQueryDependent and
        // ShouldUpdatePseudoElement. Keep container-dependent subjects in the
        // retained traversal when DOM/style changes can affect container
        // selection or computed query values. Other elements are not dirtied
        // merely because a sheet contains @container. A size/state publication
        // starts at its owning container and reaches flat-tree descendants.
        let mut container_dependents = 0;
        if let Some(dependencies) = context.container_dependencies.first_mut() {
            let _container_invalidation = trace_event::span(
                "style_invalidation",
                "StyleEngine.InvalidateContainerDependents",
            );
            let container_selection_changed = document.GetDirtyTraverser().HasNodeChanges();
            dependencies
                .elements
                .retain(|&index| ConnectedElement(document, index));
            if !all_dirty && (container_selection_changed || !dependencies.invalidated.is_empty()) {
                for &index in &dependencies.elements {
                    if !ConnectedElement(document, index) {
                        continue;
                    }
                    let in_changed_container = container_selection_changed || {
                        let mut ancestor = Some(index);
                        let mut affected = false;
                        while let Some(node) = ancestor {
                            if dependencies.invalidated.contains(&node) {
                                affected = true;
                                break;
                            }
                            ancestor = FlatTreeStyleParentElement(document, node);
                        }
                        affected
                    };
                    if in_changed_container {
                        dirty.insert(index);
                        container_dependents += 1;
                    }
                }
            }
        }
        // Element::SetNeedsAnimationStyleRecalc (element.cc:7349-7366): a
        // sampled element no other source dirtied recalcs as an animation
        // style change; the others recalc as ordinary changes.
        let animation_style_changes = if CSS_REGISTRY.Contains(CSSModule::Animations) {
            animation_dirty
                .iter()
                .copied()
                .filter(|index| !dirty.contains(index) && !inline_dirty.contains(index))
                .collect::<HashSet<_>>()
        } else {
            HashSet::new()
        };
        // Script samples still invalidate style without CSS transitions.
        dirty.extend(animation_dirty);
        // cpp: Node::SetNeedsStyleRecalc -> SVGElement::SetNeedsStyleRecalcForInstances.
        // Source dirtiness reaches its corresponding instances. Unrelated
        // lifecycle work must not dirty every <use> shadow tree. Host inheritance
        // propagates through the normal flat-tree traversal, and changed sheets
        // already invalidate their exposed TreeScopes above.
        let mut svg_instance_dependents = 0;
        if !all_dirty {
            for index in document.Traverse(document.Root(), StyleRelation::SVGInstances).Iter() {
                if ConnectedElement(document, index)
                    && document
                        .Traverse(index, StyleRelation::CorrespondingSVGElement).First()
                        .is_some_and(|source| dirty.contains(&source))
                    && dirty.insert(index)
                {
                    svg_instance_dependents += 1;
                }
            }
        }
        // Keep independently modified declarations separate until every other
        // invalidation source has upgraded its subjects to ordinary recalc.
        let incremental_style_candidates = inline_dirty
            .difference(&dirty)
            .copied()
            .collect::<HashSet<_>>();
        dirty.extend(inline_dirty);
        dirty.retain(|&index| ConnectedElement(document, index));
        if trace_event::enabled() {
            let state = document.GetDirtyTraverser();
            trace_event::instant(
                "style_invalidation",
                "StyleRecalcInvalidation",
                &[
                    ("all_dirty", all_dirty as u8 as f64),
                    ("font_features_changed", font_features_changed as u8 as f64),
                    ("registry_changed", registry_changed as u8 as f64),
                    ("environment_changed", environment_changed as u8 as f64),
                    (
                        "conservative_scope_invalidation",
                        conservative_scope_invalidation as u8 as f64,
                    ),
                    (
                        "state_all_dirty",
                        document.GetDirtyTraverser().GlobalInputsChanged() as u8 as f64,
                    ),
                    ("container_dependents", container_dependents as f64),
                    ("svg_instance_dependents", svg_instance_dependents as f64),
                    ("candidate_checks", candidate_checks as f64),
                    ("incomplete_candidates", incomplete_candidates as f64),
                    (
                        "ordinary_signature_complete",
                        ordinary_signature_complete as u8 as f64,
                    ),
                    (
                        "signature_context_unchanged",
                        signature_context_unchanged as u8 as f64,
                    ),
                    ("dirty_elements", dirty.len() as f64),
                    ("interaction_nodes", context.interaction.nodes.len() as f64),
                    (
                        "interaction_pseudos",
                        context.interaction.roots.entries().len() as f64,
                    ),
                    ("changes", state.Notifications().len() as f64),
                    (
                        "animation_changes",
                        state
                            .Notifications()
                            .filter(|c| matches!(c, StyleChange::Animation(_)))
                            .count() as f64,
                    ),
                    (
                        "node_changes",
                        state
                            .Notifications()
                            .filter(|c| {
                                matches!(c, StyleChange::Node(_) | StyleChange::AttributeValue(_))
                            })
                            .count() as f64,
                    ),
                    ("sheet_changes", sheet_changes.len() as f64),
                ],
            );
        }
        pass.dirty = dirty;
        pass.incremental_style_candidates = incremental_style_candidates;
        pass.animation_style_changes = animation_style_changes;
    }
}

// The current and previous RuleSet owners of the active sheets. DOM
// invalidations recorded against the previous RuleSets keep them alive for
// this batch, as mutation-time PendingInvalidations do in Blink. None when a
// sheet has no retained RuleSet.
fn AttributeInvalidationRuleSets(
    rule_sets: ActiveRuleSets<'_>,
    active_sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)],
    old_rule_sets: Option<&[Option<RetainedRuleSet>]>,
) -> Option<Vec<RetainedRuleSet>> {
    active_sheets
        .iter()
        .map(|(sheet, _)| rule_sets.RuleSetForSheet(sheet).cloned())
        .chain(old_rule_sets.into_iter().flatten().cloned())
        .collect()
}
