/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc.
 * All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
// cpp: third_party/blink/renderer/core/css/rule_set.h
// cpp: third_party/blink/renderer/core/css/rule_set.cc
// Maps RuleData, RuleMap storage/compaction and filtered transfer, selector
// bucketing/AddRule, RuleSet storage/intervals, recursive sheet/mixin ingestion,
// filtered diffs, media-result/route queries, substring matcher construction,
// and whole-RuleSet compaction. No production runtime bodies remain pending.
// Source ledger (effective = nonblank/noncomment/nonpreprocessor source lines;
// braces count, GC/layout/access-label/platform boilerplate excluded):
// h: 863 physical; 432 effective; 431 mapped; 1 source-only declaration omitted.
// cc: 1948 physical; 1406 effective; 1354 mapped; 52 debug-only lines omitted.
// Prior batch: h 359 mapped, cc 823 mapped. This batch adds h 62 effective
// lines at 239-243,353-357,360-367,373-384,390-398,409-417,657-672,699-702;
// h:361 (DISALLOW_NEW) and 363 (access label) are excluded.
// This batch adds cc 452 effective lines at 984-1292,1306-1477,1598-1657.
// cc:1311 (trace),1312 (DCHECK),1377 (debug all_rules),1451 (debug
// allow_unsorted) are excluded, not mapped. Previous debug-only omissions
// include cc:594,744-745. ApplyingMixin GC Trace at h:368-372 is omitted.
// The entire source pair is accounted for by mapped ranges/marked bodies,
// the boilerplate exclusions above, and these exact final ranges:
// Final batch maps h:532-536,706-710 (10 effective lines) and cc:1698-1794,
// 1800-1801 (79 effective lines). h:704 declares SortKeyframesRulesIfNeeded,
// which has no definition or call in the source pair; omitted, not mapped.
// Debug-only omitted, not mapped: cc:1796-1798 (3 effective lines),1809-1862
// (49 effective lines). Their preprocessor guards are boilerplate exclusions.
// Production runtime pending: h 0; cc 0.
// External import/navigation/clone/container/scope/property/binding/inspector
// bodies are mandatory typed operations; their source files are not claimed.

use crate::style_rule::{StyleRuleBaseRef, StyleRuleRef};
use crate::cascade_layer::CascadeLayer;
use crate::cascade_layered::CascadeLayered;
use crate::media_query_result::{MediaQueryResultFlags, MediaQuerySetResult};
use crate::css_values::CSSVariableData;
use crate::parsed_style_sheet::{
    ContainerSet as ContainerQuerySet, CachedMediaQueryEvaluator as MediaQueryEvaluator,
    QuerySet as MediaQuerySet, Unavailable,
};
use crate::rule_feature_set::RuleFeatureSet;
use crate::style_rule::MixinParameterBindings;
use crate::style_rule_counter_style::StyleRuleCounterStyle;
use crate::style_rule_font_feature_values::StyleRuleFontFeatureValues;
use crate::style_scope::StyleScope;
type StyleRuleKeyframes = crate::parsed_style_sheet::ConcreteKeyframes;
// Blink rule classes not translated yet (uninhabited; never parsed).
type StyleRuleViewTransition = Unavailable;
type StyleRulePositionTry = Unavailable;
type StyleRuleFontPaletteValues = Unavailable;
use crate::style_sheet_contents::{MixinMap, StyleSheetContents};
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use foundation::{AtomicString, String, TrustedIdentityBuildHasher};
use layout_style::style::computed_style_constants::PseudoId;
use std::collections::HashMap;
use std::rc::Rc;
use style_invalidation::selector_pre_match::SelectorPreMatch;
use style_model::css_selector::{
    CSSSelector, CSSSelectorComplex, GetPseudoId, LinkMatchMask, MatchType, PseudoType,
    QualifiedName, RelationType,
};
use style_model::css_selector_list::CSSSelectorList;
use crate::style_rule::{
    StyleRule, StyleRuleBase, StyleRuleFontFace, StyleRuleFunction, StyleRulePage,
    StyleRuleProperty,
};
use style_model::valid_property_filter::ValidPropertyFilter;

type RuleBucket = Vec<RuleData, memory_allocator::MemoryAllocator>;

// cpp: rule_set.h:63-69
pub type AddRuleFlags = u32;
pub const kRuleHasNoSpecialState: AddRuleFlags = 0;
pub const kRuleIsVisitedDependent: AddRuleFlags = 1;
pub const kRuleIsStartingStyle: AddRuleFlags = 2;

// cpp: rule_set.h:219-234. The union's two interpretations are selected by
// RuleMap::compacted; keeping one integer preserves the same state transition.
#[derive(Clone, Copy, Debug, Default)]
pub struct Extent {
    pub index: u32,
    pub length: usize,
}

// cpp: rule_set.h:214-287 RuleMap::buckets, a RobinHoodMap<AtomicString,
// Extent> (core/css/robin_hood_map.h:70-280). AtomicString equality is interned
// storage identity and its cached hash is already the source's content hash,
// so a second keyed SipHash pass only adds work to the hottest RuleMap lookup
// path. Keep ordinary content-keyed maps randomized; this table is restricted
// to resident AtomicString identities.
pub struct RuleBucketTable(
    HashMap<AtomicString, Extent, TrustedIdentityBuildHasher, memory_allocator::MemoryAllocator>,
);
impl RuleBucketTable {
    pub fn New(initial_capacity: usize) -> Self {
        Self::NewIn(initial_capacity, Default::default())
    }
    fn NewIn(initial_capacity: usize, owner: memory_allocator::MemoryAllocator) -> Self {
        Self(HashMap::with_capacity_and_hasher_in(initial_capacity, Default::default(), owner))
    }
    pub fn Find(&self, key: &AtomicString) -> Option<&Extent> {
        self.0.get(key)
    }
    pub fn FindMut(&mut self, key: &AtomicString) -> Option<&mut Extent> {
        self.0.get_mut(key)
    }
    pub fn Insert(&mut self, key: &AtomicString) -> Option<&mut Extent> {
        Some(self.0.entry(key.clone()).or_insert_with(Extent::default))
    }
    pub fn Entries(&self) -> Vec<(AtomicString, Extent)> {
        self.0
            .iter()
            .map(|(key, value)| (key.clone(), *value))
            .collect()
    }
}

// Owned UTF-8 pattern/id inputs for base::SubstringSetMatcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSetSubstringPattern {
    pub pattern: std::string::String,
    pub id: i32,
}

// cpp: base/substring_set_matcher/substring_set_matcher.h:25-343, as RuleSet uses it
// (rule_set.cc:1698-1760 Build, rule_set.cc:1659-1696 AnyMatch).
pub struct SubstringSetMatcher(Vec<RuleSetSubstringPattern>);
impl SubstringSetMatcher {
    pub fn new() -> Self {
        Self(Vec::new())
    }
    pub fn Build(&mut self, patterns: &[RuleSetSubstringPattern]) -> bool {
        self.0 = patterns.to_vec();
        true
    }
    pub fn AnyMatch(&self, value: &[u8]) -> bool {
        self.0.iter().any(|pattern| {
            !pattern.pattern.is_empty()
                && value
                    .windows(pattern.pattern.len())
                    .any(|candidate| candidate == pattern.pattern.as_bytes())
        })
    }
}

// cpp: shadow_element_names.h kPseudoWebkitMediaTrackCue, compared by
// DetermineValidPropertyFilter (rule_set.cc:87-117).
fn CueShadowPseudoId() -> AtomicString {
    AtomicString::from_str("-internal-media-track-cue")
}
// cpp: shadow_element_utils.cc:52-69 StringForUAShadowPseudoId, as
// ExtractBucketingValues reads it (rule_set.cc:332-350).
fn StringForUAShadowPseudoId(pseudo_id: PseudoId) -> AtomicString {
    match pseudo_id {
        PseudoId::kPseudoIdPlaceholder => AtomicString::from_str("-webkit-input-placeholder"),
        // ElementRuleCollector checks this bucket before rejecting author
        // rules from outside the UA shadow tree (element_rule_collector.cc:805-857).
        PseudoId::kPseudoIdPickerSelect => AtomicString::from_str("picker(select)"),
        _ => AtomicString::default(),
    }
}

// cpp: rule_set.h:793 navigation_state_ and the Document it is read from
// (Document::GetRouteMap). Rechrom has no route map or navigation state yet:
// both are uninhabited, so no document ever supplies one.
pub(crate) type NavigationState = Unavailable;
pub(crate) type Document = Unavailable;
fn NavigationStateForDocument(document: Option<&Document>) -> Option<&NavigationState> {
    document.map(|document| -> &NavigationState { match *document {} })
}

// cpp: rule_set.cc:984-1131 reads StyleRuleMedia::MediaQueries() for
// MatchMediaForAddRules, which retains the set in a MediaQuerySetResult.
fn MediaRuleQueries(rule: &crate::style_rule::StyleRuleMedia) -> Option<Rc<MediaQuerySet>> {
    rule.MediaQueries().map(|queries| Rc::new(queries.clone()))
}

// A GC base-pointer downcast retains its allocation. These owning projections
// do the same without copying the inline enum payload into a fresh Rc.
// Kept: Blink's To<StyleRuleX>/DynamicTo downcast template, one marker per
// StyleRuleBase variant (4).
pub trait TypedRuleKind {
    type Target;
    fn Get(rule: &StyleRuleBase) -> Option<&Self::Target>;
}
pub struct TypedRuleRef<K: TypedRuleKind> {
    base: StyleRuleBaseRef,
    kind: std::marker::PhantomData<K>,
}
impl<K: TypedRuleKind> TypedRuleRef<K> {
    pub fn new(base: StyleRuleBaseRef) -> Self {
        assert!(
            K::Get(&base).is_some(),
            "typed rule projection requires its variant"
        );
        Self {
            base,
            kind: std::marker::PhantomData,
        }
    }
    pub fn Base(&self) -> &StyleRuleBaseRef {
        &self.base
    }
    pub fn PtrEq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.base, &other.base)
    }
}
impl<K: TypedRuleKind> Clone for TypedRuleRef<K> {
    fn clone(&self) -> Self {
        Self::new(self.base.clone())
    }
}
impl<K: TypedRuleKind> std::ops::Deref for TypedRuleRef<K> {
    type Target = K::Target;
    fn deref(&self) -> &Self::Target {
        K::Get(&self.base).unwrap()
    }
}
macro_rules! inline_rule_kind {
    ($kind:ident, $variant:ident, $target:ident) => {
        pub struct $kind;
        impl TypedRuleKind for $kind {
            type Target = $target;
            fn Get(rule: &StyleRuleBase) -> Option<&Self::Target> {
                if let StyleRuleBase::$variant(rule) = rule {
                    Some(rule)
                } else {
                    None
                }
            }
        }
    };
}
inline_rule_kind!(PageRuleKind, Page, StyleRulePage);
inline_rule_kind!(FontFaceRuleKind, FontFace, StyleRuleFontFace);
inline_rule_kind!(PropertyRuleKind, Property, StyleRuleProperty);
inline_rule_kind!(FunctionRuleKind, Function, StyleRuleFunction);

pub struct RuleSetMixinBinding {
    pub argument: Option<Rc<CSSVariableData>>,
    pub default_value: Option<Rc<CSSVariableData>>,
    pub syntax: crate::css_syntax_definition::CSSSyntaxDefinition,
}
pub struct RuleSetCQDependentValue {
    pub data: Rc<CSSVariableData>,
    pub container_queries: Rc<ContainerQuerySet>,
}
pub type RuleSetMixinLocals = HashMap<String, Rc<CSSVariableData>>;
pub type RuleSetConditionalLocals = style_model::css_module_storage!(
    ContainerQueries, HashMap<String, Vec<RuleSetCQDependentValue>>
);

// cpp: rule_set.h:360-367,373-374. Rc identity is the cycle key, not mixin content.
pub struct ApplyingMixin {
    pub mixin: StyleRuleBaseRef,
    pub invoking_apply_rule: StyleRuleBaseRef,
    pub mixin_parameter_bindings: Rc<MixinParameterBindings>,
}
pub type ApplyMixinsStack = Vec<ApplyingMixin>;

// cpp: style_rule.cc:604-624,642-821 StyleRuleBase::Clone / Renest, as
// RuleSet invokes it for @apply/@contents/@result group clones: their
// children are re-nested under `parent` and carry the exact binding owner
// into MatchResult.
fn CloneRule(
    rule: &StyleRuleBaseRef,
    parent: Option<StyleRuleRef>,
    bindings: Option<Rc<MixinParameterBindings>>,
) -> StyleRuleBaseRef {
    use crate::style_rule::{
        StyleRuleApplyMixin, StyleRuleContainer, StyleRuleContentsStatement, StyleRuleMedia,
        StyleRuleResult, StyleRuleSupports,
    };
    fn clone_child(
        child: &StyleRuleBaseRef,
        parent: Option<StyleRuleRef>,
        bindings: Option<Rc<MixinParameterBindings>>,
    ) -> StyleRuleBaseRef {
        let clone_children = |children: &[StyleRuleBaseRef]| {
            children
                .iter()
                .map(|child| clone_child(child, parent.clone(), bindings.clone()))
                .collect::<Vec<_>>()
        };
        let share = |value| Rc::new_in(value, Rc::allocator(child).clone());
        match child.as_ref() {
            StyleRuleBase::Style(style) => {
                let parent_for_selector = parent
                    .clone()
                    .map(|parent| parent.SelectorsHandle().clone());
                let selectors = style.Selectors().Copy().Renest(parent_for_selector);
                let cloned = StyleRule::IntoRef(StyleRule::Create(
                    selectors.as_ref().clone(),
                    style.Properties().ImmutableCopyIfNeeded(),
                    bindings.clone(),
                ));
                if let Some(children) = style.ChildRules() {
                    for child in children.iter() {
                        cloned.AddChildRule(clone_child(
                            child,
                            Some(cloned.clone()),
                            bindings.clone(),
                        ));
                    }
                }
                share(StyleRuleBase::Style(cloned))
            }
            StyleRuleBase::NestedDeclarations(nested) => {
                let inner = nested.InnerStyleRule();
                let parent_for_selector = parent
                    .map(|parent| parent.SelectorsHandle().clone());
                let selectors = inner.Selectors().Copy().Renest(parent_for_selector);
                let cloned = StyleRule::Create(
                    selectors.as_ref().clone(),
                    inner.Properties().ImmutableCopyIfNeeded(),
                    bindings,
                );
                share(StyleRuleBase::NestedDeclarations(Rc::new(
                    crate::style_rule_nested_declarations::StyleRuleNestedDeclarations::new(
                        nested.NestingType(),
                        cloned,
                    ),
                )))
            }
            StyleRuleBase::Result(group) => share(StyleRuleBase::Result(
                StyleRuleResult::CopyWithRules(group, clone_children(group.ChildRules())),
            )),
            StyleRuleBase::ApplyMixin(group) => share(StyleRuleBase::ApplyMixin(
                StyleRuleApplyMixin::CopyWithRules(group, clone_children(group.ChildRules())),
            )),
            StyleRuleBase::Contents(group) => share(StyleRuleBase::Contents(
                StyleRuleContentsStatement::CopyWithRules(
                    group,
                    clone_children(group.ChildRules()),
                ),
            )),
            StyleRuleBase::Media(group) => share(StyleRuleBase::Media(
                StyleRuleMedia::CopyWithRules(group, clone_children(group.ChildRules())),
            )),
            StyleRuleBase::Supports(group) => share(StyleRuleBase::Supports(
                StyleRuleSupports::CopyWithRules(group, clone_children(group.ChildRules())),
            )),
            StyleRuleBase::Container(group) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
                share(StyleRuleBase::Container(StyleRuleContainer::CopyWithRules(
                    group, clone_children(group.ChildRules()),
                )))
            }
            _ => panic!("unsupported rule inside @mixin expansion"),
        }
    }

    let share = |value| Rc::new_in(value, Rc::allocator(rule).clone());
    match rule.as_ref() {
        StyleRuleBase::ApplyMixin(rule) => share(StyleRuleBase::ApplyMixin(
            StyleRuleApplyMixin::CopyWithRules(
                rule,
                rule.ChildRules()
                    .iter()
                    .map(|child| clone_child(child, parent.clone(), bindings.clone()))
                    .collect(),
            ),
        )),
        StyleRuleBase::Contents(rule) => share(StyleRuleBase::Contents(
            StyleRuleContentsStatement::CopyWithRules(
                rule,
                rule.ChildRules()
                    .iter()
                    .map(|child| clone_child(child, parent.clone(), bindings.clone()))
                    .collect(),
            ),
        )),
        StyleRuleBase::Result(rule) => share(StyleRuleBase::Result(
            StyleRuleResult::CopyWithRules(
                rule,
                rule.ChildRules()
                    .iter()
                    .map(|child| clone_child(child, parent.clone(), bindings.clone()))
                    .collect(),
            ),
        )),
        _ => unreachable!("RuleSet only clones @apply/@contents/@result during ingestion"),
    }
}

// cpp: style_rule_function_declarations.h:24 Properties(), read by
// RuleSet::FlattenMixinLocals (rule_set.cc:1133-1198): the custom-property
// declarations of an @function/@mixin body as (name, value) pairs.
pub(crate) fn FunctionDeclarationValues(
    rule: &crate::style_rule_function_declarations::StyleRuleFunctionDeclarations,
) -> Vec<(String, Rc<CSSVariableData>)> {
    use style_values::CSSPropertyID;
    use crate::css_property_value::CSSPropertyValue;
    use crate::css_property_value_set::CSSPropertyValueSetRuleHandle;
    use crate::css_value::CSSValuePayload;
    let properties = rule.Properties();
    let collect = |values: &[CSSPropertyValue]| {
        values
            .iter()
            .filter_map(|property| {
                if property.PropertyID() != CSSPropertyID::kVariable {
                    return None;
                }
                let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload()
                else {
                    return None;
                };
                Some((
                    String::from_utf16(
                        property
                            .CustomPropertyName()
                            .utf16_units()
                            .unwrap_or_default(),
                    ),
                    value.data.clone(),
                ))
            })
            .collect()
    };
    match properties.as_ref() {
        CSSPropertyValueSetRuleHandle::Immutable(set) => collect(set.Properties()),
        CSSPropertyValueSetRuleHandle::Mutable(set) => collect(set.borrow().Properties()),
    }
}

// cpp: rule_set.cc:87-117
fn DetermineValidPropertyFilter(
    selector: CSSSelectorComplex<'_>,
) -> ValidPropertyFilter {
    for current in selector.SimpleSelectors() {
        if current.Match() == MatchType::kPseudoElement
            && *current.Value() == CueShadowPseudoId()
        {
            return ValidPropertyFilter::kCue;
        }
        let result = match current.GetPseudoType() {
            PseudoType::kPseudoCue => Some(ValidPropertyFilter::kCue),
            PseudoType::kPseudoFirstLetter => Some(ValidPropertyFilter::kFirstLetter),
            PseudoType::kPseudoFirstLine => Some(ValidPropertyFilter::kFirstLine),
            PseudoType::kPseudoMarker => Some(ValidPropertyFilter::kMarker),
            PseudoType::kPseudoSelection
            | PseudoType::kPseudoTargetText
            | PseudoType::kPseudoGrammarError
            | PseudoType::kPseudoSpellingError
            | PseudoType::kPseudoHighlight
            | PseudoType::kPseudoSearchText => Some(ValidPropertyFilter::kHighlight),
            _ => None,
        };
        if let Some(result) = result {
            return result;
        }
    }
    ValidPropertyFilter::kNoFilter
}
// cpp: rule_set.cc:119-143
fn SelectorListHasLinkOrVisited(list: Option<&CSSSelectorList>) -> bool {
    list.is_some_and(|list| {
        list.ComplexSelectors()
            .any(|selector| selector.HasLinkOrVisited())
    })
}
fn DetermineLinkMatchType(
    flags: AddRuleFlags,
    selector: CSSSelectorComplex<'_>,
    scope: Option<&StyleScope>,
) -> u32 {
    let scoped = scope.is_some_and(|scope| {
        SelectorListHasLinkOrVisited(scope.From())
            || SelectorListHasLinkOrVisited(scope.To())
    });
    if selector.HasLinkOrVisited() || scoped {
        if flags & kRuleIsVisitedDependent != 0 {
            LinkMatchMask::kMatchVisited as u32
        } else {
            LinkMatchMask::kMatchLink as u32
        }
    } else {
        LinkMatchMask::kMatchAll as u32
    }
}

// cpp: rule_set.h:81-177; rule_set.cc:145-233
pub struct RuleData {
    rule: StyleRuleRef,
    selector_index: u32,
    position: u32,
    specificity: u32,
    link_match_type: u32,
    valid_property_filter: ValidPropertyFilter,
    is_entirely_covered_by_bucketing: bool,
    is_easy: bool,
    is_starting_style: bool,
    bloom_hash_size: u8,
    bloom_hash_pos: u32,
    subject_filter: u32,
}
impl Clone for RuleData {
    fn clone(&self) -> Self {
        Self {
            rule: self.rule.clone(),
            selector_index: self.selector_index,
            position: self.position,
            specificity: self.specificity,
            link_match_type: self.link_match_type,
            valid_property_filter: self.valid_property_filter,
            is_entirely_covered_by_bucketing: self.is_entirely_covered_by_bucketing,
            is_easy: self.is_easy,
            is_starting_style: self.is_starting_style,
            bloom_hash_size: self.bloom_hash_size,
            bloom_hash_pos: self.bloom_hash_pos,
            subject_filter: self.subject_filter,
        }
    }
}
impl RuleData {
    pub const kSelectorIndexBits: usize = 13;
    pub const kPositionBits: usize = 18;
    pub fn new(
        rule: StyleRuleRef,
        selector_index: u32,
        position: u32,
        scope: Option<&StyleScope>,
        flags: AddRuleFlags,
        backing: &mut Vec<u16>,
    ) -> Self {
        let selector_index = selector_index & ((1 << Self::kSelectorIndexBits) - 1);
        let selector = rule.Selectors().ComplexAt(selector_index as usize);
        let specificity = selector.Specificity() & 0xffffff;
        let link_match_type = DetermineLinkMatchType(flags, selector, scope);
        let valid_property_filter = DetermineValidPropertyFilter(selector);
        let mut result = Self {
            rule,
            selector_index,
            position: position & ((1 << Self::kPositionBits) - 1),
            specificity,
            link_match_type,
            valid_property_filter,
            is_entirely_covered_by_bucketing: false,
            is_easy: false,
            is_starting_style: flags & kRuleIsStartingStyle != 0,
            bloom_hash_size: 0,
            bloom_hash_pos: 0,
            subject_filter: 0,
        };
        result.ComputeBloomFilterHashes(scope, backing);
        result
    }
    pub fn GetPosition(&self) -> u32 {
        self.position
    }
    pub fn Rule(&self) -> &StyleRuleRef {
        &self.rule
    }
    #[inline]
    pub fn Selector(&self) -> CSSSelectorComplex<'_> {
        self.rule
            .Selectors()
            .ComplexAt(self.selector_index as usize)
    }
    // cpp: rule_set.h:104-106. The cursor borrows the actual shared selectors;
    // their coverage bit has interior mutation, just like the GC-owned source.
    pub fn MutableSelector(&self) -> CSSSelectorComplex<'_> {
        self.Selector()
    }
    pub fn SelectorIndex(&self) -> u32 {
        self.selector_index
    }
    #[inline]
    pub fn IsEntirelyCoveredByBucketing(&self) -> bool {
        self.is_entirely_covered_by_bucketing
    }
    #[inline]
    pub fn SelectorIsEasy(&self) -> bool {
        self.is_easy
    }
    pub fn IsStartingStyle(&self) -> bool {
        self.is_starting_style
    }
    pub fn Specificity(&self) -> u32 {
        self.specificity
    }
    pub fn LinkMatchType(&self) -> u32 {
        self.link_match_type
    }
    pub fn GetValidPropertyFilter(&self) -> ValidPropertyFilter {
        self.valid_property_filter
    }
    #[inline]
    pub fn RejectElement(&self, element_filter: u32) -> bool {
        element_filter & self.subject_filter != self.subject_filter
    }
    #[inline]
    pub fn DescendantSelectorIdentifierHashes<'a>(&self, backing: &'a [u16]) -> &'a [u16] {
        let start = self.bloom_hash_pos as usize;
        &backing[start..start + self.bloom_hash_size as usize]
    }
    pub fn ComputeEntirelyCoveredByBucketing(&mut self) {
        // cpp: rule_set.cc:169-179 RuleData::ComputeEntirelyCoveredByBucketing (EasySelectorChecker::IsEasy).
        self.is_easy = crate::easy_selector_checker::IsEasy(self.Selector());
        self.is_entirely_covered_by_bucketing = self
            .Selector()
            .SimpleSelectors()
            .all(|selector| selector.IsCoveredByBucketing());
    }
    pub fn ResetEntirelyCoveredByBucketing(&mut self) {
        UnmarkAsCoveredByBucketing(self.Selector());
        self.is_entirely_covered_by_bucketing = false;
    }
    pub fn ComputeBloomFilterHashes(
        &mut self,
        scope: Option<&StyleScope>,
        backing: &mut Vec<u16>,
    ) {
        if backing.len() >= 16777216 {
            return;
        }
        self.bloom_hash_pos = backing.len() as u32;
        let mut subject_filter = self.subject_filter;
        // cpp: rule_set.cc:192-223 RuleData::ComputeBloomFilterHashes (SelectorFilter::CollectIdentifierHashes).
        crate::selector_filter::CollectIdentifierHashes(self.Selector(), scope, backing, &mut subject_filter);
        self.subject_filter = subject_filter;
        self.bloom_hash_size = (backing.len() - self.bloom_hash_pos as usize).min(255) as u8;
        self.bloom_hash_pos = reuse_bloom_tail(backing, self.bloom_hash_pos, self.bloom_hash_size);
    }
    pub fn MovedToDifferentRuleSet(&mut self, old: &[u16], new: &mut Vec<u16>, position: u32) {
        let new_pos = new.len();
        new.extend_from_slice(self.DescendantSelectorIdentifierHashes(old));
        self.bloom_hash_pos = new_pos as u32 & 0xffffff;
        self.position = position & ((1 << Self::kPositionBits) - 1);
    }
}
// cpp: rule_set.cc:213-223; kept separate so the source's truncation/reuse
// algorithm can be checked independently of incomplete selector dependencies.
fn reuse_bloom_tail(backing: &mut Vec<u16>, position: u32, size: u8) -> u32 {
    let pos = position as usize;
    let len = size as usize;
    if len > 0 && pos >= len && backing[pos - len..pos] == backing[pos..pos + len] {
        backing.truncate(pos);
        position - u32::from(size)
    } else {
        position
    }
}
// cpp: rule_set.cc:274-574
fn ShouldStopExtractingAtPseudoElement(pseudo_type: PseudoType) -> bool {
    use PseudoType::*;
    match pseudo_type {
        kPseudoCheckMark
        | kPseudoPickerIcon
        | kPseudoExpandIcon
        | kPseudoFirstLetter
        | kPseudoScrollButton
        | kPseudoScrollMarker
        | kPseudoAfter
        | kPseudoBefore
        | kPseudoInterestButton
        | kPseudoBackdrop
        | kPseudoMarker
        | kPseudoColumn
        | kPseudoViewTransition
        | kPseudoViewTransitionGroup
        | kPseudoViewTransitionGroupChildren
        | kPseudoViewTransitionImagePair
        | kPseudoViewTransitionNew
        | kPseudoViewTransitionOld
        | kPseudoScrollMarkerGroup
        | kPseudoOverscrollAreaParent
        | kPseudoOverscrollBackdrop
        | kPseudoSkeleton => true,
        kPseudoCue
        | kPseudoFirstLine
        | kPseudoSelection
        | kPseudoScrollbar
        | kPseudoScrollbarButton
        | kPseudoScrollbarCorner
        | kPseudoScrollbarThumb
        | kPseudoScrollbarTrack
        | kPseudoScrollbarTrackPiece
        | kPseudoSlotted
        | kPseudoPart
        | kPseudoResizer
        | kPseudoSearchText
        | kPseudoTargetText
        | kPseudoHighlight
        | kPseudoSpellingError
        | kPseudoGrammarError
        | kPseudoPlaceholder
        | kPseudoFileSelectorButton
        | kPseudoDetailsContent
        | kPseudoPermissionIcon
        | kPseudoPicker
        | kPseudoSelectListbox
        | kPseudoWebKitCustomElement
        | kPseudoBlinkInternalElement => false,
        _ => panic!("missing pseudo-element bucketing classification"),
    }
}
struct BucketingValues {
    id: AtomicString,
    class_name: AtomicString,
    attr_name: AtomicString,
    attr_value: AtomicString,
    is_exact_attr: bool,
    custom_pseudo_element_name: AtomicString,
    tag_name: AtomicString,
    part_name: AtomicString,
    ua_shadow_pseudo: AtomicString,
    pseudo_type: PseudoType,
    has_slotted: bool,
}
impl Default for BucketingValues {
    fn default() -> Self {
        Self {
            id: AtomicString::default(),
            class_name: AtomicString::default(),
            attr_name: AtomicString::default(),
            attr_value: AtomicString::default(),
            is_exact_attr: false,
            custom_pseudo_element_name: AtomicString::default(),
            tag_name: AtomicString::default(),
            part_name: AtomicString::default(),
            ua_shadow_pseudo: AtomicString::default(),
            pseudo_type: PseudoType::kPseudoUnknown,
            has_slotted: false,
        }
    }
}
fn ExtractBucketingValues(
    selector: &CSSSelector,
    scope: Option<&StyleScope>,
    values: &mut BucketingValues,
    ua_shadow_id: fn(PseudoId) -> AtomicString,
) -> bool {
    use MatchType::*;
    use PseudoType::*;
    match selector.Match() {
        kId => values.id = selector.Value().clone(),
        kClass => values.class_name = selector.Value().clone(),
        kTag => values.tag_name = selector.TagQName().LocalName().clone(),
        kPseudoElement | kPseudoClass | kPagePseudoClass => {
            if selector.Match() == kPseudoElement
                && ShouldStopExtractingAtPseudoElement(selector.GetPseudoType())
            {
                return false;
            }
            match selector.GetPseudoType() {
                kPseudoFocus
                | kPseudoCue
                | kPseudoLink
                | kPseudoVisited
                | kPseudoWebkitAnyLink
                | kPseudoAnyLink
                | kPseudoFocusVisible
                | kPseudoHost
                | kPseudoHostContext
                | kPseudoSlotted
                | kPseudoRoot
                | kPseudoActiveViewTransition
                | kPseudoUnbounded => {
                    values.pseudo_type = selector.GetPseudoType();
                    values.has_slotted |= values.pseudo_type == kPseudoSlotted;
                }
                kPseudoPicker if *selector.Argument() != AtomicString::from_str("select") => {}
                kPseudoPicker
                | kPseudoPlaceholder
                | kPseudoDetailsContent
                | kPseudoPermissionIcon
                | kPseudoFileSelectorButton
                | kPseudoSelectListbox
                | kPseudoScrollbarButton
                | kPseudoScrollbarCorner
                | kPseudoScrollbarThumb
                | kPseudoScrollbarTrack
                | kPseudoScrollbarTrackPiece => {
                    if values.pseudo_type == kPseudoUnknown {
                        values.pseudo_type = selector.GetPseudoType();
                        values.ua_shadow_pseudo = ua_shadow_id(GetPseudoId(values.pseudo_type));
                    }
                }
                kPseudoWebKitCustomElement | kPseudoBlinkInternalElement => {
                    values.custom_pseudo_element_name = selector.Value().clone();
                }
                kPseudoPart => values.part_name = selector.Value().clone(),
                kPseudoIs | kPseudoWhere | kPseudoParent => {
                    if let Some(list) = selector.SelectorListOrParent() {
                        if list.IsSingleComplexSelector() {
                            assert!(ExtractBucketingValues(
                                list.First().unwrap().First(),
                                scope,
                                values,
                                ua_shadow_id
                            ));
                        }
                    }
                }
                kPseudoScope => {
                    if let Some(scope) = scope {
                        if let Some(list) = scope.From() {
                            if list.IsSingleComplexSelector() {
                                assert!(ExtractBucketingValues(
                                    list.First().unwrap().First(),
                                    scope.Parent(),
                                    values,
                                    ua_shadow_id
                                ));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        kAttributeSet => {
            values.is_exact_attr = false;
            values.attr_name = selector.Attribute().LocalName().clone();
            values.attr_value = AtomicString::from_str("");
        }
        kAttributeExact | kAttributeHyphen | kAttributeList | kAttributeContain
        | kAttributeBegin | kAttributeEnd => {
            values.is_exact_attr = selector.Match() == kAttributeExact;
            values.attr_name = selector.Attribute().LocalName().clone();
            values.attr_value = selector.Value().clone();
        }
        _ => {}
    }
    true
}
fn ExtractBestBucketingValues(
    component: CSSSelectorComplex<'_>,
    scope: Option<&StyleScope>,
    values: &mut BucketingValues,
    ua_shadow_id: fn(PseudoId) -> AtomicString,
) {
    let mut current = Some(component);
    while let Some(selector) = current {
        if !ExtractBucketingValues(selector.First(), scope, values, ua_shadow_id) {
            return;
        }
        match selector.Relation() {
            RelationType::kSubSelector => current = selector.NextSimpleSelector(),
            RelationType::kUAShadow => {
                let originating = selector
                    .NextSimpleSelector()
                    .expect("UA shadow relation needs an originating compound");
                let mut originating_values = BucketingValues::default();
                ExtractBestBucketingValues(
                    originating,
                    scope,
                    &mut originating_values,
                    ua_shadow_id,
                );
                values.has_slotted |= originating_values.has_slotted;
                return;
            }
            _ => return,
        }
    }
}

// cpp: rule_set.h:676-679
#[derive(Clone, Copy, PartialEq, Eq)]
enum BucketCoverage {
    kIgnore,
    kCompute,
}

// The subject compound walk is identical for all buckets. Keep its key
// borrowed from BucketingValues and share the walk across selector kinds.
#[derive(Clone, Copy)]
enum BucketKey<'a> {
    Id(&'a AtomicString),
    Class(&'a AtomicString),
    Tag(&'a AtomicString),
    PseudoClass(PseudoType),
    AnyLink,
    Universal,
}

// cpp: rule_set.cc:550-585 (subject compound only)
fn MarkAsCoveredByBucketing(selector: CSSSelectorComplex<'_>, key: BucketKey<'_>) {
    use PseudoType::*;
    for current in selector.SimpleSelectors() {
        let covered = match (key, current.Match()) {
            (BucketKey::Id(id), MatchType::kId) => *current.Value() == *id,
            (BucketKey::Class(name), MatchType::kClass) => *current.Value() == *name,
            (BucketKey::Tag(name), MatchType::kTag) => {
                *current.TagQName().LocalName() == *name
                    && *current.TagQName().NamespaceURI() == AtomicString::from_str("*")
            }
            (BucketKey::PseudoClass(pseudo), MatchType::kPseudoClass) => {
                current.GetPseudoType() == pseudo
            }
            (BucketKey::AnyLink, MatchType::kPseudoClass) => {
                matches!(current.GetPseudoType(), kPseudoAnyLink | kPseudoWebkitAnyLink)
            }
            (BucketKey::Universal, MatchType::kUniversalTag) => {
                *current.TagQName() == QualifiedName::AnyQName()
            }
            _ => false,
        };
        if covered {
            current.SetCoveredByBucketing(true);
        }
        if current.Relation() != RelationType::kSubSelector {
            break;
        }
    }
}
fn UnmarkAsCoveredByBucketing(selector: CSSSelectorComplex<'_>) {
    for current in selector.SimpleSelectors() {
        current.SetCoveredByBucketing(false);
        if current.Relation() != RelationType::kSubSelector {
            break;
        }
    }
}

// cpp: rule_set.h:214-338; rule_set.cc:1487-1595
pub struct RuleMap {
    buckets: Option<RuleBucketTable>,
    backing: Vec<RuleData, memory_allocator::MemoryAllocator>,
    bucket_number: Vec<u32, memory_allocator::MemoryAllocator>,
    num_buckets: u32,
    compacted: bool,
}
impl Default for RuleMap {
    fn default() -> Self {
        Self::new_in(&Default::default())
    }
}
impl RuleMap {
    fn new_in(owner: &memory_allocator::MemoryAllocator) -> Self {
        Self {
            buckets: None,
            backing: Vec::new_in(owner.clone()),
            bucket_number: Vec::new_in(owner.clone()),
            num_buckets: 0,
            compacted: false,
        }
    }
}
impl RuleMap {
    pub fn Add(&mut self, key: &AtomicString, rule: &RuleData) -> bool {
        debug_assert!(!self.compacted);
        let table = self.buckets.get_or_insert_with(|| {
            RuleBucketTable::NewIn(8, self.backing.allocator().clone())
        });
        if table.Find(key).is_none() {
            let Some(extent) = table.Insert(key) else {
                return false;
            };
            extent.index = self.num_buckets;
            self.num_buckets += 1;
        }
        let extent = table
            .FindMut(key)
            .expect("successful insertion must be findable");
        let mut copy = rule.clone();
        copy.ComputeEntirelyCoveredByBucketing();
        self.bucket_number.push(extent.index);
        extent.length += 1;
        self.backing.push(copy);
        true
    }
    pub fn Find(&self, key: &AtomicString) -> &[RuleData] {
        let Some(extent) = self.buckets.as_ref().and_then(|table| table.Find(key)) else {
            return &[];
        };
        let start = extent.index as usize;
        &self.backing[start..start + extent.length]
    }
    pub fn IsEmpty(&self) -> bool {
        self.backing.is_empty()
    }
    pub fn IsCompacted(&self) -> bool {
        self.compacted
    }
    pub fn Buckets(&self) -> impl Iterator<Item = (AtomicString, &[RuleData])> {
        self.buckets
            .as_ref()
            .map(|table| table.Entries())
            .unwrap_or_default()
            .into_iter()
            .map(move |(key, extent)| {
                let start = extent.index as usize;
                (key, &self.backing[start..start + extent.length])
            })
    }
    pub fn Compact(&mut self) {
        if self.compacted {
            return;
        }
        if self.backing.is_empty() {
            debug_assert!(self.bucket_number.is_empty());
            self.compacted = true;
            return;
        }
        self.backing.shrink_to_fit();
        let (counts, mut order) =
            counting_sort_positions(&self.bucket_number, self.num_buckets as usize);
        let table = self.buckets.as_mut().expect("nonempty map has buckets");
        for (key, extent) in table.Entries() {
            table.FindMut(&key).unwrap().index = counts[extent.index as usize];
        }
        counting_sort_permute(
            &mut self.backing,
            &mut self.bucket_number,
            &mut order,
            &counts,
        );
        self.bucket_number.clear();
        self.compacted = true;
    }
    pub fn Uncompact(&mut self) {
        self.bucket_number.resize(self.backing.len(), 0);
        self.num_buckets = 0;
        if let Some(table) = self.buckets.as_mut() {
            for (key, extent) in table.Entries() {
                self.bucket_number[extent.index as usize..extent.index as usize + extent.length]
                    .fill(self.num_buckets);
                table.FindMut(&key).unwrap().index = self.num_buckets;
                self.num_buckets += 1;
            }
        }
        self.compacted = false;
    }
}
// cpp: rule_set.cc:1534-1579. These helpers split the exact counting sort into
// prefix/order computation and the same in-place cycles used by Chromium.
fn counting_sort_positions(numbers: &[u32], bucket_count: usize) -> (Vec<u32>, Vec<u32>) {
    let mut counts = vec![0u32; bucket_count];
    let mut order = Vec::with_capacity(numbers.len());
    for &bucket in numbers {
        order.push(counts[bucket as usize]);
        counts[bucket as usize] += 1;
    }
    let mut sum = 0;
    for count in &mut counts {
        debug_assert!(*count > 0);
        let new_sum = sum + *count;
        *count = sum;
        sum = new_sum;
    }
    (counts, order)
}
fn counting_sort_permute<T>(
    backing: &mut [T],
    numbers: &mut [u32],
    order: &mut [u32],
    counts: &[u32],
) {
    let mut index = 0;
    while index < backing.len() {
        let correct = (counts[numbers[index] as usize] + order[index]) as usize;
        if correct == index {
            index += 1;
        } else {
            backing.swap(index, correct);
            numbers.swap(index, correct);
            order.swap(index, correct);
        }
    }
}

// cpp: rule_set.cc:237-264. Explicit field borrows replace the source's
// member access, preserving the same fallback and coverage state changes.
fn AddToMapBucket(
    key: &AtomicString,
    map: &mut RuleMap,
    rule_data: &RuleData,
    universal_rules: &mut RuleBucket,
    need_compaction: &mut bool,
) {
    if map.IsCompacted() {
        map.Uncompact();
    }
    if !map.Add(key, rule_data) {
        let copy = rule_data.clone();
        UnmarkAsCoveredByBucketing(copy.MutableSelector());
        AddToVectorBucket(universal_rules, &copy, need_compaction);
        return;
    }
    *need_compaction = true;
}
fn AddToVectorBucket(
    rules: &mut RuleBucket,
    rule_data: &RuleData,
    need_compaction: &mut bool,
) {
    let mut copy = rule_data.clone();
    copy.ComputeEntirelyCoveredByBucketing();
    rules.push(copy);
    *need_compaction = true;
}

// cpp: rule_set.h:597-606; rule_set.cc:909-920. Rc preserves pointer identity for external payloads;
// CascadeLayer already owns its own stable pointer identity.
pub struct Interval<T> {
    pub value: Option<T>,
    pub start_position: u32,
}
fn add_interval<T>(
    value: Option<T>,
    position: u32,
    intervals: &mut Vec<Interval<T>>,
    same: impl Fn(Option<&T>, Option<&T>) -> bool,
) {
    if same(
        value.as_ref(),
        intervals
            .last()
            .and_then(|interval| interval.value.as_ref()),
    ) {
        return;
    }
    intervals.push(Interval {
        value,
        start_position: position,
    });
}
fn same_rc<T>(left: Option<&Rc<T>>, right: Option<&Rc<T>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Rc::ptr_eq(left, right),
        _ => false,
    }
}
fn layer_for_position<'a>(
    intervals: &'a [Interval<CascadeLayer>],
    outer: Option<&'a CascadeLayer>,
    position: u32,
) -> Option<&'a CascadeLayer> {
    if intervals.is_empty() || intervals[0].start_position > position {
        return outer;
    }
    for index in 1..intervals.len() {
        if intervals[index].start_position > position {
            return intervals[index - 1].value.as_ref();
        }
    }
    intervals.last().unwrap().value.as_ref()
}

// cpp: rule_set.h:730-833. Required feature state is constructed by its own
// dependency; all the empty collections/flags below are source initializers.
pub struct RuleSet {
    id_rules: RuleMap,
    class_rules: RuleMap,
    attr_rules: RuleMap,
    tag_rules: RuleMap,
    ua_shadow_pseudo_element_rules: RuleMap,
    input_rules: RuleMap,
    attr_substring_matchers: HashMap<AtomicString, SubstringSetMatcher>,
    link_pseudo_class_rules: RuleBucket,
    cue_pseudo_rules: RuleBucket,
    focus_pseudo_class_rules: RuleBucket,
    focus_visible_pseudo_class_rules: RuleBucket,
    scrollbar_rules: RuleBucket,
    universal_rules: RuleBucket,
    shadow_host_rules: RuleBucket,
    part_pseudo_rules: RuleBucket,
    slotted_pseudo_element_rules: RuleBucket,
    active_view_transition_rules: RuleBucket,
    unbounded_pseudo_class_rules: RuleBucket,
    root_element_rules: RuleBucket,
    features: RuleFeatureSet,
    page_rules: Vec<CascadeLayered<TypedRuleRef<PageRuleKind>>>,
    font_face_rules: style_model::css_module_storage!(
        Fonts, Vec<CascadeLayered<TypedRuleRef<FontFaceRuleKind>>>
    ),
    font_feature_values_rules: style_model::css_module_storage!(
        Fonts, Vec<CascadeLayered<Rc<StyleRuleFontFeatureValues>>>
    ),
    view_transition_rules: Vec<CascadeLayered<Rc<StyleRuleViewTransition>>>,
    keyframes_rules: style_model::css_module_storage!(
        Animations, Vec<CascadeLayered<Rc<StyleRuleKeyframes>>>
    ),
    property_rules: style_model::css_module_storage!(
        PropertyRules, Vec<CascadeLayered<TypedRuleRef<PropertyRuleKind>>>
    ),
    counter_style_rules: Vec<CascadeLayered<Rc<StyleRuleCounterStyle>>>,
    position_try_rules: Vec<CascadeLayered<Rc<StyleRulePositionTry>>>,
    function_rules: style_model::css_module_storage!(
        Functions, Vec<CascadeLayered<TypedRuleRef<FunctionRuleKind>>>
    ),
    font_palette_values_rules: Vec<Rc<StyleRuleFontPaletteValues>>,
    media_query_set_results: Vec<MediaQuerySetResult>,
    navigation_state: Option<Rc<NavigationState>>,
    has_bucket_for_style_attr: bool,
    must_check_universal_bucket_for_shadow_host: bool,
    rule_count: u32,
    need_compaction: bool,
    implicit_outer_layer: Option<CascadeLayer>,
    layer_intervals: Vec<Interval<CascadeLayer>>,
    container_query_intervals: style_model::css_module_storage!(
        ContainerQueries, Vec<Interval<Rc<ContainerQuerySet>>>
    ),
    scope_intervals: Vec<Interval<Rc<StyleScope>>>,
    bloom_hash_backing: Vec<u16>,
    // An applied mixin can depend on a map with no assigned identifier.
    mixin_dependency: style_model::css_module_storage!(Mixins, Option<Option<u64>>),
}
impl RuleSet {
    // cpp: rule_set.cc:235; rule_set.h:792-833
    pub fn new() -> Self {
        Self::new_in(&Default::default())
    }

    pub(crate) fn new_in(owner: &memory_allocator::MemoryAllocator) -> Self {
        Self {
            id_rules: RuleMap::new_in(owner),
            class_rules: RuleMap::new_in(owner),
            attr_rules: RuleMap::new_in(owner),
            tag_rules: RuleMap::new_in(owner),
            ua_shadow_pseudo_element_rules: RuleMap::new_in(owner),
            input_rules: RuleMap::new_in(owner),
            attr_substring_matchers: HashMap::new(),
            link_pseudo_class_rules: Vec::new_in(owner.clone()),
            cue_pseudo_rules: Vec::new_in(owner.clone()),
            focus_pseudo_class_rules: Vec::new_in(owner.clone()),
            focus_visible_pseudo_class_rules: Vec::new_in(owner.clone()),
            scrollbar_rules: Vec::new_in(owner.clone()),
            universal_rules: Vec::new_in(owner.clone()),
            shadow_host_rules: Vec::new_in(owner.clone()),
            part_pseudo_rules: Vec::new_in(owner.clone()),
            slotted_pseudo_element_rules: Vec::new_in(owner.clone()),
            active_view_transition_rules: Vec::new_in(owner.clone()),
            unbounded_pseudo_class_rules: Vec::new_in(owner.clone()),
            root_element_rules: Vec::new_in(owner.clone()),
            page_rules: Vec::new(),
            font_face_rules: Default::default(),
            font_feature_values_rules: Default::default(),
            view_transition_rules: Vec::new(),
            keyframes_rules: Default::default(),
            property_rules: Default::default(),
            counter_style_rules: Vec::new(),
            position_try_rules: Vec::new(),
            function_rules: Default::default(),
            font_palette_values_rules: Vec::new(),
            media_query_set_results: Vec::new(),
            layer_intervals: Vec::new(),
            container_query_intervals: Default::default(),
            scope_intervals: Vec::new(),
            bloom_hash_backing: Vec::new(),
            features: RuleFeatureSet::new_in(owner),
            navigation_state: None,
            has_bucket_for_style_attr: false,
            must_check_universal_bucket_for_shadow_host: false,
            rule_count: 0,
            need_compaction: false,
            implicit_outer_layer: None,
            mixin_dependency: Default::default(),
        }
    }
    // cpp: rule_set.h:681-689; rule_set.cc:587-890
    fn FindBestBucketAndAdd(
        &mut self,
        component: CSSSelectorComplex<'_>,
        rule_data: &RuleData,
        scope: Option<&StyleScope>,
        coverage: BucketCoverage,
    ) {
        use PseudoType::*;
        let mut values = BucketingValues::default();
        ExtractBestBucketingValues(component, scope, &mut values, StringForUAShadowPseudoId);
        if values.has_slotted {
            AddToVectorBucket(
                &mut self.slotted_pseudo_element_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if !values.ua_shadow_pseudo.empty() {
            assert!(values.part_name.empty());
            AddToMapBucket(
                &values.ua_shadow_pseudo,
                &mut self.ua_shadow_pseudo_element_rules,
                rule_data,
                &mut self.universal_rules,
                &mut self.need_compaction,
            );
            return;
        }
        if !values.part_name.empty() {
            assert!(values.ua_shadow_pseudo.empty());
            AddToVectorBucket(
                &mut self.part_pseudo_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if values.pseudo_type == kPseudoFocus {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::PseudoClass(values.pseudo_type));
            }
            AddToVectorBucket(
                &mut self.focus_pseudo_class_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if values.pseudo_type == kPseudoFocusVisible {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::PseudoClass(values.pseudo_type));
            }
            AddToVectorBucket(
                &mut self.focus_visible_pseudo_class_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if matches!(
            values.pseudo_type,
            kPseudoScrollbarButton
                | kPseudoScrollbarCorner
                | kPseudoScrollbarThumb
                | kPseudoScrollbarTrack
                | kPseudoScrollbarTrackPiece
        ) {
            AddToVectorBucket(
                &mut self.scrollbar_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if values.pseudo_type == kPseudoActiveViewTransition {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::PseudoClass(values.pseudo_type));
            }
            AddToVectorBucket(
                &mut self.active_view_transition_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if values.pseudo_type == kPseudoUnbounded {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::PseudoClass(values.pseudo_type));
            }
            AddToVectorBucket(
                &mut self.unbounded_pseudo_class_rules,
                rule_data,
                &mut self.need_compaction,
            );
            return;
        }
        if !values.id.empty() {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::Id(&values.id));
            }
            AddToMapBucket(
                &values.id,
                &mut self.id_rules,
                rule_data,
                &mut self.universal_rules,
                &mut self.need_compaction,
            );
            return;
        }
        if !values.class_name.empty() {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::Class(&values.class_name));
            }
            AddToMapBucket(
                &values.class_name,
                &mut self.class_rules,
                rule_data,
                &mut self.universal_rules,
                &mut self.need_compaction,
            );
            return;
        }
        if !values.attr_name.empty() {
            if values.tag_name == AtomicString::from_str("input")
                && values.attr_name == AtomicString::from_str("type")
                && values.is_exact_attr
            {
                if coverage == BucketCoverage::kCompute {
                    MarkAsCoveredByBucketing(component, BucketKey::Tag(&values.tag_name));
                }
                AddToMapBucket(
                    &values.attr_value.ToAsciiLower(),
                    &mut self.input_rules,
                    rule_data,
                    &mut self.universal_rules,
                    &mut self.need_compaction,
                );
                return;
            }
            AddToMapBucket(
                &values.attr_name,
                &mut self.attr_rules,
                rule_data,
                &mut self.universal_rules,
                &mut self.need_compaction,
            );
            if values.attr_name == AtomicString::from_str("style") {
                self.has_bucket_for_style_attr = true;
            }
            return;
        }
        if !values.custom_pseudo_element_name.empty() {
            AddToMapBucket(
                &values.custom_pseudo_element_name,
                &mut self.ua_shadow_pseudo_element_rules,
                rule_data,
                &mut self.universal_rules,
                &mut self.need_compaction,
            );
            return;
        }
        match values.pseudo_type {
            kPseudoCue => {
                AddToVectorBucket(
                    &mut self.cue_pseudo_rules,
                    rule_data,
                    &mut self.need_compaction,
                );
                return;
            }
            kPseudoLink | kPseudoVisited | kPseudoAnyLink | kPseudoWebkitAnyLink => {
                if coverage == BucketCoverage::kCompute {
                    MarkAsCoveredByBucketing(component, BucketKey::AnyLink);
                }
                AddToVectorBucket(
                    &mut self.link_pseudo_class_rules,
                    rule_data,
                    &mut self.need_compaction,
                );
                return;
            }
            kPseudoFocus | kPseudoFocusVisible | kPseudoSlotted => unreachable!("handled above"),
            kPseudoHost | kPseudoHostContext => {
                AddToVectorBucket(
                    &mut self.shadow_host_rules,
                    rule_data,
                    &mut self.need_compaction,
                );
                return;
            }
            kPseudoRoot => {
                if coverage == BucketCoverage::kCompute {
                    MarkAsCoveredByBucketing(
                        component,
                        BucketKey::PseudoClass(values.pseudo_type),
                    );
                }
                AddToVectorBucket(
                    &mut self.root_element_rules,
                    rule_data,
                    &mut self.need_compaction,
                );
                return;
            }
            _ => {}
        }
        if !values.tag_name.empty() {
            if coverage == BucketCoverage::kCompute {
                MarkAsCoveredByBucketing(component, BucketKey::Tag(&values.tag_name));
            }
            AddToMapBucket(
                &values.tag_name,
                &mut self.tag_rules,
                rule_data,
                &mut self.universal_rules,
                &mut self.need_compaction,
            );
            return;
        }
        if component.IsScopeContaining() || component.IsOrContainsHostPseudoClass() {
            self.must_check_universal_bucket_for_shadow_host = true;
        }
        MarkAsCoveredByBucketing(component, BucketKey::Universal);
        AddToVectorBucket(
            &mut self.universal_rules,
            rule_data,
            &mut self.need_compaction,
        );
    }
    pub fn AddRule(
        &mut self,
        rule: StyleRuleRef,
        selector_index: u32,
        flags: AddRuleFlags,
        container_queries: Option<Rc<ContainerQuerySet>>,
        layer: Option<CascadeLayer>,
        scope: Option<Rc<StyleScope>>,
    ) {
        if selector_index >= 1 << RuleData::kSelectorIndexBits
            || self.rule_count >= 1 << RuleData::kPositionBits
        {
            return;
        }
        let mut data = RuleData::new(
            rule.clone(),
            selector_index,
            self.rule_count,
            scope.as_deref(),
            flags,
            &mut self.bloom_hash_backing,
        );
        self.rule_count += 1;
        // cpp: rule_set.cc:213-233. The inspector's SelectorScope
        // (core/inspector/invalidation_set_to_selector_map.h:89-93) records nothing in Rechrom.
        if self.features.CollectFeaturesFromSelector(data.Selector(), scope.as_deref())
            == SelectorPreMatch::kNeverMatches
        {
            return;
        }
        self.FindBestBucketAndAdd(
            data.MutableSelector(),
            &data,
            scope.as_deref(),
            BucketCoverage::kCompute,
        );
        if data.LinkMatchType() == LinkMatchMask::kMatchLink as u32 {
            data.ResetEntirelyCoveredByBucketing();
            let visited = RuleData::new(
                rule,
                data.SelectorIndex(),
                data.GetPosition(),
                scope.as_deref(),
                flags | kRuleIsVisitedDependent,
                &mut self.bloom_hash_backing,
            );
            self.FindBestBucketAndAdd(
                visited.MutableSelector(),
                &visited,
                scope.as_deref(),
                BucketCoverage::kIgnore,
            );
        }
        self.AddRuleToLayerIntervals(layer, data.GetPosition());
        if let Some(intervals) = self.container_query_intervals.first_mut() {
            add_interval(container_queries, data.GetPosition(), intervals, same_rc);
        }
        add_interval(
            scope,
            data.GetPosition(),
            &mut self.scope_intervals,
            same_rc,
        );
    }
    // cpp: rule_set.h:419-622 (storage accessors, excluding pending compact)
    pub fn Features(&self) -> &RuleFeatureSet {
        &self.features
    }
    pub fn IdRules(&self, key: &AtomicString) -> &[RuleData] {
        self.id_rules.Find(key)
    }
    pub fn ClassRules(&self, key: &AtomicString) -> &[RuleData] {
        self.class_rules.Find(key)
    }
    pub fn AttrRules(&self, key: &AtomicString) -> &[RuleData] {
        self.attr_rules.Find(key)
    }
    pub fn TagRules(&self, key: &AtomicString) -> &[RuleData] {
        self.tag_rules.Find(key)
    }
    pub fn InputRules(&self, key: &AtomicString) -> &[RuleData] {
        self.input_rules.Find(key)
    }
    pub fn UAShadowPseudoElementRules(&self, key: &AtomicString) -> &[RuleData] {
        self.ua_shadow_pseudo_element_rules.Find(key)
    }
    pub fn UAShadowPseudoElementRuleBuckets(
        &self,
    ) -> impl Iterator<Item = (AtomicString, &[RuleData])> {
        self.ua_shadow_pseudo_element_rules.Buckets()
    }
    pub fn LinkPseudoClassRules(&self) -> &[RuleData] {
        &self.link_pseudo_class_rules
    }
    pub fn CuePseudoRules(&self) -> &[RuleData] {
        &self.cue_pseudo_rules
    }
    pub fn FocusPseudoClassRules(&self) -> &[RuleData] {
        &self.focus_pseudo_class_rules
    }
    pub fn FocusVisiblePseudoClassRules(&self) -> &[RuleData] {
        &self.focus_visible_pseudo_class_rules
    }
    pub fn ScrollbarRules(&self) -> &[RuleData] {
        &self.scrollbar_rules
    }
    pub fn UniversalRules(&self) -> &[RuleData] {
        &self.universal_rules
    }
    pub fn ShadowHostRules(&self) -> &[RuleData] {
        &self.shadow_host_rules
    }
    pub fn PartPseudoRules(&self) -> &[RuleData] {
        &self.part_pseudo_rules
    }
    pub fn SlottedPseudoElementRules(&self) -> &[RuleData] {
        &self.slotted_pseudo_element_rules
    }
    pub fn ActiveViewTransitionRules(&self) -> &[RuleData] {
        &self.active_view_transition_rules
    }
    pub fn UnboundedPseudoClassRules(&self) -> &[RuleData] {
        &self.unbounded_pseudo_class_rules
    }
    pub fn RootElementRules(&self) -> &[RuleData] {
        &self.root_element_rules
    }
    /// Returns every selector-bearing RuleData retained by this RuleSet.
    ///
    /// This is intentionally an identity-preserving view over the translated
    /// buckets.  Production collectors use it to prove that every selector in
    /// a retained StyleRule has a RuleData entry before making the translated
    /// buckets authoritative.  Callers must still use the keyed bucket
    /// accessors for candidate selection.
    pub fn AllRuleData(&self) -> impl Iterator<Item = &RuleData> {
        // Bucketing only indexes RuleMap's backing store. Inventory walks
        // need neither the keys nor a copy of every bucket on media changes.
        [
            self.id_rules.backing.as_slice(),
            self.class_rules.backing.as_slice(),
            self.attr_rules.backing.as_slice(),
            self.tag_rules.backing.as_slice(),
            self.ua_shadow_pseudo_element_rules.backing.as_slice(),
            self.input_rules.backing.as_slice(),
            self.link_pseudo_class_rules.as_slice(),
            self.cue_pseudo_rules.as_slice(),
            self.focus_pseudo_class_rules.as_slice(),
            self.focus_visible_pseudo_class_rules.as_slice(),
            self.scrollbar_rules.as_slice(),
            self.universal_rules.as_slice(),
            self.shadow_host_rules.as_slice(),
            self.part_pseudo_rules.as_slice(),
            self.slotted_pseudo_element_rules.as_slice(),
            self.active_view_transition_rules.as_slice(),
            self.unbounded_pseudo_class_rules.as_slice(),
            self.root_element_rules.as_slice(),
        ]
        .into_iter()
        .flatten()
    }
    pub fn PageRules(&self) -> &[CascadeLayered<TypedRuleRef<PageRuleKind>>] {
        &self.page_rules
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddPageRule(
        &mut self,
        rule: TypedRuleRef<PageRuleKind>,
        layer: Option<CascadeLayer>,
    ) {
        self.need_compaction = true;
        self.page_rules.push(CascadeLayered::new(rule, layer));
    }
    pub fn FontFaceRules(&self) -> &[CascadeLayered<TypedRuleRef<FontFaceRuleKind>>] {
        self.font_face_rules.first().map_or(&[], Vec::as_slice)
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddFontFaceRule(
        &mut self,
        rule: TypedRuleRef<FontFaceRuleKind>,
        layer: Option<CascadeLayer>,
    ) {
        if let Some(rules) = self.font_face_rules.first_mut() {
            self.need_compaction = true;
            rules.push(CascadeLayered::new(rule, layer));
        }
    }
    pub fn FontFeatureValuesRules(&self) -> &[CascadeLayered<Rc<StyleRuleFontFeatureValues>>] {
        self.font_feature_values_rules.first().map_or(&[], Vec::as_slice)
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddFontFeatureValuesRule(
        &mut self,
        rule: Rc<StyleRuleFontFeatureValues>,
        layer: Option<CascadeLayer>,
    ) {
        if let Some(rules) = self.font_feature_values_rules.first_mut() {
            self.need_compaction = true;
            rules.push(CascadeLayered::new(rule, layer));
        }
    }
    pub fn ViewTransitionRules(&self) -> &[CascadeLayered<Rc<StyleRuleViewTransition>>] {
        &self.view_transition_rules
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddViewTransitionRule(
        &mut self,
        rule: Rc<StyleRuleViewTransition>,
        layer: Option<CascadeLayer>,
    ) {
        self.need_compaction = true;
        self.view_transition_rules
            .push(CascadeLayered::new(rule, layer));
    }
    pub fn KeyframesRules(&self) -> &[CascadeLayered<Rc<StyleRuleKeyframes>>] {
        self.keyframes_rules.first().map_or(&[], Vec::as_slice)
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddKeyframesRule(
        &mut self,
        rule: Rc<StyleRuleKeyframes>,
        layer: Option<CascadeLayer>,
    ) {
        if let Some(rules) = self.keyframes_rules.first_mut() {
            self.need_compaction = true;
            rules.push(CascadeLayered::new(rule, layer));
        }
    }
    pub fn PropertyRules(&self) -> &[CascadeLayered<TypedRuleRef<PropertyRuleKind>>] {
        self.property_rules.first().map_or(&[], Vec::as_slice)
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddPropertyRule(
        &mut self,
        rule: TypedRuleRef<PropertyRuleKind>,
        layer: Option<CascadeLayer>,
    ) {
        if let Some(rules) = self.property_rules.first_mut() {
            self.need_compaction = true;
            rules.push(CascadeLayered::new(rule, layer));
        }
    }
    pub fn CounterStyleRules(&self) -> &[CascadeLayered<Rc<StyleRuleCounterStyle>>] {
        &self.counter_style_rules
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddCounterStyleRule(
        &mut self,
        rule: Rc<StyleRuleCounterStyle>,
        layer: Option<CascadeLayer>,
    ) {
        self.need_compaction = true;
        self.counter_style_rules
            .push(CascadeLayered::new(rule, layer));
    }
    pub fn PositionTryRules(&self) -> &[CascadeLayered<Rc<StyleRulePositionTry>>] {
        &self.position_try_rules
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddPositionTryRule(
        &mut self,
        rule: Rc<StyleRulePositionTry>,
        layer: Option<CascadeLayer>,
    ) {
        self.need_compaction = true;
        self.position_try_rules
            .push(CascadeLayered::new(rule, layer));
    }
    pub fn FunctionRules(&self) -> &[CascadeLayered<TypedRuleRef<FunctionRuleKind>>] {
        self.function_rules.first().map_or(&[], Vec::as_slice)
    }
    // cpp: rule_set.cc:922-982 category insertion
    pub fn AddFunctionRule(
        &mut self,
        rule: TypedRuleRef<FunctionRuleKind>,
        layer: Option<CascadeLayer>,
    ) {
        if let Some(rules) = self.function_rules.first_mut() {
            self.need_compaction = true;
            rules.push(CascadeLayered::new(rule, layer));
        }
    }
    pub fn FontPaletteValuesRules(&self) -> &[Rc<StyleRuleFontPaletteValues>] {
        &self.font_palette_values_rules
    }
    pub fn AddFontPaletteValuesRule(&mut self, rule: Rc<StyleRuleFontPaletteValues>) {
        self.need_compaction = true;
        self.font_palette_values_rules.push(rule);
    }
    pub fn HasAnyAttrRules(&self) -> bool {
        !self.attr_rules.IsEmpty()
    }
    pub fn HasAnyInputRules(&self) -> bool {
        !self.input_rules.IsEmpty()
    }
    pub fn HasSlottedRules(&self) -> bool {
        !self.slotted_pseudo_element_rules.is_empty()
    }
    pub fn HasPartPseudoRules(&self) -> bool {
        !self.part_pseudo_rules.is_empty()
    }
    pub fn HasBucketForStyleAttribute(&self) -> bool {
        self.has_bucket_for_style_attr
    }
    pub fn MustCheckUniversalBucketForShadowHost(&self) -> bool {
        self.must_check_universal_bucket_for_shadow_host
    }
    pub fn HasUAShadowPseudoElementRules(&self) -> bool {
        !self.ua_shadow_pseudo_element_rules.IsEmpty()
    }
    pub fn HasCascadeLayers(&self) -> bool {
        self.implicit_outer_layer.is_some()
    }
    pub fn CascadeLayers(&self) -> &CascadeLayer {
        self.implicit_outer_layer
            .as_ref()
            .expect("cascade layers must exist")
    }
    pub fn RuleCount(&self) -> u32 {
        self.rule_count
    }
    // cpp: rule_set.h:532-536
    pub fn CompactRulesIfNeeded(&mut self) {
        if self.need_compaction {
            self.CompactRules();
        }
    }
    pub fn AssertCompacted(&self) {
        debug_assert!(!self.need_compaction);
    }
    pub fn SingleScope(&self) -> Option<&StyleScope> {
        if self.scope_intervals.len() == 1 && self.scope_intervals[0].start_position == 0 {
            self.scope_intervals[0].value.as_deref()
        } else {
            None
        }
    }
    pub fn DependingOnMixins(&self) -> bool {
        self.mixin_dependency.first().is_some_and(Option::is_some)
    }
    pub fn DependingOnOutdatedMixins(&self, current_identifier: Option<u64>) -> bool {
        self.mixin_dependency.first().copied().flatten()
            .is_some_and(|identifier| identifier != current_identifier)
    }
    pub fn LayerIntervals(&self) -> &[Interval<CascadeLayer>] {
        &self.layer_intervals
    }
    pub fn ContainerQueryIntervals(&self) -> &[Interval<Rc<ContainerQuerySet>>] {
        self.container_query_intervals.first().map(Vec::as_slice).unwrap_or_default()
    }
    pub fn ScopeIntervals(&self) -> &[Interval<Rc<StyleScope>>] {
        &self.scope_intervals
    }
    #[inline]
    pub fn BloomHashBacking(&self) -> &[u16] {
        &self.bloom_hash_backing
    }
    // cpp: rule_set.h:716-725; rule_set.cc:1479-1485
    pub fn EnsureImplicitOuterLayer(&mut self) -> CascadeLayer {
        self.implicit_outer_layer
            .get_or_insert_with(CascadeLayer::default)
            .clone()
    }
    pub fn GetOrAddSubLayer(
        &mut self,
        layer: Option<CascadeLayer>,
        name: &[AtomicString],
    ) -> CascadeLayer {
        layer
            .unwrap_or_else(|| self.EnsureImplicitOuterLayer())
            .GetOrAddSubLayer(name)
    }
    // cpp: rule_set.cc:892-920
    pub fn AddRuleToLayerIntervals(&mut self, layer: Option<CascadeLayer>, position: u32) {
        let layer = match layer {
            Some(layer) => layer,
            None if self.layer_intervals.is_empty() => return,
            None => self.EnsureImplicitOuterLayer(),
        };
        add_interval(
            Some(layer),
            position,
            &mut self.layer_intervals,
            |left, right| left == right,
        );
    }
    // cpp: rule_set.cc:1294-1304
    pub fn MatchMediaForAddRules(
        &mut self,
        evaluator: &MediaQueryEvaluator,
        queries: Option<Rc<MediaQuerySet>>,
    ) -> bool {
        let Some(queries) = queries else {
            return true;
        };
        let result = evaluator.EvalMedia(
            &queries,
            &mut self.features.media_query_result_flags,
        );
        self.media_query_set_results
            .push(MediaQuerySetResult::new(queries, result));
        result
    }
    // cpp: rule_set.cc:1659-1696
    pub fn CanIgnoreEntireList(
        &self,
        list: &[RuleData],
        key: &AtomicString,
        value: &AtomicString,
    ) -> bool {
        let expected = self.attr_rules.Find(key);
        debug_assert_eq!(list.len(), expected.len());
        if !list.is_empty() {
            debug_assert_eq!(list.as_ptr(), expected.as_ptr());
        }
        if list.len() < 50 || value.length() == 0 {
            return false;
        }
        let Some(matcher) = self.attr_substring_matchers.get(key) else {
            return false;
        };
        !matcher.AnyMatch(value.ToAsciiLower().Utf8().as_bytes())
    }
    // cpp: rule_set.h:707-710; rule_set.cc:1698-1760
    fn CreateSubstringMatchers(
        attr_map: &RuleMap,
        scope_intervals: &[Interval<Rc<StyleScope>>],
        substring_matcher_map: &mut HashMap<AtomicString, SubstringSetMatcher>,
    ) {
        for (attr, ruleset) in attr_map.Buckets() {
            if ruleset.len() < 50 {
                continue;
            }
            let mut patterns = Vec::<RuleSetSubstringPattern>::new();
            let mut rule_index = 0;
            // Each compacted bucket preserves insertion/position order. Seek
            // forward through the actual scope intervals once for this bucket.
            let mut scope_cursor = 0;
            for rule in ruleset {
                while scope_cursor < scope_intervals.len()
                    && scope_intervals[scope_cursor].start_position <= rule.GetPosition()
                {
                    scope_cursor += 1;
                }
                let scope = scope_cursor
                    .checked_sub(1)
                    .and_then(|index| scope_intervals[index].value.as_deref());
                let mut values = BucketingValues::default();
                ExtractBestBucketingValues(
                    rule.Selector(),
                    scope,
                    &mut values,
                    StringForUAShadowPseudoId,
                );
                debug_assert_ne!(values.attr_name.length(), 0);
                if values.attr_value.length() == 0 {
                    if values.is_exact_attr {
                        continue;
                    }
                    patterns.clear();
                    break;
                }
                let pattern = values.attr_value.ToAsciiLower().Utf8();
                if !patterns.iter().any(|existing| existing.pattern == pattern) {
                    patterns.push(RuleSetSubstringPattern {
                        pattern,
                        id: rule_index,
                    });
                }
                rule_index += 1;
            }
            if patterns.is_empty() {
                continue;
            }
            let mut matcher = SubstringSetMatcher::new();
            if matcher.Build(&patterns) {
                // WTF HashMap::insert retains an existing entry.
                substring_matcher_map.entry(attr).or_insert(matcher);
            }
        }
    }
    // cpp: rule_set.h:706; rule_set.cc:1762-1794,1800-1801.
    // EXPENSIVE_DCHECKS sort validation at 1796-1798 is explicitly omitted.
    fn CompactRules(&mut self) {
        debug_assert!(self.need_compaction);
        self.id_rules.Compact();
        self.class_rules.Compact();
        self.attr_rules.Compact();
        Self::CreateSubstringMatchers(
            &self.attr_rules,
            &self.scope_intervals,
            &mut self.attr_substring_matchers,
        );
        self.tag_rules.Compact();
        self.input_rules.Compact();
        self.ua_shadow_pseudo_element_rules.Compact();
        self.link_pseudo_class_rules.shrink_to_fit();
        self.cue_pseudo_rules.shrink_to_fit();
        self.focus_pseudo_class_rules.shrink_to_fit();
        self.focus_visible_pseudo_class_rules.shrink_to_fit();
        self.scrollbar_rules.shrink_to_fit();
        self.universal_rules.shrink_to_fit();
        self.shadow_host_rules.shrink_to_fit();
        self.part_pseudo_rules.shrink_to_fit();
        self.slotted_pseudo_element_rules.shrink_to_fit();
        self.active_view_transition_rules.shrink_to_fit();
        self.unbounded_pseudo_class_rules.shrink_to_fit();
        self.page_rules.shrink_to_fit();
        if let Some(rules) = self.font_face_rules.first_mut() {
            rules.shrink_to_fit();
        }
        self.font_palette_values_rules.shrink_to_fit();
        if let Some(rules) = self.keyframes_rules.first_mut() {
            rules.shrink_to_fit();
        }
        if let Some(rules) = self.property_rules.first_mut() {
            rules.shrink_to_fit();
        }
        self.counter_style_rules.shrink_to_fit();
        self.position_try_rules.shrink_to_fit();
        self.layer_intervals.shrink_to_fit();
        self.view_transition_rules.shrink_to_fit();
        self.bloom_hash_backing.shrink_to_fit();
        self.need_compaction = false;
    }
    // cpp: rule_set.cc:1864-1888
    pub fn DidMediaQueryResultsChange(&self, evaluator: &MediaQueryEvaluator) -> bool {
        evaluator.DidResultsChange(&self.media_query_set_results)
    }
    pub fn DidRoutesChange(&self, document: Option<&Document>) -> bool {
        let current = NavigationStateForDocument(document);
        if current.is_some() != self.navigation_state.is_some() {
            return true;
        }
        current.is_some_and(|current| current != self.navigation_state.as_deref().unwrap())
    }
    pub fn GetLayerForTest(&self, rule: &RuleData) -> Option<&CascadeLayer> {
        self.LayerForRule(rule)
    }
    pub fn LayerForRule(&self, rule: &RuleData) -> Option<&CascadeLayer> {
        layer_for_position(
            &self.layer_intervals,
            self.implicit_outer_layer.as_ref(),
            rule.GetPosition(),
        )
    }
    pub fn ContainerQueriesForRule(&self, rule: &RuleData) -> Option<Rc<ContainerQuerySet>> {
        value_at_position(self.container_query_intervals.first()?, rule.GetPosition())
    }
    pub fn ScopeForRule(&self, rule: &RuleData) -> Option<Rc<StyleScope>> {
        value_at_position(&self.scope_intervals, rule.GetPosition())
    }
}

// A set owns the included handles while hashing only allocation identity.
// Equal rule contents never make two distinct rules interchangeable in a diff.
pub struct StyleRuleIdentitySet {
    rules: HashMap<*const StyleRule, StyleRuleRef>,
}
impl Default for StyleRuleIdentitySet {
    fn default() -> Self {
        Self {
            rules: HashMap::new(),
        }
    }
}
impl StyleRuleIdentitySet {
    pub fn Insert(&mut self, rule: StyleRuleRef) {
        self.rules.insert(Rc::as_ptr(&rule), rule);
    }
    pub fn Contains(&self, rule: &StyleRuleRef) -> bool {
        self.rules.contains_key(&Rc::as_ptr(rule))
    }
}
impl FromIterator<StyleRuleRef> for StyleRuleIdentitySet {
    fn from_iter<T: IntoIterator<Item = StyleRuleRef>>(iter: T) -> Self {
        let mut result = Self::default();
        for rule in iter {
            result.Insert(rule);
        }
        result
    }
}
fn scope_at_position(
    intervals: &[Interval<Rc<StyleScope>>],
    position: u32,
) -> Option<Rc<StyleScope>> {
    value_at_position(intervals, position)
}
fn value_at_position<T: Clone>(intervals: &[Interval<T>], position: u32) -> Option<T> {
    let end = intervals.partition_point(|interval| interval.start_position <= position);
    end.checked_sub(1)
        .and_then(|index| intervals[index].value.clone())
}
// Split fields make the source's ownership of diff position/bloom/scope updates
// explicit while allowing RuleMap to append to its own bucket simultaneously.
struct DiffRuleTransfer<'a> {
    old: &'a RuleSet,
    bloom: &'a mut Vec<u16>,
    scopes: &'a mut Vec<Interval<Rc<StyleScope>>>,
    count: &'a mut u32,
}
impl DiffRuleTransfer<'_> {
    // cpp: rule_set.h:699-702; rule_set.cc:1364-1379
    fn NewlyAddedFromDifferentRuleSet(&mut self, data: &mut RuleData) {
        let scope = scope_at_position(&self.old.scope_intervals, data.GetPosition());
        data.MovedToDifferentRuleSet(&self.old.bloom_hash_backing, self.bloom, *self.count);
        add_interval(scope, *self.count, self.scopes, same_rc);
        *self.count += 1;
    }
}
impl RuleMap {
    // cpp: rule_set.h:239-243; rule_set.cc:1598-1657
    fn AddFilteredRulesFromOtherSet(
        &mut self,
        other: &Self,
        only_include: &StyleRuleIdentitySet,
        transfer: &mut DiffRuleTransfer<'_>,
        universal: &mut RuleBucket,
    ) {
        if self.compacted {
            self.Uncompact();
        }
        let add = |dst: &mut Self,
                   key: &AtomicString,
                   data: &RuleData,
                   transfer: &mut DiffRuleTransfer<'_>,
                   universal: &mut RuleBucket| {
            if !only_include.Contains(&data.rule) {
                return;
            }
            if dst.Add(key, data) {
                transfer.NewlyAddedFromDifferentRuleSet(dst.backing.last_mut().unwrap());
            } else {
                let mut copy = data.clone();
                UnmarkAsCoveredByBucketing(copy.MutableSelector());
                copy.ComputeEntirelyCoveredByBucketing();
                transfer.NewlyAddedFromDifferentRuleSet(&mut copy);
                universal.push(copy);
            }
        };
        if other.compacted {
            if let Some(buckets) = other.buckets.as_ref() {
                for (key, extent) in buckets.Entries() {
                    for data in
                        &other.backing[extent.index as usize..extent.index as usize + extent.length]
                    {
                        add(self, &key, data, transfer, universal);
                    }
                }
            }
        } else {
            let mut keys = vec![AtomicString::default(); other.num_buckets as usize];
            if let Some(buckets) = other.buckets.as_ref() {
                for (key, extent) in buckets.Entries() {
                    keys[extent.index as usize] = key;
                }
            }
            for (index, data) in other.backing.iter().enumerate() {
                add(
                    self,
                    &keys[other.bucket_number[index] as usize],
                    data,
                    transfer,
                    universal,
                );
            }
        }
    }
}
impl RuleSet {
    // cpp: rule_set.h:409-417; rule_set.cc:1381-1394
    fn AddFilteredRulesFromOtherBucket(
        other: &[RuleData],
        only_include: &StyleRuleIdentitySet,
        transfer: &mut DiffRuleTransfer<'_>,
        destination: &mut RuleBucket,
    ) {
        for data in other {
            if only_include.Contains(&data.rule) {
                let mut copy = data.clone();
                transfer.NewlyAddedFromDifferentRuleSet(&mut copy);
                destination.push(copy);
            }
        }
    }
    // cpp: rule_set.h:409-411; rule_set.cc:1396-1453
    // Diff rulesets are for CheckIfAnyRuleMatches; layers, containers and
    // non-style rule categories deliberately do not transfer.
    pub fn AddFilteredRulesFromOtherSet(
        &mut self,
        other: &Self,
        only_include: &StyleRuleIdentitySet,
    ) {
        if other.rule_count == 0 || only_include.rules.is_empty() {
            return;
        }
        let mut transfer = DiffRuleTransfer {
            old: other,
            bloom: &mut self.bloom_hash_backing,
            scopes: &mut self.scope_intervals,
            count: &mut self.rule_count,
        };
        macro_rules! map_bucket {
            ($field:ident) => {
                self.$field.AddFilteredRulesFromOtherSet(
                    &other.$field,
                    only_include,
                    &mut transfer,
                    &mut self.universal_rules,
                );
            };
        }
        map_bucket!(id_rules);
        map_bucket!(class_rules);
        map_bucket!(attr_rules);
        map_bucket!(tag_rules);
        map_bucket!(input_rules);
        map_bucket!(ua_shadow_pseudo_element_rules);
        macro_rules! vector_bucket {
            ($field:ident) => {
                Self::AddFilteredRulesFromOtherBucket(
                    &other.$field,
                    only_include,
                    &mut transfer,
                    &mut self.$field,
                );
            };
        }
        vector_bucket!(link_pseudo_class_rules);
        vector_bucket!(cue_pseudo_rules);
        vector_bucket!(focus_pseudo_class_rules);
        vector_bucket!(focus_visible_pseudo_class_rules);
        vector_bucket!(scrollbar_rules);
        vector_bucket!(universal_rules);
        vector_bucket!(shadow_host_rules);
        vector_bucket!(part_pseudo_rules);
        vector_bucket!(slotted_pseudo_element_rules);
        vector_bucket!(active_view_transition_rules);
        vector_bucket!(unbounded_pseudo_class_rules);
        vector_bucket!(root_element_rules);
        self.need_compaction = true;
    }
}

// cpp: rule_set.h:353-357,373-384,390-398,657-672;
// cpp: rule_set.cc:984-1292,1306-1362,1455-1477
impl RuleSet {
    pub fn AddChildRules(
        &mut self,
        parent_rule: Option<StyleRuleRef>,
        rules: &[StyleRuleBaseRef],
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
        flags: AddRuleFlags,
        container_queries: Option<Rc<ContainerQuerySet>>,
        layer: Option<CascadeLayer>,
        scope: Option<Rc<StyleScope>>,
        stack: &mut ApplyMixinsStack,
    ) {
        for base in rules {
            use StyleRuleBase::*;
            match base.as_ref() {
                Style(rule) => self.AddStyleRule(
                    rule.clone(),
                    parent_rule.clone(),
                    medium,
                    mixins,
                    flags,
                    stack,
                    container_queries.clone(),
                    layer.clone(),
                    scope.clone(),
                ),
                Page(_) => self.AddPageRule(TypedRuleRef::new(base.clone()), layer.clone()),
                // cpp: rule_set.cc:1000-1002 StyleRuleLocation::CreateRouteIfNeeded. @location rules are
                // not translated (uninhabited); the parser never builds one.
                Location(rule) => match **rule {},
                // cpp: rule_set.cc:1003-1009 NavigationQuery::Evaluate(document) gates the
                // children. NavigationQuery is not translated (uninhabited); the
                // parser never builds an @navigation rule.
                Navigation(rule) => match *rule.GetNavigationQuery() {},
                Media(rule) => {
                    if self.MatchMediaForAddRules(medium, MediaRuleQueries(rule)) {
                        self.AddChildRules(
                            parent_rule.clone(),
                            rule.ChildRules(),
                            medium,
                            mixins,
                            flags,
                            container_queries.clone(),
                            layer.clone(),
                            scope.clone(),
                            stack,
                        );
                    }
                }
                FontFace(_) if CSS_REGISTRY.Contains(CSSModule::Fonts) => self.AddFontFaceRule(TypedRuleRef::new(base.clone()), layer.clone()),
                FontPaletteValues(rule) if CSS_REGISTRY.Contains(CSSModule::Fonts) => self.AddFontPaletteValuesRule(rule.clone()),
                FontFeatureValues(rule) if CSS_REGISTRY.Contains(CSSModule::Fonts) => {
                    self.AddFontFeatureValuesRule(rule.clone(), layer.clone())
                }
                Keyframes(rule) => self.AddKeyframesRule(rule.clone(), layer.clone()),
                Property(_) => self.AddPropertyRule(TypedRuleRef::new(base.clone()), layer.clone()),
                CounterStyle(rule) => self.AddCounterStyleRule(rule.clone(), layer.clone()),
                ViewTransition(rule) => self.AddViewTransitionRule(rule.clone(), layer.clone()),
                PositionTry(rule) => self.AddPositionTryRule(rule.clone(), layer.clone()),
                Function(_) if CSS_REGISTRY.Contains(CSSModule::Functions) => {
                    self.AddFunctionRule(TypedRuleRef::new(base.clone()), layer.clone());
                }
                Supports(rule) => {
                    if rule.ConditionIsSupported() {
                        self.AddChildRules(
                            parent_rule.clone(),
                            rule.ChildRules(),
                            medium,
                            mixins,
                            flags,
                            container_queries.clone(),
                            layer.clone(),
                            scope.clone(),
                            stack,
                        );
                    }
                }
                Container(rule) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
                    let own = Rc::new(rule.GetContainerQuerySet().clone());
                    let inner = container_queries.as_ref().map_or_else(
                        || own.clone(),
                        |parent| own.CopyWithParent(Some(parent.clone())),
                    );
                    self.AddChildRules(
                        parent_rule.clone(),
                        rule.ChildRules(),
                        medium,
                        mixins,
                        flags,
                        Some(inner),
                        layer.clone(),
                        scope.clone(),
                        stack,
                    );
                }
                LayerBlock(rule) => {
                    let inner = self.GetOrAddSubLayer(layer.clone(), rule.GetName());
                    self.AddChildRules(
                        parent_rule.clone(),
                        rule.ChildRules(),
                        medium,
                        mixins,
                        flags,
                        container_queries.clone(),
                        Some(inner),
                        scope.clone(),
                        stack,
                    );
                }
                LayerStatement(rule) => {
                    for name in rule.GetNames() {
                        self.GetOrAddSubLayer(layer.clone(), name);
                    }
                }
                Scope(rule) => {
                    let own = rule.StyleScopeHandle();
                    let inner = scope.as_ref().map_or_else(
                        || own.clone(),
                        |parent| own.CopyWithParent(Some(parent.clone())),
                    );
                    self.AddChildRules(
                        parent_rule.clone(),
                        rule.ChildRules(),
                        medium,
                        mixins,
                        flags,
                        container_queries.clone(),
                        layer.clone(),
                        Some(inner),
                        stack,
                    );
                }
                StartingStyle(rule) => self.AddChildRules(
                    parent_rule.clone(),
                    rule.ChildRules(),
                    medium,
                    mixins,
                    flags | kRuleIsStartingStyle,
                    container_queries.clone(),
                    layer.clone(),
                    scope.clone(),
                    stack,
                ),
                ApplyMixin(_) if CSS_REGISTRY.Contains(CSSModule::Mixins) => self.ApplyMixin(
                    parent_rule.clone(),
                    base.clone(),
                    medium,
                    mixins,
                    flags,
                    container_queries.clone(),
                    layer.clone(),
                    scope.clone(),
                    stack,
                ),
                Contents(rule) if CSS_REGISTRY.Contains(CSSModule::Mixins) => {
                    let applying = stack.last().expect("@contents is inside a mixin");
                    let ApplyMixin(apply) = applying.invoking_apply_rule.as_ref() else {
                        unreachable!()
                    };
                    let source = if apply.HasContentsBlock() {
                        Some(&applying.invoking_apply_rule)
                    } else if !rule.ChildRules().is_empty() {
                        Some(base)
                    } else {
                        None
                    };
                    if let Some(source) = source {
                        let cloned = CloneRule(
                            source,
                            parent_rule.clone(),
                            Some(applying.mixin_parameter_bindings.clone()),
                        );
                        let children = match cloned.as_ref() {
                            ApplyMixin(rule) => rule.ChildRules(),
                            Contents(rule) => rule.ChildRules(),
                            _ => panic!("clone must retain the group rule type"),
                        };
                        self.AddChildRules(
                            parent_rule.clone(),
                            children,
                            medium,
                            mixins,
                            flags,
                            container_queries.clone(),
                            layer.clone(),
                            scope.clone(),
                            stack,
                        );
                    }
                }
                NestedDeclarations(rule) => self.AddStyleRule(
                    rule.InnerStyleRule().clone(),
                    parent_rule.clone(),
                    medium,
                    mixins,
                    flags,
                    stack,
                    container_queries.clone(),
                    layer.clone(),
                    scope.clone(),
                ),
                Result(_) if CSS_REGISTRY.Contains(CSSModule::Mixins) => {
                    let applying = stack.last().expect("@result is inside a mixin");
                    let cloned = CloneRule(
                        base,
                        parent_rule.clone(),
                        Some(applying.mixin_parameter_bindings.clone()),
                    );
                    let Result(rule) = cloned.as_ref() else {
                        panic!("clone must retain @result type")
                    };
                    self.AddChildRules(
                        parent_rule.clone(),
                        rule.ChildRules(),
                        medium,
                        mixins,
                        flags,
                        container_queries.clone(),
                        layer.clone(),
                        scope.clone(),
                        stack,
                    );
                }
                // Definitions and other non-style-bearing statements are not
                // ingested by AddChildRules in Chromium.
                _ => {}
            }
        }
    }
    // cpp: rule_set.cc:1133-1198
    pub fn FlattenMixinLocals(
        &mut self,
        rules: &[StyleRuleBaseRef],
        medium: &MediaQueryEvaluator,
        container_queries: Option<Rc<ContainerQuerySet>>,
        locals: &mut RuleSetMixinLocals,
        conditional_locals: &mut RuleSetConditionalLocals,
    ) {
        for base in rules {
            match base.as_ref() {
                StyleRuleBase::Media(rule) => {
                    if self.MatchMediaForAddRules(medium, MediaRuleQueries(rule)) {
                        self.FlattenMixinLocals(
                            rule.ChildRules(),
                            medium,
                            container_queries.clone(),
                            locals,
                            conditional_locals,
                        );
                    }
                }
                StyleRuleBase::Supports(rule) => {
                    if rule.ConditionIsSupported() {
                        self.FlattenMixinLocals(
                            rule.ChildRules(),
                            medium,
                            container_queries.clone(),
                            locals,
                            conditional_locals,
                        );
                    }
                }
                StyleRuleBase::Container(rule) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
                    let own = Rc::new(rule.GetContainerQuerySet().clone());
                    let inner = container_queries.as_ref().map_or_else(
                        || own.clone(),
                        |parent| own.CopyWithParent(Some(parent.clone())),
                    );
                    self.FlattenMixinLocals(
                        rule.ChildRules(),
                        medium,
                        Some(inner),
                        locals,
                        conditional_locals,
                    );
                }
                StyleRuleBase::FunctionDeclarations(rule) => {
                    for (name, data) in FunctionDeclarationValues(rule) {
                        if let (Some(queries), Some(conditions)) =
                            (container_queries.as_ref(), conditional_locals.first_mut())
                        {
                            let values = conditions.entry(name).or_default();
                            values.retain(|value| !Rc::ptr_eq(&value.container_queries, queries));
                            values.push(RuleSetCQDependentValue {
                                data,
                                container_queries: queries.clone(),
                            });
                        } else {
                            locals.insert(name.clone(), data);
                            if let Some(conditions) = conditional_locals.first_mut() {
                                conditions.remove(&name);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // cpp: rule_set.cc:1200-1292
    pub fn ApplyMixin(
        &mut self,
        parent_rule: Option<StyleRuleRef>,
        apply_base: StyleRuleBaseRef,
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
        flags: AddRuleFlags,
        container_queries: Option<Rc<ContainerQuerySet>>,
        layer: Option<CascadeLayer>,
        scope: Option<Rc<StyleScope>>,
        stack: &mut ApplyMixinsStack,
    ) {
        let (Some(mixins), Some(dependency)) = (mixins, self.mixin_dependency.first_mut()) else {
            return;
        };
        let identifier = mixins.MapIdentifier();
        assert_eq!(
            *dependency.get_or_insert(identifier),
            identifier,
            "one RuleSet uses one mixin map"
        );
        let StyleRuleBase::ApplyMixin(apply) = apply_base.as_ref() else {
            panic!("ApplyMixin requires @apply")
        };
        let Some(mixin_base) = mixins.Mixins().get(apply.GetName()) else {
            return;
        };
        let StyleRuleBase::Mixin(mixin) = mixin_base.as_ref() else {
            panic!("mixin map contains a non-mixin")
        };
        if stack
            .iter()
            .any(|entry| Rc::ptr_eq(&entry.mixin, mixin_base))
        {
            return;
        }
        if apply.GetArguments().len() > mixin.GetParameters().len() {
            return;
        }
        let mut bindings = HashMap::new();
        for (index, parameter) in mixin.GetParameters().iter().enumerate() {
            let argument = apply.GetArguments().get(index).cloned().flatten();
            if argument.is_none() && parameter.default_value.is_none() {
                continue;
            }
            bindings.insert(
                parameter.name.clone(),
                RuleSetMixinBinding {
                    argument,
                    default_value: parameter.default_value.clone(),
                    syntax: parameter.r#type.clone(),
                },
            );
        }
        let mut locals = HashMap::new();
        let mut conditional_locals = RuleSetConditionalLocals::default();
        self.FlattenMixinLocals(
            mixin.ChildRules(),
            medium,
            None,
            &mut locals,
            &mut conditional_locals,
        );
        let bindings = Rc::new(MixinParameterBindings::new(
            bindings,
            locals,
            conditional_locals,
            stack
                .last()
                .map(|entry| entry.mixin_parameter_bindings.clone()),
        ));
        stack.push(ApplyingMixin {
            mixin: mixin_base.clone(),
            invoking_apply_rule: apply_base.clone(),
            mixin_parameter_bindings: bindings,
        });
        self.AddChildRules(
            parent_rule,
            mixin.ChildRules(),
            medium,
            Some(mixins),
            flags,
            container_queries,
            layer,
            scope,
            stack,
        );
        stack.pop();
        self.features.media_query_result_flags.Add(mixins.MediaQueryResultFlags());
        self.media_query_set_results
            .extend_from_slice(mixins.MediaQuerySetResults());
    }
    // cpp: rule_set.cc:1306-1362
    pub fn AddRulesFromSheet(
        &mut self,
        sheet: &StyleSheetContents,
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
        layer: Option<CascadeLayer>,
        scope: Option<Rc<StyleScope>>,
    ) {
        let mut trace = trace_event::span("style_rules", "RuleSet.AddRulesFromSheet");
        trace.set("child_rules", sheet.ChildRules().len() as f64);
        for rule in sheet.PreImportLayerStatementRules().clone() {
            let StyleRuleBase::LayerStatement(rule) = rule.as_ref() else {
                panic!("pre-import rule is @layer statement")
            };
            for name in rule.GetNames() {
                self.GetOrAddSubLayer(layer.clone(), name);
            }
        }
        for rule in sheet.ImportRules().clone() {
            let StyleRuleBase::Import(rule) = rule.as_ref() else {
                panic!("import list contains a non-import")
            };
            if !rule.IsSupported()
                || !self.MatchMediaForAddRules(medium, Some(rule.MediaQueries()))
            {
                continue;
            }
            let import_layer = if !rule.GetLayerName().is_empty() {
                Some(self.GetOrAddSubLayer(layer.clone(), rule.GetLayerName()))
            } else {
                layer.clone()
            };
            if let Some(imported) = rule.GetStyleSheet() {
                self.AddRulesFromSheet(
                    imported.as_ref(),
                    medium,
                    mixins,
                    import_layer,
                    rule.GetScope(),
                );
            }
        }
        let child_rules = sheet.ChildRules().clone();
        self.AddChildRules(
            None,
            &child_rules,
            medium,
            mixins,
            kRuleHasNoSpecialState,
            None,
            layer,
            scope,
            &mut vec![],
        );
        // cpp: rule_set.cc:1356-1361 copies the document's NavigationState.
        // No document carries one yet (see NavigationStateForDocument).
        self.navigation_state = NavigationStateForDocument(None)
            .map(|state| -> Rc<NavigationState> { match *state {} });
    }
    // cpp: rule_set.cc:1455-1477. The current source adds the supplied style
    // rule directly; clone/renest occurs in @contents/@result above.
    pub fn AddStyleRule(
        &mut self,
        style_rule: StyleRuleRef,
        _parent_rule: Option<StyleRuleRef>,
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
        flags: AddRuleFlags,
        stack: &mut ApplyMixinsStack,
        container_queries: Option<Rc<ContainerQuerySet>>,
        layer: Option<CascadeLayer>,
        scope: Option<Rc<StyleScope>>,
    ) {
        for selector in style_rule.Selectors().ComplexSelectors() {
            let index = style_rule.Selectors().SelectorIndex(selector.First());
            self.AddRule(
                style_rule.clone(),
                index as u32,
                flags,
                container_queries.clone(),
                layer.clone(),
                scope.clone(),
            );
        }
        if let Some(children) = style_rule.ChildRules() {
            self.AddChildRules(
                Some(style_rule.clone()),
                &children,
                medium,
                mixins,
                flags,
                container_queries,
                layer,
                scope,
                stack,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counting_sort_preserves_each_buckets_insertion_order() {
        let mut values = vec!["a0", "b0", "c0", "a1", "c1", "b1", "a2"];
        let mut numbers = vec![0, 1, 2, 0, 2, 1, 0];
        let (starts, mut order) = counting_sort_positions(&numbers, 3);
        assert_eq!(starts, vec![0, 3, 5]);
        counting_sort_permute(&mut values, &mut numbers, &mut order, &starts);
        assert_eq!(values, vec!["a0", "a1", "a2", "b0", "b1", "c0", "c1"]);
        assert_eq!(numbers, vec![0, 0, 0, 1, 1, 2, 2]);
    }
    #[test]
    fn counting_sort_exhaustive_small_inputs_preserves_bucket_order() {
        for length in 1..=7u32 {
            for encoded in 0..3u32.pow(length) {
                let mut code = encoded;
                let mut numbers: Vec<_> = (0..length)
                    .map(|_| {
                        let value = code % 3;
                        code /= 3;
                        value
                    })
                    .collect();
                // Canonical bucket numbers are dense and every bucket is nonempty.
                let used: Vec<_> = (0..3).filter(|bucket| numbers.contains(bucket)).collect();
                for number in &mut numbers {
                    *number = used.iter().position(|bucket| bucket == number).unwrap() as u32;
                }
                let mut values: Vec<_> = (0..length).collect();
                let mut expected = values.clone();
                expected.sort_by_key(|&index| numbers[index as usize]);
                let (starts, mut order) = counting_sort_positions(&numbers, used.len());
                counting_sort_permute(&mut values, &mut numbers, &mut order, &starts);
                assert_eq!(values, expected);
            }
        }
    }
    #[test]
    fn bloom_tail_reuses_only_adjacent_equal_hashes_and_discards_overflow_tail() {
        let mut hashes = vec![1, 2, 1, 2];
        assert_eq!(reuse_bloom_tail(&mut hashes, 2, 2), 0);
        assert_eq!(hashes, vec![1, 2]);
        hashes.extend([3, 4]);
        assert_eq!(reuse_bloom_tail(&mut hashes, 2, 2), 2);
        assert_eq!(hashes, vec![1, 2, 3, 4]);
        let mut clamped = vec![7; 255];
        clamped.extend(vec![7; 300]);
        assert_eq!(reuse_bloom_tail(&mut clamped, 255, 255), 0);
        assert_eq!(clamped.len(), 255);
    }
    #[test]
    fn intervals_compare_pointer_identity_and_retain_return_to_null() {
        let first = Rc::new(7);
        let equal_value_other_identity = Rc::new(7);
        let mut intervals = Vec::new();
        add_interval(None, 0, &mut intervals, same_rc::<i32>);
        assert!(intervals.is_empty());
        add_interval(Some(first.clone()), 2, &mut intervals, same_rc);
        add_interval(Some(first), 5, &mut intervals, same_rc);
        add_interval(Some(equal_value_other_identity), 6, &mut intervals, same_rc);
        add_interval(None, 8, &mut intervals, same_rc);
        add_interval(None, 10, &mut intervals, same_rc);
        assert_eq!(
            intervals
                .iter()
                .map(|entry| entry.start_position)
                .collect::<Vec<_>>(),
            vec![2, 6, 8]
        );
    }
    #[test]
    fn layer_positions_use_outer_layer_before_first_interval() {
        let outer = CascadeLayer::default();
        let first = outer.GetOrAddSubLayer(&[AtomicString::from_str("a")]);
        let second = outer.GetOrAddSubLayer(&[AtomicString::from_str("b")]);
        let intervals = vec![
            Interval {
                value: Some(first.clone()),
                start_position: 3,
            },
            Interval {
                value: Some(second.clone()),
                start_position: 5,
            },
            Interval {
                value: Some(outer.clone()),
                start_position: 9,
            },
        ];
        assert_eq!(
            layer_for_position(&intervals, Some(&outer), 0),
            Some(&outer)
        );
        assert_eq!(
            layer_for_position(&intervals, Some(&outer), 3),
            Some(&first)
        );
        assert_eq!(
            layer_for_position(&intervals, Some(&outer), 4),
            Some(&first)
        );
        assert_eq!(
            layer_for_position(&intervals, Some(&outer), 5),
            Some(&second)
        );
        assert_eq!(
            layer_for_position(&intervals, Some(&outer), 9),
            Some(&outer)
        );
    }
}
