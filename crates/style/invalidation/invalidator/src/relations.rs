// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Schedule attribute, sibling and :has() invalidations into the selected
//! traversal. Blink StyleEngine::ClassChangedForElement and related changes.
use dom::style_document::{StyleNodeState, StyleRelation};
use super::*;

impl StyleInvalidationEngine {
    // Blink core/mathml/mathml_padded_element.cc:15-69. Width is a
    // presentation hint and lspace/voffset request local style recalc.
    // Height and depth are read during style resolution, but changing
    // either alone does not request it. Keep ordinary selector and attr()
    // invalidation, including changes batched with other attributes.
    // HTMLImageElement::ParseAttribute (html_image_element.cc:327-338)
    // updates the shadow text without requesting local style recalc.
    // StyleEngine::AttributeChangedForElement (style_engine.cc:1889-1939)
    // can still invalidate the host when CSS observes alt or title.
    pub(super) fn UnobservedAttributeChange(
        document: &StyleDocument,
        index: usize,
        dependencies: &SelectorDependencies,
    ) -> bool {
        let view = document.Query(index);
        let fallback = view.Has(StyleNodeState::ImageFallback);
        if !fallback && !view.node.IsElement("mpadded", dom::persistent_document::DOMNamespace::kMathML)
        {
            return false;
        }
        let Some(change) = document.GetDirtyTraverser().AttributeChanges().get(&index) else {
            return false;
        };
        !change.names.is_empty()
            && change.names.iter().all(|name| match name.as_str() {
                "height" if !fallback => !dependencies.height_selector,
                "depth" if !fallback => !dependencies.depth_selector,
                "alt" if fallback => !dependencies.alt_selector,
                "title" if fallback => !dependencies.title_selector,
                _ => false,
            })
            && view.style
                .and_then(|node| node.ComputedStyle())
                .is_some_and(|style| !style.HasAttrFunction() && !style.HasAnyPseudoElementStyles())
    }

    // Source's invalidation traversal is separate from the style resolver.
    // Relations widen candidates; retained matched-rule signatures decide which
    // candidates need a cascade. This includes losing a selector match.
    // cpp: StyleEngine::{Class,Id,Attribute}ChangedForElement ->
    // PendingInvalidations -> StyleInvalidator. DOM supplies changed keys,
    // RuleSet supplies retained subject sets. HTML state/presentation and
    // cross-tree changes keep the existing conservative route.
    pub(super) fn InvalidateAttributeRelations(
        &self,
        document: &StyleDocument,
        index: usize,
        rule_sets: Option<&[RetainedRuleSet]>,
        candidates: &mut HashSet<usize>,
    ) -> bool {
        use style_invalidation::invalidation_set::InvalidationLists;
        use style_sheets::rule_feature_set::AttributeInvalidationKey as Key;
        let Some(change) = document.GetDirtyTraverser().AttributeChanges().get(&index) else {
            return false;
        };
        // Quirks mode keeps the precise route: Blink only folds id and class
        // case there (Element::ClassAttributeChanged `should_fold_case`; DOM
        // records the folded keys), and StyleEngine::ClassChangedForElement /
        // IdChangedForElement still schedule the compiled invalidation sets.
        // HTML control/flat-tree attributes also drive implicit pseudo
        // state, so retain their conservative route. Ordinary metadata
        // attributes use the same compiled attribute sets as class/id;
        // an unrecognized HTML attribute cannot become a whole-subtree
        // invalidation merely because it has no special DOM semantics.
        if change.names.iter().any(|name| {
            matches!(
                name.as_str(),
                "disabled"
                    | "checked"
                    | "selected"
                    | "readonly"
                    | "required"
                    | "multiple"
                    | "size"
                    | "type"
                    | "value"
                    | "min"
                    | "max"
                    | "step"
                    | "pattern"
                    | "minlength"
                    | "maxlength"
                    | "placeholder"
                    | "dir"
                    | "lang"
                    | "contenteditable"
                    | "inert"
                    | "popover"
                    | "open"
                    | "align"
                    | "bgcolor"
                    | "background"
                    | "text"
                    | "link"
                    | "vlink"
                    | "alink"
                    | "marginwidth"
                    | "leftmargin"
                    | "marginheight"
                    | "topmargin"
                    | "width"
                    | "height"
                    | "border"
                    | "bordercolor"
                    | "cellpadding"
                    | "cellspacing"
                    | "valign"
                    | "nowrap"
                    | "face"
                    | "clear"
                    | "form"
                    | "name"
                    | "slot"
                    | "part"
                    | "exportparts"
                    | "tabindex"
                    | "autofocus"
                    | "is"
            )
        }) {
            return false;
        }
        let keys = change
            .names
            .iter()
            .map(|s| Key::Attribute(AtomicString::from_str(s)))
            .chain(
                change
                    .classes
                    .iter()
                    .map(|s| Key::Class(AtomicString::from_str(s))),
            )
            .chain(
                change
                    .ids
                    .iter()
                    .map(|s| Key::Id(AtomicString::from_str(s))),
            )
            .collect::<Vec<_>>();
        let mut work = Vec::new();
        let Some(rule_sets) = rule_sets else {
            return false;
        };
        // `hidden` is a local presentation hint (HTMLElement::CollectStyleFor-
        // PresentationAttribute). The caller dirties this element; computed style style
        // difference propagates display/inherited changes. Only compiled
        // selectors such as [hidden] .child invalidate additional subjects.
        for rules in rule_sets {
            for key in &keys {
                let Some(set) = rules.Features().attribute_invalidation.get(key) else {
                    continue;
                };
                if set.cross_tree {
                    return false;
                }
                let root = if set.siblings {
                    document.ParentOrShadowHostElement(index).unwrap_or(index)
                } else {
                    index
                };
                work.push((root, set.set.clone()));
            }
        }
        if work.is_empty() {
            return true;
        }
        let mut pending =
            style_invalidation::pending_invalidations::PendingInvalidations::default();
        for (root, set) in work {
            pending.ScheduleInvalidationSetsForNode(
                &InvalidationLists {
                    descendants: vec![set],
                    siblings: Vec::new(),
                },
                root,
                document,
            );
        }
        self.InvalidatePending(document, pending, candidates);
        true
    }

    /// cpp: RuleInvalidationData::NeedsHasInvalidationForClass / ForAttribute
    /// as gated in StyleEngine::{Class,Id,Attribute}ChangedForElement: a
    /// class, id or attribute change walks the :has() anchors only when some
    /// :has() argument names a changed key. `style` names the inline style
    /// write (Element::InvalidateStyleAttribute ->
    /// AttributeChangedForElement(kStyleAttr)).
    pub(super) fn NeedsHasInvalidationForChange(
        document: &StyleDocument,
        index: usize,
        style: bool,
        rule_sets: Option<&[RetainedRuleSet]>,
    ) -> bool {
        use style_sheets::rule_feature_set::AttributeInvalidationKey as Key;
        let Some(rule_sets) = rule_sets else {
            return true;
        };
        let mut keys = Vec::new();
        if style {
            keys.push(Key::Attribute(AtomicString::from_str("style")));
        }
        if let Some(change) = document.GetDirtyTraverser().AttributeChanges().get(&index) {
            keys.extend(
                change
                    .names
                    .iter()
                    .map(|s| Key::Attribute(AtomicString::from_str(s))),
            );
            keys.extend(
                change
                    .classes
                    .iter()
                    .map(|s| Key::Class(AtomicString::from_str(s))),
            );
            keys.extend(
                change
                    .ids
                    .iter()
                    .map(|s| Key::Id(AtomicString::from_str(s))),
            );
        } else if !style {
            return true;
        }
        rule_sets.iter().any(|rules| {
            keys.iter()
                .any(|key| rules.Features().has_argument_keys.contains(key))
        })
    }

    pub(super) fn InvalidateRelations(
        &self,
        context: &StyleInvalidationRequest<'_>,
        index: usize,
        dependencies: &SelectorDependencies,
        candidates: &mut HashSet<usize>,
    ) {
        let document = context.document;
        let state = document.GetDirtyTraverser();
        let before = candidates.len();
        if dependencies.descendant && state.DescendantSensitiveNodes().contains(&index) {
            AddSubtree(document, index, candidates);
        }
        if (dependencies.sibling || dependencies.positional)
            && state.SiblingSensitiveNodes().contains(&index)
        {
            if let Some(parent) = document.Traverse(index, StyleRelation::Parent).First() {
                AddSubtree(document, parent, candidates);
            }
        }
        if browser_tracing::enabled() && candidates.len().saturating_sub(before) > 32 {
            browser_tracing::instant_with_text(
                "style_invalidation",
                "StyleRelationInvalidation",
                document.Query(index).node.Name(),
                &[
                    ("node_id", document.Query(index).node.Id() as f64),
                    (
                        "parent_id",
                        document
                            .Traverse(index, StyleRelation::Parent).First()
                            .map_or(0, |p| document.Query(p).node.Id()) as f64,
                    ),
                    ("added", candidates.len().saturating_sub(before) as f64),
                    ("descendant_rules", dependencies.descendant as u8 as f64),
                    ("sibling_rules", dependencies.sibling as u8 as f64),
                    ("positional_rules", dependencies.positional as u8 as f64),
                    (
                        "sibling_sensitive",
                        state.SiblingSensitiveNodes().contains(&index) as u8 as f64,
                    ),
                ],
            );
        }
        if dependencies.has {
            self.InvalidateHasForAttribute(context, index, candidates);
        }
    }

    // cpp: PseudoHasInvalidationTraversalContext::ForAttributeOrPseudoStateChange
    // and StyleEngine::InvalidateAncestorsOrSiblingsAffectedByHas (1580-1606,
    // 1708-1752). SelectorChecker retains the same ancestor and sibling flags.
    pub(super) fn InvalidateHasForAttribute(
        &self,
        context: &StyleInvalidationRequest<'_>,
        changed: usize,
        candidates: &mut HashSet<usize>,
    ) {
        self.InvalidateHasForAttributeInto(context, changed, candidates, None, false);
    }

    /// InvalidateHasForAttribute writing the elements Chromium marks for
    /// recalc (InvalidateElementAffectedByHas and the :has() invalidation
    /// sets) into 	argets, and the Rechrom-only document-wide fallback of
    /// InvalidateNonSubjectHas into allback when given.
    /// `pseudo_only` is PseudoHasInvalidationTraversalContext::
    /// SetForElementAffectedByPseudoInHas: StyleEngine::
    /// InvalidateElementAffectedByHas skips every element without the
    /// AffectedByPseudoInHas flag (style_engine.cc:1511-1517).
    fn InvalidateHasForAttributeInto(
        &self,
        context: &StyleInvalidationRequest<'_>,
        changed: usize,
        candidates: &mut HashSet<usize>,
        mut fallback: Option<&mut HashSet<usize>>,
        pseudo_only: bool,
    ) {
        let document = context.document;
        use matching::selector_checker::ElementInvalidationFlag as F;
        // Release each selector borrow before invoking a supplied traversal.
        let flag = |index, flag| {
            context
                .selectors
                .borrow()
                .ElementHasInvalidationFlag(index, flag)
        };
        let has_sibling_flags =
            |index| context.selectors.borrow().SiblingsAffectedByHasFlags(index) != 0;
        let previous = |mut index| {
            loop {
                index = document.Traverse(index, StyleRelation::PreviousSibling).First()?;
                if document.Query(index).node.Type() == DOMNodeType::kElement {
                    return Some(index);
                }
            }
        };
        let mut to_parent = flag(changed, F::AncestorsOrAncestorSiblingsAffectedByHas);
        let parent = document
            .Traverse(changed, StyleRelation::Parent).First()
            .filter(|&i| document.Query(i).node.Type() == DOMNodeType::kElement);
        let mut shadow_host = if to_parent && parent.is_none() {
            document.ParentOrShadowHostElement(changed)
        } else {
            None
        };
        let mut current = if to_parent { parent } else { None };
        if has_sibling_flags(changed) {
            if let Some(sibling) = previous(changed) {
                current = Some(sibling);
                shadow_host = None;
            }
        }
        let invalidate =
            |index, candidates: &mut HashSet<usize>, fallback: Option<&mut HashSet<usize>>| {
                if pseudo_only && !flag(index, F::AffectedByPseudoInHas) {
                    return;
                }
                if flag(index, F::AffectedBySubjectHas) {
                    candidates.insert(index);
                }
                if flag(index, F::AffectedByNonSubjectHas) {
                    self.InvalidateNonSubjectHasInto(context, index, candidates, fallback);
                }
            };
        if flag(changed, F::AffectedByLogicalCombinationsInHas) {
            invalidate(changed, candidates, fallback.as_deref_mut());
        }
        while let Some(index) = current {
            to_parent |= flag(index, F::AncestorsOrAncestorSiblingsAffectedByHas);
            invalidate(index, candidates, fallback.as_deref_mut());
            if has_sibling_flags(index) {
                if let Some(sibling) = previous(index) {
                    current = Some(sibling);
                    continue;
                }
            }
            if !to_parent {
                return;
            }
            current = document
                .Traverse(index, StyleRelation::Parent).First()
                .filter(|&i| document.Query(i).node.Type() == DOMNodeType::kElement);
            if current.is_none() {
                shadow_host = document.ParentOrShadowHostElement(index);
            }
            to_parent = false;
        }
        if let Some(host) = shadow_host {
            invalidate(host, candidates, fallback.as_deref_mut());
        }
    }

    /// 	argets receives the elements Chromium's :has() insertion /
    /// removal invalidation marks for recalc (they go straight to recalc, as
    /// SetNeedsStyleRecalc does); allback receives the Rechrom-only
    /// document-wide fallback of InvalidateNonSubjectHas, counted apart
    /// because it is broader than Chromium's sets.
    /// `pseudo_only` restricts the walk to AffectedByPseudoInHas elements
    /// (PseudoHasInvalidationTraversalContext::SetForElementAffectedByPseudoInHas).
    pub(super) fn InvalidateHasAncestors(
        &self,
        context: &StyleInvalidationRequest<'_>,
        index: usize,
        pseudo_only: bool,
        targets: &mut HashSet<usize>,
        fallback: &mut HashSet<usize>,
    ) {
        let document = context.document;
        // cpp: StyleEngine::ScheduleInvalidationsForHasPseudoAffectedByInsertion
        // / ...ByRemoval (style_engine.cc). An inserted or removed child can
        // change the :has() state of only (a) the parent and its ancestors /
        // ancestor siblings, gated by the parent's flags
        // (InsertionOrRemovalPossiblyAffectHasStateOfAncestorsOrAncestorSiblings
        // (parent)), and (b) earlier siblings, gated by sibling :has() flags
        // (InsertionOrRemovalPossiblyAffectHasStateOfPreviousSiblings). A
        // child that is itself a :has() subject is unaffected by a sibling's
        // insertion: its own children did not change. DOM batches child-list
        // facts by parent, so the children carrying sibling flags stand in
        // for the unknown previous sibling of each change.
        use matching::selector_checker::ElementInvalidationFlag as F;
        if document.Query(index).node.Type() != DOMNodeType::kElement {
            return;
        }
        let selectors = context.selectors.borrow();
        let skip_self =
            pseudo_only && !selectors.ElementHasInvalidationFlag(index, F::AffectedByPseudoInHas);
        let subject =
            !skip_self && selectors.ElementHasInvalidationFlag(index, F::AffectedBySubjectHas);
        let non_subject =
            !skip_self && selectors.ElementHasInvalidationFlag(index, F::AffectedByNonSubjectHas);
        let sibling_sources = document
            .Traverse(index, StyleRelation::Children).AsSlice()
            .iter()
            .copied()
            .filter(|&child| {
                document.Query(child).node.Type() == DOMNodeType::kElement
                    && selectors.SiblingsAffectedByHasFlags(child) != 0
            })
            .collect::<Vec<_>>();
        drop(selectors);
        if subject {
            targets.insert(index);
        }
        if non_subject {
            self.InvalidateNonSubjectHasInto(context, index, targets, Some(&mut *fallback));
        }
        self.InvalidateHasForAttributeInto(
            context,
            index,
            targets,
            Some(&mut *fallback),
            pseudo_only,
        );
        for child in sibling_sources {
            self.InvalidateHasForAttributeInto(
                context,
                child,
                targets,
                Some(&mut *fallback),
                pseudo_only,
            );
        }
    }

    /// cpp: RuleInvalidationData::NeedsHasInvalidationForInsertedOrRemovedElement
    /// (rule_invalidation_data.cc:329-352) over every active RuleSet: an
    /// inserted or removed element can change a :has() state only through a
    /// :not(), its id, a class, an attribute (when some argument names one),
    /// its tag name or a universal argument compound.
    pub(super) fn NeedsHasInvalidationForInsertedOrRemovedElement(
        document: &StyleDocument,
        element: usize,
        rule_sets: &[RetainedRuleSet],
    ) -> bool {
        use style_sheets::rule_feature_set::AttributeInvalidationKey as Key;
        let node = document.Query(element).node;
        if node.Type() != DOMNodeType::kElement {
            return false;
        }
        // Element::IdForStyleResolution / ClassNames fold case in quirks
        // mode, as the quirks-mode selector values are folded.
        let quirks = document.Query(document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks;
        let fold = |value: &str| {
            if quirks {
                AtomicString::from_str(&value.to_ascii_lowercase())
            } else {
                AtomicString::from_str(value)
            }
        };
        let id = node
            .FindAttribute("id")
            .filter(|attribute| !attribute.value.is_empty())
            .map(|attribute| Key::Id(fold(&attribute.value)));
        let classes = node
            .FindAttribute("class")
            .map(|attribute| {
                attribute
                    .value
                    .split_ascii_whitespace()
                    .map(|class| Key::Class(fold(class)))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let has_attributes = !node.Attributes().is_empty();
        let tag = AtomicString::from_str(node.Name());
        rule_sets.iter().any(|rules| {
            let features = rules.Features();
            features.not_pseudo_in_has_argument
                || features.universal_in_has_argument
                || id
                    .as_ref()
                    .is_some_and(|id| features.has_argument_keys.contains(id))
                || classes
                    .iter()
                    .any(|class| features.has_argument_keys.contains(class))
                || (has_attributes
                    && features
                        .has_argument_keys
                        .iter()
                        .any(|key| matches!(key, Key::Attribute(_))))
                || features.has_argument_tag_names.contains(&tag)
        })
    }

    /// cpp: StyleEngine::ScheduleInvalidationsForHasPseudoAffectedByInsertion /
    /// ...ByRemoval (style_engine.cc:2304-2423) for the element children
    /// `parent` gained or lost in this batch (StyleState::
    /// has_changed_children). Propagates the :has() flags onto inserted
    /// subtrees as Blink does at insertion, and returns which :has()
    /// invalidation the change needs: None for none, Some(false) for the
    /// ordinary walk (ForInsertion / ForRemoval), Some(true) for the walk
    /// limited to AffectedByPseudoInHas elements.
    pub(super) fn HasInvalidationForChildrenChange(
        &self,
        context: &StyleInvalidationRequest<'_>,
        parent: usize,
        changed: Option<&Option<Vec<usize>>>,
        rule_sets: Option<&[RetainedRuleSet]>,
    ) -> Option<bool> {
        let document = context.document;
        use matching::selector_checker::{
            ContainerInvalidationFlag as C, ElementInvalidationFlag as F,
        };
        // kFlagForSiblingDescendantRelationship (SiblingsAffectedByHasFlags;
        // CheckPseudoHasArgumentContext::GetSiblingsAffectedByHasFlags).
        const SIBLING_DESCENDANT: u8 = 2;
        // A change that is not a known element insertion or removal, or a
        // sheet without a retained RuleSet, keeps the ordinary walk.
        let (Some(Some(children)), Some(rule_sets)) = (changed, rule_sets) else {
            return Some(false);
        };
        if document.Query(parent).node.Type() != DOMNodeType::kElement {
            return Some(false);
        }
        let selectors = context.selectors.borrow();
        // InsertionOrRemovalPossiblyAffectHasStateOfAncestorsOrAncestorSiblings
        // (style_engine.cc:1461-1472).
        let parent_affects = selectors
            .ElementHasInvalidationFlag(parent, F::AncestorsOrAncestorSiblingsAffectedByHas)
            || selectors.SiblingsAffectedByHasFlags(parent) & SIBLING_DESCENDANT != 0;
        // '.a:has(+ .b)': any insertion or removal before '.b' changes the
        // sibling order the compound after the direct adjacent combinator
        // reads (style_engine.cc:2335-2346, 2389-2399).
        let direct_adjacent = selectors
            .ContainerHasInvalidationFlag(parent, C::ChildrenAffectedByDirectAdjacentRules);
        let previous_element = |index: usize| {
            let mut sibling = document.Traverse(index, StyleRelation::PreviousSibling).First();
            while let Some(current) = sibling {
                if document.Query(current).node.Type() == DOMNodeType::kElement {
                    return Some(current);
                }
                sibling = document.Traverse(current, StyleRelation::PreviousSibling).First();
            }
            None
        };
        // A removed element's previous sibling at removal time is not
        // retained (nor that of an element removed and reinserted in this
        // batch); the current children carrying sibling :has() flags stand
        // in for it, as InvalidateHasAncestors visits them.
        let any_child_sibling_flags = document.Traverse(parent, StyleRelation::Children).AsSlice().iter().any(|&child| {
            document.Query(child).node.Type() == DOMNodeType::kElement
                && selectors.SiblingsAffectedByHasFlags(child) != 0
        });
        let mut possibly_affecting = false;
        let mut needs_full = false;
        for &child in children {
            let inserted = document.Traverse(child, StyleRelation::Parent).First() == Some(parent)
                && document.Query(child).Has(StyleNodeState::Connected);
            let mut descendants_affect = false;
            let child_affects = if inserted {
                // InsertionOrRemovalPossiblyAffectHasStateOfPreviousSiblings
                // (style_engine.cc:1474-1480, 2312-2320).
                let previous_flags = previous_element(child)
                    .map_or(0, |previous| selectors.SiblingsAffectedByHasFlags(previous));
                if previous_flags != 0 {
                    selectors.SetSiblingsAffectedByHasFlags(child, previous_flags);
                    descendants_affect |= previous_flags & SIBLING_DESCENDANT != 0;
                }
                if parent_affects {
                    selectors.SetElementInvalidationFlag(
                        child,
                        F::AncestorsOrAncestorSiblingsAffectedByHas,
                    );
                    descendants_affect = true;
                }
                previous_flags != 0 || parent_affects || any_child_sibling_flags
            } else {
                parent_affects || any_child_sibling_flags
            };
            if !child_affects {
                continue;
            }
            possibly_affecting = true;
            // An insertion tests the inserted element, and its descendants
            // only when they may affect :has() states; a removal tests the
            // inclusive descendants (style_engine.cc:2342-2359, 2404-2414).
            // ElementTraversal does not enter shadow trees.
            let traverse_descendants = !inserted || descendants_affect;
            let mut stack = vec![child];
            while let Some(element) = stack.pop() {
                if document.Query(element).node.Type() != DOMNodeType::kElement {
                    continue;
                }
                if element != child && inserted {
                    // style_engine.cc:2348-2359: every inserted descendant
                    // carries the flag; the walk does not stop early.
                    selectors.SetElementInvalidationFlag(
                        element,
                        F::AncestorsOrAncestorSiblingsAffectedByHas,
                    );
                }
                if !needs_full
                    && (direct_adjacent
                        || Self::NeedsHasInvalidationForInsertedOrRemovedElement(
                            document, element, rule_sets,
                        ))
                {
                    needs_full = true;
                }
                if needs_full && !inserted {
                    break;
                }
                if traverse_descendants {
                    stack.extend(document.Traverse(element, StyleRelation::Children).AsSlice().iter().copied());
                }
            }
        }
        if !possibly_affecting {
            return None;
        }
        if needs_full {
            return Some(false);
        }
        // NeedsHasInvalidationForPseudoStateChange (style_engine.cc:2368-2373,
        // 2416-2422).
        rule_sets
            .iter()
            .any(|rules| !rules.Features().has_argument_pseudos.is_empty())
            .then_some(true)
    }

    // cpp: StyleEngine::InvalidateElementAffectedByHas (style_engine.cc:
    // 1511-1543). Non-subject Has schedules the compiled kPseudoHas
    // descendant and sibling sets on the affected anchor, rather than
    // promoting the complete document to style recalc.
    // Write document-wide fallbacks separately when requested.
    fn InvalidateNonSubjectHasInto(
        &self,
        context: &StyleInvalidationRequest<'_>,
        anchor: usize,
        candidates: &mut HashSet<usize>,
        fallback: Option<&mut HashSet<usize>>,
    ) {
        let document = context.document;
        use style_invalidation::invalidation_set::InvalidationLists;
        let mut descendants = Vec::new();
        let mut siblings = Vec::new();
        for (sheet_index, (sheet, _)) in context.sheets.previous_sheets.iter().enumerate() {
            let Some(rules) = context.sheets.rules.RuleSetForSheet(sheet) else {
                browser_tracing::instant(
                    "style_invalidation",
                    "StyleHasInvalidationFallback",
                    &[
                        ("anchor_id", document.Query(anchor).node.Id() as f64),
                        ("sheet", sheet_index as f64),
                        ("reason", 1.0),
                    ],
                );
                AddSubtree(document, document.Root(), fallback.unwrap_or(candidates));
                return;
            };
            let features = rules.Features();
            if features.non_descendant_has_invalidation
                || features
                    .scope_pseudo_states
                    .contains(&PseudoType::kPseudoHas)
            {
                browser_tracing::instant(
                    "style_invalidation",
                    "StyleHasInvalidationFallback",
                    &[
                        ("anchor_id", document.Query(anchor).node.Id() as f64),
                        ("sheet", sheet_index as f64),
                        (
                            "reason",
                            if features.non_descendant_has_invalidation {
                                2.0
                            } else {
                                3.0
                            },
                        ),
                    ],
                );
                AddSubtree(document, document.Root(), fallback.unwrap_or(candidates));
                return;
            }
            if let Some(set) = features
                .pseudo_state_invalidation
                .get(&PseudoType::kPseudoHas)
            {
                descendants.push(set.clone());
            }
            // RuleFeatureSet::CollectInvalidationSetsForPseudoClass
            // (kPseudoHas) also yields the sibling set of a :has() compound
            // followed by `+` / `~`; the invalidator applies it to the
            // anchor's following siblings.
            if let Some(set) = &features.has_sibling_invalidation {
                siblings.push(set.clone());
            }
        }
        if descendants.is_empty() && siblings.is_empty() {
            return;
        }
        let mut pending =
            style_invalidation::pending_invalidations::PendingInvalidations::default();
        pending.ScheduleInvalidationSetsForNode(
            &InvalidationLists {
                descendants,
                siblings,
            },
            anchor,
            document,
        );
        self.InvalidatePending(document, pending, candidates);
    }
}

fn ShadowTreeHasSlot(document: &StyleDocument, shadow_root: usize) -> bool {
    let mut stack = vec![shadow_root];
    while let Some(index) = stack.pop() {
        if document.Query(index).Has(StyleNodeState::Slot) {
            return true;
        }
        stack.extend_from_slice(document.Traverse(index, StyleRelation::Children).AsSlice());
    }
    false
}

fn DirtyDistributedHost(document: &StyleDocument, host: usize, dirty: &mut HashSet<usize>) {
    let Some(shadow_root) = document.Traverse(host, StyleRelation::ShadowRoot).First() else {
        return;
    };
    // A shadow tree without slots has no SlotAssignment to recalc
    // (ShadowRoot::HasSlotAssignment, slot_assignment.cc): no change of the
    // host's children or of the shadow tree's children redistributes
    // anything. A user-agent shadow tree's slots are created and kept by its
    // element (never removed by script), so one without a slot stays so;
    // e.g. a text control's inner editor value change re-styles nothing.
    if document.Query(shadow_root).ShadowRootMode()
        == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
        && !ShadowTreeHasSlot(document, shadow_root)
    {
        return;
    }
    AddSubtree(document, shadow_root, dirty);
    for &child in document.Traverse(host, StyleRelation::Children).AsSlice() {
        AddSubtree(document, child, dirty);
    }
}

pub(super) fn InvalidateSlotAssignmentForNode(
    document: &StyleDocument,
    index: usize,
    dirty: &mut HashSet<usize>,
) {
    if document.Query(index).Has(StyleNodeState::Slot) {
        if let Some(host) = document.OwnerShadowHost(index) {
            DirtyDistributedHost(document, host, dirty);
        }
        return;
    }
    let Some(parent) = document.Traverse(index, StyleRelation::Parent).First() else {
        return;
    };
    if document.Traverse(parent, StyleRelation::ShadowRoot).First().is_some() {
        DirtyDistributedHost(document, parent, dirty);
    }
}

pub(super) fn InvalidateSlotAssignmentForChildren(
    document: &StyleDocument,
    parent: usize,
    dirty: &mut HashSet<usize>,
) {
    if document.Traverse(parent, StyleRelation::ShadowRoot).First().is_some() {
        DirtyDistributedHost(document, parent, dirty);
        return;
    }
    if let Some(host) = document.OwnerShadowHost(parent) {
        // Adding/removing a slot anywhere in this shadow scope can redistribute
        // the host's light children and toggle fallback content.
        DirtyDistributedHost(document, host, dirty);
    }
}

/// A structural pseudo-state change on `subject` (Element::PseudoStateChanged
/// / an nth invalidation set): the subject goes straight to recalc, as
/// SetNeedsStyleRecalc does; its descendants, which Chromium reaches only
/// through the set's descendant features, stay candidates. Returns
/// 1 when the subject was newly marked.
pub(super) fn AddSubjectAndDescendants(
    document: &StyleDocument,
    subject: usize,
    dirty: &mut HashSet<usize>,
    candidates: &mut HashSet<usize>,
) -> usize {
    for &child in document.Traverse(subject, StyleRelation::Children).AsSlice() {
        AddSubtree(document, child, candidates);
    }
    if let Some(shadow_root) = document.Traverse(subject, StyleRelation::ShadowRoot).First() {
        AddSubtree(document, shadow_root, candidates);
    }
    usize::from(dirty.insert(subject))
}
