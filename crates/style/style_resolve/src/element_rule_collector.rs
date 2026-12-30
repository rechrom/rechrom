/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2003-2011 Apple Inc. All rights reserved.
 * GNU Library General Public License version 2 or later; see COPYING.LIB.
 */
// cpp: third_party/blink/renderer/core/css/element_rule_collector.h
// cpp: third_party/blink/renderer/core/css/element_rule_collector.cc
// cpp: third_party/blink/renderer/core/css/resolver/match_request.h/.cc
// cpp: third_party/blink/renderer/core/css/resolver/style_request.h
// cpp: third_party/blink/renderer/core/css/style_recalc_context.h
// Source ledger, Chromium commit 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// /Users/zhenghuaiyu/chromium/src/third_party/blink/renderer/core/css/:
// element_rule_collector.h: physical=333 effective=161 mapped=129 omitted=32 pending=0.
// element_rule_collector.cc: physical=1515 effective=948 mapped=741 omitted=207 pending=0.
// resolver/match_request.h: physical=317 effective=153 mapped=110 omitted=43 pending=0.
// resolver/match_request.cc: physical=56 effective=29 mapped=29 omitted=0 pending=0.
// Effective excludes comments/copyright, blanks, preprocessing/includes,
// namespaces and lines consisting only of braces/parentheses/semicolons.
// Collector header omitted: 44-49 forward declarations, 52/61/85/87,
// 101-103 test-only Selector, 105/119-123/128/134/149/151/157-159,
// 230 perf-map API, 244/246/251/255/303/304 (GC/macros/access/copy/default-dtor).
// Collector implementation omitted: perf/statistics 78-84,215-219,376-418,
// 583-589,597-600,606-609,706-709,715-733,756-762,1297-1363,1398-1400,
// 1446-1449,1459-1480; debug-only 120/202/450/457/538,543-568,631-636,
// 643-651,809-815,828/1240/1438; layout/access/default-dtor/CFI-only
// 91/93/186/348/350/367/443/788. Everything else in h:51-329 and
// cc:90-1512 is mapped, except the CSSOM-wrapper branches noted below.
// MatchRequest header omitted: 38-39/59/61,79-97 debug equality,100-104 GC,
// 106/138/145/147/184/186/196/198/204/216/220/228/230/238/289/292,
// 309-313 VectorTraits layout. Remaining h:58-307 and cc:8-54 map here.
//
// The collector reads the live dom Document through SelectorDocument (Blink's
// Element / Document), the RuleSet buckets, and the container-query
// evaluator directly, as Blink's ElementRuleCollector does. Element,
// ContainerNode and TreeScope are dom arena indices: identity is index
// equality, as a raw `Element*` compares by address.
//
// CSSOM wrapper lookup (element_rule_collector.cc:1166-1295
// FindStyleRule / FindStyleSheet / AppendCSSOMWrapperForRule and the
// StyleRuleUsageTracker) is not mapped: Rechrom's style engine owns no
// CSSRule wrapper objects (CSSOM rules are cssom values), and no caller
// requests kCollectingCSSRules or passes a usage tracker.
#![allow(non_snake_case, non_camel_case_types)]

use style_parser::css_property_value_set::RulePropertySetRef;
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use crate::container_query_evaluator::{
    ApplyContainerUnitDependencies, ContainerQueryEvaluator, ContainerSelector,
};
use dom::persistent_document::{CompatibilityMode, DOMAttribute, DOMNodeType};
use crate::style_resolver_state::ComputedStyleHandle;
use dom::Document;
use foundation::{g_star_atom, AtomicString};
use style_values::{CSSPropertyID, EInsideLink};
use layout_style::style::computed_style_constants::{IsHighlightPseudoElement, PseudoId};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use style_match::cascade_origin::CascadeOrigin;
use style_match::match_flags::{MatchFlag, MatchFlags};
use style_match::match_result::{
    MatchResult, MatchedProperties, MatchedPropertiesData, TreeScope as MatchTreeScope,
};
use style_match::part_names::PartNames;
use style_match::scrollbar_style::{ScrollbarStylePart, ScrollbarStyleState};
use style_match::selector_checker::{
    EasySelectorChecker, MatchResult as CheckerMatchResult, SelectorChecker,
    SelectorCheckingContext,
};
use style_match::selector_document::{SelectorDocument, SelectorDocumentState};
use style_match::style_scope_frame::{StyleScope as SelectorStyleScope, StyleScopeFrame};
use style_model::css_selector::{CSSSelectorComplex, GetPseudoId, MatchType};
use style_model::properties::css_property::CSSProperty;
use style_model::valid_property_filter::ValidPropertyFilter;
use style_sheets::active_style_sheets::ActiveStyleSheet;
use style_sheets::cascade_layer_map::CascadeLayerMap;
use style_sheets::rule_set::{Interval, RuleData, RuleSet};
use style_sheets::selector_filter::SelectorFilter;
use style_sheets::style_rule::{ContainerQuery, StyleRuleRef};
use style_sheets::style_scope::StyleScope;
// The concrete classes the collector reads from RuleSet (rule_set.h).
type CSSPropertyValueSet = style_sheets::css_property_value_set::CSSPropertyValueSetRuleHandle;
type ContainerQuerySet = style_sheets::parsed_style_sheet::ContainerSet;

pub use style_match::selector_checker::Mode as SelectorCheckerMode;

// cpp: style_request.h:34-40 StyleRequest::SearchTextRequest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchTextRequest {
    kNone,
    kCurrent,
    kNotCurrent,
}

// cpp: style_request.h:30-120. The pseudo-element part of StyleRequest that
// ElementRuleCollector and SelectorChecker read.
#[derive(Clone, Debug)]
pub struct StyleRequest {
    pub id: PseudoId,
    pub originating_id: PseudoId,
    pub argument: Option<AtomicString>,
    pub ident_list: Vec<AtomicString>,
    pub search_text: SearchTextRequest,
    pub scrollbar: Option<Rc<ScrollbarStyleState>>,
    pub scrollbar_part: ScrollbarStylePart,
    // cpp: style_request.h:52 originating_element_style: the originating
    // element's style a pseudo-element's cascade inherits highlight and
    // originating-element values from.
    pub originating_style: Option<ComputedStyleHandle>,
    // cpp: style_request.h:50-51 parent_override / layout_parent_override: the
    // explicit inheritance and layout parents StyleResolver::ResolveBaseStyle
    // supplies instead of the flat-tree parent's style.
    pub parent_override: Option<ComputedStyleHandle>,
    pub layout_parent_override: Option<ComputedStyleHandle>,
}
// Equal requests ask for the same pseudo of the same originating style
// (compared by identity).
impl PartialEq for StyleRequest {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.originating_id == other.originating_id
            && self.argument == other.argument
            && self.ident_list == other.ident_list
            && self.search_text == other.search_text
            && self.scrollbar == other.scrollbar
            && self.scrollbar_part == other.scrollbar_part
            && self.originating_style.as_ref().map(|style| style.Get())
                == other.originating_style.as_ref().map(|style| style.Get())
    }
}
impl Eq for StyleRequest {}
impl Default for StyleRequest {
    fn default() -> Self {
        Self::Element()
    }
}
impl StyleRequest {
    pub fn Element() -> Self {
        Self {
            id: PseudoId::kPseudoIdNone,
            originating_id: PseudoId::kPseudoIdNone,
            argument: None,
            ident_list: Vec::new(),
            search_text: SearchTextRequest::kNone,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            originating_style: None,
            parent_override: None,
            layout_parent_override: None,
        }
    }

    pub fn Pseudo(id: PseudoId, argument: Option<AtomicString>) -> Self {
        Self {
            id,
            originating_id: PseudoId::kPseudoIdNone,
            argument,
            ident_list: Vec::new(),
            search_text: SearchTextRequest::kNone,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            originating_style: None,
            parent_override: None,
            layout_parent_override: None,
        }
    }

    pub fn NestedPseudo(originating_id: PseudoId, id: PseudoId) -> Self {
        Self {
            id,
            originating_id,
            argument: None,
            ident_list: Vec::new(),
            search_text: SearchTextRequest::kNone,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            originating_style: None,
            parent_override: None,
            layout_parent_override: None,
        }
    }
}

/// Inputs behind ElementRuleCollector's `reject_starting_styles` calculation
/// (StyleRecalcContext::is_ensuring_style / old_style).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartingStyleContext {
    pub is_ensuring_style: bool,
    pub has_old_style: bool,
    pub resolving_style: bool,
    pub force_starting_style: bool,
}
impl StartingStyleContext {
    pub fn InitialResolution() -> Self {
        Self {
            resolving_style: true,
            ..Default::default()
        }
    }
}

// cpp: element_resolve_context.h:39-98. The element being styled (its rules are
// collected; a pseudo-element is styled through its originating element and
// `pseudo_id`), with the parent and root element styles the resolver state
// inherits from. A cascade over declarations alone (no DOM node) has no
// element.
#[derive(Clone, Debug)]
pub struct ElementResolveContext {
    pub element: Option<usize>,
    pub parent_style: Option<ComputedStyleHandle>,
    pub root_element_style: Option<ComputedStyleHandle>,
    pub pseudo_id: PseudoId,
}
impl ElementResolveContext {
    pub fn new(
        element: Option<usize>,
        parent_style: Option<ComputedStyleHandle>,
        root_element_style: Option<ComputedStyleHandle>,
        pseudo_id: PseudoId,
    ) -> Self {
        Self {
            element,
            parent_style,
            root_element_style,
            pseudo_id,
        }
    }
    /// The context rule collection runs over.
    pub fn ForElement(element: usize) -> Self {
        Self::new(Some(element), None, None, PseudoId::kPseudoIdNone)
    }
    /// cpp: ElementResolveContext::GetElement(). Rule collection always has
    /// an element.
    pub fn Element(&self) -> usize {
        self.element
            .expect("ElementResolveContext for rule collection has an element")
    }
}

// cpp: style_recalc_context.h:30-150. The parts the collector reads: the
// starting-style inputs and the nearest size container. Rechrom carries no
// StyleScopeFrame, try set or try-tactics set here yet.
#[derive(Clone, Debug, Default)]
pub struct StyleRecalcContext {
    pub starting_style: StartingStyleContext,
    pub size_container: Option<usize>,
    pub can_use_incremental_style: bool,
}

impl StyleRecalcContext {
    /// Mirrors StyleRecalcContext::old_style for the style request being
    /// resolved. A newly generated pseudo has no old style even when its
    /// originating element does; an existing pseudo rejects @starting-style
    /// unless DevTools supplies the separate force flag.
    pub fn ForStyleRequest(
        document: &Document,
        element: usize,
        pseudo_id: PseudoId,
        size_container: Option<usize>,
    ) -> Self {
        let resolved = document.ResolvedStyleFor(element);
        let has_old_style = match pseudo_id {
            PseudoId::kPseudoIdNone => resolved.is_some(),
            PseudoId::kPseudoIdBefore => resolved.is_some_and(|style| style.before.is_some()),
            PseudoId::kPseudoIdAfter => resolved.is_some_and(|style| style.after.is_some()),
            PseudoId::kPseudoIdFirstLetter => {
                resolved.is_some_and(|style| style.first_letter.is_some())
            }
            PseudoId::kPseudoIdPlaceholder => {
                resolved.is_some_and(|style| style.placeholder.is_some())
            }
            // ::backdrop's @starting-style (`dialog::backdrop` entry
            // transitions) applies only to a newly generated backdrop.
            PseudoId::kPseudoIdBackdrop => {
                resolved.is_some_and(|style| style.backdrop.is_some())
            }
            _ => false,
        };
        let mut starting_style = StartingStyleContext::InitialResolution();
        starting_style.has_old_style = has_old_style;
        Self {
            starting_style,
            size_container,
            can_use_incremental_style: false,
        }
    }

    /// Normal element recalc convenience matching StyleRequest::kForElement.
    pub fn ForElement(document: &Document, element: usize, size_container: Option<usize>) -> Self {
        Self::ForStyleRequest(document, element, PseudoId::kPseudoIdNone, size_container)
    }
}

/// A TreeScope as MatchResult records it: the scope's root node index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeScope(pub usize);
impl MatchTreeScope for TreeScope {}

// cpp: scoped_style_resolver.h:60-160. The ScopedStyleResolver state the
// collector reads for the TreeScope whose RuleSets it matches: the cascade
// layer map and the implicit @scope triggers (ForEachImplicitScopeTrigger).
// The SelectorChecker view of each retained StyleScope chain is cached here,
// so every collector over the same resolver shares it.
pub struct ScopedStyleResolver {
    cascade_layer_map_: Option<Rc<CascadeLayerMap>>,
    implicit_scope_roots_: Rc<HashMap<usize, Vec<usize>>>,
    checker_style_scopes_: RefCell<HashMap<usize, Rc<SelectorStyleScope>>>,
}
impl ScopedStyleResolver {
    pub fn new(
        cascade_layer_map: Option<Rc<CascadeLayerMap>>,
        implicit_scope_roots: impl Into<Rc<HashMap<usize, Vec<usize>>>>,
    ) -> Self {
        Self {
            cascade_layer_map_: cascade_layer_map,
            implicit_scope_roots_: implicit_scope_roots.into(),
            checker_style_scopes_: RefCell::new(HashMap::new()),
        }
    }
    /// A resolver without layers or implicit scopes (RuleSet invalidation).
    pub fn Empty() -> Self {
        Self::new(None, HashMap::new())
    }
    pub fn GetCascadeLayerMap(&self) -> Option<&Rc<CascadeLayerMap>> {
        self.cascade_layer_map_.as_ref()
    }
    fn CheckerStyleScope(&self, scope: &StyleScope) -> Rc<SelectorStyleScope> {
        let identity = scope as *const StyleScope as usize;
        if let Some(scope) = self.checker_style_scopes_.borrow().get(&identity) {
            return scope.clone();
        }
        let roots = self
            .implicit_scope_roots_
            .get(&identity)
            .map_or(&[][..], Vec::as_slice);
        let checker_scope = StyleScopeWithImplicitRoots(scope, roots);
        self.checker_style_scopes_
            .borrow_mut()
            .insert(identity, checker_scope.clone());
        checker_scope
    }
}

/// Builds the SelectorChecker view of one retained StyleScope chain with
/// the exact StyleScopeData trigger set installed by active sheet owners.
/// Each chain belongs to one StyleSheetContents, so every implicit scope
/// in the chain observes the same owner-parent set, as in
/// ScopedStyleResolver::ForEachImplicitScopeTrigger.
fn StyleScopeWithImplicitRoots(
    scope: &StyleScope,
    implicit_roots: &[usize],
) -> Rc<SelectorStyleScope> {
    Rc::new(SelectorStyleScope {
        from: scope.From().map(|selectors| selectors.clone().IntoRef()),
        to: scope.To().map(|selectors| selectors.clone().IntoRef()),
        parent: scope
            .Parent()
            .map(|parent| StyleScopeWithImplicitRoots(parent, implicit_roots)),
        implicit_roots: implicit_roots.to_vec(),
    })
}

// cpp: container_selector.h:202-204 ContainerSelectorCache (used by container_query_evaluator.h).
#[derive(Default)]
pub struct ContainerSelectorCache {
    selected: HashMap<(Option<usize>, usize), Option<usize>>,
}

// cpp: match_request.h:63-136; match_request.cc:8-45.
pub struct RuleSetGroup {
    rule_sets: Vec<Rc<RuleSet>>,
    first_index: u32,
    single_scope: u32,
    not_single_scope: u32,
    attr: u32,
    input: u32,
    universal: u32,
    link: u32,
    focus: u32,
    focus_visible: u32,
    need_style_synchronized: bool,
}
impl RuleSetGroup {
    pub const kRulesetsRoom: usize = 32;
    pub fn new(group_index: u32) -> Self {
        Self {
            rule_sets: Vec::new(),
            first_index: group_index * 32,
            single_scope: 0,
            not_single_scope: 0,
            attr: 0,
            input: 0,
            universal: 0,
            link: 0,
            focus: 0,
            focus_visible: 0,
            need_style_synchronized: false,
        }
    }
    pub fn IsEmpty(&self) -> bool {
        self.rule_sets.is_empty()
    }
    pub fn IsFull(&self) -> bool {
        self.rule_sets.len() == Self::kRulesetsRoom
    }
    pub fn AddRuleSet(&mut self, set: Rc<RuleSet>) {
        assert!(!self.IsFull());
        let bit = 1u32 << self.rule_sets.len();
        if set.HasAnyAttrRules() {
            self.attr |= bit;
            if set.HasBucketForStyleAttribute() {
                self.need_style_synchronized = true;
            }
        }
        if !set.UniversalRules().is_empty() {
            self.universal |= bit;
        }
        if set.HasAnyInputRules() {
            self.input |= bit;
        }
        if !set.LinkPseudoClassRules().is_empty() {
            self.link |= bit;
        }
        if !set.FocusPseudoClassRules().is_empty() {
            self.focus |= bit;
        }
        if !set.FocusVisiblePseudoClassRules().is_empty() {
            self.focus_visible |= bit;
        }
        if set.SingleScope().is_some() {
            self.single_scope |= bit;
        } else {
            self.not_single_scope |= bit;
        }
        self.rule_sets.push(set);
    }

    /// Borrows the parser-owned rule sets retained by this request group.
    pub fn RuleSets(&self) -> &[Rc<RuleSet>] {
        &self.rule_sets
    }
}
// cpp: match_request.cc:47-54.
pub fn AddRuleSetToRuleSetGroupList(set: Rc<RuleSet>, groups: &mut Vec<RuleSetGroup>) {
    if groups.last().map_or(true, |g| g.IsFull()) {
        groups.push(RuleSetGroup::new(groups.len() as u32));
    }
    groups.last_mut().unwrap().AddRuleSet(set);
}
pub struct RuleSetWithIndex<'a> {
    pub rule_set: &'a RuleSet,
    pub style_sheet_index: u32,
}
pub struct RuleSetIterator<'a> {
    group: &'a RuleSetGroup,
    bitmap: u32,
}
impl<'a> Iterator for RuleSetIterator<'a> {
    type Item = RuleSetWithIndex<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.bitmap == 0 {
            return None;
        }
        let index = self.bitmap.trailing_zeros();
        self.bitmap &= self.bitmap - 1;
        Some(RuleSetWithIndex {
            rule_set: &self.group.rule_sets[index as usize],
            style_sheet_index: index + self.group.first_index,
        })
    }
}
// cpp: match_request.h:142-307. Borrowing the group keeps RuleData buckets
// immutable for the complete matching operation, as required by Chromium.
// `scope` is the ContainerNode and `vtt` the VTT originating Element.
// `scoped_resolver` is the ScopedStyleResolver that owns the group's RuleSets:
// Blink's collector reaches it per request through the scope's TreeScope
// (TreeScope::GetScopedStyleResolver) for the cascade layer map and the
// implicit @scope triggers (ScopedStyleResolver::ForEachImplicitScopeTrigger).
pub struct MatchRequest<'a> {
    group: &'a RuleSetGroup,
    scope: Option<usize>,
    vtt: Option<usize>,
    scoped_resolver: &'a ScopedStyleResolver,
    enabled: u32,
}
impl<'a> MatchRequest<'a> {
    pub fn new(
        group: &'a RuleSetGroup,
        scope: Option<usize>,
        vtt: Option<usize>,
        scoped_resolver: &'a ScopedStyleResolver,
    ) -> Self {
        Self {
            group,
            scope,
            vtt,
            scoped_resolver,
            enabled: group.single_scope | group.not_single_scope,
        }
    }
    pub fn ForCollector(
        group: &'a RuleSetGroup,
        scope: Option<usize>,
        vtt: Option<usize>,
        scoped_resolver: &'a ScopedStyleResolver,
        collector: &ElementRuleCollector<'_, '_>,
    ) -> Self {
        let mut result = Self {
            group,
            scope,
            vtt,
            scoped_resolver,
            enabled: group.not_single_scope,
        };
        for bundle in (RuleSetIterator {
            group,
            bitmap: group.single_scope,
        }) {
            if !collector.CanRejectScope(bundle.rule_set.SingleScope().unwrap()) {
                result.enabled |= 1 << (bundle.style_sheet_index - group.first_index);
            }
        }
        result
    }
    pub fn Scope(&self) -> Option<usize> {
        self.scope
    }
    pub fn VTTOriginatingElement(&self) -> Option<usize> {
        self.vtt
    }
    fn Iter(&self, bitmap: u32) -> RuleSetIterator<'a> {
        RuleSetIterator {
            group: self.group,
            bitmap: bitmap & self.enabled,
        }
    }
    pub fn AllRuleSets(&self) -> RuleSetIterator<'a> {
        self.Iter(self.enabled)
    }
    pub fn HasAnyRuleSetsWithAttrRules(&self) -> bool {
        self.group.attr & self.enabled != 0
    }
    pub fn RuleSetsWithAttrRules(&self) -> RuleSetIterator<'a> {
        self.Iter(self.group.attr)
    }
    pub fn RuleSetsWithInputRules(&self) -> RuleSetIterator<'a> {
        self.Iter(self.group.input)
    }
    pub fn RuleSetsWithUniversalRules(&self) -> RuleSetIterator<'a> {
        self.Iter(self.group.universal)
    }
    pub fn RuleSetsWithLinkPseudoClassRules(&self) -> RuleSetIterator<'a> {
        self.Iter(self.group.link)
    }
    pub fn HasAnyRuleSetsWithFocusPseudoClassRules(&self) -> bool {
        self.group.focus & self.enabled != 0
    }
    pub fn RuleSetsWithFocusPseudoClassRules(&self) -> RuleSetIterator<'a> {
        self.Iter(self.group.focus)
    }
    pub fn HasAnyRuleSetsWithFocusVisiblePseudoClassRules(&self) -> bool {
        self.group.focus_visible & self.enabled != 0
    }
    pub fn RuleSetsWithFocusVisiblePseudoClassRules(&self) -> RuleSetIterator<'a> {
        self.Iter(self.group.focus_visible)
    }
    pub fn NeedStyleSynchronized(&self) -> bool {
        self.group.need_style_synchronized
    }
}

// The collector packs scope proximity into the low 16 bits of its sort key.
// Equality-only retained signatures must use the same saturation, including
// the unscoped u32::MAX sentinel, without changing actual cascade order.
pub fn CanonicalMatchedRuleProximity(proximity: u32) -> u32 {
    proximity.min(u16::MAX as u32)
}

// cpp: element_rule_collector.h:51-124. Owns the same StyleRule allocation;
// RuleData itself cannot escape the borrowed RuleSet.
pub struct MatchedRule {
    sort_key_: u64,
    position_: u64,
    rule_: StyleRuleRef,
    link_match_type_: u8,
    valid_property_filter_: ValidPropertyFilter,
    selector_index_: u16,
}
impl MatchedRule {
    fn new(data: &RuleData, layer: u16, proximity: u32, sheet: u32) -> Self {
        Self {
            sort_key_: ((layer as u64) << 48)
                | ((data.Specificity() as u64) << 16)
                | (65535 - CanonicalMatchedRuleProximity(proximity)) as u64,
            position_: ((sheet as u64) << 18) + data.GetPosition() as u64,
            rule_: data.Rule().clone(),
            link_match_type_: data.LinkMatchType() as u8,
            valid_property_filter_: data.GetValidPropertyFilter(),
            selector_index_: data.SelectorIndex() as u16,
        }
    }
    pub fn Rule(&self) -> &StyleRuleRef {
        &self.rule_
    }
    pub fn LayerOrder(&self) -> u16 {
        (self.sort_key_ >> 48) as u16
    }
    pub fn SortKey(&self) -> u64 {
        self.sort_key_
    }
    pub fn Specificity(&self) -> u32 {
        ((self.sort_key_ >> 16) & u32::MAX as u64) as u32
    }
    pub fn Proximity(&self) -> u32 {
        65535 - (self.sort_key_ & 0xffff) as u32
    }
    pub fn GetPosition(&self) -> u64 {
        self.position_
    }
    pub fn StyleSheetIndex(&self) -> usize {
        (self.position_ >> 18) as usize
    }
    pub fn PositionInStyleSheet(&self) -> u32 {
        (self.position_ & ((1 << 18) - 1)) as u32
    }
    pub fn LinkMatchType(&self) -> u8 {
        self.link_match_type_
    }
    pub fn GetValidPropertyFilter(&self, ua: bool) -> ValidPropertyFilter {
        if ua {
            ValidPropertyFilter::kNoFilter
        } else {
            self.valid_property_filter_
        }
    }
    pub fn SelectorIndex(&self) -> u16 {
        self.selector_index_
    }
}
pub type StyleRuleList = Vec<StyleRuleRef>;

// cpp: selector_checker.h:133-270 SelectorCheckingContext, as
// ElementRuleCollector prepares it once per MatchRequest
// (element_rule_collector.cc:91-215).
#[derive(Clone)]
struct CheckingContext {
    element: usize,
    pseudo_element: Option<usize>,
    style_scope_frame: Option<Rc<StyleScopeFrame>>,
    scope: Option<usize>,
    tree_scope: Option<usize>,
    pseudo_id: PseudoId,
    pseudo_argument: Option<AtomicString>,
    vtt_origin: Option<usize>,
    search_text_current: bool,
    style_scope: Option<Rc<StyleScope>>,
}

// cpp: element_rule_collector.cc:91-215. Keeps the actual checking context and
// frame; only the source's precomputed values are duplicated in this wrapper.
// `scoped_resolver` is the request's ScopedStyleResolver.
struct ContextWithStyleScopeFrame<'r> {
    _frame: Rc<StyleScopeFrame>,
    context: CheckingContext,
    scoped_resolver: &'r ScopedStyleResolver,
    layer_map: Option<Rc<CascadeLayerMap>>,
    reject_starting_styles: bool,
    can_use_easy_selector_matching: bool,
}
impl<'r> ContextWithStyleScopeFrame<'r> {
    fn new(collector: &ElementRuleCollector<'_, '_>, request: &MatchRequest<'r>) -> Self {
        let document = collector.selector_document_.document();
        let origin = collector.ContextUltimateOriginatingElementOrSelf();
        // StyleRecalcContext::style_scope_frame is not carried yet, so the
        // frame has no parent and GetParentFrameOrThis(origin) is the frame.
        let frame = collector
            .style_scope_frame_
            .get_or_init(|| StyleScopeFrame::new(origin, None))
            .clone();
        let layer_map = if request.vtt.is_some()
            || collector.matching_ua_rules_
            || collector.matching_rules_from_no_style_sheet_
        {
            None
        } else {
            // The scope's ScopedStyleResolver and the document (user) layer
            // map are the same retained map for the selected TreeScope.
            request.scoped_resolver.cascade_layer_map_.clone()
        };
        let request_id = collector.pseudo_style_request_.id;
        let argument = collector
            .pseudo_style_request_
            .argument
            .clone()
            .unwrap_or_default();
        let element = origin;
        let pseudo_element = document
            .PseudoElementFacts(collector.context_.Element())
            .is_some()
            .then_some(collector.context_.Element());
        let checking = CheckingContext {
            element,
            pseudo_element,
            style_scope_frame: Some(frame.clone()),
            scope: request.scope,
            tree_scope: request.scope,
            pseudo_id: request_id,
            pseudo_argument: (!argument.IsNull()).then(|| argument.clone()),
            vtt_origin: request.vtt,
            search_text_current: match collector.pseudo_style_request_.search_text {
                SearchTextRequest::kNone => false,
                SearchTextRequest::kCurrent => true,
                SearchTextRequest::kNotCurrent => false,
            },
            style_scope: None,
        };
        // Element::GetForceStartingStyle is never set (no DevTools forcing),
        // for the element or its pseudo element.
        let force = false;
        let recalc = &collector.style_recalc_context_;
        let reject = (recalc.starting_style.is_ensuring_style
            || recalc.starting_style.has_old_style
            || collector.mode_ != SelectorCheckerMode::kResolvingStyle)
            && !force;
        let is_host = request
            .scope
            .and_then(|scope| document.ShadowHost(scope))
            .is_some_and(|host| host == element);
        let easy = request.vtt.is_none()
            && !is_host
            && !(checking.pseudo_element.is_some() && request_id != PseudoId::kPseudoIdNone);
        Self {
            _frame: frame,
            context: checking,
            scoped_resolver: request.scoped_resolver,
            layer_map,
            reject_starting_styles: reject,
            can_use_easy_selector_matching: easy,
        }
    }
}
fn AdjustLinkMatchType(inside: EInsideLink, kind: u8) -> u8 {
    if inside == EInsideLink::kNotInsideLink {
        1
    } else {
        kind
    }
}
fn SeekInterval<'a, T>(
    intervals: &'a [Interval<T>],
    cursor: &mut usize,
    position: u32,
) -> Option<&'a T> {
    while *cursor < intervals.len() && intervals[*cursor].start_position <= position {
        *cursor += 1;
    }
    if *cursor == 0 {
        None
    } else {
        intervals[*cursor - 1].value.as_ref()
    }
}
fn Properties(set: &CSSPropertyValueSet) -> Cow<'_, [style_parser::css_property_value::CSSPropertyValue]> {
    match set {
        CSSPropertyValueSet::Immutable(set) => Cow::Borrowed(set.Properties()),
        CSSPropertyValueSet::Mutable(set) => Cow::Owned(set.borrow().Properties().to_vec()),
    }
}

// cpp: element_rule_collector.h:126-329. Constructed once per element match
// over its MatchResult (StyleResolver::ApplyBaseStyleNoCache); each
// CollectMatching* call takes the MatchRequest naming the RuleSets, scope and
// ScopedStyleResolver to match, as StyleResolver::MatchAllRules and
// ScopedStyleResolver::CollectMatching*Rules issue them.
pub struct ElementRuleCollector<'a, 'd> {
    selector_document_: &'a Rc<SelectorDocument<'d>>,
    container_runtime_: Option<&'a ContainerQueryEvaluator<'a>>,
    context_: &'a ElementResolveContext,
    style_recalc_context_: StyleRecalcContext,
    selector_filter_: &'a SelectorFilter,
    pseudo_style_request_: StyleRequest,
    mode_: SelectorCheckerMode,
    can_use_fast_reject_: bool,
    matching_ua_rules_: bool,
    matching_rules_from_no_style_sheet_: bool,
    suppress_visited_: bool,
    inside_link_: EInsideLink,
    current_rule_tree_scope_: Option<usize>,
    matched_rules_: Vec<MatchedRule>,
    candidates_considered_: usize,
    container_selector_cache_: style_model::css_module_storage!(ContainerQueries, ContainerSelectorCache),
    style_rule_list_: Option<StyleRuleList>,
    // cpp: StyleRecalcContext::style_scope_frame (style_recalc_context.h):
    // Blink creates one StyleScopeFrame for the element being styled and
    // every MatchRequest of its resolution reads (and fills) the same
    // frame. Created on the first request instead of once per request.
    style_scope_frame_: std::cell::OnceCell<Rc<StyleScopeFrame>>,
    result_: &'a mut MatchResult,
}
impl<'a, 'd> ElementRuleCollector<'a, 'd> {
    // cpp: element_rule_collector.cc:427-473
    pub fn new(
        selector_document: &'a Rc<SelectorDocument<'d>>,
        container_runtime: Option<&'a ContainerQueryEvaluator<'a>>,
        context: &'a ElementResolveContext,
        recalc: &StyleRecalcContext,
        filter: &'a SelectorFilter,
        result: &'a mut MatchResult,
        inside: EInsideLink,
    ) -> Self {
        let document = selector_document.document();
        let element = context.Element();
        let parent = if document.PseudoElementFacts(element).is_some() {
            // LayoutTreeBuilderTraversal::ParentElement of the ultimate
            // originating element.
            document.FlatTreeParentElement(document.UltimateOriginatingElement(element))
        } else {
            document.FlatTreeParentElement(element)
        };
        // Quirks matching folds identifiers. Disable the ancestor fast reject
        // until its hashes are built from the same folded representation.
        let fast = document.GetCompatibilityMode() != CompatibilityMode::kQuirks
            && filter.ParentStackIsConsistent(parent);
        Self {
            selector_document_: selector_document,
            container_runtime_: container_runtime,
            context_: context,
            style_recalc_context_: recalc.clone(),
            selector_filter_: filter,
            pseudo_style_request_: StyleRequest::Element(),
            mode_: SelectorCheckerMode::kResolvingStyle,
            can_use_fast_reject_: fast,
            matching_ua_rules_: false,
            matching_rules_from_no_style_sheet_: false,
            suppress_visited_: false,
            inside_link_: inside,
            current_rule_tree_scope_: None,
            matched_rules_: Vec::new(),
            candidates_considered_: 0,
            container_selector_cache_: Default::default(),
            style_rule_list_: None,
            style_scope_frame_: std::cell::OnceCell::new(),
            result_: result,
        }
    }
    pub fn SetMode(&mut self, mode: SelectorCheckerMode) {
        self.mode_ = mode;
    }
    pub fn SetPseudoElementStyleRequest(&mut self, request: &StyleRequest) {
        self.pseudo_style_request_ = request.clone();
    }
    pub fn SetMatchingUARules(&mut self, value: bool) {
        self.matching_ua_rules_ = value;
    }
    pub fn SetMatchingRulesFromNoStyleSheet(&mut self, value: bool) {
        self.matching_rules_from_no_style_sheet_ = value;
    }
    pub fn SetSuppressVisited(&mut self, value: bool) {
        self.suppress_visited_ = value;
    }
    pub fn MatchedResult(&self) -> &MatchResult {
        self.result_
    }
    pub fn MatchedStyleRuleList(&mut self) -> Option<StyleRuleList> {
        self.style_rule_list_.take()
    }
    pub fn ClearMatchedRules(&mut self) {
        self.matched_rules_.clear();
    }
    fn EnsureStyleRuleList(&mut self) -> &mut StyleRuleList {
        self.style_rule_list_.get_or_insert_with(Vec::new)
    }
    pub fn GetPseudoId(&self) -> PseudoId {
        self.pseudo_style_request_.id
    }
    pub fn GetPseudoArgument(&self) -> AtomicString {
        self.pseudo_style_request_
            .argument
            .clone()
            .unwrap_or_default()
    }
    pub fn BeginAddingAuthorRulesForTreeScope(&mut self, scope: usize) {
        self.current_rule_tree_scope_ = Some(scope);
        self.result_
            .BeginAddingAuthorRulesForTreeScope(Rc::new(TreeScope(scope)));
    }
    pub fn MatchedRulesForTest(&self) -> &[MatchedRule] {
        &self.matched_rules_
    }
    /// Number of RuleData entries visited through translated RuleSet buckets.
    pub fn CandidatesConsidered(&self) -> usize {
        self.candidates_considered_
    }
    pub fn CanRejectScope(&self, scope: &StyleScope) -> bool {
        if !scope.IsImplicit() {
            return false;
        }
        // StyleRecalcContext::style_scope_frame is not carried yet: there is
        // no frame whose seen implicit scopes could reject this one.
        false
    }

    // cpp: ElementResolveContext::UltimateOriginatingElementOrSelf. Retained
    // UA shadow implementation nodes (such as the placeholder div) are
    // ordinary Elements and therefore match from themselves. Only real
    // PseudoElements replace the selector subject with their ultimate
    // originating element.
    fn ContextUltimateOriginatingElementOrSelf(&self) -> usize {
        let document = self.selector_document_.document();
        let element = self.context_.Element();
        if document.PseudoElementFacts(element).is_some() {
            document.UltimateOriginatingElement(element)
        } else {
            element
        }
    }

    // cpp: element_rule_collector.cc:492-545
    pub fn AddElementStyleProperties(
        &mut self,
        set: Option<RulePropertySetRef>,
        origin: CascadeOrigin,
        cacheable: bool,
        inline: bool,
    ) {
        let Some(set) = set else {
            return;
        };
        let mut data = MatchedPropertiesData::default();
        data.origin = origin;
        data.set_link_match_type(AdjustLinkMatchType(self.inside_link_, 3));
        data.set_is_inline_style(inline);
        self.result_.AddMatchedProperties(set, None, data);
        if !cacheable {
            self.result_.SetIsCacheable(false);
        }
    }

    // cpp: container_query_evaluator.cc:136-173 EvalAndAdd's container
    // selection: size queries start at the recalc context's nearest size
    // container; others at the flat-tree parent (or the originating element
    // for a pseudo request).
    fn DetermineContainerStartingElement(
        &self,
        element: usize,
        pseudo: PseudoId,
        query: &ContainerQuery,
    ) -> Option<usize> {
        let runtime = self.container_runtime_?;
        let selector = ContainerSelector::FromQuery(query);
        runtime.DetermineStartingElement(
            element,
            pseudo,
            &selector,
            self.style_recalc_context_.size_container,
        )
    }
    // cpp: container_query_evaluator.cc:136-173,316-324 EvalAndAdd.
    fn EvalAndAddContainerQuery(&mut self, start: Option<usize>, query: &ContainerQuery) -> bool {
        let Some(runtime) = self.container_runtime_ else {
            return false;
        };
        let selector = ContainerSelector::FromQuery(query);
        if !selector.SelectsAnyContainer() {
            return false;
        }
        selector.SetDependencyFlags(self.result_);
        let key = (start, query as *const ContainerQuery as usize);
        let Some(cache) = self.container_selector_cache_.first_mut() else {
            return false;
        };
        let container = *cache.selected
            .entry(key)
            .or_insert_with(|| runtime.FindContainer(start, &selector));
        let Some(container) = container else {
            return false;
        };
        if query.Query().is_none() {
            return true;
        }
        let Ok(evaluation) = runtime.Evaluate(container, query) else {
            return false;
        };
        ApplyContainerUnitDependencies(evaluation.unit_flags, self.result_);
        evaluation.value == style_model::kleene_value::KleeneValue::kTrue
    }
    fn EvaluateAndAddContainerQueries(&mut self, set: &ContainerQuerySet) -> bool {
        let mut current = Some(set);
        let element = self.context_.Element();
        let pseudo = self.GetPseudoId();
        while let Some(set) = current {
            let mut matched = false;
            for query in set.Queries() {
                let start = self.DetermineContainerStartingElement(element, pseudo, query);
                if self.EvalAndAddContainerQuery(start, query) {
                    matched = true;
                    break;
                }
            }
            if !matched {
                return false;
            }
            current = set.Parent();
        }
        true
    }
    fn AddContainerDependencyFlags(&mut self, set: &ContainerQuerySet) {
        let mut current = Some(set);
        while let Some(set) = current {
            for query in set.Queries() {
                ContainerSelector::FromQuery(query).SetDependencyFlags(self.result_);
            }
            current = set.Parent();
        }
    }
    fn AffectsAnimations(&self, data: &RuleData) -> bool {
        for property in Properties(&data.Rule().Properties()).iter() {
            let id = property.PropertyID();
            if id == CSSPropertyID::kAll {
                return true;
            }
            if id == CSSPropertyID::kVariable {
                continue;
            }
            if CSSProperty::Get(id).IsAnimationProperty() {
                return true;
            }
        }
        false
    }

    // cpp: selector_checker.cc:515-531 SelectorChecker::Match over the context the
    // collector prepared, plus the dynamic subject flags it reports.
    fn CheckerMatch(
        &self,
        checker: &SelectorChecker<'d>,
        c: &CheckingContext,
        scoped_resolver: &ScopedStyleResolver,
        selector: CSSSelectorComplex<'_>,
        match_visited: bool,
        result: &mut CheckerMatchResult,
    ) -> bool {
        let backend = self.selector_document_;
        let document = backend.document();
        let mut actual = SelectorCheckingContext::new(c.element);
        // ElementResolveContext::BuildPseudoElementAncestors, cc:48-69.
        // Borrow identities from the retained DOM pseudo-parent chain.
        actual.pseudo_element = c.pseudo_element;
        if let Some(pseudo) = c.pseudo_element {
            let mut current = Some(pseudo);
            while let Some(element) = current {
                if document.PseudoElementFacts(element).is_none() {
                    break;
                }
                actual.pseudo_element_ancestors.push(element);
                current = document.Node(element).Parent();
            }
            actual.pseudo_element_ancestors.reverse();
        }
        actual.selector = Some(selector);
        actual.scope = c.scope;
        actual.tree_scope = c.tree_scope;
        actual.style_scope = c
            .style_scope
            .as_deref()
            .map(|scope| scoped_resolver.CheckerStyleScope(scope));
        actual.style_scope_frame = c.style_scope_frame.clone();
        actual.pseudo_id = c.pseudo_id;
        actual.pseudo_argument = c.pseudo_argument.clone();
        actual.vtt_originating_element = c.vtt_origin;
        actual.search_text_request_is_current = c.search_text_current;
        actual.match_visited = match_visited;
        // Chromium 6c1d401f keeps CSSLogicalCombinationPseudo disabled.  The
        // ordinary element pass must therefore retain SelectorChecker's
        // dynamic-pseudo result too: ElementRuleCollector consumes that result
        // to set MatchResult::pseudo_element_styles without transferring the
        // pseudo declarations into the originating element.  Enabling logical
        // pseudo mode here made successful production resolution silently lose
        // ::before/::after markers; the former second matcher masked it.
        let matched = backend.WithLogicalPseudoMode(false, || checker.Match(&actual, result));
        backend.RememberSubjectFlags(c.element, result.flags);
        matched
    }
    // cpp: selector_checker.h:89-108 SelectorChecker(element_style, scrollbar,
    // part_names, StyleRequest, mode, is_ua_rule).
    fn NewSelectorChecker(&self, parts: Option<&PartNames>) -> SelectorChecker<'d> {
        let request = &self.pseudo_style_request_;
        let mut checker = SelectorChecker::ForStyleRequest(
            self.selector_document_.clone(),
            parts.cloned().map(Rc::new),
            request.scrollbar.clone(),
            request.scrollbar_part,
            request.argument.clone().unwrap_or_default(),
            request.ident_list.clone(),
            self.mode_,
            self.matching_ua_rules_,
        );
        checker.SetOriginatingPseudoId(request.originating_id);
        checker
    }

    // cpp: element_rule_collector.cc:589-738,741-771. Pure perf/statistics
    // variants share this same production matching body.
    fn CollectMatchingRulesForList<const STOP: bool>(
        &mut self,
        rules: &[RuleData],
        set: &RuleSet,
        sheet: u32,
        checker: &SelectorChecker<'d>,
        context: &mut ContextWithStyleScopeFrame<'_>,
    ) -> bool {
        if rules.is_empty() {
            return false;
        }
        let (mut layer_cursor, mut query_cursor, mut scope_cursor) = (0, 0, 0);
        let element = context.context.element;
        let bloom = if self.selector_document_.document().GetCompatibilityMode()
            == CompatibilityMode::kQuirks
        {
            u32::MAX
        } else {
            self.selector_document_.ElementSubjectFilter(element)
        };
        let pseudo_element = context.context.pseudo_element;
        let is_pseudo = pseudo_element.is_some() || self.GetPseudoId() != PseudoId::kPseudoIdNone;
        for data in rules {
            self.candidates_considered_ += 1;
            if data.RejectElement(bloom)
                || (self.can_use_fast_reject_
                    && self
                        .selector_filter_
                        .FastRejectSelector(data.DescendantSelectorIdentifierHashes(set.BloomHashBacking())))
            {
                continue;
            }
            let selector = data.Selector();
            if is_pseudo && !selector.MatchesPseudoElement() {
                continue;
            }
            if data.IsStartingStyle() && context.reject_starting_styles {
                continue;
            }
            let scope =
                SeekInterval(set.ScopeIntervals(), &mut scope_cursor, data.GetPosition()).cloned();
            context.context.style_scope = scope.clone();
            let easy = context.can_use_easy_selector_matching && scope.is_none();
            let mut result = CheckerMatchResult::default();
            if easy && data.IsEntirelyCoveredByBucketing() {
            } else if easy && data.SelectorIsEasy() {
                if !EasySelectorChecker::Match(
                    self.selector_document_.as_ref(),
                    selector,
                    element,
                    pseudo_element.as_ref(),
                    self.GetPseudoId(),
                    &mut result.dynamic_pseudo,
                ) {
                    continue;
                }
            } else {
                let matched = self.CheckerMatch(
                    checker,
                    &context.context,
                    context.scoped_resolver,
                    selector,
                    !self.suppress_visited_ && data.LinkMatchType() == 2,
                    &mut result,
                );
                self.result_.AddFlags(result.flags);
                if !matched {
                    continue;
                }
            }
            if STOP {
                return true;
            }
            let queries = if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
                SeekInterval(set.ContainerQueryIntervals(), &mut query_cursor, data.GetPosition())
            } else {
                None
            };
            if let Some(queries) = queries {
                if self.GetPseudoId() != PseudoId::kPseudoIdNone
                    || result.dynamic_pseudo == PseudoId::kPseudoIdNone
                {
                    if !self.EvaluateAndAddContainerQueries(queries) {
                        if self.AffectsAnimations(data) {
                            self.result_.SetConditionallyAffectsAnimations();
                        }
                        continue;
                    }
                } else {
                    self.AddContainerDependencyFlags(queries);
                }
            }
            let layer = SeekInterval(set.LayerIntervals(), &mut layer_cursor, data.GetPosition());
            let order = match (context.layer_map.as_deref(), layer) {
                (Some(map), Some(layer)) => map.GetLayerOrder(layer),
                _ => CascadeLayerMap::kImplicitOuterLayerOrder,
            };
            self.DidMatchRule(data, order, queries.is_some(), result.proximity, &result, sheet);
        }
        false
    }
    // cpp: element_rule_collector.cc:805-1089. Attribute snapshots are refreshed
    // after every matching call; source-order bucket iteration stays explicit.
    fn CollectMatchingRulesInternal<const STOP: bool>(
        &mut self,
        request: &MatchRequest<'_>,
        parts: Option<&PartNames>,
    ) -> bool {
        let checker = self.NewSelectorChecker(parts);
        let mut context = ContextWithStyleScopeFrame::new(self, request);
        let selector_document = self.selector_document_;
        let document = selector_document.document();
        let element = context.context.element;
        let shadow_id = selector_document.ShadowPseudoId(&element);
        if !shadow_id.empty() {
            for bundle in request.AllRuleSets() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.UAShadowPseudoElementRules(&shadow_id),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if document.IsVTTElement(element) {
            for bundle in request.AllRuleSets() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.CuePseudoRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if !self.matching_ua_rules_
            && request
                .scope
                .is_some_and(|scope| selector_document.ElementTreeScope(&element) != scope)
        {
            return false;
        }
        if selector_document.HasID(&element) {
            let id = selector_document.IdForStyleResolution(&element);
            for bundle in request.AllRuleSets() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.IdRules(&id),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if document.Node(element).Type() == DOMNodeType::kElement
            && selector_document.HasClass(&element)
        {
            for name in selector_document.ClassNamesForElement(element).iter() {
                for bundle in request.AllRuleSets() {
                    if self.CollectMatchingRulesForList::<STOP>(
                        bundle.rule_set.ClassRules(name),
                        bundle.rule_set,
                        bundle.style_sheet_index,
                        &checker,
                        &mut context,
                    ) {
                        return true;
                    }
                }
            }
        }
        if request.HasAnyRuleSetsWithAttrRules() {
            let lower =
                !selector_document.IsHTMLElement(&element) && document.IsInHTMLDocument(element);
            // Element::Attributes / AttributesWithoutStyleUpdate: the dom
            // keeps style attribute data synchronized, so both read the
            // resident attribute list.
            let mut attributes: &[DOMAttribute] = selector_document.AttributesWithoutUpdate(&element);
            let mut index = 0;
            while index < attributes.len() {
                let name = selector_document.AttributeAtom(&attributes[index].local_name);
                let name = if lower
                    && selector_document
                        .AttributeAtom(&attributes[index].namespace_uri)
                        .IsNull()
                {
                    name.ToAsciiLower()
                } else {
                    name
                };
                for bundle in request.RuleSetsWithAttrRules() {
                    let list = bundle.rule_set.AttrRules(&name);
                    if list.is_empty() {
                        continue;
                    }
                    let value = selector_document.AttributeAtom(&attributes[index].value);
                    if bundle.rule_set.CanIgnoreEntireList(list, &name, &value) {
                        continue;
                    }
                    if self.CollectMatchingRulesForList::<STOP>(
                        list,
                        bundle.rule_set,
                        bundle.style_sheet_index,
                        &checker,
                        &mut context,
                    ) {
                        return true;
                    }
                    attributes = selector_document.AttributesWithoutUpdate(&element);
                }
                index += 1;
            }
        }
        // cpp: element_rule_collector.cc IsA<HTMLInputElement>(element) /
        // html_names::kInputTag: a static atom compared by identity. Interning
        // "input" here per request took the global atom-table lock and hashed
        // and compared the string for every element.
        #[allow(non_upper_case_globals)]
        static kInputTag: std::sync::LazyLock<AtomicString> =
            std::sync::LazyLock::new(|| AtomicString::from_str("input"));
        if selector_document.ElementLocalName(&element) == *kInputTag {
            let value = document
                .Node(element)
                .FindAttribute("type")
                .map(|attribute| selector_document.AttributeAtom(&attribute.value))
                .unwrap_or_default();
            if !value.IsNull() {
                let value = value.ToAsciiLower();
                for bundle in request.RuleSetsWithInputRules() {
                    if self.CollectMatchingRulesForList::<STOP>(
                        bundle.rule_set.InputRules(&value),
                        bundle.rule_set,
                        bundle.style_sheet_index,
                        &checker,
                        &mut context,
                    ) {
                        return true;
                    }
                }
            }
        }
        if selector_document.IsLink(&element) {
            for bundle in request.RuleSetsWithLinkPseudoClassRules() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.LinkPseudoClassRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if request.HasAnyRuleSetsWithFocusPseudoClassRules()
            && SelectorChecker::new(selector_document.clone(), SelectorCheckerMode::kResolvingStyle)
                .MatchesFocusPseudoClass(&element, PseudoId::kPseudoIdNone)
        {
            for bundle in request.RuleSetsWithFocusPseudoClassRules() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.FocusPseudoClassRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if request.HasAnyRuleSetsWithFocusVisiblePseudoClassRules()
            && SelectorChecker::new(selector_document.clone(), SelectorCheckerMode::kResolvingStyle)
                .MatchesFocusVisiblePseudoClass(&element)
        {
            for bundle in request.RuleSetsWithFocusVisiblePseudoClassRules() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.FocusVisiblePseudoClassRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        // cpp: element_rule_collector.cc:1018-1027 ActiveViewTransitionRules. The dom
        // Document has no active ViewTransition state, so
        // :active-view-transition never matches and that bucket is skipped.
        if selector_document.IsHTMLElement(&element)
            && selector_document.IsUnboundedElementActive(&element)
        {
            for bundle in request.AllRuleSets() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.UnboundedPseudoClassRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if self.GetPseudoId() >= PseudoId::kPseudoIdScrollbarThumb
            && self.GetPseudoId() <= PseudoId::kPseudoIdScrollbarCorner
        {
            for bundle in request.AllRuleSets() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.ScrollbarRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        if selector_document
            .DocumentElement(&element)
            .is_some_and(|root| root == element)
        {
            for bundle in request.AllRuleSets() {
                if self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.RootElementRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                ) {
                    return true;
                }
            }
        }
        // Element::LocalNameForSelectorMatching is the local name for every
        // element the dom stores.
        let name = selector_document.ElementLocalName(&element);
        for bundle in request.AllRuleSets() {
            if self.CollectMatchingRulesForList::<STOP>(
                bundle.rule_set.TagRules(&name),
                bundle.rule_set,
                bundle.style_sheet_index,
                &checker,
                &mut context,
            ) {
                return true;
            }
        }
        for bundle in request.RuleSetsWithUniversalRules() {
            if self.CollectMatchingRulesForList::<STOP>(
                bundle.rule_set.UniversalRules(),
                bundle.rule_set,
                bundle.style_sheet_index,
                &checker,
                &mut context,
            ) {
                return true;
            }
        }
        false
    }
    pub fn CollectMatchingRules(&mut self, request: &MatchRequest<'_>, parts: Option<&PartNames>) {
        self.CollectMatchingRulesInternal::<false>(request, parts);
    }
    pub fn CheckIfAnyRuleMatches(&mut self, request: &MatchRequest<'_>) -> bool {
        self.CollectMatchingRulesInternal::<true>(request, None)
    }
    fn CollectMatchingShadowHostRulesInternal<const STOP: bool>(
        &mut self,
        request: &MatchRequest<'_>,
    ) -> bool {
        let checker = self.NewSelectorChecker(None);
        let mut context = ContextWithStyleScopeFrame::new(self, request);
        for bundle in request.AllRuleSets() {
            if self.CollectMatchingRulesForList::<STOP>(
                bundle.rule_set.ShadowHostRules(),
                bundle.rule_set,
                bundle.style_sheet_index,
                &checker,
                &mut context,
            ) {
                return true;
            }
            if bundle.rule_set.MustCheckUniversalBucketForShadowHost()
                && self.CollectMatchingRulesForList::<STOP>(
                    bundle.rule_set.UniversalRules(),
                    bundle.rule_set,
                    bundle.style_sheet_index,
                    &checker,
                    &mut context,
                )
            {
                return true;
            }
        }
        false
    }
    pub fn CollectMatchingShadowHostRules(&mut self, request: &MatchRequest<'_>) {
        self.CollectMatchingShadowHostRulesInternal::<false>(request);
    }
    pub fn CheckIfAnyShadowHostRuleMatches(&mut self, request: &MatchRequest<'_>) -> bool {
        self.CollectMatchingShadowHostRulesInternal::<true>(request)
    }
    pub fn CollectMatchingSlottedRules(&mut self, request: &MatchRequest<'_>) {
        let checker = self.NewSelectorChecker(None);
        let mut context = ContextWithStyleScopeFrame::new(self, request);
        for bundle in request.AllRuleSets() {
            self.CollectMatchingRulesForList::<false>(
                bundle.rule_set.SlottedPseudoElementRules(),
                bundle.rule_set,
                bundle.style_sheet_index,
                &checker,
                &mut context,
            );
        }
    }
    pub fn CollectMatchingPartPseudoRules(
        &mut self,
        request: &MatchRequest<'_>,
        parts: Option<&PartNames>,
    ) {
        let checker = self.NewSelectorChecker(parts);
        let mut context = ContextWithStyleScopeFrame::new(self, request);
        for bundle in request.AllRuleSets() {
            self.CollectMatchingRulesForList::<false>(
                bundle.rule_set.PartPseudoRules(),
                bundle.rule_set,
                bundle.style_sheet_index,
                &checker,
                &mut context,
            );
        }
    }
    // cpp: element_rule_collector.cc:1367-1460.
    fn DidMatchRule(
        &mut self,
        data: &RuleData,
        layer: u16,
        has_queries: bool,
        proximity: u32,
        result: &CheckerMatchResult,
        sheet: u32,
    ) {
        let pseudo = result.dynamic_pseudo;
        if pseudo != PseudoId::kPseudoIdNone && self.GetPseudoId() == PseudoId::kPseudoIdNone {
            if self.mode_ == SelectorCheckerMode::kCollectingCSSRules
                || self.mode_ == SelectorCheckerMode::kCollectingStyleRules
            {
                return;
            }
            if pseudo > PseudoId::kLastTrackedPublicPseudoId {
                return;
            }
            let rule_properties = data.Rule().Properties();
            let properties = Properties(&rule_properties);
            if [
                PseudoId::kPseudoIdCheckMark,
                PseudoId::kPseudoIdBefore,
                PseudoId::kPseudoIdAfter,
                PseudoId::kPseudoIdExpandIcon,
                PseudoId::kPseudoIdPickerIcon,
                PseudoId::kPseudoIdInterestButton,
            ]
            .contains(&pseudo)
                && !properties
                    .iter()
                    .any(|property| property.PropertyID() == CSSPropertyID::kContent)
            {
                return;
            }
            if properties.is_empty() {
                return;
            }
            self.result_.SetHasPseudoElementStyle(pseudo);
            if IsHighlightPseudoElement(pseudo) {
                let selector = data.Selector();
                let universal = if GetPseudoId(selector.GetPseudoType()) == pseudo {
                    selector.IsLastInComplexSelector()
                } else if let Some(next) = selector.NextSimpleSelector() {
                    next.IsLastInComplexSelector()
                        && GetPseudoId(next.GetPseudoType()) == pseudo
                        && selector.Match() == MatchType::kUniversalTag
                        && *selector.TagQName().Prefix() == *g_star_atom
                } else {
                    false
                };
                if !universal || has_queries {
                    self.result_.SetHasNonUniversalHighlightPseudoStyles();
                }
                if !self.matching_ua_rules_ {
                    self.result_.SetHasNonUaHighlightPseudoStyles();
                }
                if has_queries {
                    self.result_.SetHighlightsDependOnSizeContainerQueries();
                }
                if pseudo == PseudoId::kPseudoIdHighlight {
                    self.result_.AddCustomHighlightName(
                        result.custom_highlight_name.clone().unwrap_or_default(),
                    );
                }
            } else if pseudo == PseudoId::kPseudoIdFirstLine && has_queries {
                self.result_.SetFirstLineDependsOnSizeContainerQueries();
            }
        } else {
            if data.IsStartingStyle() {
                self.result_
                    .AddFlags(MatchFlag::kAffectedByStartingStyle as MatchFlags);
            }
            self.matched_rules_
                .push(MatchedRule::new(data, layer, proximity, sheet));
        }
    }
    fn SortMatchedRules(&mut self) {
        if self.matched_rules_.len() > 1 {
            self.matched_rules_
                .sort_unstable_by_key(|r| (r.SortKey(), r.GetPosition()));
        }
    }
    pub fn SortAndTransferMatchedRules(&mut self, origin: CascadeOrigin, vtt: bool) {
        if self.matched_rules_.is_empty() {
            return;
        }
        self.SortMatchedRules();
        if self.mode_ == SelectorCheckerMode::kCollectingStyleRules {
            let rules = self
                .matched_rules_
                .iter()
                .map(|r| r.Rule().clone())
                .collect::<Vec<_>>();
            self.EnsureStyleRuleList().extend(rules);
            return;
        }
        if self.mode_ == SelectorCheckerMode::kCollectingCSSRules {
            // CSSOM wrapper collection is not mapped (see the file header).
            return;
        }
        for rule in &self.matched_rules_ {
            let mut data = MatchedPropertiesData::default();
            data.origin = origin;
            data.layer_order = rule.LayerOrder();
            data.set_link_match_type(AdjustLinkMatchType(self.inside_link_, rule.LinkMatchType()));
            data.set_valid_property_filter(
                rule.GetValidPropertyFilter(self.matching_ua_rules_) as u8
            );
            data.set_is_inline_style(vtt);
            let bindings = rule.Rule().GetMixinParameterBindings().cloned();
            self.result_
                .AddMatchedProperties(rule.Rule().Properties(), bindings, data);
        }
    }
}

// ---------------------------------------------------------------------------
// StyleResolver's rule-collection passes over one selected set of RuleSets.
// cpp: resolver/style_resolver.cc:715-802,862-879,929-1031 (MatchUARules,
// MatchUserRules, MatchAuthorRules, MatchElementScopeRules,
// MatchPseudoPartRules); scoped_style_resolver.cc:453-485 (implicit @scope
// triggers); part_names.cc:22-48.
// ---------------------------------------------------------------------------

/// One matched rule's transferred declarations with its sheet identity.
#[derive(Clone)]
pub struct TransferredRule {
    pub sheet_index: usize,
    pub rule_identity: usize,
    pub specificity: u32,
    pub proximity: u32,
    pub matched: MatchedProperties,
}

pub struct RuleSetInput {
    pub sheet_index: usize,
    pub rule_set: Rc<RuleSet>,
    /// Parent element of the CSSStyleSheet owner (or adopted-sheet shadow
    /// host), matching ScopedStyleResolver::ImplicitScopeTrigger.
    pub implicit_scope_trigger: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleMatchReport {
    pub collector_invocations: usize,
    pub transferred_property_sets: usize,
    pub candidates_considered: usize,
    pub selector_matches: usize,
}

/// One matched rule's declarations with its cascade origin, retained for
/// StyleResolver::StyleRulesForElement (style_resolver.cc:2445-2458) like an
/// entry of Blink's StyleRuleList.
pub struct SerializationDeclaration {
    // Preserve selector identity only in inspector builds. Do not serialize
    // selectors during ordinary style resolution or editing.
    #[cfg(feature = "inspector")]
    pub rule: StyleRuleRef,
    pub origin: CascadeOrigin,
    pub properties: RulePropertySetRef,
}

pub struct RuleMatchCollection {
    pub serialization_declarations: Vec<SerializationDeclaration>,
    pub report: RuleMatchReport,
    pub rules: Vec<TransferredRule>,
}

impl RuleMatchCollection {
    fn Empty() -> Self {
        Self {
            serialization_declarations: Vec::new(),
            report: RuleMatchReport::default(),
            rules: Vec::new(),
        }
    }
}

/// Build the StyleScope identity -> stylesheet-owner trigger table used by
/// StyleScopeData::TriggersScope. Multiple CSSStyleSheet clients may share one
/// RuleSet, so every trigger remains in the value vector.
pub fn ImplicitScopeRoots<'a>(
    inputs: impl IntoIterator<Item = (&'a RuleSet, Option<usize>)>,
) -> HashMap<usize, Vec<usize>> {
    let mut implicit_scope_roots = HashMap::<usize, Vec<usize>>::new();
    for (rule_set, trigger) in inputs {
        let Some(trigger) = trigger else { continue };
        for interval in rule_set.ScopeIntervals() {
            let Some(scope_root) = interval.value.as_deref() else {
                continue;
            };
            let mut scope = Some(scope_root);
            let mut has_implicit_scope = false;
            while let Some(current) = scope {
                if current.IsImplicit() {
                    has_implicit_scope = true;
                }
                scope = current.Parent();
            }
            if has_implicit_scope {
                let roots = implicit_scope_roots
                    .entry(scope_root as *const _ as usize)
                    .or_default();
                if !roots.contains(&trigger) {
                    roots.push(trigger);
                }
            }
        }
    }
    implicit_scope_roots
}

/// The source StyleResolver shadow pass that selected a scoped RuleSet.
/// Scope selection stays with the caller; this owns the translated
/// ElementRuleCollector invocation and matched-property transfer.
pub enum ShadowRulePass {
    Host,
    Slotted,
    Part(PartNames),
    /// StyleResolver::MatchElementScopeRules collects ordinary element rules
    /// and :host::part rules into one sort/transfer batch.
    ElementScope(Option<PartNames>),
}

fn PartAttributeNames(document: &Document, element: usize) -> Option<PartNames> {
    if !document.IsInShadowTree(element) {
        return None;
    }
    let value = &document
        .Node(element)
        .AttributesWithoutUpdate()
        .iter()
        .find(|attribute| attribute.local_name == "part" && attribute.namespace_uri.is_empty())?
        .value;
    // SpaceSplitString/DOMTokenList use Infra ASCII whitespace. Rust's
    // split_ascii_whitespace additionally accepts vertical tab, which Blink
    // deliberately does not treat as a token separator.
    let names = value
        .split(|character| matches!(character, '\t' | '\n' | '\u{000c}' | '\r' | ' '))
        .filter(|name| !name.is_empty())
        .map(AtomicString::from_str)
        .collect::<Vec<_>>();
    (!names.is_empty()).then(|| PartNames::FromNames(names))
}

/// cpp: resolver/style_resolver.cc:946-955,969-1030;
///      part_names.cc:22-48.
///
/// Returns each outer TreeScope that can address `element` through ::part,
/// paired with the exact part-name set visible in that scope. Every host's
/// retained exportparts NamesMap is queued after matching its own scope and
/// before advancing to its owner host. An absent or empty map terminates the
/// chain; names are never implicitly forwarded.
pub fn PartRuleScopes(document: &Document, element: usize) -> Vec<(usize, PartNames)> {
    let Some(mut current_names) = PartAttributeNames(document, element) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    let mut owner_shadow_host = document.OwnerShadowHost(element);
    while let Some(host) = owner_shadow_host {
        result.push((document.TreeScopeRoot(host), current_names.clone()));
        let Some(map) = document.PartNamesMap(host).filter(|map| !map.IsEmpty()) else {
            break;
        };
        current_names.PushMap(map);
        owner_shadow_host = document.OwnerShadowHost(host);
    }
    result
}

// cpp: ScopedStyleResolver (scoped_style_resolver.h:60-160) keeps the
// RuleSetGroups of its TreeScope's active sheets (rule_set_groups_), its
// CascadeLayerMap and its implicit @scope triggers across style recalcs,
// rebuilding them only when AppendActiveStyleSheets / RebuildCascadeLayerMap
// see the active sheets change. The direct collectors below run once per
// element and pseudo request; this keeps the same preparation for each exact
// RuleSet input list so a request matches against the retained groups and
// resolver instead of rebuilding them (AddRuleSet, the layer map's and
// implicit-root HashMaps) for every element.
pub struct PreparedRuleSetInputs {
    rule_sets: Vec<(Rc<RuleSet>, Option<usize>)>,
    with_layers: bool,
    groups: Vec<RuleSetGroup>,
    resolver: ScopedStyleResolver,
}

impl PreparedRuleSetInputs {
    fn new(inputs: &[RuleSetInput], with_layers: bool) -> Self {
        let mut groups = Vec::new();
        for input in inputs {
            AddRuleSetToRuleSetGroupList(input.rule_set.clone(), &mut groups);
        }
        let layers = with_layers.then(|| CascadeLayerMapFor(inputs));
        let implicit_scope_roots = ImplicitScopeRoots(
            inputs
                .iter()
                .map(|input| (input.rule_set.as_ref(), input.implicit_scope_trigger)),
        );
        Self {
            rule_sets: inputs
                .iter()
                .map(|input| (input.rule_set.clone(), input.implicit_scope_trigger))
                .collect(),
            with_layers,
            groups,
            resolver: ScopedStyleResolver::new(layers, implicit_scope_roots),
        }
    }

    fn Matches(&self, inputs: &[RuleSetInput], with_layers: bool) -> bool {
        self.with_layers == with_layers
            && self.rule_sets.len() == inputs.len()
            && self
                .rule_sets
                .iter()
                .zip(inputs)
                .all(|((rule_set, trigger), input)| {
                    Rc::ptr_eq(rule_set, &input.rule_set) && *trigger == input.implicit_scope_trigger
                })
    }
}

/// The StyleEngine-owned set of retained ScopedStyleResolver preparations
/// for the direct collectors. Entries hold their RuleSets, so a pointer match
/// is an identity match; the owner clears the cache whenever the active
/// RuleSets are synchronized again, and it is bounded in between.
#[derive(Default)]
pub struct RuleSetInputPreparationCache {
    entries: RefCell<Vec<Rc<PreparedRuleSetInputs>>>,
}

impl RuleSetInputPreparationCache {
    const kMaxEntries: usize = 32;

    pub fn Clear(&self) {
        self.entries.borrow_mut().clear();
    }

    fn Prepare(&self, inputs: &[RuleSetInput], with_layers: bool) -> Rc<PreparedRuleSetInputs> {
        let mut entries = self.entries.borrow_mut();
        if let Some(position) = entries
            .iter()
            .rposition(|entry| entry.Matches(inputs, with_layers))
        {
            let entry = entries[position].clone();
            // Most recently used last.
            if position + 1 != entries.len() {
                entries.remove(position);
                entries.push(entry.clone());
            }
            return entry;
        }
        let prepared = Rc::new(PreparedRuleSetInputs::new(inputs, with_layers));
        if entries.len() == Self::kMaxEntries {
            entries.remove(0);
        }
        entries.push(prepared.clone());
        prepared
    }
}

fn PrepareRuleSetInputs(
    preparations: Option<&RuleSetInputPreparationCache>,
    inputs: &[RuleSetInput],
    with_layers: bool,
) -> Rc<PreparedRuleSetInputs> {
    match preparations {
        Some(cache) => cache.Prepare(inputs, with_layers),
        None => Rc::new(PreparedRuleSetInputs::new(inputs, with_layers)),
    }
}

fn CascadeLayerMapFor(inputs: &[RuleSetInput]) -> Rc<CascadeLayerMap> {
    let active = inputs
        .iter()
        .map(|input| ActiveStyleSheet::new(Rc::new(()), Some(input.rule_set.clone())))
        .collect::<Vec<_>>();
    Rc::new(CascadeLayerMap::new(&active))
}

fn TransferredRules(
    collector: &ElementRuleCollector<'_, '_>,
    inputs: &[RuleSetInput],
    first_result: usize,
) -> Vec<TransferredRule> {
    collector
        .MatchedRulesForTest()
        .iter()
        .zip(collector.MatchedResult().GetMatchedProperties()[first_result..].iter())
        .map(|(rule, matched)| TransferredRule {
            sheet_index: inputs[rule.StyleSheetIndex()].sheet_index,
            rule_identity: Rc::as_ptr(rule.Rule()) as usize,
            specificity: rule.Specificity(),
            proximity: rule.Proximity(),
            matched: matched.clone(),
        })
        .collect()
}

/// Runs the element through translated RuleSet buckets and writes the
/// collector's transferred property sets directly into `cascade_result`.
///
/// Inputs are one cascade origin in active-sheet order. The collector owns
/// candidate selection, selector matching, sorting, and transfer.
pub fn CollectRuleMatchesInto<'d>(
    inputs: &[RuleSetInput],
    document: &'d Document,
    element_index: usize,
    selectors: &mut SelectorDocumentState,
    origin: CascadeOrigin,
    pseudo: &StyleRequest,
    container_runtime: Option<&'d ContainerQueryEvaluator<'d>>,
    cascade_result: &mut MatchResult,
) -> RuleMatchCollection {
    CollectRuleMatchesIntoWithPurpose(
        inputs,
        document,
        element_index,
        selectors,
        origin,
        pseudo,
        container_runtime,
        cascade_result,
        false,
        None,
    )
}

/// `preparations` is the caller's retained ScopedStyleResolver state for
/// these inputs (None builds it for this call only).
pub fn CollectRuleMatchesIntoWithPurpose<'d>(
    inputs: &[RuleSetInput],
    document: &'d Document,
    element_index: usize,
    selectors: &mut SelectorDocumentState,
    origin: CascadeOrigin,
    pseudo: &StyleRequest,
    container_runtime: Option<&'d ContainerQueryEvaluator<'d>>,
    cascade_result: &mut MatchResult,
    for_serialization: bool,
    preparations: Option<&RuleSetInputPreparationCache>,
) -> RuleMatchCollection {
    let node = document.Node(element_index);
    if node.Type() != DOMNodeType::kElement || inputs.is_empty() {
        return RuleMatchCollection::Empty();
    }

    // cpp: selector_checker.cc:3239-3247 MatchesUAShadowElement. ::placeholder is not a
    // virtual pseudo request. Blink matches the retained implementation
    // element in the text control's UA shadow tree, then crosses kUAShadow to
    // the host for the originating compound.
    let placeholder_request;
    let (matching_element, matching_pseudo) = if pseudo.id == PseudoId::kPseudoIdPlaceholder {
        let Some(placeholder) =
            document.UAShadowPseudoElement(element_index, "-webkit-input-placeholder")
        else {
            return RuleMatchCollection::Empty();
        };
        placeholder_request = StyleRequest::Element();
        (placeholder, &placeholder_request)
    } else {
        (element_index, pseudo)
    };

    let mut report = RuleMatchReport::default();

    // The RuleSetGroups, the author CascadeLayerMap and, per
    // scoped_style_resolver.cc:453-485, every implicit scope (including
    // implicit parents that do not directly own a StyleRule) with the trigger
    // set of its interval's full scope chain. The same StyleScope may be
    // shared by multiple CSSStyleSheet clients, so the triggers are a vector
    // rather than a single reconstructed root.
    let prepared =
        PrepareRuleSetInputs(preparations, inputs, origin == CascadeOrigin::kAuthor);
    let groups = &prepared.groups;
    let scoped_resolver = &prepared.resolver;

    let session = selectors.BindDocument(document);
    let context = ElementResolveContext::ForElement(matching_element);
    let recalc = StyleRecalcContext::ForStyleRequest(
        document,
        element_index,
        pseudo.id,
        container_runtime.and_then(|runtime| {
            runtime.NearestSizeContainerForStyleRequest(element_index, pseudo.id)
        }),
    );
    let first_result = cascade_result.GetMatchedProperties().len();
    let selector_filter = session.SelectorFilterForElement(context.Element());
    let mut collector = ElementRuleCollector::new(
        &session,
        container_runtime,
        &context,
        &recalc,
        &selector_filter,
        cascade_result,
        EInsideLink::kNotInsideLink,
    );
    if for_serialization {
        collector.SetMode(SelectorCheckerMode::kCollectingStyleRules);
        collector.SetSuppressVisited(true);
    }
    collector.SetPseudoElementStyleRequest(matching_pseudo);
    collector.SetMatchingUARules(origin == CascadeOrigin::kUserAgent);
    if origin == CascadeOrigin::kAuthor {
        // All active document sheets belong to the document tree scope.  The
        // translated StyleCascade consults this exact MatchResult ownership
        // when applying author declarations.
        collector.BeginAddingAuthorRulesForTreeScope(document.Root());
    }
    for group in groups {
        let request = MatchRequest::new(group, None, None, scoped_resolver);
        collector.CollectMatchingRules(&request, None);
        report.collector_invocations += 1;
    }
    report.candidates_considered = collector.CandidatesConsidered();
    report.selector_matches = collector.MatchedRulesForTest().len();
    collector.SortAndTransferMatchedRules(origin, false);
    report.transferred_property_sets =
        collector.MatchedResult().GetMatchedProperties().len() - first_result;

    let serialization_declarations = if for_serialization {
        collector
            .MatchedStyleRuleList()
            .unwrap_or_default()
            .into_iter()
            .map(|rule| SerializationDeclaration {
                origin,
                properties: rule.Properties().clone(),
                #[cfg(feature = "inspector")]
                rule,
            })
            .collect()
    } else {
        Vec::new()
    };
    let rules = TransferredRules(&collector, inputs, first_result);
    RuleMatchCollection {
        report,
        rules,
        serialization_declarations,
    }
}

/// cpp: resolver/style_resolver.cc:715-802,862-879,929-1031;
/// element_rule_collector.cc:1085-1165.
///
/// Runs one already-selected shadow-tree scope through the exact translated
/// special bucket. `scope_root` is the TreeScope that owns `inputs`: the
/// attached ShadowRoot for `:host`/`::slotted`, or the outer scope root for
/// `::part`. Selecting the relevant scoped resolver remains the StyleResolver
/// owner's job, as it does in Blink.
pub fn CollectShadowRuleMatchesInto(
    inputs: &[RuleSetInput],
    document: &Document,
    element_index: usize,
    selectors: &mut SelectorDocumentState,
    scope_root: usize,
    pass: &ShadowRulePass,
    container_runtime: Option<&ContainerQueryEvaluator<'_>>,
    cascade_result: &mut MatchResult,
) -> RuleMatchCollection {
    CollectShadowRuleMatchesIntoWithPurpose(
        inputs,
        document,
        element_index,
        selectors,
        scope_root,
        pass,
        container_runtime,
        cascade_result,
        false,
        None,
    )
}

/// `preparations` is the caller's retained ScopedStyleResolver state for
/// these inputs (None builds it for this call only).
pub fn CollectShadowRuleMatchesIntoWithPurpose(
    inputs: &[RuleSetInput],
    document: &Document,
    element_index: usize,
    selectors: &mut SelectorDocumentState,
    scope_root: usize,
    pass: &ShadowRulePass,
    container_runtime: Option<&ContainerQueryEvaluator<'_>>,
    cascade_result: &mut MatchResult,
    for_serialization: bool,
    preparations: Option<&RuleSetInputPreparationCache>,
) -> RuleMatchCollection {
    let node = document.Node(element_index);
    if node.Type() != DOMNodeType::kElement || inputs.is_empty() {
        return RuleMatchCollection::Empty();
    }
    debug_assert_eq!(document.TreeScopeRoot(scope_root), scope_root);

    // The scope's retained RuleSetGroups, CascadeLayerMap and implicit
    // @scope triggers (ScopedStyleResolver).
    let prepared = PrepareRuleSetInputs(preparations, inputs, true);
    let groups = &prepared.groups;
    let scoped_resolver = &prepared.resolver;
    let session = selectors.BindDocument(document);
    let context = ElementResolveContext::ForElement(element_index);
    let recalc = StyleRecalcContext::ForElement(
        document,
        element_index,
        container_runtime.and_then(|runtime| runtime.NearestSizeContainer(element_index)),
    );
    let first_result = cascade_result.GetMatchedProperties().len();
    let selector_filter = session.SelectorFilterForElement(context.Element());
    let mut collector = ElementRuleCollector::new(
        &session,
        container_runtime,
        &context,
        &recalc,
        &selector_filter,
        cascade_result,
        EInsideLink::kNotInsideLink,
    );
    if for_serialization {
        collector.SetMode(SelectorCheckerMode::kCollectingStyleRules);
        collector.SetSuppressVisited(true);
    }
    // StyleResolver::MatchElementScopeRules selects the corresponding source
    // RuleSets but begins the transfer/matching scope on the instance itself.
    // Conflating these scopes silently drops SVG use rules in conservative recalc.
    let matching_scope = if matches!(pass, ShadowRulePass::ElementScope(_)) {
        document.TreeScopeRoot(element_index)
    } else {
        scope_root
    };
    collector.BeginAddingAuthorRulesForTreeScope(matching_scope);
    for group in groups {
        let request = MatchRequest::new(group, Some(matching_scope), None, scoped_resolver);
        match pass {
            ShadowRulePass::Host => collector.CollectMatchingShadowHostRules(&request),
            ShadowRulePass::Slotted => collector.CollectMatchingSlottedRules(&request),
            ShadowRulePass::Part(names) => {
                collector.CollectMatchingPartPseudoRules(&request, Some(names))
            }
            ShadowRulePass::ElementScope(names) => {
                collector.CollectMatchingRules(&request, None);
                if let Some(names) = names {
                    collector.CollectMatchingPartPseudoRules(&request, Some(names));
                }
            }
        }
    }

    let mut report = RuleMatchReport {
        collector_invocations: groups.len(),
        candidates_considered: collector.CandidatesConsidered(),
        selector_matches: collector.MatchedRulesForTest().len(),
        ..Default::default()
    };
    collector.SortAndTransferMatchedRules(CascadeOrigin::kAuthor, false);
    report.transferred_property_sets =
        collector.MatchedResult().GetMatchedProperties().len() - first_result;
    let serialization_declarations = if for_serialization {
        collector
            .MatchedStyleRuleList()
            .unwrap_or_default()
            .into_iter()
            .map(|rule| SerializationDeclaration {
                origin: CascadeOrigin::kAuthor,
                properties: rule.Properties().clone(),
                #[cfg(feature = "inspector")]
                rule,
            })
            .collect()
    } else {
        Vec::new()
    };
    let rules = TransferredRules(&collector, inputs, first_result);
    RuleMatchCollection {
        report,
        rules,
        serialization_declarations,
    }
}

/// cpp: StyleEngine::ApplyRuleSetInvalidationForElement's
/// AnyRuleCausesInvalidation: the collector stops at the first matching rule
/// of `groups` (or any dynamic-state flag) for `element` in the document
/// TreeScope. Changed RuleSets with @scope rules take the full-invalidation
/// path, so `scoped_resolver` carries no layers or implicit scopes.
pub fn AnyRuleCausesInvalidation(
    session: &Rc<SelectorDocument<'_>>,
    scoped_resolver: &ScopedStyleResolver,
    groups: &[RuleSetGroup],
    element: usize,
) -> bool {
    let document = session.document();
    let context = ElementResolveContext::ForElement(element);
    let recalc = StyleRecalcContext::ForElement(document, element, None);
    let filter = session.SelectorFilterForElement(element);
    let mut result = MatchResult::default();
    let mut collector = ElementRuleCollector::new(
        session,
        None,
        &context,
        &recalc,
        &filter,
        &mut result,
        EInsideLink::kNotInsideLink,
    );
    collector.BeginAddingAuthorRulesForTreeScope(document.Root());
    for group in groups {
        let request = MatchRequest::new(group, Some(document.Root()), None, scoped_resolver);
        if collector.CheckIfAnyRuleMatches(&request)
            || [
                MatchFlag::kAffectedByDrag,
                MatchFlag::kAffectedByFocusWithin,
                MatchFlag::kAffectedByHover,
                MatchFlag::kAffectedByActive,
            ]
            .into_iter()
            .any(|flag| collector.MatchedResult().HasFlag(flag))
        {
            return true;
        }
    }
    false
}
