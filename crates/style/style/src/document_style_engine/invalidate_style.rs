// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleEngine::InvalidateStyle (style_engine.cc:2448-2454) with the pending
//! invalidations the DOM recorded (StyleInvalidator, PendingInvalidations):
//! turns this update's DOM, pseudo-state, sheet, container and environment
//! changes into the elements RecalcStyle must resolve and the
//! ChildNeedsStyleRecalc paths it must enter.
#![allow(non_snake_case)]
use super::*;

/// InvalidateStyle's result: the elements needing recalc and the marked
/// ancestor paths of the recalc walk.
pub(super) struct StyleInvalidation {
    pub(super) dirty: HashSet<usize>,
    pub(super) visit: DirtyPathVisitSet,
    pub(super) ensure_path: HashSet<usize>,
    pub(super) incremental_style_candidates: HashSet<usize>,
    /// The elements whose only style change is their animation sample
    /// (Element::SetNeedsAnimationStyleRecalc sets the AnimationStyleChange
    /// bit only when no other style change is pending, element.cc:7349-7366;
    /// any other Node::SetNeedsStyleRecalc clears it, node.cc:1712-1716).
    pub(super) animation_style_changes: HashSet<usize>,
}

impl DocumentStyleEngine {
    /// cpp: style_engine.cc:2448-2454 StyleEngine::InvalidateStyle, called from
    /// UpdateStyleAndLayoutTree after UpdateActiveStyle.
    pub(super) fn InvalidateStyle(
        &mut self,
        document: &Document,
        media: &MediaValuesCachedData,
        environment_variables: Option<&dyn EnvironmentVariableResolver>,
        ensure_target: Option<usize>,
        active: &ActiveStyleUpdate,
        scoped_sheets: &HashMap<usize, Vec<(&CSSStyleSheet, CascadeOrigin)>>,
    ) -> StyleInvalidation {
        let &ActiveStyleUpdate {
            ref active_sheets,
            ref active_sheet_scopes,
            ua_unchanged,
            viewport_only_environment_change,
            ref old_rule_sets,
            font_features_changed,
            registry_changed,
            conservative_scope_invalidation,
            ref scope_subtree_roots,
            environment_changed,
            all_dirty,
            ref sheet_changes,
            media_rule_sets_changed,
            rule_sets_changed,
            ref changed_tree_scopes,
            document_sheets_changed,
            rule_set_invalidation_context_unchanged,
            signature_non_rule_context_unchanged,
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
        if all_dirty {
            AddSubtree(document, document.Root(), &mut dirty);
        } else {
            if viewport_only_environment_change {
                // LocalFrameView::ViewportSizeChanged marks only styles which
                // consumed viewport units. Media queries whose truth value did
                // not change keep their RuleSet and unrelated ComputedStyles.
                // Layout still receives the new containing-block constraint.
                self.viewport_dependent_elements
                    .retain(|&index| ConnectedElement(document, index));
                dirty.extend(self.viewport_dependent_elements.iter().copied());
            }
            let state = document.StyleState();
            dirty.extend(state.detach_parent_recalc_roots.iter().copied());
            for &root in &state.subtree_style_recalc_roots {
                AddSubtree(document, root, &mut dirty);
            }
            // @scope activation below an attribute / pseudo-state change
            // (UpdateActiveStyle's scope_subtree_roots).
            for &root in scope_subtree_roots {
                if document.IsConnectedToDocument(root) {
                    AddSubtree(document, root, &mut dirty);
                }
            }
            let mut dom_invalidation =
                browser_tracing::span("style_invalidation", "StyleEngine.InvalidateDOMChanges");
            // Candidates each change kind added (trace counters): Children,
            // FinishedParsingChildren, AttributeValue, InlineStyle, Node /
            // ExportParts, EmptyState, other.
            let mut candidates_by_kind = [0usize; 7];
            // Candidates each Children step added (trace counters): :empty
            // parent and its following siblings, nth (forward/backward)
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
            for change in &state.changes {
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
                if !document.IsConnectedToDocument(index) {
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
                    let node = document.Node(index);
                    eprintln!(
                        "style invalidation {change:?} node_id={} tag={} id={} class={} connected={}",
                        node.Id(),
                        node.Name(),
                        node.FindAttribute("id").map_or("", |a| &a.value),
                        node.FindAttribute("class").map_or("", |a| &a.value),
                        document.IsConnectedToDocument(index)
                    );
                }
                match *change {
                    StyleChange::PseudoSelection(index) => {
                        // LayoutSelection requests a local recalc as well as
                        // Element::PseudoStateChanged(kPseudoSelection). Keep
                        // all compiled descendant/sibling/relational feature
                        // data on the existing pseudo-invalidation path below.
                        dirty.insert(index);
                        self.PseudoStateChangedForElement(
                            document,
                            document.Node(index).Id(),
                            PseudoType::kPseudoSelection,
                        );
                    }
                    StyleChange::Directionality(index) => {
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos
                            .insert(PseudoType::kPseudoDir);
                        self.interaction_invalidation_roots
                            .entry(PseudoType::kPseudoDir)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::Defined(index) => {
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos
                            .insert(PseudoType::kPseudoDefined);
                        self.interaction_invalidation_roots
                            .entry(PseudoType::kPseudoDefined)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::Dragged(index, has_layout) => {
                        // Element::SetDragged cc:8660-8674: when :-webkit-drag
                        // removed layout, clearing the flag must still restore
                        // style. Setting it on an already unlaid-out node does
                        // not force attachment.
                        if !has_layout {
                            if document.IsNodeDragged(index) {
                                continue;
                            }
                            let relational = self.selectors.borrow().ElementHasInvalidationFlag(
                                index, crate::selector_checker::ElementInvalidationFlag::ChildrenOrSiblingsAffectedByDrag,
                            );
                            if !relational {
                                self.interaction_changed_nodes
                                    .insert(document.Node(index).Id());
                                continue;
                            }
                        }
                        self.RecordUserActionChange(
                            document,
                            document.Node(index).Id(),
                            PseudoType::kPseudoDrag,
                        );
                    }
                    StyleChange::UserAction(index, state) => {
                        let pseudo = match state {
                            dom::style_state::UserActionPseudoState::Hover => {
                                PseudoType::kPseudoHover
                            }
                            dom::style_state::UserActionPseudoState::Active => {
                                PseudoType::kPseudoActive
                            }
                            dom::style_state::UserActionPseudoState::Focus => {
                                PseudoType::kPseudoFocus
                            }
                            dom::style_state::UserActionPseudoState::FocusVisible => {
                                PseudoType::kPseudoFocusVisible
                            }
                            dom::style_state::UserActionPseudoState::FocusWithin => {
                                PseudoType::kPseudoFocusWithin
                            }
                        };
                        self.RecordUserActionChange(document, document.Node(index).Id(), pseudo);
                    }
                    StyleChange::ControlPseudo(index, state) => {
                        use dom::style_state::ControlPseudoState;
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
                        while let Some(facts) = document.PseudoElementFacts(index) {
                            index = facts.originating_element;
                        }
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos.insert(pseudo);
                        self.interaction_invalidation_roots
                            .entry(pseudo)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::PlaceholderShown(index) => {
                        dirty.insert(index);
                        self.interaction_changed_nodes
                            .insert(document.Node(index).Id());
                        self.interaction_changed_pseudos
                            .insert(PseudoType::kPseudoPlaceholderShown);
                        self.interaction_invalidation_roots
                            .entry(PseudoType::kPseudoPlaceholderShown)
                            .or_default()
                            .insert(index);
                    }
                    StyleChange::EmptyState(parent) => {
                        use crate::selector_checker::ElementInvalidationFlag as E;
                        let empty = self
                            .selectors
                            .borrow()
                            .ElementHasInvalidationFlag(parent, E::StyleAffectedByEmpty);
                        if empty {
                            candidates.insert(parent);
                            // cpp: Element::PseudoStateChanged(kPseudoEmpty).
                            // Character data never changes element sibling
                            // indices, so nth and adjacent-child invalidation do
                            // not participate in this mutation.
                            if dependencies.sibling {
                                if let Some(grandparent) = document.Node(parent).Parent() {
                                    let siblings = document.Node(grandparent).Children();
                                    if let Some(position) =
                                        siblings.iter().position(|&index| index == parent)
                                    {
                                        for &sibling in &siblings[position + 1..] {
                                            AddSubtree(document, sibling, &mut candidates);
                                        }
                                    }
                                }
                            }
                            if dependencies.has {
                                let step = dirty.len();
                                let fallback_step = candidates.len();
                                self.InvalidateHasAncestors(
                                    document,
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
                        dirty.insert(index);
                        if document.Node(index).IsHTMLElement("body")
                            && document
                                .StyleState()
                                .attribute_changes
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
                        if document.Node(index).IsHTMLElement("table")
                            && document
                                .StyleState()
                                .attribute_changes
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
                            .StyleState()
                            .attribute_changes
                            .get(&index)
                            .is_some_and(|change| change.names.contains("href"))
                            && matches!(document.Node(index).Name(), "a" | "area" | "link")
                        {
                            self.interaction_changed_nodes
                                .insert(document.Node(index).Id());
                            for pseudo in [
                                PseudoType::kPseudoAnyLink,
                                PseudoType::kPseudoWebkitAnyLink,
                                PseudoType::kPseudoLink,
                                PseudoType::kPseudoVisited,
                            ] {
                                self.interaction_changed_pseudos.insert(pseudo);
                                self.interaction_invalidation_roots
                                    .entry(pseudo)
                                    .or_default()
                                    .insert(index);
                            }
                        }
                        if !self.InvalidateAttributeRelations(
                            document,
                            index,
                            attribute_invalidation_rules
                                .get_or_init(|| {
                                    AttributeInvalidationRuleSets(
                                        &self.translated_rule_sets,
                                        &active_sheets,
                                        old_rule_sets.as_deref(),
                                    )
                                })
                                .as_deref(),
                            &mut candidates,
                        ) {
                            self.InvalidateRelations(
                                document,
                                index,
                                &dependencies,
                                &mut candidates,
                            );
                        } else if dependencies.has
                            && Self::NeedsHasInvalidationForChange(
                                document,
                                index,
                                false,
                                attribute_invalidation_rules.get().and_then(|r| r.as_deref()),
                            )
                        {
                            self.InvalidateHasForAttribute(document, index, &mut candidates);
                        }
                    }
                    StyleChange::Node(index) => {
                        dirty.insert(index);
                        InvalidateSlotAssignmentForNode(document, index, &mut dirty);
                        self.InvalidateRelations(document, index, &dependencies, &mut candidates);
                    }
                    StyleChange::ExportParts(index) => {
                        dirty.insert(index);
                        self.InvalidateRelations(document, index, &dependencies, &mut candidates);
                        // cpp: style_engine.cc:2041-2056. Blink schedules the
                        // global part invalidation set on the host. In this
                        // retained owner, that is the attached shadow subtree
                        // whose elements can be forwarded through this map.
                        if dependencies.part {
                            if let Some(shadow_root) = document.ShadowRoot(index) {
                                AddSubtree(document, shadow_root, &mut dirty);
                            }
                        }
                    }
                    StyleChange::InlineStyle(index) => {
                        if state.independent_inline_styles.contains(&index) {
                            inline_dirty.insert(index);
                        } else {
                            dirty.insert(index);
                        }
                        if dependencies.inline_selector {
                            // Attribute selectors can upgrade this subject to a
                            // full recalc; compare their retained signature too.
                            candidates.insert(index);
                            if !self.InvalidateAttributeRelations(
                                document,
                                index,
                                attribute_invalidation_rules
                                    .get_or_init(|| {
                                        AttributeInvalidationRuleSets(
                                            &self.translated_rule_sets,
                                            &active_sheets,
                                            old_rule_sets.as_deref(),
                                        )
                                    })
                                    .as_deref(),
                                &mut candidates,
                            ) {
                                self.InvalidateRelations(
                                    document,
                                    index,
                                    &dependencies,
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
                                self.InvalidateHasForAttribute(
                                    document,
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
                        use crate::selector_checker::ContainerInvalidationFlag as C;
                        let selectors = self.selectors.borrow();
                        let affected = |flag| selectors.ContainerHasInvalidationFlag(parent, flag);
                        let backward = affected(C::ChildrenAffectedByBackwardPositionalRules);
                        let last = affected(C::ChildrenAffectedByLastChildRules);
                        drop(selectors);
                        let children = document.Node(parent).Children();
                        if backward {
                            // The nth invalidation set reaches every child
                            // whose reverse index the parse completed. The
                            // set marks those children for recalc
                            // (SetNeedsStyleRecalc); their
                            // descendants, which Chromium reaches only through
                            // the set's descendant features, stay candidates.
                            for &child in children {
                                if document.Node(child).Type() == DOMNodeType::kElement {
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
                                .find(|&&child| document.Node(child).Type() == DOMNodeType::kElement)
                                .filter(|&&last_element| {
                                    self.selectors.borrow().ElementHasInvalidationFlag(
                                        last_element,
                                        crate::selector_checker::ElementInvalidationFlag::AffectedByLastChildRules,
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
                        use crate::selector_checker::{
                            ContainerInvalidationFlag as C, ElementInvalidationFlag as E,
                        };
                        let selectors = self.selectors.borrow();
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
                        let element_flag = |element, flag| {
                            self.selectors.borrow().ElementHasInvalidationFlag(element, flag)
                        };
                        // cpp: ContainerNode::ChildrenChanged
                        // (container_node.cc:1454-1495) marks only the
                        // inserted node (SetStyleChangeOnInsertion), never the
                        // parent. The parent's own selector state changes only
                        // through Element::CheckForEmptyStyleChange
                        // (element.cc:8028-8042), gated by
                        // StyleAffectedByEmpty; :has() subjects are reached by
                        // InvalidateHasAncestors below. Probing every parent
                        // that received children with a matching prepass made
                        // streaming documents pay full rule matching per
                        // parent per frame.
                        let step = candidates.len();
                        if empty {
                            candidates.insert(parent);
                        }
                        InvalidateSlotAssignmentForChildren(document, parent, &mut dirty);
                        // Child-state subjects such as :empty can be on the
                        // left side of a sibling combinator.
                        if dependencies.sibling && empty {
                            if let Some(grandparent) = document.Node(parent).Parent() {
                                let siblings = document.Node(grandparent).Children();
                                if let Some(position) = siblings.iter().position(|&i| i == parent) {
                                    for &sibling in &siblings[position + 1..] {
                                        AddSubtree(document, sibling, &mut candidates);
                                    }
                                }
                            }
                        }
                        children_sources[0] += candidates.len() - step;
                        // The new first / last children whose
                        // Element::PseudoStateChanged(kPseudoFirstChild /
                        // kPseudoLastChild, kPseudoOnlyChild) runs below.
                        let mut child_position_changes = Vec::new();
                        // cpp: ContainerNode::CheckForSiblingStyleChanges.
                        // End insertion/removal has no succeeding sibling, so
                        // forward positional and adjacent rules cannot change
                        // existing siblings. Preserve that boundary fact.
                        if let Some(Some(boundaries)) = state.child_change_boundaries.get(&parent) {
                            for boundary in boundaries {
                                let siblings = document.Node(parent).Children();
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
                            let id = document.Node(element).Id();
                            self.interaction_changed_nodes.insert(id);
                            for pseudo in [pseudo, PseudoType::kPseudoOnlyChild] {
                                self.interaction_changed_pseudos.insert(pseudo);
                                self.interaction_invalidation_roots
                                    .entry(pseudo)
                                    .or_default()
                                    .insert(element);
                            }
                        }
                        if browser_tracing::enabled() {
                            browser_tracing::instant(
                                "style_invalidation",
                                "StyleChildrenInvalidation",
                                &[
                                    ("parent_id", document.Node(parent).Id() as f64),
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
                                    document,
                                    parent,
                                    state.has_changed_children.get(&parent),
                                    attribute_invalidation_rules
                                        .get_or_init(|| {
                                            AttributeInvalidationRuleSets(
                                                &self.translated_rule_sets,
                                                &active_sheets,
                                                old_rule_sets.as_deref(),
                                            )
                                        })
                                        .as_deref(),
                                )
                            };
                            if let Some(pseudo_only) = pseudo_only {
                                self.InvalidateHasAncestors(
                                    document,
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
                if browser_tracing::enabled()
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
                    let node = document.Node(index);
                    let attributes = state.attribute_changes.get(&index);
                    browser_tracing::instant_with_text(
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
            for &index in &state.inserted_style_subtrees {
                AddSubtree(document, index, &mut dirty);
            }
            // A span or instant records at most eight fields.
            dom_invalidation.set("changes", state.changes.len() as f64);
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
            browser_tracing::instant(
                "style_invalidation",
                "StyleChildrenCandidateSources",
                &[
                    ("empty", children_sources[0] as f64),
                    ("nth_ranges", children_sources[1] as f64),
                    ("first_last", children_sources[2] as f64),
                    ("adjacent_ranges", children_sources[3] as f64),
                    ("parent_fallback", children_sources[4] as f64),
                    ("has_fallback", children_sources[5] as f64),
                ],
            );
            browser_tracing::instant(
                "style_invalidation",
                "StyleDirectRecalcSources",
                &[
                    ("has_dirty", has_dirty as f64),
                    ("has_fallback_candidates", has_fallback as f64),
                    ("finished_parsing_dirty", finished_parsing_dirty as f64),
                ],
            );
            drop(dom_invalidation);
            // Rule-set invalidation checks both previously matched rules and
            // current matches. The former survives simultaneous DOM mutations.
            if rule_sets_changed && document_sheets_changed {
                let mut changed_sheets_trace = browser_tracing::span(
                    "style_invalidation",
                    "StyleEngine.InvalidateChangedSheets",
                );
                let precise_changes = old_rule_sets.as_ref().and_then(|old_rules| {
                    ChangedRuleSetSheetIdentities(
                        &self.active_sheets,
                        &active_sheets,
                        old_rules,
                        &self.translated_rule_sets,
                    )
                });
                changed_sheets_trace.set("old_rule_sets", old_rule_sets.is_some() as u8 as f64);
                changed_sheets_trace.set("precise_changes", precise_changes.is_some() as u8 as f64);
                changed_sheets_trace.set(
                    "changed_rule_sets",
                    precise_changes.as_ref().map_or(0, HashSet::len) as f64,
                );
                changed_sheets_trace.set(
                    "signature_context",
                    signature_non_rule_context_unchanged as u8 as f64,
                );
                changed_sheets_trace.set(
                    "rule_set_context",
                    rule_set_invalidation_context_unchanged as u8 as f64,
                );
                changed_sheets_trace.set("ua_unchanged", ua_unchanged as u8 as f64);
                let mut old_sheets_changed = false;
                let mut old_highlight_pseudos = HashSet::new();
                let changed_rules = precise_changes.as_ref().and_then(|changed| {
                    if !rule_set_invalidation_context_unchanged || !ua_unchanged {
                        return None;
                    }
                    let mut rules = Vec::new();
                    let mut media_diff_sheets = HashSet::new();
                    for (position, (sheet, _)) in self.active_sheets.iter().enumerate() {
                        if changed.contains(&(sheet.Identity(), sheet.Revision())) {
                            let scope = self
                                .active_sheet_scopes
                                .get(position)
                                .copied()
                                .flatten()
                                .unwrap_or_else(|| document.Root());
                            let typed = sheet
                                .ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
                                .or_else(|| {
                                    self.typed_sheets
                                        .get(&(sheet.Identity(), sheet.Revision()))
                                        .cloned()
                                })?;
                            if !typed.functions.is_empty() || !typed.mixins.is_empty() { return None; }
                            let old = old_rule_sets.as_ref()?.get(position)?.as_ref()?;
                            old_sheets_changed = true;
                            // Highlights contribute originating-style metadata,
                            // not ordinary transferred declarations/signatures.
                            // Preserve that positive old-match evidence too.
                            for data in old.AllRuleData() {
                                for selector in data.Selector().SimpleSelectors() {
                                    let pseudo = GetPseudoId(selector.GetPseudoType());
                                    if layout_style::style::computed_style_constants::IsHighlightPseudoElement(pseudo) {
                                        old_highlight_pseudos.insert(pseudo);
                                    }
                                }
                            }
                            let key = (sheet.Identity(), sheet.Revision());
                            if media_rule_sets_changed {
                                if let Some(current) = self.translated_rule_sets.get(&key) {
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
                                        if difference.AllRuleData().is_empty() {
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
                    for (position, (sheet, _)) in active_sheets.iter().enumerate() {
                        let key = (sheet.Identity(), sheet.Revision());
                        if changed.contains(&key) && !media_diff_sheets.contains(&key) {
                            let scope = active_sheet_scopes
                                .get(position)
                                .copied()
                                .flatten()
                                .unwrap_or_else(|| document.Root());
                            let typed = self.typed_sheets.get(&key)?;
                            if !typed.functions.is_empty() || !typed.mixins.is_empty() { return None; }
                            let ruleset = self.translated_rule_sets.get(&key)?;
                            if !rules.iter().any(|(old_scope, old)| {
                                *old_scope == scope && Rc::ptr_eq(old, ruleset)
                            }) {
                                rules.push((scope, ruleset.clone()));
                            }
                        }
                    }
                    Some(rules)
                });
                changed_sheets_trace.set("changed_rules", changed_rules.is_some() as u8 as f64);
                changed_sheets_trace.set(
                    "rule_sets",
                    changed_rules.as_ref().map_or(0, Vec::len) as f64,
                );
                let dirty_before_changed_sheets = dirty.len();
                let mut invalidated_count = 0usize;
                let mut missing_old_match_count = 0usize;
                // Blink runs ApplyRuleSetInvalidationForTreeScope in element
                // traversal order and keeps SelectorFilter's ancestor stack in
                // step with that walk. Preserve the same order here; iterating
                // a HashSet rebuilds the ancestor filter for almost every node.
                let elements = ConnectedElements(document).collect::<Vec<_>>();
                let invalidated = changed_rules.as_ref().and_then(|rules| {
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
                            &mut self.selectors.borrow_mut(),
                            &elements
                                .iter()
                                .copied()
                                .filter(|index| !dirty.contains(index))
                                .collect::<Vec<_>>(),
                        )?
                    };
                    InvalidateChangedTreeScopes(document, &shadow_scopes, &mut invalidated);
                    Some(invalidated)
                });
                if let Some(invalidated) = invalidated {
                    invalidated_count = invalidated.len();
                    dirty.extend(invalidated);
                    if old_sheets_changed {
                        for &index in &elements {
                            if dirty.contains(&index) {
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
                            let missing_old_match = (!media_rule_sets_changed
                                || !document.StyleState().changes.is_empty())
                                && old_style.is_some()
                                && !self.matches.contains_key(&index);
                            let old_highlight = old_style
                                .and_then(|style| unsafe {
                                    style.computed_style_owner.Get().as_ref()
                                })
                                .is_some_and(|style| {
                                    old_highlight_pseudos
                                        .iter()
                                        .any(|pseudo| style.HasPseudoElementStyle(*pseudo))
                                });
                            if missing_old_match || old_highlight {
                                missing_old_match_count += usize::from(dirty.insert(index));
                            }
                        }
                    }
                } else {
                    let mut fallback_trace = browser_tracing::span(
                        "style_invalidation",
                        "StyleEngine.InvalidateFallbackRules",
                    );
                    fallback_trace.set("elements", elements.len() as f64);
                    // Production RuleSet invalidation is the only retained
                    // selector-feature proof. If it cannot represent this
                    // sheet change, schedule one conservative scope recalc.
                    // A second complete old/new selector match before that
                    // recalc has no Chromium counterpart and doubles the hot
                    // path on late stylesheet arrival.
                    fallback_trace.set("full_scope", 1.0);
                    AddSubtree(document, document.Root(), &mut dirty);
                    self.matches.clear();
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
                changed_sheets_trace.set("dirty_after_changed_sheets", dirty.len() as f64);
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
                        ("dirty_after", dirty.len() as f64),
                    ],
                );
            }
            // cpp: style_engine.cc:3225-3231. A ShadowRoot sheet collection
            // update invalidates its scoped subtree plus the exact elements
            // reached through :host and ::slotted. Outer-scope ::part rules
            // can reach into descendant shadow scopes, so a changed ancestor
            // scope also visits those scoped subtrees.
            InvalidateChangedTreeScopes(document, &changed_tree_scopes, &mut dirty);
            for id in &self.interaction_changed_subtrees {
                if let Some(node) = document
                    .FindNodeById(*id)
                    .filter(|&node| ConnectedElement(document, node))
                {
                    AddSubtree(document, node, &mut dirty);
                }
            }
            if !self.interaction_changed_nodes.is_empty() {
                // RuleSet's compiled features select relational subjects.
                // Local user-action state was compared through the production
                // selector backend above; unrelated elements keep their style
                // even when a sheet cannot certify a complete match signature.
                let candidates_before_interaction = candidates.len();
                let mut buckets = Vec::new();
                let mut whole_scope = false;
                let mut pending =
                    crate::invalidation::pending_invalidations::PendingInvalidations::default();
                for (sheet, _) in active_sheets.iter() {
                    let Some(rules) = self
                        .translated_rule_sets
                        .get(&(sheet.Identity(), sheet.Revision()))
                    else {
                        whole_scope = true;
                        continue;
                    };
                    for pseudo in &self.interaction_changed_pseudos {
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
                            let lists = crate::invalidation::invalidation_set::InvalidationLists {
                                descendants: vec![set.clone()],
                                siblings: rules
                                    .Features()
                                    .pseudo_sibling_invalidation
                                    .get(pseudo)
                                    .cloned()
                                    .into_iter()
                                    .collect(),
                            };
                            if let Some(roots) = self.interaction_invalidation_roots.get(pseudo) {
                                for &root in roots {
                                    pending.ScheduleInvalidationSetsForNode(&lists, root, document);
                                }
                            }
                            continue;
                        }
                        let set = set.borrow();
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
                {
                    crate::invalidation::style_invalidator::StyleInvalidator::new(
                        pending.GetPendingInvalidationMap(),
                    )
                    .Invalidate(document, document.DocumentElement());
                    // The Node style bits the pass set on dom become this
                    // recalc's candidates; taking them clears the bits.
                    document.TakeStyleChanges(|index, change| {
                        if change == dom::persistent_document::StyleChangeType::SubtreeStyleChange {
                            AddSubtree(document, index, &mut candidates);
                        } else {
                            candidates.insert(index);
                        }
                    });
                }
                let set_candidates = candidates.len() - candidates_before_interaction;
                // Only a sheet without a RuleSet, a scoped pseudo-class or a
                // selector neither set reaches (shadow part/slot, :has(),
                // nth, a nested sibling combinator) keeps the conservative
                // subject-feature scan; every other pseudo change stays on the
                // set-based route above and never walks the document.
                if whole_scope || !buckets.is_empty() {
                    let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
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
                for &id in &self.interaction_changed_nodes {
                    if let Some(index) = document
                        .FindNodeById(id)
                        .filter(|&index| ConnectedElement(document, index))
                    {
                        dirty.insert(index);
                    }
                }
                if browser_tracing::enabled() {
                    // Attribute only this pass's own candidates: the running
                    // total also holds the DOM, sheet and :has candidates.
                    let mut pseudos = String::new();
                    for pseudo in &self.interaction_changed_pseudos {
                        if !pseudos.is_empty() {
                            pseudos.push(',');
                        }
                        pseudos.push_str(&format!("{pseudo:?}"));
                    }
                    browser_tracing::instant_with_text(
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
                                (candidates.len()
                                    - candidates_before_interaction
                                    - set_candidates) as f64,
                            ),
                            ("candidates", candidates.len() as f64),
                            ("nodes", self.interaction_changed_nodes.len() as f64),
                        ],
                    );
                }
            }
            let mut candidates_trace =
                browser_tracing::span("style_invalidation", "StyleEngine.InvalidateCandidates");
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
            let _ = (
                media,
                environment_variables,
                scoped_sheets,
                signature_non_rule_context_unchanged,
            );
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
                    self.matches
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
        let container_invalidation = browser_tracing::span(
            "style_invalidation",
            "StyleEngine.InvalidateContainerDependents",
        );
        let mut container_dependents = 0;
        let container_selection_changed = !document.StyleState().changes.is_empty();
        self.container_dependent_elements
            .retain(|&index| ConnectedElement(document, index));
        if !all_dirty
            && (container_selection_changed || !self.invalidated_container_nodes.is_empty())
        {
            for &index in &self.container_dependent_elements {
                if !ConnectedElement(document, index) {
                    continue;
                }
                let in_changed_container = container_selection_changed || {
                    let mut ancestor = Some(index);
                    let mut affected = false;
                    while let Some(node) = ancestor {
                        if self.invalidated_container_nodes.contains(&node) {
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
        // Element::SetNeedsAnimationStyleRecalc (element.cc:7349-7366): a
        // sampled element no other source dirtied recalcs as an animation
        // style change; the others recalc as ordinary changes.
        let mut animation_style_changes = animation_dirty
            .iter()
            .copied()
            .filter(|index| !dirty.contains(index) && !inline_dirty.contains(index))
            .collect::<HashSet<_>>();
        dirty.extend(animation_dirty);
        // cpp: Node::SetNeedsStyleRecalc -> SVGElement::SetNeedsStyleRecalcForInstances.
        // Source dirtiness reaches its corresponding instances. Unrelated
        // lifecycle work must not dirty every <use> shadow tree. Host inheritance
        // propagates through the normal flat-tree traversal, and changed sheets
        // already invalidate their exposed TreeScopes above.
        let mut svg_instance_dependents = 0;
        if !all_dirty {
            for index in document.SVGInstanceElements() {
                if ConnectedElement(document, index)
                    && document
                        .CorrespondingSVGElement(index)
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
        drop(container_invalidation);
        if browser_tracing::enabled() {
            let state = document.StyleState();
            browser_tracing::instant(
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
                        document.StyleState().all_dirty as u8 as f64,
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
                    (
                        "interaction_nodes",
                        self.interaction_changed_nodes.len() as f64,
                    ),
                    (
                        "interaction_pseudos",
                        self.interaction_changed_pseudos.len() as f64,
                    ),
                    ("changes", state.changes.len() as f64),
                    (
                        "animation_changes",
                        state
                            .changes
                            .iter()
                            .filter(|c| matches!(c, StyleChange::Animation(_)))
                            .count() as f64,
                    ),
                    (
                        "node_changes",
                        state
                            .changes
                            .iter()
                            .filter(|c| {
                                matches!(c, StyleChange::Node(_) | StyleChange::AttributeValue(_))
                            })
                            .count() as f64,
                    ),
                    ("sheet_changes", sheet_changes.len() as f64),
                ],
            );
        }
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
