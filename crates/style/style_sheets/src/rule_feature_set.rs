// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! RuleFeatureSet (core/css/rule_feature_set.h:57-101): the selector
//! features RuleSet::AddRule collects for each selector (rule_set.cc:213-233),
//! with the user-action and attribute invalidation sets
//! RuleInvalidationDataVisitor builds from them.
#![allow(non_snake_case)]
use crate::{
    css_selector::{CSSSelectorComplex, MatchType, PseudoType, PseudoTypeMap, PseudoTypeSet},
    invalidation::selector_pre_match::SelectorPreMatch,
    media_query_result::MediaQueryResultFlags,
};
use foundation::AtomicString;
use memory_allocator::MemoryAllocator;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AttributeInvalidationKey {
    Class(AtomicString),
    Id(AtomicString),
    Attribute(AtomicString),
}
pub struct AttributeInvalidation {
    pub set: crate::invalidation::invalidation_set::InvalidationSetRef,
    pub siblings: bool,
    pub cross_tree: bool,
}

pub struct RuleFeatureSet {
    owner: MemoryAllocator,
    pub uses_window_inactive_selector: bool,
    /// A non-subject :has() this set cannot express as a descendant or
    /// sibling invalidation set (inside @scope, under a shadow combinator,
    /// in a nested complex selector or :nth-child(of :has)); the owner keeps
    /// its conservative whole-document route for it.
    pub non_descendant_has_invalidation: bool,
    /// The sibling half of RuleInvalidationData::pseudo_invalidation_sets_
    /// for CSSSelector::kPseudoHas (rule_invalidation_data_visitor.cc:
    /// 590-640 UpdateFeaturesFromCombinator, 925-993
    /// AddFeaturesToInvalidationSetsForSimpleSelector): a :has() compound
    /// followed by `+` / `~` invalidates the anchor's following siblings
    /// that carry the features of the last compound in that adjacent chain,
    /// or their descendants with the subject's features.
    pub has_sibling_invalidation: Option<crate::invalidation::invalidation_set::InvalidationSetRef>,
    pub attribute_invalidation: HashMap<
        AttributeInvalidationKey, AttributeInvalidation, std::hash::RandomState, MemoryAllocator,
    >,
    /// RuleInvalidationData::{classes,ids,attributes}_in_has_argument_
    /// (rule_invalidation_data.h): the keys a :has() argument names. A class,
    /// id or attribute change walks the :has anchors only for these keys
    /// (RuleInvalidationData::NeedsHasInvalidationForClass / ForAttribute,
    /// StyleEngine::{Class,Id,Attribute}ChangedForElement).
    pub has_argument_keys: HashSet<AttributeInvalidationKey>,
    /// RuleInvalidationData::tag_names_in_has_argument_ (rule_invalidation_
    /// data.h), read by NeedsHasInvalidationForTagName for an inserted or
    /// removed element.
    pub has_argument_tag_names: HashSet<AtomicString>,
    /// RuleInvalidationData::universal_in_has_argument_: a compound of a
    /// :has() argument with no class, id, attribute, tag or pseudo-class, so
    /// any inserted or removed element may change the :has() state.
    pub universal_in_has_argument: bool,
    /// RuleInvalidationData::not_pseudo_in_has_argument_.
    pub not_pseudo_in_has_argument: bool,
    /// RuleInvalidationData::pseudos_in_has_argument_: a non-empty set is
    /// NeedsHasInvalidationForPseudoStateChange, which keeps the
    /// AffectedByPseudoInHas invalidation of an insertion or removal whose
    /// elements match no other :has() argument feature
    /// (style_engine.cc:2368-2373, 2416-2422).
    pub has_argument_pseudos: PseudoTypeSet,
    pub scope_pseudo_states: PseudoTypeSet,
    pub non_descendant_pseudo_states: PseudoTypeSet,
    pub media_query_result_flags: MediaQueryResultFlags,
    pub pseudo_state_invalidation:
        PseudoTypeMap<crate::invalidation::invalidation_set::InvalidationSetRef>,
    /// The sibling half of RuleInvalidationData::pseudo_invalidation_sets_
    /// for every pseudo-class but :has() (which keeps
    /// `has_sibling_invalidation`): a compound holding the pseudo-class
    /// followed by `+` / `~` (`.a:invalid + .b`, `.a:hover ~ .b .c`) gets a
    /// sibling invalidation set (rule_invalidation_data_visitor.cc:590-640
    /// UpdateFeaturesFromCombinator, 925-993
    /// AddFeaturesToInvalidationSetsForSimpleSelector), which
    /// StyleEngine::PseudoStateChangedForElement schedules on the changed
    /// element with the descendant set (style_engine.cc:1982-2021).
    pub pseudo_sibling_invalidation:
        PseudoTypeMap<crate::invalidation::invalidation_set::InvalidationSetRef>,
}

impl Default for RuleFeatureSet {
    fn default() -> Self {
        Self::new_in(&MemoryAllocator::default())
    }
}

impl RuleFeatureSet {
    pub(crate) fn new_in(owner: &MemoryAllocator) -> Self {
        Self {
            owner: owner.clone(),
            uses_window_inactive_selector: false,
            non_descendant_has_invalidation: false,
            has_sibling_invalidation: None,
            attribute_invalidation: HashMap::new_in(owner.clone()),
            has_argument_keys: Default::default(),
            has_argument_tag_names: Default::default(),
            universal_in_has_argument: false,
            not_pseudo_in_has_argument: false,
            has_argument_pseudos: Default::default(),
            scope_pseudo_states: Default::default(),
            non_descendant_pseudo_states: Default::default(),
            media_query_result_flags: Default::default(),
            pseudo_state_invalidation: Default::default(),
            pseudo_sibling_invalidation: Default::default(),
        }
    }

    // cpp: RuleFeatureSet::CollectFeaturesFromSelector, called by
    // RuleSet::AddRule (rule_set.cc:213-233) for each selector.
    pub fn CollectFeaturesFromSelector(
        &mut self,
        selector: CSSSelectorComplex<'_>,
        scope: Option<&crate::style_scope::StyleScope>,
    ) -> SelectorPreMatch {
        let mut metadata = FeatureMetadata::default();
        metadata.collect(selector, true, true);
        self.uses_window_inactive_selector |= metadata.window_inactive;
        if metadata.has {
            collect_has_argument_values(self, selector);
        }
        if metadata.has_combinator || metadata.cross_tree || metadata.has || scope.is_some() {
            collect_attribute_features(self, selector, &metadata, scope.is_some());
        }
        // RuleInvalidationDataVisitor (rule_invalidation_data_visitor.cc:
        // 741-751) sets InvalidatesSelf only in subject position. In
        // :empty + .target only the sibling set needs to reach .target.
        if metadata.empty_subject {
            use crate::invalidation::invalidation_set::DescendantInvalidationSet;
            self.pseudo_state_invalidation
                .get_or_insert_with(PseudoType::kPseudoEmpty, || {
                    DescendantInvalidationSet::CreateIn(&self.owner)
                })
                .borrow_mut()
                .SetInvalidatesSelf();
        }
        if !metadata.pseudos.is_empty() || scope.is_some() {
            collect_user_action_features(self, selector, metadata, scope);
        }
        SelectorPreMatch::kMayMatch
    }
}

/// RuleInvalidationDataVisitor::CollectValuesInHasArgument
/// (rule_invalidation_data_visitor.cc:1189-1219), run for every :has() the
/// visitor reaches, including those inside :is() / :where() / :not()
/// arguments: per compound of each relative selector, a compound without a
/// class, id, attribute, tag or pseudo-class value makes the argument
/// universal. Classes, ids and attributes are `has_argument_keys`.
fn collect_has_argument_values(features: &mut RuleFeatureSet, selector: CSSSelectorComplex<'_>) {
    use crate::css_selector::RelationType;
    for simple in selector.SimpleSelectors() {
        let Some(list) = simple.SelectorListOrParent() else {
            continue;
        };
        if simple.Match() == MatchType::kPseudoClass
            && simple.GetPseudoType() == PseudoType::kPseudoHas
        {
            for relative in list.ComplexSelectors() {
                let mut value_added = false;
                for argument_simple in relative.SimpleSelectors() {
                    if argument_simple.GetPseudoType() == PseudoType::kPseudoRelativeAnchor {
                        break;
                    }
                    value_added |=
                        add_value_of_simple_selector_in_has_argument(features, argument_simple);
                    if argument_simple.Relation() != RelationType::kSubSelector {
                        if !value_added {
                            features.universal_in_has_argument = true;
                        }
                        value_added = false;
                    }
                }
            }
        } else {
            for nested in list.ComplexSelectors() {
                collect_has_argument_values(features, nested);
            }
        }
    }
}

/// RuleInvalidationDataVisitor::AddValueOfSimpleSelectorInHasArgument
/// (rule_invalidation_data_visitor.cc:1126-1187).
fn add_value_of_simple_selector_in_has_argument(
    features: &mut RuleFeatureSet,
    simple: &crate::css_selector::CSSSelector,
) -> bool {
    if matches!(simple.Match(), MatchType::kClass | MatchType::kId) || simple.IsAttributeSelector()
    {
        // classes_in_has_argument_ / ids_in_has_argument_ /
        // attributes_in_has_argument_ are `has_argument_keys`.
        return true;
    }
    match simple.Match() {
        MatchType::kTag => {
            let name = simple.TagQName().LocalName().clone();
            // The universal type selector names no element: the compound
            // stays universal, so every inserted element is tested.
            if name.Utf8() == "*" {
                return false;
            }
            features.has_argument_tag_names.insert(name);
            true
        }
        MatchType::kPseudoClass => {
            match simple.GetPseudoType() {
                pseudo @ (PseudoType::kPseudoNot
                | PseudoType::kPseudoIs
                | PseudoType::kPseudoWhere
                | PseudoType::kPseudoParent) => {
                    if pseudo == PseudoType::kPseudoNot {
                        features.not_pseudo_in_has_argument = true;
                    }
                    // AddValuesInComplexSelectorInsideIsWhereNot (1111-1124).
                    if let Some(list) = simple.SelectorListOrParent() {
                        for complex in list.ComplexSelectors() {
                            for nested in complex.SimpleSelectors() {
                                add_value_of_simple_selector_in_has_argument(features, nested);
                            }
                        }
                    }
                }
                // :visited is ignored to prevent history leakage; :scope
                // inside :has() matches no argument element.
                PseudoType::kPseudoVisited | PseudoType::kPseudoScope => {}
                pseudo => {
                    features.has_argument_pseudos.insert(pseudo);
                }
            }
            true
        }
        _ => false,
    }
}

// cpp: RuleInvalidationDataVisitor::CollectMetadataFromSelector and
// CollectMetadataFromSelectorList (rule_invalidation_data_visitor.cc:402-483).
// Accumulate the combinators and pseudo states in one walk of the compiled
// selector, including its nested lists. Only construct invalidation sets for
// features that are present.
#[derive(Default)]
struct FeatureMetadata {
    pseudos: PseudoTypeSet,
    window_inactive: bool,
    empty_subject: bool,
    has: bool,
    has_combinator: bool,
    siblings: bool,
    outer_siblings: bool,
    cross_tree: bool,
    non_descendant: bool,
}

impl FeatureMetadata {
    fn collect(&mut self, selector: CSSSelectorComplex<'_>, mut subject: bool, top_level: bool) {
        use crate::css_selector::RelationType::*;
        for simple in selector.SimpleSelectors() {
            let pseudo = simple.GetPseudoType();
            let relation = simple.Relation();
            self.window_inactive |= pseudo == PseudoType::kPseudoWindowInactive;
            self.empty_subject |= subject && pseudo == PseudoType::kPseudoEmpty;
            self.has |= pseudo == PseudoType::kPseudoHas;
            self.has_combinator |= relation != kSubSelector;
            let adjacent = matches!(relation, kDirectAdjacent | kIndirectAdjacent);
            self.outer_siblings |= top_level && adjacent;
            self.siblings |= adjacent
                || matches!(
                    relation,
                    kRelativeDirectAdjacent | kRelativeIndirectAdjacent
                );
            self.cross_tree |= matches!(relation, kUAShadow | kShadowSlot | kShadowPart)
                || matches!(
                    pseudo,
                    PseudoType::kPseudoHost
                        | PseudoType::kPseudoHostContext
                        | PseudoType::kPseudoPart
                        | PseudoType::kPseudoSlotted
                );
            // Only siblings in the outer complex selector are covered by
            // the sibling set. A nested sibling needs the conservative path.
            self.non_descendant |= matches!(relation, kShadowSlot | kShadowPart)
                || (!top_level && adjacent)
                || matches!(
                    pseudo,
                    PseudoType::kPseudoHas
                        | PseudoType::kPseudoNthChild
                        | PseudoType::kPseudoNthLastChild
                        | PseudoType::kPseudoNthOfType
                        | PseudoType::kPseudoNthLastOfType
                );
            if !subject && is_user_action_pseudo(simple.Match(), pseudo) {
                self.pseudos.insert(pseudo);
            }
            if let Some(list) = simple.SelectorListOrParent() {
                // :is(), :where(), :not() and nesting preserve subject
                // position. Other lists contribute all their pseudo states.
                let nested_subject = subject
                    && matches!(
                        pseudo,
                        PseudoType::kPseudoIs
                            | PseudoType::kPseudoAny
                            | PseudoType::kPseudoWhere
                            | PseudoType::kPseudoNot
                            | PseudoType::kPseudoParent
                    );
                for nested in list.ComplexSelectors() {
                    self.collect(nested, nested_subject, false);
                }
            }
            subject &= matches!(relation, kSubSelector | kPseudoChild);
        }
    }
}

fn is_user_action_pseudo(kind: MatchType, pseudo: PseudoType) -> bool {
    matches!(kind, MatchType::kPseudoClass | MatchType::kPseudoElement)
        && matches!(
            pseudo,
            PseudoType::kPseudoHover
            | PseudoType::kPseudoActive
            | PseudoType::kPseudoActiveOption
            | PseudoType::kPseudoOpen
            | PseudoType::kPseudoFiltered
            | PseudoType::kPseudoFocus
            | PseudoType::kPseudoFocusVisible
            | PseudoType::kPseudoFocusWithin
            | PseudoType::kPseudoMultiSelectFocus
            | PseudoType::kPseudoSpatialNavigationFocus
            | PseudoType::kPseudoAnyLink
            | PseudoType::kPseudoWebkitAnyLink
            | PseudoType::kPseudoLink
            | PseudoType::kPseudoVisited
            | PseudoType::kPseudoPlaceholderShown
            | PseudoType::kPseudoDefault
            | PseudoType::kPseudoHasDatalist
            | PseudoType::kPseudoIndeterminate
            | PseudoType::kPseudoHas
            | PseudoType::kPseudoDir
            // SupportsInvalidation (rule_invalidation_data_visitor.cc:
            // 42-199): the form-validity and element-state pseudo-classes
            // DOM reports through Element::PseudoStateChanged
            // (ListedElement::SetNeedsValidityCheck, listed_element.cc:
            // 654-665; HTMLMediaElement and CustomStateSet) also get
            // pseudo invalidation sets, so a relational `form:invalid
            // .submit` or `input:invalid + label` is invalidated through
            // its sets instead of being missed.
            | PseudoType::kPseudoValid
            | PseudoType::kPseudoInvalid
            | PseudoType::kPseudoUserValid
            | PseudoType::kPseudoUserInvalid
            | PseudoType::kPseudoState
            | PseudoType::kPseudoPaused
            | PseudoType::kPseudoPlaying
            | PseudoType::kPseudoBuffering
            | PseudoType::kPseudoStalled
            | PseudoType::kPseudoMuted
            | PseudoType::kPseudoSeeking
            | PseudoType::kPseudoEmpty
            // SupportsInvalidation: ContainerNode::
            // CheckForSiblingStyleChanges reports a new first / last
            // child through Element::PseudoStateChanged
            // (container_node.cc:1696-1709), so a relational
            // `li:first-child .x` or `li:last-child + li` gets sets too.
            | PseudoType::kPseudoFirstChild
            | PseudoType::kPseudoLastChild
            | PseudoType::kPseudoOnlyChild
        )
}

fn all_pseudo_states(selector: CSSSelectorComplex<'_>) -> PseudoTypeSet {
    let mut metadata = FeatureMetadata::default();
    metadata.collect(selector, false, true);
    metadata.pseudos
}

/// The element-state pseudo-classes DOM reports through
/// Element::PseudoStateChanged (form validity, media playback, custom
/// state). They take only the descendant and sibling sets: none falls back to
/// the conservative whole-document subject scan of the user-action states.
fn element_state_pseudo(pseudo: PseudoType) -> bool {
    matches!(
        pseudo,
        PseudoType::kPseudoValid
            | PseudoType::kPseudoInvalid
            | PseudoType::kPseudoUserValid
            | PseudoType::kPseudoUserInvalid
            | PseudoType::kPseudoState
            | PseudoType::kPseudoPaused
            | PseudoType::kPseudoPlaying
            | PseudoType::kPseudoBuffering
            | PseudoType::kPseudoStalled
            | PseudoType::kPseudoMuted
            | PseudoType::kPseudoSeeking
    )
}

/// RuleInvalidationDataVisitor::AddFeaturesToInvalidationSets
/// (rule_invalidation_data_visitor.cc:861-890) for the :has() pseudo-class
/// of each compound. Walking from the subject, UpdateFeaturesFromCombinator
/// (590-640) takes the features of the compound right of the first adjacent
/// combinator as the sibling features, counts `+` into
/// max_direct_adjacent_selectors (`~` makes it unbounded) and clears them at
/// the next descendant or child combinator. A :has() compound reached with
/// sibling features gets a sibling invalidation set
/// (AddFeaturesToInvalidationSetsForSimpleSelector, 966-990): it invalidates
/// a matching following sibling itself when the sibling features are the
/// subject's, else that sibling's descendants with the subject's features.
/// A :has() compound reached without them is covered by the descendant set
/// `pseudo_state_invalidation[kPseudoHas]`. Returns false when :has() sits
/// where neither set reaches the subject: in a nested complex selector, in
/// :nth-child(of ...), or left of a shadow combinator.
fn collect_has_sibling_features(
    features: &mut RuleFeatureSet,
    selector: CSSSelectorComplex<'_>,
) -> bool {
    collect_pseudo_sibling_features(
        &features.owner,
        &mut features.has_sibling_invalidation,
        selector,
        PseudoType::kPseudoHas,
    )
}

/// The same walk for any other relational pseudo-class `pseudo`
/// (RuleInvalidationDataVisitor builds the sibling half of every pseudo
/// invalidation set this way): combines the sibling set of each compound
/// holding `pseudo` that a `+` / `~` chain reaches into `slot`. Returns false
/// where neither set reaches the subject, as for :has().
fn collect_pseudo_sibling_features(
    owner: &MemoryAllocator,
    slot: &mut Option<crate::invalidation::invalidation_set::InvalidationSetRef>,
    selector: CSSSelectorComplex<'_>,
    pseudo: PseudoType,
) -> bool {
    use crate::css_selector::RelationType::*;
    use crate::invalidation::invalidation_set::{InvalidationSet, SiblingInvalidationSet};
    fn in_compound(relation: crate::css_selector::RelationType) -> bool {
        matches!(relation, kSubSelector | kPseudoChild)
    }
    // Some(true) when the compound starting at `compound` holds `pseudo`,
    // directly or in a single-compound argument (`:not(:has(.x))`, a nesting
    // parent `.a:has(.x)`); None when a nested argument places it behind its
    // own combinator or under :nth-child(of ...).
    fn compound_has(compound: CSSSelectorComplex<'_>, pseudo: PseudoType) -> Option<bool> {
        let mut found = false;
        let mut cursor = Some(compound);
        while let Some(current) = cursor {
            let simple = current.First();
            if simple.GetPseudoType() == pseudo
                && matches!(
                    simple.Match(),
                    MatchType::kPseudoClass | MatchType::kPseudoElement
                )
            {
                found = true;
            } else if let Some(list) = simple.SelectorListOrParent() {
                for nested in list.ComplexSelectors() {
                    if !all_pseudo_states(nested).contains(&pseudo) {
                        continue;
                    }
                    if matches!(
                        simple.GetPseudoType(),
                        PseudoType::kPseudoNthChild | PseudoType::kPseudoNthLastChild
                    ) {
                        return None;
                    }
                    if nested
                        .SimpleSelectors()
                        .any(|nested_simple| !in_compound(nested_simple.Relation()))
                    {
                        // A nested complex selector (`:is(.group:has(.x) *)`):
                        // RuleInvalidationDataVisitor recurses into it with
                        // the outer descendant features
                        // (rule_invalidation_data_visitor.cc
                        // AddFeaturesToInvalidationSetsForSelectorList).
                        match nested_pseudo_position(nested, pseudo) {
                            // `pseudo` on the nested rightmost compound: the
                            // anchor is this compound's element.
                            Some(true) => found = true,
                            // `pseudo` only on compounds whose rightward
                            // combinator is descendant or child: the subject
                            // lies in the anchor's subtree, which the
                            // descendant set reaches.
                            Some(false) => {}
                            None => return None,
                        }
                        continue;
                    }
                    found = true;
                }
            }
            if !in_compound(simple.Relation()) {
                break;
            }
            cursor = current.NextSimpleSelector();
        }
        Some(found)
    }
    // The compound whose features the invalidated siblings carry, and
    // whether it is the subject (sibling_features == &descendant_features).
    let mut sibling: Option<(CSSSelectorComplex<'_>, bool)> = None;
    let mut max_direct_adjacent = 0u32;
    let mut is_subject = true;
    let mut compound = Some(selector);
    while let Some(start) = compound {
        let Some(has) = compound_has(start, pseudo) else {
            return false;
        };
        if has && !is_subject {
            if let Some((sibling_compound, sibling_is_subject)) = sibling {
                let set = SiblingInvalidationSet::CreateIn(None, owner);
                {
                    let mut value = set.borrow_mut();
                    collect_user_action_subject(&mut value, sibling_compound);
                    value.UpdateMaxDirectAdjacentSelectors(max_direct_adjacent);
                    if sibling_is_subject {
                        value.SetInvalidatesSelf();
                    } else {
                        collect_user_action_subject(
                            &mut value.EnsureSiblingDescendants(),
                            selector,
                        );
                    }
                }
                match slot.as_ref() {
                    Some(existing) => InvalidationSet::CombineSets(existing, &set),
                    None => *slot = Some(set),
                }
            }
        }
        // The last simple selector of this compound carries the combinator
        // to the next compound (last_in_compound->Relation()).
        let mut last = start;
        while in_compound(last.Relation()) {
            match last.NextSimpleSelector() {
                Some(next) => last = next,
                None => break,
            }
        }
        let next = last.NextSimpleSelector();
        if let Some(next) = next {
            match last.Relation() {
                relation @ (kDirectAdjacent | kIndirectAdjacent) => {
                    if sibling.is_none() {
                        sibling = Some((start, is_subject));
                        max_direct_adjacent = 0;
                    }
                    if max_direct_adjacent != SiblingInvalidationSet::kDirectAdjacentMax {
                        if relation == kDirectAdjacent {
                            max_direct_adjacent += 1;
                        } else {
                            max_direct_adjacent = SiblingInvalidationSet::kDirectAdjacentMax;
                        }
                    }
                }
                kDescendant | kChild => sibling = None,
                // A shadow combinator crosses a tree boundary these sets do
                // not follow from a pseudo-class anchor further left.
                _ => {
                    if all_pseudo_states(next).contains(&pseudo) {
                        return false;
                    }
                    sibling = None;
                }
            }
        }
        is_subject = false;
        compound = next;
    }
    true
}

/// Where `pseudo` sits in the nested complex selector `nested` (an :is() /
/// :where() / :not() argument with its own combinators): Some(true) when its
/// rightmost compound holds it (the anchor is the outer compound's element),
/// Some(false) when every compound holding it is joined to the compound on
/// its right by a descendant or child combinator (the outer subject lies in
/// the anchor's subtree), None otherwise (a sibling combinator, a shadow
/// combinator or a deeper nesting places the subject outside the subtree the
/// descendant set reaches). SimpleSelectors() walks right to left; a
/// compound's last simple selector carries the combinator to the compound on
/// its left.
fn nested_pseudo_position(nested: CSSSelectorComplex<'_>, pseudo: PseudoType) -> Option<bool> {
    use crate::css_selector::RelationType::*;
    let mut rightward: Option<crate::css_selector::RelationType> = None;
    let mut holds = false;
    let mut rightmost_holds = false;
    let mut in_rightmost = true;
    for simple in nested.SimpleSelectors() {
        if simple.GetPseudoType() == pseudo
            && matches!(
                simple.Match(),
                MatchType::kPseudoClass | MatchType::kPseudoElement
            )
        {
            holds = true;
        } else if let Some(list) = simple.SelectorListOrParent() {
            if list
                .ComplexSelectors()
                .any(|deeper| all_pseudo_states(deeper).contains(&pseudo))
            {
                return None;
            }
        }
        let relation = simple.Relation();
        if matches!(relation, kSubSelector | kPseudoChild) {
            continue;
        }
        // End of a compound.
        if holds {
            if in_rightmost {
                rightmost_holds = true;
            } else if !matches!(rightward, Some(kDescendant | kChild)) {
                return None;
            }
        }
        if !matches!(
            relation,
            kDescendant | kChild | kDirectAdjacent | kIndirectAdjacent
        ) {
            return None;
        }
        rightward = Some(relation);
        holds = false;
        in_rightmost = false;
    }
    // The leftmost compound ends the walk without a combinator.
    if holds {
        if in_rightmost {
            rightmost_holds = true;
        } else if !matches!(rightward, Some(kDescendant | kChild)) {
            return None;
        }
    }
    Some(rightmost_holds)
}
// cpp: RuleInvalidationDataVisitor::AddFeaturesToInvalidationSets and
// StyleEngine::{Class,Id,Attribute}ChangedForElement. Admit ordinary tree
// relations here; cross-tree keys retain the owner's conservative route.
fn collect_attribute_features(
    features: &mut RuleFeatureSet,
    selector: CSSSelectorComplex<'_>,
    metadata: &FeatureMetadata,
    scoped: bool,
) {
    use crate::css_selector::RelationType::*;
    use crate::invalidation::invalidation_set::DescendantInvalidationSet;
    use AttributeInvalidationKey as Key;
    fn keys(selector: CSSSelectorComplex<'_>, result: &mut Vec<Key>) {
        for simple in selector.SimpleSelectors() {
            match simple.Match() {
                MatchType::kClass => result.push(Key::Class(simple.Value().clone())),
                MatchType::kId => result.push(Key::Id(simple.Value().clone())),
                MatchType::kPseudoClass if simple.GetPseudoType() == PseudoType::kPseudoTarget => {
                    result.push(Key::Attribute(AtomicString::from_str("id")))
                }
                _ if simple.IsAttributeSelector() => {
                    result.push(Key::Attribute(simple.Attribute().LocalName().clone()))
                }
                _ => {}
            }
            if let Some(list) = simple.SelectorListOrParent() {
                for nested in list.ComplexSelectors() {
                    keys(nested, result);
                }
            }
        }
    }
    // cpp: RuleInvalidationDataVisitor::CollectValuesInHasArgument: every
    // class, id and attribute inside a :has() argument (including its nested
    // logical combinations) is recorded for the :has change gate.
    fn has_argument_keys(selector: CSSSelectorComplex<'_>, result: &mut Vec<Key>) {
        for simple in selector.SimpleSelectors() {
            let Some(list) = simple.SelectorListOrParent() else {
                continue;
            };
            for nested in list.ComplexSelectors() {
                if simple.GetPseudoType() == PseudoType::kPseudoHas {
                    keys(nested, result);
                } else {
                    has_argument_keys(nested, result);
                }
            }
        }
    }
    if metadata.has {
        let mut in_has = Vec::new();
        has_argument_keys(selector, &mut in_has);
        features.has_argument_keys.extend(in_has);
    }
    let cross_tree = scoped || metadata.cross_tree;
    let mut changed_keys = Vec::new();
    if cross_tree {
        keys(selector, &mut changed_keys);
    } else {
        let mut subject = true;
        for simple in selector.SimpleSelectors() {
            if !subject {
                match simple.Match() {
                    MatchType::kClass => changed_keys.push(Key::Class(simple.Value().clone())),
                    MatchType::kId => changed_keys.push(Key::Id(simple.Value().clone())),
                    MatchType::kPseudoClass
                        if simple.GetPseudoType() == PseudoType::kPseudoTarget =>
                    {
                        changed_keys.push(Key::Attribute(AtomicString::from_str("id")))
                    }
                    _ if simple.IsAttributeSelector() => {
                        changed_keys.push(Key::Attribute(simple.Attribute().LocalName().clone()))
                    }
                    _ => {}
                }
            }
            if let Some(list) = simple.SelectorListOrParent() {
                for nested in list.ComplexSelectors() {
                    // Logical combinations may carry ancestor/sibling keys
                    // even while their outer compound is the subject.
                    if !subject
                        || nested
                            .SimpleSelectors()
                            .any(|s| s.Relation() != kSubSelector)
                    {
                        keys(nested, &mut changed_keys);
                    }
                }
            }
            if simple.Relation() != kSubSelector && simple.Relation() != kPseudoChild {
                subject = false;
            }
        }
    }
    for key in changed_keys {
        let entry = features
            .attribute_invalidation
            .entry(key)
            .or_insert_with(|| AttributeInvalidation {
                set: DescendantInvalidationSet::CreateIn(&features.owner),
                siblings: false,
                cross_tree: false,
            });
        entry.siblings |= metadata.siblings;
        entry.cross_tree |= cross_tree;
        collect_user_action_subject(&mut entry.set.borrow_mut(), selector);
    }
}

fn collect_user_action_features(
    features: &mut RuleFeatureSet,
    selector: CSSSelectorComplex<'_>,
    metadata: FeatureMetadata,
    scope: Option<&crate::style_scope::StyleScope>,
) {
    use crate::invalidation::invalidation_set::DescendantInvalidationSet;
    let mut pseudos = metadata.pseudos;
    if pseudos.contains(&PseudoType::kPseudoHas) {
        features.non_descendant_has_invalidation |=
            scope.is_some() || !collect_has_sibling_features(features, selector);
    }
    if metadata.non_descendant {
        // An element-state pseudo-class the sets cannot reach (inside :has(),
        // under nth or a shadow part/slot) is never sent to the
        // document-wide subject scan: it has no set here, as before these
        // pseudo-classes had sets at all.
        pseudos.retain(|pseudo| !element_state_pseudo(pseudo));
        features.non_descendant_pseudo_states.union_with(pseudos);
    } else if metadata.outer_siblings {
        // RuleInvalidationDataVisitor: a pseudo-class left of `+` / `~`
        // invalidates through its sibling set, scheduled with the descendant
        // set on the changed element; only a compound the sets cannot reach
        // keeps the conservative non-descendant route.
        for pseudo in pseudos.iter() {
            // Combine into an existing Rc in place. Only insert for a new key.
            let siblings = &mut features.pseudo_sibling_invalidation;
            let mut slot = siblings.get(&pseudo).cloned();
            let vacant = slot.is_none();
            if !collect_pseudo_sibling_features(&features.owner, &mut slot, selector, pseudo) {
                if element_state_pseudo(pseudo) {
                    pseudos.remove(&pseudo);
                } else {
                    features.non_descendant_pseudo_states.insert(pseudo);
                }
            }
            if vacant {
                if let Some(set) = slot {
                    siblings.get_or_insert_with(pseudo, || set);
                }
            }
        }
    }
    let mut scoped = PseudoTypeSet::default();
    if let Some(scope) = scope {
        collect_scope_pseudo_states(scope, &mut scoped);
        scoped.retain(|pseudo| !element_state_pseudo(pseudo));
    }
    features.scope_pseudo_states.union_with(scoped);
    pseudos.union_with(scoped);
    for pseudo in pseudos.iter() {
        let mut set = features
            .pseudo_state_invalidation
            .get_or_insert_with(pseudo, || DescendantInvalidationSet::CreateIn(&features.owner))
            .borrow_mut();
        // Scope activation can depend on a user-action selector outside this rule.
        if scoped.contains(&pseudo) {
            set.SetWholeSubtreeInvalid();
            continue;
        }
        collect_user_action_subject(&mut set, selector);
    }
}

fn collect_user_action_subject(
    set: &mut crate::invalidation::invalidation_set::InvalidationSet,
    selector: CSSSelectorComplex<'_>,
) {
    use crate::css_selector::RelationType;
    let (mut class, mut attribute, mut tag, mut custom_pseudo) = (None, None, None, None);
    for simple in selector.SimpleSelectors() {
        match simple.Match() {
            MatchType::kId => {
                set.AddId(&simple.Value());
                return;
            }
            MatchType::kClass if class.is_none() => class = Some((*simple.Value()).clone()),
            MatchType::kTag if tag.is_none() => tag = Some(simple.TagQName().LocalName().clone()),
            MatchType::kPseudoElement
                if matches!(
                    simple.GetPseudoType(),
                    PseudoType::kPseudoWebKitCustomElement
                        | PseudoType::kPseudoBlinkInternalElement
                ) =>
            {
                custom_pseudo = Some((*simple.Value()).clone())
            }
            _ if simple.IsAttributeSelector() && attribute.is_none() => {
                attribute = Some(simple.Attribute().LocalName().clone())
            }
            _ => {}
        }
        if !matches!(
            simple.Relation(),
            RelationType::kSubSelector | RelationType::kPseudoChild
        ) {
            break;
        }
    }
    if let Some(class) = class {
        set.AddClass(&class);
    } else if let Some(attribute) = attribute {
        set.AddAttribute(&attribute);
    } else if let Some(tag) = tag {
        set.AddTagName(&tag);
    } else if let Some(custom_pseudo) = custom_pseudo {
        set.AddCustomPseudoName(&custom_pseudo);
    } else {
        set.SetWholeSubtreeInvalid();
    }
    // RuleInvalidationDataVisitor::UpdateFeaturesFromCombinator
    // (rule_invalidation_data_visitor.cc:635-637): a compound left of a
    // kUAShadow combinator (`input:hover::-webkit-inner-spin-button`)
    // invalidates into the host's UA shadow tree, so its descendant set is
    // tree-boundary crossing; StyleInvalidator::InvalidateShadowRootChildren
    // (style_invalidator.cc:236-268) descends into the shadow root only then.
    if !set.WholeSubtreeInvalid()
        && selector
            .SimpleSelectors()
            .any(|simple| simple.Relation() == RelationType::kUAShadow)
    {
        set.SetTreeBoundaryCrossing();
    }
}

fn collect_scope_pseudo_states(
    scope: &crate::style_scope::StyleScope,
    pseudos: &mut PseudoTypeSet,
) {
    for list in scope.From().into_iter().chain(scope.To()) {
        for selector in list.ComplexSelectors() {
            pseudos.union_with(all_pseudo_states(selector));
        }
    }
    if let Some(parent) = scope.Parent() {
        collect_scope_pseudo_states(parent, pseudos);
    }
}
