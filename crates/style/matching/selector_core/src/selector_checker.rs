/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004-2013 Apple Inc. and Chromium contributors.
 * GNU Library General Public License version 2 or later; see COPYING.LIB.
 */
// cpp: third_party/blink/renderer/core/css/selector_checker.h
// cpp: third_party/blink/renderer/core/css/selector_checker.cc
// Source: /Users/zhenghuaiyu/chromium/src/third_party/blink/renderer/core/css/
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// Source ledger (physical / effective / mapped / omitted / pending):
//   selector_checker.h:  602 / 218 / 167 / 51 / 0.
//   selector_checker.cc: 4079 / 2474 / 2360 / 114 / 0.
// Effective excludes copyright/comments/blank/preprocessor/include/namespace
// lines and lines consisting only of braces/parentheses/semicolons. Every
// remaining production declaration/statement in these two files is mapped.
// Header omissions: 53-57,60,62,108-109,134,136,273,275,356,358,382,398,
// 436-441,520,523,555-562,574-597 (only effective lines within these ranges).
// These are C++ forward/access/allocation/deleted/friend/debug boilerplate;
// MatchForPseudoContent/Shadow have no definitions in the source; the
// EasySelectorChecker definitions belong to selector_checker-inl.h, outside
// these two source files, so their isolated declarations are omitted here.
// Implementation omissions: C++ access/allocation boilerplate at 269,271,306,
// 1782,1784,1829; all DCHECK statements with their continuation lines; debug
// sections 519-522,876-884,1434-1441,1523-1529; UseCounter statements at
// 668-672,2323-2324,3131-3135 and the metrics-only conditional at 3472-3475.
// Source-local helper bodies 118-376 and all production implementation
// 377-4079 are mapped. DOM, CheckPseudoHasArgumentContext/TraversalIterator,
// cache/filter and StyleScope owner objects remain typed collaborators.
// The checker drives all matching, traversal, early-break and cache-propagation
// branches itself. No pending seam, default result or production stub remains.
// Element, ContainerNode and TreeScope are the live dom arena indices, read
// through the SelectorDocument (Element::GetDocument()) as Blink reads Element.
#![allow(non_snake_case, non_camel_case_types)]

use style_contracts::style_document::{StyleNodeState, StyleRelation};
use crate::check_pseudo_has::{
    CheckPseudoHasArgumentContext, CheckPseudoHasArgumentTraversalIterator,
    CheckPseudoHasCacheScope, CheckPseudoHasCacheScopeContext,
};
use crate::css_selector::{
    AttributeMatchType, CSSSelectorComplex, MatchType, PseudoType, QualifiedName, RelationType,
};
use crate::css_selector_list::CSSSelectorList;
use crate::match_flags::{MatchFlag, MatchFlags};
use crate::part_names::PartNames;
use crate::scrollbar_style::{ScrollbarStylePart, ScrollbarStyleState};
use crate::selector_document::{AttributeMatches, SelectorDocument};
use crate::style_scope_frame::{
    StyleScope, StyleScopeActivation, StyleScopeActivations, StyleScopeFrame,
};
use foundation::{g_star_atom, AtomicString};
use layout_style::style::computed_style_constants::PseudoId;
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;

/// Blink's ViewTransition. The dom arena retains no ViewTransition object, so
/// no element has one: TransitionForElement is always None.
pub enum ViewTransition {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    kResolvingStyle,
    kCollectingStyleRules,
    kCollectingCSSRules,
    kQueryingRules,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Impact {
    kSubject = 1,
    kNonSubject = 2,
    kBoth = 3,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchStatus {
    kSelectorMatches,
    kSelectorFailsLocally,
    kSelectorFailsAllSiblings,
    kSelectorFailsCompletely,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeaturelessMatch {
    kFeaturelessMatches,
    kFeaturelessFails,
    kFeaturelessUnknown,
}

// Typed DOM class/runtime/invalidation selectors; no stored element-state model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementClass {
    Option,
    Input,
    Select,
    MenuOwner,
    SVG,
    Image,
    TextControl,
    Form,
    HTMLElement,
    FormControl,
    FormControlWithState,
    MenuItem,
    ScrollMarker,
    Anchor,
    VTT,
    Dialog,
    Details,
    MenuList,
    MenuBar,
    Capability,
    Media,
    Video,
    Slot,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementInvalidationFlag {
    AffectedBySubjectHas,
    AffectedByNonSubjectHas,
    AffectedByPseudoInHas,
    AffectedByLogicalCombinationsInHas,
    AncestorsOrAncestorSiblingsAffectedByHas,
    AffectedByMultipleHas,
    StyleAffectedByEmpty,
    AffectedByFirstChildRules,
    AffectedByLastChildRules,
    ChildrenOrSiblingsAffectedByDrag,
    AncestorsOrSiblingsAffectedByFocusInHas,
    ChildrenOrSiblingsAffectedByFocus,
    AncestorsOrSiblingsAffectedByFocusVisibleInHas,
    ChildrenOrSiblingsAffectedByFocusVisible,
    ChildrenOrSiblingsAffectedByFocusWithin,
    AncestorsOrSiblingsAffectedByHoverInHas,
    ChildrenOrSiblingsAffectedByHover,
    AncestorsOrSiblingsAffectedByActiveInHas,
    ChildrenOrSiblingsAffectedByActive,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerInvalidationFlag {
    ChildrenAffectedByDirectAdjacentRules,
    ChildrenAffectedByIndirectAdjacentRules,
    ChildrenAffectedByFirstChildRules,
    ChildrenAffectedByLastChildRules,
    ChildrenAffectedByForwardPositionalRules,
    ChildrenAffectedByBackwardPositionalRules,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectorRuntimeFeature {
    CSSImageAnimation,
    CustomizableCombobox,
    FilterableSelect,
    CSSLangExtendedRanges,
    GeolocationElement,
    UserMediaElement,
    InstallElement,
}

// cpp: selector_checker.h:133-270. Selector is a borrowed cursor over the
// existing flat CSSSelector storage; cloning only retains DOM object identity.
pub struct SelectorCheckingContext<'s> {
    pub selector: Option<CSSSelectorComplex<'s>>,
    pub tree_scope: Option<usize>,
    pub scope: Option<usize>,
    pub style_scope: Option<Rc<StyleScope>>,
    pub style_scope_frame: Option<Rc<StyleScopeFrame>>,
    pub element: usize,
    pub previous_element: Option<usize>,
    pub vtt_originating_element: Option<usize>,
    pub relative_anchor_element: Option<usize>,
    pub pseudo_argument: Option<AtomicString>,
    pub pseudo_id: PseudoId,
    pub previously_matched_pseudo_element: PseudoId,
    pub impact: Impact,
    pub is_sub_selector: bool,
    pub in_rightmost_compound: bool,
    pub has_scrollbar_pseudo: bool,
    pub in_nested_complex_selector: bool,
    pub match_visited: bool,
    pub had_match_visited: bool,
    pub pseudo_has_in_rightmost_compound: bool,
    pub is_inside_has_pseudo_class: bool,
    pub search_text_request_is_current: bool,
    pub pseudo_element: Option<usize>,
    pub pseudo_element_ancestors: Vec<usize>,
}
impl<'s> SelectorCheckingContext<'s> {
    pub fn new(element: usize) -> Self {
        Self {
            selector: None,
            tree_scope: None,
            scope: None,
            style_scope: None,
            style_scope_frame: None,
            element,
            previous_element: None,
            vtt_originating_element: None,
            relative_anchor_element: None,
            pseudo_argument: None,
            pseudo_id: PseudoId::kPseudoIdNone,
            previously_matched_pseudo_element: PseudoId::kPseudoIdNone,
            impact: Impact::kSubject,
            is_sub_selector: false,
            in_rightmost_compound: true,
            has_scrollbar_pseudo: false,
            in_nested_complex_selector: false,
            match_visited: false,
            had_match_visited: false,
            pseudo_has_in_rightmost_compound: true,
            is_inside_has_pseudo_class: false,
            search_text_request_is_current: false,
            pseudo_element: None,
            pseudo_element_ancestors: Vec::new(),
        }
    }
    fn Rebind<'t>(
        &self,
        selector: Option<CSSSelectorComplex<'t>>,
    ) -> SelectorCheckingContext<'t> {
        SelectorCheckingContext {
            selector,
            tree_scope: self.tree_scope.clone(),
            scope: self.scope.clone(),
            style_scope: self.style_scope.clone(),
            style_scope_frame: self.style_scope_frame.clone(),
            element: self.element.clone(),
            previous_element: self.previous_element.clone(),
            vtt_originating_element: self.vtt_originating_element.clone(),
            relative_anchor_element: self.relative_anchor_element.clone(),
            pseudo_argument: self.pseudo_argument.clone(),
            pseudo_id: self.pseudo_id,
            previously_matched_pseudo_element: self.previously_matched_pseudo_element,
            impact: self.impact,
            is_sub_selector: self.is_sub_selector,
            in_rightmost_compound: self.in_rightmost_compound,
            has_scrollbar_pseudo: self.has_scrollbar_pseudo,
            in_nested_complex_selector: self.in_nested_complex_selector,
            match_visited: self.match_visited,
            had_match_visited: self.had_match_visited,
            pseudo_has_in_rightmost_compound: self.pseudo_has_in_rightmost_compound,
            is_inside_has_pseudo_class: self.is_inside_has_pseudo_class,
            search_text_request_is_current: self.search_text_request_is_current,
            pseudo_element: self.pseudo_element.clone(),
            pseudo_element_ancestors: self.pseudo_element_ancestors.clone(),
        }
    }
    // cpp: selector_checker.cc:489-508
    pub fn GetElementForMatching(&self, index: usize) -> usize {
        if self.pseudo_element.is_none() || index == usize::MAX {
            return self.element.clone();
        }
        assert!(index <= self.pseudo_element_ancestors.len());
        let last = self
            .pseudo_element_ancestors
            .len()
            .checked_sub(1)
            .expect("pseudo-element must have its ancestors array");
        self.pseudo_element_ancestors[index.min(last)].clone()
    }
}
impl Clone for SelectorCheckingContext<'_> {
    fn clone(&self) -> Self {
        self.Rebind(self.selector)
    }
}

// This is SelectorChecker::MatchResult, distinct from the existing aggregate
// resolver::match_result::MatchResult; no second aggregate match model is made.
pub struct MatchResult {
    pub dynamic_pseudo: PseudoId,
    pub pseudo_ancestor_index: usize,
    pub custom_highlight_name: Option<AtomicString>,
    pub has_argument_leftmost_compound_matches: Option<Rc<RefCell<Vec<usize>>>>,
    pub proximity: u32,
    pub flags: MatchFlags,
}
impl Default for MatchResult {
    fn default() -> Self {
        Self {
            dynamic_pseudo: PseudoId::kPseudoIdNone,
            pseudo_ancestor_index: usize::MAX,
            custom_highlight_name: None,
            has_argument_leftmost_compound_matches: None,
            proximity: u32::MAX,
            flags: 0,
        }
    }
}
impl MatchResult {
    pub fn SetFlag(&mut self, flag: MatchFlag) {
        self.flags |= flag as MatchFlags;
    }
    pub fn HasFlag(&self, flag: MatchFlag) -> bool {
        self.flags & flag as MatchFlags != 0
    }
    pub fn DescendToNextPseudoElement(&mut self) {
        self.pseudo_ancestor_index = if self.pseudo_ancestor_index == usize::MAX {
            0
        } else {
            self.pseudo_ancestor_index + 1
        };
    }
}
// cpp: selector_checker.h:351-386. Safe separate mutable references let callers
// access the outer result while retaining RAII propagation on every return.
pub struct SubResult<'p> {
    pub result: MatchResult,
    parent: &'p mut MatchResult,
}
impl<'p> SubResult<'p> {
    pub fn new(parent: &'p mut MatchResult) -> Self {
        let mut result = MatchResult::default();
        result.pseudo_ancestor_index = parent.pseudo_ancestor_index;
        Self { result, parent }
    }
    pub fn PropagatePseudoAncestorIndex(&mut self) {
        let index = self.result.pseudo_ancestor_index;
        if index != usize::MAX {
            self.parent.pseudo_ancestor_index = if self.parent.pseudo_ancestor_index == usize::MAX {
                index
            } else {
                index.max(self.parent.pseudo_ancestor_index)
            };
        }
    }
    fn Parts(&mut self) -> (&mut MatchResult, &mut MatchResult) {
        (&mut self.result, self.parent)
    }
}
impl Drop for SubResult<'_> {
    fn drop(&mut self) {
        self.parent.flags |= self.result.flags;
        self.PropagatePseudoAncestorIndex();
    }
}
struct DynamicPseudoScope<'p> {
    result: &'p mut MatchResult,
    saved: PseudoId,
}
impl<'p> DynamicPseudoScope<'p> {
    fn new(result: &'p mut MatchResult) -> Self {
        let saved = result.dynamic_pseudo;
        result.dynamic_pseudo = PseudoId::kPseudoIdNone;
        Self { result, saved }
    }
}
impl Deref for DynamicPseudoScope<'_> {
    type Target = MatchResult;
    fn deref(&self) -> &Self::Target {
        self.result
    }
}
impl DerefMut for DynamicPseudoScope<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.result
    }
}
impl Drop for DynamicPseudoScope<'_> {
    fn drop(&mut self) {
        self.result.dynamic_pseudo = self.saved;
    }
}

pub struct SelectorChecker<'d> {
    // cpp: the checker reaches the Document through Element::GetDocument().
    document: Rc<SelectorDocument<'d>>,
    scrollbar_: Option<Rc<ScrollbarStyleState>>,
    part_names_: Option<Rc<PartNames>>,
    pseudo_argument_: AtomicString,
    pseudo_ident_list_: Vec<AtomicString>,
    originating_pseudo_id_: PseudoId,
    scrollbar_part_: ScrollbarStylePart,
    mode_: Mode,
    is_ua_rule_: bool,
}
impl<'d> SelectorChecker<'d> {
    // cpp: selector_checker.h:89-108
    pub fn SelectorDocument(&self) -> &SelectorDocument<'d> {
        self.document.as_ref()
    }

    pub fn IsUARule(&self) -> bool {
        self.is_ua_rule_
    }

    pub fn new(document: Rc<SelectorDocument<'d>>, mode: Mode) -> Self {
        Self {
            document,
            scrollbar_: None,
            part_names_: None,
            pseudo_argument_: AtomicString::default(),
            pseudo_ident_list_: Vec::new(),
            originating_pseudo_id_: PseudoId::kPseudoIdNone,
            scrollbar_part_: ScrollbarStylePart::kNoPart,
            mode_: mode,
            is_ua_rule_: false,
        }
    }
    /// Constructs a checker for an already decoded pseudo style request.
    /// Production RuleSet matching has no CSSOM StyleRequest object, but must
    /// preserve the same pseudo argument and identifier-list inputs.
    pub fn ForPseudoRequest(
        document: Rc<SelectorDocument<'d>>,
        mode: Mode,
        pseudo_argument: AtomicString,
        pseudo_ident_list: Vec<AtomicString>,
    ) -> Self {
        Self::ForPseudoRequestWithParts(
            document,
            None,
            mode,
            pseudo_argument,
            pseudo_ident_list,
            false,
        )
    }
    pub fn ForPseudoRequestWithParts(
        document: Rc<SelectorDocument<'d>>,
        parts: Option<Rc<PartNames>>,
        mode: Mode,
        pseudo_argument: AtomicString,
        pseudo_ident_list: Vec<AtomicString>,
        ua: bool,
    ) -> Self {
        let mut checker = Self::new(document, mode);
        checker.part_names_ = parts;
        checker.pseudo_argument_ = pseudo_argument;
        checker.pseudo_ident_list_ = pseudo_ident_list;
        checker.is_ua_rule_ = ua;
        checker
    }
    pub fn SetOriginatingPseudoId(&mut self, id: PseudoId) {
        self.originating_pseudo_id_ = id;
    }
    // cpp: selector_checker.h:89-108 SelectorChecker(element_style, scrollbar,
    // part_names, StyleRequest, mode, is_ua_rule): the StyleRequest's
    // scrollbar, scrollbar part, pseudo argument and identifier list.
    pub fn ForStyleRequest(
        document: Rc<SelectorDocument<'d>>,
        parts: Option<Rc<PartNames>>,
        scrollbar: Option<Rc<ScrollbarStyleState>>,
        scrollbar_part: ScrollbarStylePart,
        pseudo_argument: AtomicString,
        pseudo_ident_list: Vec<AtomicString>,
        mode: Mode,
        ua: bool,
    ) -> Self {
        Self {
            document,
            scrollbar_: scrollbar,
            part_names_: parts,
            pseudo_argument_: pseudo_argument,
            pseudo_ident_list_: pseudo_ident_list,
            originating_pseudo_id_: PseudoId::kPseudoIdNone,
            scrollbar_part_: scrollbar_part,
            mode_: mode,
            is_ua_rule_: ua,
        }
    }
    fn Selector<'s>(&self, c: &SelectorCheckingContext<'s>) -> CSSSelectorComplex<'s> {
        c.selector.expect("selector checking requires a selector")
    }
    /// Chromium's nth-index selection policy belongs to selector matching.
    /// Backends provide only retained element identity and adjacency.
    fn NthIndex(
        &self,
        element: &usize,
        kind: PseudoType,
        list: Option<&CSSSelectorList>,
        context: &SelectorCheckingContext<'_>,
    ) -> u32 {
        let document = self.document.as_ref();
        let Some(parent) = document.ParentElement(element) else {
            return 1;
        };
        let mut siblings = Vec::new();
        let mut sibling = document.FirstChildElement(&parent);
        while let Some(current) = sibling {
            sibling = document.NextSibling(&current);
            siblings.push(current);
        }
        static PROFILE_RULES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let _trace = (*PROFILE_RULES.get_or_init(|| {
            std::env::var_os("BROWSER_PROFILE_STYLE_RULES").is_some_and(|value| value == "1")
        }))
        .then(|| {
            let mut trace = trace_event::span("style_match", "SelectorChecker.NthIndex");
            trace.set("siblings", siblings.len() as f64);
            trace.set("filtered", list.is_some() as u8 as f64);
            trace.set("kind", kind as u32 as f64);
            trace
        });
        if matches!(
            kind,
            PseudoType::kPseudoNthOfType | PseudoType::kPseudoNthLastOfType
        ) {
            let name = document.ElementTagQName(element);
            siblings.retain(|candidate| document.ElementTagQName(candidate) == name);
        }
        if let Some(list) = list {
            siblings.retain(|candidate| {
                list.ComplexSelectors().any(|selector| {
                    let mut nested = SelectorCheckingContext::new(candidate.clone());
                    nested.selector = Some(selector);
                    nested.scope = context.scope.clone();
                    self.Match(&nested, &mut MatchResult::default())
                })
            });
        }
        if matches!(
            kind,
            PseudoType::kPseudoNthLastChild | PseudoType::kPseudoNthLastOfType
        ) {
            siblings.reverse();
        }
        siblings
            .iter()
            .position(|candidate| candidate == element)
            .map_or(0, |index| index as u32 + 1)
    }
    // ShadowHost's source-local helper cc:364-370 is required by this batch.
    fn ShadowHost(&self, c: &SelectorCheckingContext<'_>) -> Option<usize> {
        c.tree_scope
            .as_ref()
            .and_then(|scope| self.document.TreeScopeShadowHost(scope))
    }
    pub fn IsAtShadowHost(&self, c: &SelectorCheckingContext<'_>) -> bool {
        self.ShadowHost(c)
            .is_some_and(|h| h == c.element)
    }
    fn ParentElement(&self, c: &SelectorCheckingContext<'_>) -> Option<usize> {
        if c.tree_scope.is_none() {
            return self.document.ParentElement(&c.element);
        }
        if self.IsAtShadowHost(c) {
            return None;
        }
        self.document.document().ParentOrShadowHostElement(c.element)
    }
    fn PreviousSiblingElement(&self, c: &SelectorCheckingContext<'_>) -> Option<usize> {
        if self.IsAtShadowHost(c) {
            None
        } else {
            self.document.PreviousSibling(&c.element)
        }
    }
    fn FindSlotElementInScope(&self, c: &SelectorCheckingContext<'_>) -> Option<usize> {
        let mut slot = self.document.document().Traverse(c.element, StyleRelation::AssignedSlot).First();
        let Some(scope) = c.tree_scope.as_ref() else {
            return slot;
        };
        while let Some(current) = slot {
            if self.document.ElementTreeScope(&current) == *scope {
                return Some(current);
            }
            slot = self.document.document().Traverse(current, StyleRelation::AssignedSlot).First();
        }
        None
    }
    fn ShouldMatchHoverOrActive(&self, c: &SelectorCheckingContext<'_>) -> bool {
        if !self.document.InQuirksMode(&c.element)
            || c.is_sub_selector
            || self.document.IsLink(&c.element)
        {
            return true;
        }
        let mut selector = self.Selector(c);
        while selector.Relation() == RelationType::kSubSelector {
            let Some(next) = selector.NextSimpleSelector() else {
                break;
            };
            selector = next;
            if selector.Match() != MatchType::kPseudoClass
                || !matches!(
                    selector.GetPseudoType(),
                    PseudoType::kPseudoHover | PseudoType::kPseudoActive
                )
            {
                return true;
            }
        }
        false
    }
    fn Impacts(c: &SelectorCheckingContext<'_>, impact: Impact) -> bool {
        c.impact as u8 & impact as u8 != 0
    }
    fn ImpactsSubject(c: &SelectorCheckingContext<'_>) -> bool {
        Self::Impacts(c, Impact::kSubject)
    }
    fn ImpactsNonSubject(c: &SelectorCheckingContext<'_>) -> bool {
        Self::Impacts(c, Impact::kNonSubject)
    }
    fn IsFirstChild(&self, e: &usize) -> bool {
        self.document.PreviousSibling(e).is_none()
    }
    fn IsLastChild(&self, e: &usize) -> bool {
        self.document.NextSibling(e).is_none()
    }
    fn IsFirstOfType(&self, e: &usize, t: &QualifiedName) -> bool {
        self.document.PreviousSiblingWithTagName(e, t).is_none()
    }
    fn IsLastOfType(&self, e: &usize, t: &QualifiedName) -> bool {
        self.document.NextSiblingWithTagName(e, t).is_none()
    }
    fn DisallowMatchVisited(c: &mut SelectorCheckingContext<'_>) {
        c.had_match_visited |= c.match_visited;
        c.match_visited = false;
    }
    // cpp: selector_checker.cc:510-528
    pub fn Match(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) -> bool {
        if c.vtt_originating_element.is_some() && self.Selector(c).IsLastInComplexSelector() {
            return false;
        }
        self.MatchSelector(c, r) == MatchStatus::kSelectorMatches
    }
    pub fn MatchWithoutResult(&self, c: &SelectorCheckingContext<'_>) -> bool {
        self.Match(c, &mut MatchResult::default())
    }
    fn MatchScrollButton(
        &self,
        e: &usize,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> bool {
        if !self.document.IsPseudoElement(e) {
            r.dynamic_pseudo = PseudoId::kPseudoIdScrollButton;
            return true;
        }
        if !self.document.IsScrollButtonPseudoElement(e) {
            return false;
        }
        let style = self
            .document
            .ParentComputedStyle(e)
            .expect("scroll button requires parent style");
        let id = self
            .document
            .ScrollButtonPseudoIdFromArgument(&self.Selector(c).Argument(), unsafe {
                &*style.Get()
            });
        id == PseudoId::kPseudoIdScrollButton || self.document.ElementPseudoIdForStyling(e) == id
    }
    fn NeedsScopeActivation(&self, c: &SelectorCheckingContext<'_>) -> bool {
        c.style_scope.is_some()
            && (self.Selector(c).IsScopeContaining() || self.Selector(c).IsLastInComplexSelector())
    }
    // cpp: ViewTransitionUtils::GetTransition(element). The dom retains no
    // ViewTransition, so no element has one.
    fn TransitionForElement(&self, _e: &usize) -> Option<Rc<ViewTransition>> {
        None
    }
    fn GetTransitionForScope(&self, e: &usize) -> Option<Rc<ViewTransition>> {
        if self.document.IsPseudoElement(e) {
            None
        } else {
            self.TransitionForElement(e)
        }
    }
    // cpp: selector_checker.cc:578-853. Featureless matching is tri-state;
    // negative logical selectors never turn an unknown into a match.
    fn MatchesShadowHostInComplexSelector(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> FeaturelessMatch {
        let mut sub = c.clone();
        let mut matched = FeaturelessMatch::kFeaturelessMatches;
        while let Some(selector) = sub.selector {
            if selector.Relation() != RelationType::kSubSelector {
                return FeaturelessMatch::kFeaturelessUnknown;
            }
            let mut result = SubResult::new(r);
            match self.MatchShadowHost(&sub, &mut result.result) {
                FeaturelessMatch::kFeaturelessMatches => (),
                FeaturelessMatch::kFeaturelessFails => {
                    matched = FeaturelessMatch::kFeaturelessFails
                }
                FeaturelessMatch::kFeaturelessUnknown => {
                    return FeaturelessMatch::kFeaturelessUnknown;
                }
            }
            sub.selector = selector.NextSimpleSelector();
        }
        matched
    }
    fn MatchesShadowHostInList(
        &self,
        c: &SelectorCheckingContext<'_>,
        list: &CSSSelectorList,
        r: &mut MatchResult,
    ) -> FeaturelessMatch {
        let mut sub = c.Rebind(None);
        sub.is_sub_selector = true;
        sub.in_nested_complex_selector = true;
        sub.pseudo_id = PseudoId::kPseudoIdNone;
        sub.pseudo_element = None;
        let mut matched = FeaturelessMatch::kFeaturelessUnknown;
        for selector in list.ComplexSelectors() {
            sub.selector = Some(selector);
            match self.MatchesShadowHostInComplexSelector(&sub, r) {
                FeaturelessMatch::kFeaturelessMatches => {
                    return FeaturelessMatch::kFeaturelessMatches;
                }
                FeaturelessMatch::kFeaturelessFails => {
                    matched = FeaturelessMatch::kFeaturelessFails
                }
                FeaturelessMatch::kFeaturelessUnknown => (),
            }
        }
        matched
    }
    fn MatchShadowHost(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> FeaturelessMatch {
        let selector = self.Selector(c);

        match selector.GetPseudoType() {
            PseudoType::kPseudoIs | PseudoType::kPseudoWhere | PseudoType::kPseudoAny => selector
                .SelectorListOrParent()
                .map_or(FeaturelessMatch::kFeaturelessUnknown, |list| {
                    self.MatchesShadowHostInList(c, &list, r)
                }),
            PseudoType::kPseudoNot => {
                let result = selector
                    .SelectorListOrParent()
                    .map_or(FeaturelessMatch::kFeaturelessUnknown, |list| {
                        self.MatchesShadowHostInList(c, &list, r)
                    });
                match result {
                    FeaturelessMatch::kFeaturelessMatches => FeaturelessMatch::kFeaturelessFails,
                    FeaturelessMatch::kFeaturelessFails => FeaturelessMatch::kFeaturelessMatches,
                    FeaturelessMatch::kFeaturelessUnknown => FeaturelessMatch::kFeaturelessUnknown,
                }
            }
            PseudoType::kPseudoParent => {
                if let Some(list) = selector.SelectorListOrParent() {
                    self.MatchesShadowHostInList(c, &list, r)
                } else {
                    if self.CheckPseudoScope(c, r) {
                        FeaturelessMatch::kFeaturelessMatches
                    } else {
                        FeaturelessMatch::kFeaturelessFails
                    }
                }
            }
            PseudoType::kPseudoHostContext | PseudoType::kPseudoHost => {
                if self.CheckPseudoHost(c, r) {
                    FeaturelessMatch::kFeaturelessMatches
                } else {
                    FeaturelessMatch::kFeaturelessFails
                }
            }
            PseudoType::kPseudoScope => {
                if self.CheckPseudoScope(c, r) {
                    FeaturelessMatch::kFeaturelessMatches
                } else {
                    FeaturelessMatch::kFeaturelessFails
                }
            }
            PseudoType::kPseudoHas => {
                if self.CheckPseudoHas(c, r) {
                    FeaturelessMatch::kFeaturelessMatches
                } else {
                    FeaturelessMatch::kFeaturelessFails
                }
            }
            _ => FeaturelessMatch::kFeaturelessUnknown,
        }
    }
    // cpp: selector_checker.cc:861-947. SubResult and dynamic-pseudo scopes
    // preserve flag/index propagation and restoration on every early return.
    pub fn MatchSelector(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> MatchStatus {
        use MatchStatus::*;
        if self.NeedsScopeActivation(c) {
            return self.MatchForScopeActivation(c, r);
        }
        let mut sub = SubResult::new(r);
        let selector = self.Selector(c);
        let covered =
            selector.IsCoveredByBucketing() && !c.is_sub_selector && c.tree_scope.is_none();
        if !covered && !self.CheckOne(c, &mut sub.result) {
            return kSelectorFailsLocally;
        }
        sub.PropagatePseudoAncestorIndex();
        let (child, r) = sub.Parts();
        if child.dynamic_pseudo != PseudoId::kPseudoIdNone || c.pseudo_element.is_some() {
            r.dynamic_pseudo = child.dynamic_pseudo;
            r.custom_highlight_name = child.custom_highlight_name.take();
        }
        if selector.IsLastInComplexSelector()
            || !matches!(
                selector.Relation(),
                RelationType::kSubSelector | RelationType::kPseudoChild
            )
        {
            if !self.document.CSSLogicalCombinationPseudoEnabled()
                && c.pseudo_id != PseudoId::kPseudoIdNone
                && c.pseudo_id != r.dynamic_pseudo
            {
                return kSelectorFailsCompletely;
            }
            if c.pseudo_element.is_some()
                && (r.pseudo_ancestor_index == usize::MAX
                    || r.pseudo_ancestor_index < c.pseudo_element_ancestors.len() - 1)
            {
                return kSelectorFailsCompletely;
            }
        }
        if selector.IsLastInComplexSelector() {
            return kSelectorMatches;
        }
        if selector.Relation() == RelationType::kSubSelector {
            self.MatchForSubSelector(c, r)
        } else {
            let mut reset = DynamicPseudoScope::new(r);
            self.MatchForRelation(c, &mut reset)
        }
    }
    fn PrepareNextContextForRelation<'s>(
        &self,
        c: &SelectorCheckingContext<'s>,
    ) -> SelectorCheckingContext<'s> {
        c.Rebind(self.Selector(c).NextSimpleSelector())
    }
    fn MatchForSubSelector(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> MatchStatus {
        use MatchStatus::*;
        let mut next = self.PrepareNextContextForRelation(c);
        if next.pseudo_element.is_some()
            && r.pseudo_ancestor_index != usize::MAX
            && r.pseudo_ancestor_index > next.pseudo_element_ancestors.len()
        {
            return kSelectorFailsLocally;
        }
        let dynamic = r.dynamic_pseudo;
        next.has_scrollbar_pseudo = dynamic != PseudoId::kPseudoIdNone
            && (self.scrollbar_.is_some()
                || dynamic == PseudoId::kPseudoIdScrollbarCorner
                || dynamic == PseudoId::kPseudoIdResizer);
        if c.in_rightmost_compound
            && dynamic != PseudoId::kPseudoIdNone
            && c.pseudo_element.is_none()
            && c.pseudo_id == PseudoId::kPseudoIdNone
        {
            if !next.has_scrollbar_pseudo && dynamic == PseudoId::kPseudoIdScrollbar {
                return kSelectorFailsCompletely;
            }
            return kSelectorMatches;
        }
        next.previously_matched_pseudo_element = dynamic;
        next.is_sub_selector = true;
        self.MatchSelector(&next, r)
    }
    fn MatchForScopeActivation(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> MatchStatus {
        use MatchStatus::*;
        let scope = c
            .style_scope
            .as_deref()
            .expect("scope activation requires a StyleScope");
        let mut next = c.clone();
        next.is_sub_selector = true;
        let activations = self.EnsureActivations(c, scope);
        if Self::ImpactsSubject(c) {
            r.flags |= activations.match_flags;
        }
        if activations.vector.is_empty() {
            return kSelectorFailsCompletely;
        }
        for activation in activations.vector.iter().rev() {
            next.match_visited = c.match_visited;
            next.impact = c.impact;
            next.style_scope = None;
            next.scope = activation.root;
            assert!(!self.NeedsScopeActivation(&next));
            if self.MatchSelector(&next, r) == kSelectorMatches {
                r.proximity = activation.proximity;
                return kSelectorMatches;
            }
        }
        kSelectorFailsLocally
    }
    fn RecordRelativeAnchor(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) {
        r.has_argument_leftmost_compound_matches
            .as_ref()
            .expect("relative selector requires has() matches vector")
            .borrow_mut()
            .push(c.element.clone());
    }
    // cpp: selector_checker.cc:1075-1291. All parent/sibling/slot/shadow loops
    // and the four distinct failure statuses remain in Rust.
    fn MatchForRelation(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> MatchStatus {
        use MatchStatus::*;
        use RelationType::*;
        let mut next = self.PrepareNextContextForRelation(c);
        let relation = self.Selector(c).Relation();
        if self.document.IsLink(&c.element) || !matches!(relation, kDescendant | kChild) {
            Self::DisallowMatchVisited(&mut next);
        }
        next.in_rightmost_compound = false;
        next.impact = Impact::kNonSubject;
        next.is_sub_selector = false;
        next.previous_element = Some(c.element.clone());
        next.pseudo_id = PseudoId::kPseudoIdNone;
        next.pseudo_element = None;
        match relation {
            kRelativeDescendant | kDescendant => {
                if relation == kRelativeDescendant {
                    self.RecordRelativeAnchor(c, r);
                }
                let mut parent = self.ParentElement(&next);
                while let Some(element) = parent {
                    next.element = element;
                    let status = self.MatchSelector(&next, r);
                    if matches!(status, kSelectorMatches | kSelectorFailsCompletely) {
                        return status;
                    }
                    if self.document.IsLink(&next.element) {
                        Self::DisallowMatchVisited(&mut next);
                    }
                    parent = self.ParentElement(&next);
                }
                kSelectorFailsCompletely
            }
            kRelativeChild | kChild => {
                if relation == kRelativeChild {
                    self.RecordRelativeAnchor(c, r);
                }
                let Some(parent) = self.ParentElement(&next) else {
                    return kSelectorFailsCompletely;
                };
                next.element = parent;
                let status = self.MatchSelector(&next, r);
                if status == kSelectorFailsLocally {
                    kSelectorFailsAllSiblings
                } else {
                    status
                }
            }
            kRelativeDirectAdjacent | kDirectAdjacent => {
                if relation == kRelativeDirectAdjacent {
                    self.RecordRelativeAnchor(c, r);
                }
                if self.mode_ == Mode::kResolvingStyle {
                    if let Some(parent) = self.document.ParentElementOrShadowRoot(&c.element) {
                        self.document
                            .SetChildrenAffectedByDirectAdjacentRules(&parent);
                    }
                }
                let Some(previous) = self.PreviousSiblingElement(c) else {
                    return kSelectorFailsAllSiblings;
                };
                next.element = previous;
                self.MatchSelector(&next, r)
            }
            kRelativeIndirectAdjacent | kIndirectAdjacent => {
                if relation == kRelativeIndirectAdjacent {
                    self.RecordRelativeAnchor(c, r);
                }
                if self.mode_ == Mode::kResolvingStyle {
                    if let Some(parent) = self.document.ParentElementOrShadowRoot(&c.element) {
                        self.document
                            .SetChildrenAffectedByIndirectAdjacentRules(&parent);
                    }
                }
                let mut previous = self.PreviousSiblingElement(c);
                while let Some(element) = previous {
                    next.element = element;
                    let status = self.MatchSelector(&next, r);
                    if matches!(
                        status,
                        kSelectorMatches | kSelectorFailsAllSiblings | kSelectorFailsCompletely
                    ) {
                        return status;
                    }
                    previous = self.PreviousSiblingElement(&next);
                }
                kSelectorFailsAllSiblings
            }
            kPseudoChild => {
                if self.originating_pseudo_id_ != PseudoId::kPseudoIdNone {
                    if r.dynamic_pseudo != self.originating_pseudo_id_ {
                        return kSelectorFailsCompletely;
                    }
                    next.previously_matched_pseudo_element = self.originating_pseudo_id_;
                } else if c.pseudo_id != PseudoId::kPseudoIdNone {
                    next.pseudo_id = PseudoId::kPseudoIdNone;
                    next.pseudo_element = c.pseudo_element.clone();
                } else {
                    let pseudo = c
                        .pseudo_element
                        .as_ref()
                        .expect("pseudo-child requires a pseudo-element");
                    next.pseudo_id = PseudoId::kPseudoIdNone;
                    next.pseudo_element = self
                        .document
                        .ParentElement(pseudo)
                        .filter(|parent| self.document.IsPseudoElement(parent));
                }
                self.MatchSelector(&next, r)
            }
            kUAShadow => {
                if c.tree_scope.as_ref().is_some_and(|scope| {
                    self.document.TreeScopeIsShadowRoot(scope)
                        && *scope == self.document.ElementTreeScope(&c.element)
                }) {
                    return kSelectorFailsCompletely;
                }
                let Some(mut host) = self.document.document().OwnerShadowHost(c.element) else {
                    return kSelectorFailsCompletely;
                };
                if let Some(origin) = c.vtt_originating_element.as_ref() {
                    host = origin.clone();
                }
                next.element = host;
                if c.tree_scope.as_ref().is_some_and(|scope| {
                    *scope != self.document.ElementTreeScope(&next.element)
                }) && !self.Selector(&next).CrossesTreeScopes()
                {
                    return kSelectorFailsCompletely;
                }
                self.MatchSelector(&next, r)
            }
            kShadowSlot => {
                if self.document.document().Query(c.element).Has(StyleNodeState::Slot) {
                    return kSelectorFailsCompletely;
                }
                let Some(slot) = self.FindSlotElementInScope(c) else {
                    return kSelectorFailsCompletely;
                };
                next.element = slot;
                self.MatchSelector(&next, r)
            }
            kShadowPart => {
                let scope = c
                    .tree_scope
                    .as_ref()
                    .expect("shadow part requires tree scope");
                loop {
                    let Some(host) = self.document.document().OwnerShadowHost(next.element) else {
                        return kSelectorFailsCompletely;
                    };
                    next.element = host;
                    let host_scope = if self.Selector(&next).IsDeeplyHostPseudoClass()
                        && self.document.ElementTreeScope(&c.element) == *scope
                    {
                        self.document
                            .ParentTreeScope(scope)
                            .expect("host tree scope requires a parent scope")
                    } else {
                        scope.clone()
                    };
                    if self.document.ElementTreeScope(&next.element) == host_scope {
                        return self.MatchSelector(&next, r);
                    }
                }
            }
            kSubSelector => unreachable!("subselectors are handled by MatchForSubSelector"),
        }
    }
    // cpp: selector_checker.cc:1401-1472
    fn AnyAttributeMatches(
        &self,
        e: &usize,
        kind: MatchType,
        selector: CSSSelectorComplex<'_>,
    ) -> bool {
        let name = selector.Attribute();
        self.document.SynchronizeAttribute(e, name.LocalName());
        if !self.document.CouldHaveAttribute(e, &name) {
            return false;
        }
        // The source's value reference is never used for an attribute-set test.
        let value = if kind == MatchType::kAttributeSet {
            AtomicString::default()
        } else {
            selector.Value().clone()
        };
        let insensitive = selector.AttributeMatch() == AttributeMatchType::kCaseInsensitive
            || (selector.LegacyCaseInsensitiveMatch()
                && (!CSSAttributeValueCaseSensitiveNonHTMLEnabled()
                    || self.document.IsHTMLElement(e))
                && self.document.IsInHTMLDocument(e));
        for attribute in self.document.AttributesWithoutUpdate(e).iter() {
            if !AttributeMatches(&attribute, &name, false) {
                if self.document.IsHTMLElement(e) || !self.document.IsInHTMLDocument(e) {
                    continue;
                }
                if !AttributeMatches(attribute, &name, true) {
                    continue;
                }
            }
            if AttributeValueMatches(
                &self.document.AttributeValue(&attribute),
                kind,
                &value,
                insensitive,
            ) {
                return true;
            }
            if name.NamespaceURI() != &*g_star_atom {
                return false;
            }
        }
        false
    }
    fn GetCandidateElement(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &MatchResult,
    ) -> usize {
        if self.document.CSSLogicalCombinationPseudoEnabled() {
            c.pseudo_element
                .clone()
                .unwrap_or_else(|| c.element.clone())
        } else {
            c.GetElementForMatching(r.pseudo_ancestor_index)
        }
    }
    /// The element a scroll-marker pseudo-class tests while resolving the
    /// ::scroll-marker request of `e`: in the rightmost compound, to the
    /// right of the not yet matched ::scroll-marker, the pseudo-class
    /// belongs to the ScrollMarkerPseudoElement (CSSNestedPseudoElements
    /// styles a PseudoElement as itself, pseudo_element.cc:380-397; Rechrom
    /// requests the pseudo on its originating element). Otherwise `e`.
    fn ScrollMarkerForPseudoRequest(&self, c: &SelectorCheckingContext<'_>, e: &usize) -> usize {
        if c.pseudo_element.is_none()
            && c.pseudo_id == PseudoId::kPseudoIdScrollMarker
            && c.in_rightmost_compound
            && c.previously_matched_pseudo_element == PseudoId::kPseudoIdNone
        {
            if let Some(marker) = self
                .document
                .document()
                .Traverse(*e, StyleRelation::GeneratedPseudo(PseudoId::kPseudoIdScrollMarker)).First()
            {
                return marker;
            }
        }
        *e
    }
    // cpp: selector_checker.cc:1484-1557. Simple selector dispatch.
    fn CheckOne(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) -> bool {
        let element = &c.element;
        let selector = self.Selector(c);

        if self.IsAtShadowHost(c) && selector.Match() != MatchType::kPseudoElement {
            if !selector.IsHostPseudoClass()
                && selector.SelectorListOrParent().is_none()
                && selector.GetPseudoType() != PseudoType::kPseudoScope
            {
                return false;
            }
            return self.MatchShadowHost(c, r) == FeaturelessMatch::kFeaturelessMatches;
        }
        if self.document.CSSLogicalCombinationPseudoEnabled() {
            if c.pseudo_id != PseudoId::kPseudoIdNone {
                return self.CheckVirtualPseudo(c, r);
            } else if c.pseudo_element.is_some()
                && !matches!(
                    selector.Match(),
                    MatchType::kPseudoElement | MatchType::kPseudoClass
                )
            {
                return false;
            }
        }
        match selector.Match() {
            MatchType::kTag => self.MatchesTagName(element, selector.TagQName()),
            MatchType::kUniversalTag => self.MatchesUniversalTagName(element, selector.TagQName()),
            MatchType::kClass => {
                if !self.document.CouldHaveClass(element, &selector.Value()) {
                    return false;
                }
                self.document.HasClass(element)
                    && self.document.ClassNamesContain(element, &selector.Value())
            }
            MatchType::kId => {
                self.document.HasID(element)
                    && self.document.IdForStyleResolution(element) == *selector.Value()
            }
            MatchType::kAttributeExact
            | MatchType::kAttributeSet
            | MatchType::kAttributeHyphen
            | MatchType::kAttributeList
            | MatchType::kAttributeContain
            | MatchType::kAttributeBegin
            | MatchType::kAttributeEnd => {
                self.AnyAttributeMatches(element, selector.Match(), selector)
            }
            MatchType::kPseudoClass => self.CheckPseudoClass(c, r),
            MatchType::kPseudoElement => self.CheckPseudoElement(c, r),
            _ => unreachable!("unexpected selector match type"),
        }
    }
}

// cpp: RuntimeEnabledFeatures::CSSAttributeValueCaseSensitiveNonHTMLEnabled
// (runtime_enabled_features.json5, status: stable at the pinned revision).
pub fn CSSAttributeValueCaseSensitiveNonHTMLEnabled() -> bool {
    true
}

// cpp: selector_checker.cc:1294-1400. Preserve UTF-16 positions and HTML-space
// token boundaries; ASCII-insensitive comparison never folds Unicode case.
fn AttributeValueMatches(
    value: &AtomicString,
    kind: MatchType,
    selector: &AtomicString,
    insensitive: bool,
) -> bool {
    fn lower(u: u16) -> u16 {
        if (0x41..=0x5a).contains(&u) {
            u + 0x20
        } else {
            u
        }
    }
    fn html_space(u: u16) -> bool {
        matches!(u, 0x09 | 0x0a | 0x0c | 0x0d | 0x20)
    }
    let value = value.utf16_units().unwrap_or_default();
    let selector = selector.utf16_units().unwrap_or_default();
    let equal = |a: &[u16], b: &[u16]| {
        a == b
            || (insensitive
                && a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| lower(*a) == lower(*b)))
    };
    let starts = |a: &[u16]| a.len() >= selector.len() && equal(&a[..selector.len()], &selector);
    match kind {
        MatchType::kAttributeExact => equal(&value, &selector),
        MatchType::kAttributeSet => true,
        MatchType::kAttributeList => {
            if selector.is_empty() || selector.iter().any(|u| html_space(*u)) {
                return false;
            }
            let mut at = 0;
            while at + selector.len() <= value.len() {
                if equal(&value[at..at + selector.len()], &selector)
                    && (at == 0 || html_space(value[at - 1]))
                    && (at + selector.len() == value.len()
                        || html_space(value[at + selector.len()]))
                {
                    return true;
                }
                at += 1;
            }
            false
        }
        MatchType::kAttributeContain => {
            !selector.is_empty()
                && value
                    .windows(selector.len())
                    .any(|part| equal(part, &selector))
        }
        MatchType::kAttributeBegin => !selector.is_empty() && starts(&value),
        MatchType::kAttributeEnd => {
            !selector.is_empty()
                && value.len() >= selector.len()
                && equal(&value[value.len() - selector.len()..], &selector)
        }
        MatchType::kAttributeHyphen => {
            starts(&value) && (value.len() == selector.len() || value[selector.len()] == 0x2d)
        }
        _ => unreachable!("non-attribute selector"),
    }
}

// cpp: selector_checker.cc:118-376. Source-local helpers stay local algorithms.
fn ascii_equal(a: &AtomicString, b: &AtomicString) -> bool {
    let a = a.utf16_units().unwrap_or_default();
    let b = b.utf16_units().unwrap_or_default();
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| ascii_lower(*a) == ascii_lower(*b))
}
fn ascii_lower(u: u16) -> u16 {
    if (65..=90).contains(&u) {
        u + 32
    } else {
        u
    }
}
fn IsValidBCP47Value(value: &AtomicString, allow_wildcards: bool) -> bool {
    let value = value.utf16_units().unwrap_or_default();
    if value.is_empty() {
        return false;
    }
    for (index, subtag) in value.split(|c| *c == 45).enumerate() {
        if subtag.is_empty() {
            return false;
        }
        if subtag == [42] {
            if !allow_wildcards {
                return false;
            }
        } else if subtag.len() > 8
            || !subtag.iter().all(|c| {
                (65..=90).contains(c)
                    || (97..=122).contains(c)
                    || (index > 0 && (48..=57).contains(c))
            })
        {
            return false;
        }
    }
    true
}
fn MatchesLangPseudoClass(language: &AtomicString, ranges: &[AtomicString]) -> bool {
    for range in ranges {
        if language.empty() {
            if !language.IsNull() && range.empty() {
                return true;
            }
            continue;
        }
        if !IsValidBCP47Value(range, true) {
            continue;
        }
        let lang: Vec<_> = language
            .utf16_units()
            .unwrap()
            .split(|c| *c == 45)
            .collect();
        let range: Vec<_> = range.utf16_units().unwrap().split(|c| *c == 45).collect();
        let same = |a: &[u16], b: &[u16]| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(a, b)| ascii_lower(*a) == ascii_lower(*b))
        };
        if range[0] != [42] && !same(range[0], lang[0]) {
            continue;
        }
        let (mut r, mut l) = (1, 1);
        while r < range.len() && l < lang.len() {
            if range[r] == [42] || same(range[r], lang[l]) {
                r += 1;
                l += 1;
            } else if lang[l].len() == 1 {
                break;
            } else {
                l += 1;
            }
        }
        if r == range.len() {
            return true;
        }
    }
    false
}
impl<'d> SelectorChecker<'d> {
    fn IsFrameFocused(&self, e: &usize) -> bool {
        self.document.FrameFocusedAndActive(e).is_some_and(|v| v)
    }
    fn MatchesTagName(&self, e: &usize, name: &QualifiedName) -> bool {
        let local = self.document.ElementLocalName(e);
        if name.LocalName() != &local {
            if self.document.IsHTMLElement(e) || !self.document.IsInHTMLDocument(e) {
                return false;
            }
            if !ascii_equal(&local, name.LocalName()) {
                return false;
            }
        }
        name.NamespaceURI() == &*g_star_atom
            || name.NamespaceURI() == &self.document.ElementNamespaceURI(e)
    }
    fn MatchesUniversalTagName(&self, e: &usize, name: &QualifiedName) -> bool {
        name == &QualifiedName::AnyQName()
            || name.NamespaceURI() == &*g_star_atom
            || name.NamespaceURI() == &self.document.ElementNamespaceURI(e)
    }
    fn MatchesExternalSVGUseTarget(&self, e: &usize) -> bool {
        if !self.document.ElementIs(e, ElementClass::SVG) {
            return false;
        }
        self.document.document().Traverse(*e, StyleRelation::CorrespondingSVGElement).First().map_or_else(
            || self.document.IsResourceTarget(e),
            |corresponding| self.document.IsResourceTarget(&corresponding),
        )
    }
    fn MatchesUAShadowElement(&self, e: &usize, id: &AtomicString) -> bool {
        let origin = self
            .document
            .IsPseudoElement(e)
            .then(|| self.document.document().Traverse(*e, StyleRelation::UltimateOriginatingElement).First().unwrap_or(*e));
        let e = origin.as_ref().unwrap_or(e);
        self.document.ContainingShadowRootIsUserAgent(e) == Some(true)
            && self.document.ShadowPseudoId(e) == *id
    }
    fn MatchesAnyInList(
        &self,
        c: &SelectorCheckingContext<'_>,
        list: &CSSSelectorList,
        r: &mut MatchResult,
    ) -> bool {
        let mut sub = c.Rebind(list.First());
        sub.is_sub_selector = true;
        sub.in_nested_complex_selector = true;
        if !self.document.CSSLogicalCombinationPseudoEnabled() {
            sub.pseudo_id = PseudoId::kPseudoIdNone;
            sub.pseudo_element = None;
        }
        while let Some(selector) = sub.selector {
            let mut result = SubResult::new(r);
            if self.MatchSelector(&sub, &mut result.result) == MatchStatus::kSelectorMatches {
                return true;
            }
            sub.selector = selector.NextComplexSelector();
        }
        false
    }
    fn CheckPseudoNot(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) -> bool {
        let list = self.Selector(c).SelectorList().expect(":not selector list");
        !self.MatchesAnyInList(c, &list, r)
    }
    fn CheckPseudoLinkTo(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> bool {
        let location = self
            .Selector(c)
            .GetNavigationLocation()
            .expect("link-to location");
        self.document
            .NavigationLocationMatches(location.as_ref(), &self.GetCandidateElement(c, r))
    }
    fn CheckPseudoAutofill(&self, p: PseudoType, e: &usize) -> bool {
        use PseudoType::*;
        if self.document.ProbeForcePseudoState(e, kPseudoAutofill) {
            return true;
        }
        if !self.document.ElementIs(e, ElementClass::FormControl) {
            return false;
        }
        match p {
            kPseudoAutofill | kPseudoWebKitAutofill => {
                self.document.IsAutofilled(e) || self.document.IsPreviewed(e)
            }
            kPseudoAutofillPreviewed => self.document.IsPreviewed(e),
            kPseudoAutofillSelected => self.document.IsAutofilled(e),
            _ => unreachable!("autofill pseudo type"),
        }
    }
    fn CheckPseudoHost(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) -> bool {
        let selector = self.Selector(c);
        let element = c.GetElementForMatching(r.pseudo_ancestor_index);
        if c.tree_scope.is_none()
            || !self
                .ShadowHost(c)
                .is_some_and(|host| host == element)
        {
            return false;
        }
        let Some(list) = selector.SelectorList() else {
            return true;
        };
        let mut sub = c.Rebind(list.First());
        sub.is_sub_selector = true;
        sub.pseudo_id = PseudoId::kPseudoIdNone;
        sub.pseudo_element = None;
        let scope = self.document.ElementTreeScope(&c.element);
        sub.scope = Some(scope);
        sub.tree_scope = Some(scope);
        let mut next = Some(element);
        while let Some(element) = next {
            sub.element = element;
            let mut result = SubResult::new(r);
            if self.MatchSelector(&sub, &mut result.result) == MatchStatus::kSelectorMatches {
                return true;
            }
            sub.scope = None;
            sub.tree_scope = None;
            if selector.GetPseudoType() == PseudoType::kPseudoHost {
                break;
            }
            sub.in_rightmost_compound = false;
            sub.impact = Impact::kNonSubject;
            next = self.document.document().FlatTreeParentElement(sub.element);
        }
        false
    }
    fn CheckPseudoScope(
        &self,
        c: &SelectorCheckingContext<'_>,
        _r: &mut MatchResult,
    ) -> bool {
        let Some(scope) = c.scope.as_ref() else {
            return false;
        };
        if let Some(element) = self.document.AsElement(*scope) {
            element == c.element
        } else {
            self.document
                .DocumentElement(&c.element)
                .is_some_and(|e| e == c.element)
        }
    }
    fn CheckVirtualPseudo(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> bool {
        let selector = self.Selector(c);
        use PseudoType::*;
        match selector.Match() {
            MatchType::kPseudoClass => match selector.GetPseudoType() {
                kPseudoIs | kPseudoWhere => selector
                    .SelectorListOrParent()
                    .is_some_and(|list| self.MatchesAnyInList(c, &list, r)),
                kPseudoNot => self.CheckPseudoNot(c, r),
                _ => false,
            },
            MatchType::kPseudoElement => match selector.GetPseudoType() {
                kPseudoBefore | kPseudoAfter | kPseudoMarker | kPseudoBackdrop => {
                    c.pseudo_id == crate::css_selector::GetPseudoId(selector.GetPseudoType())
                }
                _ => false,
            },
            _ => false,
        }
    }
    pub fn MatchesActiveViewTransitionPseudoClass(&self, e: &usize) -> bool {
        self.GetTransitionForScope(e).is_some()
    }
    pub fn MatchesFocusPseudoClass(&self, e: &usize, pseudo: PseudoId) -> bool {
        let pseudo = if pseudo != PseudoId::kPseudoIdNone {
            let Some(p) = self.document.GetPseudoElement(e, pseudo) else {
                return false;
            };
            Some(p)
        } else {
            None
        };
        let e = pseudo.as_ref().unwrap_or(e);
        self.document
            .ProbeForcePseudoState(e, PseudoType::kPseudoFocus)
            || (self.document.document().Query(*e).Has(StyleNodeState::Focus) && self.IsFrameFocused(e))
    }
    pub fn MatchesFocusVisiblePseudoClass(&self, e: &usize) -> bool {
        let b = &self.document;
        if b.ProbeForcePseudoState(e, PseudoType::kPseudoFocusVisible) {
            return true;
        }
        let view = b.document().Query(*e);
        if !view.Has(StyleNodeState::Focus) || !self.IsFrameFocused(e) {
            return false;
        }
        if !b
            .FocusedElement(e)
            .is_some_and(|focused| focused == *e)
            && b.document().Traverse(*e, StyleRelation::ShadowRoot).First().is_some()
            && !b.ShadowRootIsUserAgent(e)
        {
            return false;
        }
        let focus = view.FocusForStyle();
        let accessibility = focus.always_visible;
        let option = focus.visible;
        if !accessibility && option == Some(false) {
            return false;
        }
        let always = accessibility || option == Some(true);
        let mouse = b.FrameFocusedAndActive(e).is_some_and(|v| v) && focus.mouse;
        always || b.MayTriggerVirtualKeyboard(e) || !mouse || focus.keyboard
    }
    fn CheckScrollbarPseudoClass(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> bool {
        use PseudoType::*;
        let p = self.Selector(c).GetPseudoType();
        let b = &self.document;
        if p == kPseudoNot {
            return self.CheckPseudoNot(c, r);
        }
        if p == kPseudoWindowInactive {
            return !b.PageIsActive(&c.element);
        }
        let Some(scrollbar) = self.scrollbar_.as_ref() else {
            return false;
        };
        // Values are the actual ScrollbarPart bit representation; no duplicate part type.
        let part = self.scrollbar_part_.Bits();
        match p {
            kPseudoEnabled => scrollbar.enabled,
            kPseudoDisabled => !scrollbar.enabled,
            kPseudoHover | kPseudoActive => {
                let selected = if p == kPseudoHover {
                    scrollbar.hovered_part
                } else {
                    scrollbar.pressed_part
                };
                let selected = selected.Bits();
                if part == 128 {
                    selected != 0
                } else if part == 256 {
                    matches!(selected, 4 | 16 | 8)
                } else {
                    part == selected
                }
            }
            kPseudoHorizontal => scrollbar.horizontal,
            kPseudoVertical => !scrollbar.horizontal,
            kPseudoDecrement => matches!(part, 1 | 32 | 4),
            kPseudoIncrement => matches!(part, 2 | 64 | 16),
            kPseudoStart => matches!(part, 1 | 2 | 4),
            kPseudoEnd => matches!(part, 32 | 64 | 16),
            kPseudoDoubleButton => false,
            kPseudoSingleButton => {
                scrollbar.native_theme_has_buttons && matches!(part, 1 | 64 | 4 | 16)
            }
            kPseudoNoButton => !scrollbar.native_theme_has_buttons && matches!(part, 4 | 16),
            kPseudoCornerPresent => scrollbar.scroll_corner_visible,
            _ => false,
        }
    }
    fn CheckPseudoElement(
        &self,
        c: &SelectorCheckingContext<'_>,
        r: &mut MatchResult,
    ) -> bool {
        use PseudoType::*;
        let selector = self.Selector(c);
        let p = selector.GetPseudoType();
        let id = crate::css_selector::GetPseudoId(p);
        let b = &self.document;
        if id != PseudoId::kPseudoIdNone && id <= PseudoId::kLastPublicPseudoId {
            r.DescendToNextPseudoElement();
        }
        let element = self.GetCandidateElement(c, r);
        let e = &element;
        if !b.CSSLogicalCombinationPseudoEnabled() && c.in_nested_complex_selector {
            return false;
        }
        match p {
            kPseudoCue => {
                let list = selector.SelectorList().expect("cue selector list");
                let mut sub = c.Rebind(list.First());
                sub.is_sub_selector = true;
                sub.scope = None;
                sub.tree_scope = None;
                while let Some(s) = sub.selector {
                    let mut result = SubResult::new(r);
                    if self.MatchSelector(&sub, &mut result.result) == MatchStatus::kSelectorMatches
                    {
                        return true;
                    }
                    sub.selector = s.NextComplexSelector();
                }
                false
            }
            kPseudoPart => self.part_names_.as_ref().is_some_and(|parts| {
                selector
                    .IdentList()
                    .iter()
                    .all(|name| parts.Contains(name))
            }),
            kPseudoFileSelectorButton => self
                .MatchesUAShadowElement(e, &AtomicString::from_str("-webkit-file-upload-button")),
            kPseudoPicker => {
                *selector.Argument() == AtomicString::from_str("select")
                    && self.MatchesUAShadowElement(e, &AtomicString::from_str("picker(select)"))
            }
            kPseudoSelectListbox => {
                self.MatchesUAShadowElement(e, &AtomicString::from_str("select-listbox"))
            }
            kPseudoPlaceholder => {
                self.MatchesUAShadowElement(e, &AtomicString::from_str("-webkit-input-placeholder"))
            }
            kPseudoDetailsContent => {
                self.MatchesUAShadowElement(e, &AtomicString::from_str("details-content"))
            }
            kPseudoPermissionIcon => {
                self.MatchesUAShadowElement(e, &AtomicString::from_str("permission-icon"))
            }
            kPseudoWebKitCustomElement | kPseudoBlinkInternalElement => {
                self.MatchesUAShadowElement(e, &selector.Value())
            }
            kPseudoSlotted => {
                let list = selector.SelectorList().expect("slotted selector list");
                let mut sub = c.Rebind(list.First());
                sub.is_sub_selector = true;
                sub.scope = None;
                sub.tree_scope = None;
                sub.pseudo_id = PseudoId::kPseudoIdNone;
                sub.pseudo_element = None;
                let mut result = SubResult::new(r);
                self.MatchSelector(&sub, &mut result.result) == MatchStatus::kSelectorMatches
            }
            kPseudoHighlight => {
                r.dynamic_pseudo = PseudoId::kPseudoIdHighlight;
                if self.pseudo_argument_.IsNull() || self.pseudo_argument_ == *selector.Argument() {
                    r.custom_highlight_name = Some(selector.Argument().clone());
                    true
                } else {
                    false
                }
            }
            kPseudoViewTransition
            | kPseudoViewTransitionGroup
            | kPseudoViewTransitionGroupChildren
            | kPseudoViewTransitionImagePair
            | kPseudoViewTransitionOld
            | kPseudoViewTransitionNew => {
                if c.pseudo_id == PseudoId::kPseudoIdNone {
                    // cpp: ViewTransition::Scope() == element. No element has one.
                    if let Some(transition) = self.TransitionForElement(e) {
                        match *transition {}
                    }
                }
                let check = if b.IsPseudoElement(e) {
                    b.ElementPseudoIdForStyling(e)
                } else {
                    c.pseudo_id
                };
                if id != check {
                    return false;
                }
                r.dynamic_pseudo = c.pseudo_id;
                if id == PseudoId::kPseudoIdViewTransition {
                    return true;
                }
                let names = selector.IdentList();
                assert!(!names.is_empty());
                let argument = if b.IsPseudoElement(e) {
                    b.ElementPseudoArgument(e)
                } else {
                    self.pseudo_argument_.clone()
                };
                if names[0] != *g_star_atom && names[0] != argument {
                    return false;
                }
                let classes = if b.IsPseudoElement(e) {
                    b.ElementViewTransitionClasses(e)
                } else {
                    self.pseudo_ident_list_.clone()
                };
                names[1..].iter().all(|name| classes.contains(name))
            }
            kPseudoScrollbarButton
            | kPseudoScrollbarCorner
            | kPseudoScrollbarThumb
            | kPseudoScrollbarTrack
            | kPseudoScrollbarTrackPiece => {
                if id != c.pseudo_id {
                    return false;
                }
                r.dynamic_pseudo = c.pseudo_id;
                true
            }
            kPseudoOverscrollAreaParent => b.ElementPseudoIdForStyling(e) == id,
            kPseudoScrollButton => self.MatchScrollButton(e, c, r),
            _ => {
                if b.CSSLogicalCombinationPseudoEnabled() {
                    return matches!(
                        p,
                        kPseudoBefore | kPseudoAfter | kPseudoMarker | kPseudoBackdrop
                    ) && b.ElementPseudoIdForStyling(e) == id;
                }
                r.dynamic_pseudo = id;
                if let Some(pseudo) = c.pseudo_element.as_ref() {
                    if r.pseudo_ancestor_index == c.pseudo_element_ancestors.len() - 1
                        && *pseudo == element
                    {
                        r.dynamic_pseudo = PseudoId::kPseudoIdNone;
                    }
                    if r.pseudo_ancestor_index == c.pseudo_element_ancestors.len() {
                        return true;
                    }
                    return b.ElementPseudoIdForStyling(e) == id;
                }
                c.previously_matched_pseudo_element == PseudoId::kPseudoIdNone
                    || id == c.pseudo_id
                        && c.previously_matched_pseudo_element == self.originating_pseudo_id_
            }
        }
    }
}

// cpp: selector_checker.cc:1558-2285. Cache owners are external typed objects;
// SelectorChecker retains the candidate traversal and cache propagation logic.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EarlyBreakOnHasArgumentChecking {
    Matched,
    NextArgument,
    NoBreak,
}
impl<'d> SelectorChecker<'d> {
    fn SetAffectedByHasFlagsForElementAtDepth(
        &self,
        a: &CheckPseudoHasArgumentContext,
        e: &usize,
        depth: i32,
    ) {
        if depth > 0 {
            self.document.SetElementFlag(
                e,
                ElementInvalidationFlag::AncestorsOrAncestorSiblingsAffectedByHas,
            );
        } else {
            self.document
                .SetSiblingsAffectedByHasFlags(e, a.GetSiblingsAffectedByHasFlags());
        }
    }
    fn SetAffectedByHasFlagsForHasAnchorElement(&self, a: &CheckPseudoHasArgumentContext, e: &usize) {
        use RelationType::*;
        match a.LeftmostRelation() {
            kRelativeChild | kRelativeDescendant => self.document.SetElementFlag(
                e,
                ElementInvalidationFlag::AncestorsOrAncestorSiblingsAffectedByHas,
            ),
            kRelativeDirectAdjacent | kRelativeIndirectAdjacent => self
                .document
                .SetSiblingsAffectedByHasFlags(e, a.GetSiblingsAffectedByHasFlags()),
            _ => unreachable!("has relation"),
        }
    }
    fn SetAffectedByHasFlagsForHasAnchorSiblings(&self, a: &CheckPseudoHasArgumentContext, e: &usize) {
        let limit = a.AdjacentDistanceLimit();
        if limit == 0 {
            return;
        }
        let mut distance = 1;
        let mut sibling = self.document.NextSibling(e);
        while let Some(element) = sibling {
            if distance > limit {
                break;
            }
            self.document
                .SetSiblingsAffectedByHasFlags(&element, a.GetSiblingsAffectedByHasFlags());
            sibling = self.document.NextSibling(&element);
            distance += 1;
        }
    }
    fn SetAffectedByHasForArgumentMatchedElement(
        &self,
        a: &CheckPseudoHasArgumentContext,
        anchor: &usize,
        matched: usize,
        matched_depth: i32,
    ) {
        let mut element = matched;
        let mut depth = matched_depth;
        loop {
            if depth == 0 {
                element = self
                    .document
                    .PreviousSibling(&element)
                    .expect("has affected iterator previous sibling");
            } else {
                let needs = if depth == matched_depth {
                    a.SiblingCombinatorAtRightmost()
                } else {
                    a.SiblingCombinatorBetweenChildOrDescendantCombinator()
                };
                if let Some(previous) = needs
                    .then(|| self.document.PreviousSibling(&element))
                    .flatten()
                {
                    element = previous;
                } else {
                    depth -= 1;
                    element = self
                        .document
                        .document()
                        .ParentOrShadowHostElement(element)
                        .expect("has affected iterator parent");
                }
            }
            if element == *anchor {
                break;
            }
            self.SetAffectedByHasFlagsForElementAtDepth(a, &element, depth);
        }
    }
    fn SetHasAnchorElementAsCheckedAndGetOldResult(
        &self,
        c: &SelectorCheckingContext<'_>,
        cache: &CheckPseudoHasCacheScopeContext,
    ) -> u8 {
        let b = &self.document;
        let e = &c.element;
        let previous = cache.GetResult(e);
        if previous & 1 != 0 {
            return previous;
        }
        let subject = c.in_rightmost_compound
            && c.scope
                .as_ref()
                .and_then(|n| b.AsElement(*n))
                .is_some_and(|root| root == *e);
        if !subject && cache.AlreadyChecked(e) {
            if previous != 0 {
                cache.SetChecked(e);
            }
            return previous | 1;
        }
        cache.SetChecked(e);
        previous
    }
    fn CacheMatchedElementsAndReturnMatchedResult(
        &self,
        relation: RelationType,
        anchor: &usize,
        matches: &[usize],
        cache: &CheckPseudoHasCacheScopeContext,
    ) -> bool {
        use RelationType::*;
        let b = &self.document;
        let (parent, indirect) = match relation {
            kRelativeDescendant => (true, true),
            kRelativeChild => (true, false),
            kRelativeDirectAdjacent => (false, false),
            kRelativeIndirectAdjacent => (false, true),
            _ => unreachable!("relative has relation"),
        };
        let next = |e: &usize| {
            if parent {
                b.document().ParentOrShadowHostElement(*e)
            } else {
                b.PreviousSibling(e)
            }
        };
        let caching = cache.CacheAllowed();
        let mut matched = false;
        for leftmost in matches {
            let mut current = next(leftmost);
            while let Some(element) = current {
                if element == *anchor {
                    matched = true;
                    if !caching {
                        return true;
                    }
                }
                if caching {
                    let old = cache.SetMatchedAndGetOldResult(&element);
                    if indirect && old != 0 && old & 2 != 0 {
                        break;
                    }
                }
                if !indirect {
                    break;
                }
                current = next(&element);
            }
        }
        matched
    }
    fn CheckEarlyBreakForHasArgument(
        &self,
        c: &SelectorCheckingContext<'_>,
        a: &CheckPseudoHasArgumentContext,
        cache: &CheckPseudoHasCacheScopeContext,
        update: &mut bool,
    ) -> EarlyBreakOnHasArgumentChecking {
        use EarlyBreakOnHasArgumentChecking::*;
        let b = &self.document;
        if !cache.CacheAllowed() {
            return NoBreak;
        }
        let old = self.SetHasAnchorElementAsCheckedAndGetOldResult(c, cache);
        if old & 1 != 0 {
            if *update {
                self.SetAffectedByHasFlagsForHasAnchorSiblings(a, &c.element);
            }
            return if old & 2 != 0 { Matched } else { NextArgument };
        }
        let (filter, new) = cache.EnsureFastRejectFilter(&c.element);
        if new && !b.AffectedByMultipleHas(&c.element) {
            return NoBreak;
        }
        if !filter.BloomFilterAllocated() {
            if *update {
                b.SetElementFlag(&c.element, ElementInvalidationFlag::AffectedByMultipleHas);
            }
            filter.AllocateBloomFilter();
            let mut iterator = CheckPseudoHasArgumentTraversalIterator::new(b, c.element, a);
            while let Some(element) = iterator.CurrentElement() {
                filter.AddElementIdentifierHashes(b, &element);
                if *update {
                    self.SetAffectedByHasFlagsForElementAtDepth(
                        a,
                        &element,
                        iterator.CurrentDepth(),
                    );
                }
                iterator.Next();
            }
        }
        *update = false;
        if filter.FastReject(a) {
            let mut last = Some(c.element.clone());
            let mut depth = 0;
            if a.AdjacentDistanceLimit() > 0 {
                last = last.and_then(|e| b.NextSibling(&e));
            }
            if a.DepthLimit() > 0 {
                last = last.and_then(|e| b.FirstChildElement(&e));
                depth = 1;
            }
            if let Some(last) = last {
                cache.SetAllTraversedElementsAsChecked(&last, depth);
            }
            return NextArgument;
        }
        NoBreak
    }
    fn CheckPseudoHas(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) -> bool {
        let b = &self.document;
        let e = &c.element;
        let selector = self.Selector(c);
        if self.mode_ == Mode::kResolvingStyle {
            if Self::ImpactsSubject(c) {
                b.SetElementFlag(e, ElementInvalidationFlag::AffectedBySubjectHas);
            }
            if Self::ImpactsNonSubject(c) {
                b.SetElementFlag(e, ElementInvalidationFlag::AffectedByNonSubjectHas);
            }
            if selector.ContainsPseudoInsideHasPseudoClass() {
                b.SetElementFlag(e, ElementInvalidationFlag::AffectedByPseudoInHas);
            }
            if selector.ContainsComplexLogicalCombinationsInsideHasPseudoClass() {
                b.SetElementFlag(
                    e,
                    ElementInvalidationFlag::AffectedByLogicalCombinationsInHas,
                );
            }
        }
        if b.InPseudoHasChecking(e) {
            return false;
        }
        let _scope = CheckPseudoHasCacheScope::new(b);
        let shadow = selector.HasArgumentMatchInShadowTree();
        if shadow && !b.document().Traverse(*e, StyleRelation::ShadowRoot).First().is_some() {
            return false;
        }
        let list = selector.SelectorList().expect(":has selector list");
        let mut sub = SelectorCheckingContext::new(e.clone());
        sub.tree_scope = c.tree_scope.clone();
        sub.scope = c.scope.clone();
        sub.is_inside_has_pseudo_class = true;
        sub.pseudo_has_in_rightmost_compound = c.in_rightmost_compound;
        let mut update = self.mode_ == Mode::kResolvingStyle;
        let mut cursor = list.First();
        while let Some(selector) = cursor {
            cursor = selector.NextComplexSelector();
            let a = CheckPseudoHasArgumentContext::new(selector, shadow);
            if a.InvalidShadowTraversal() {
                continue;
            }
            let relation = a.LeftmostRelation();
            let cache = CheckPseudoHasCacheScopeContext::new(&a);
            if a.AdjacentDistanceLimit() > 0 && a.AdjacentDistanceFixed() {
                if let Some(parent) = b.ParentElementOrShadowRoot(e) {
                    b.SetChildrenAffectedByDirectAdjacentRules(&parent);
                }
            }
            if update {
                self.SetAffectedByHasFlagsForHasAnchorElement(&a, e);
            }
            match self.CheckEarlyBreakForHasArgument(c, &a, &cache, &mut update) {
                EarlyBreakOnHasArgumentChecking::Matched => return true,
                EarlyBreakOnHasArgumentChecking::NextArgument => continue,
                EarlyBreakOnHasArgumentChecking::NoBreak => {}
            }
            sub.selector = Some(selector);
            sub.relative_anchor_element = Some(*e);
            let mut matched = false;
            let mut last = None;
            let mut last_depth = -1;
            let mut iterator = CheckPseudoHasArgumentTraversalIterator::new(b, *e, &a);
            while let Some(element) = iterator.CurrentElement() {
                let depth = iterator.CurrentDepth();
                if update {
                    self.SetAffectedByHasFlagsForElementAtDepth(&a, &element, depth);
                }
                if (a.DepthLimit() > 0 && depth == 0)
                    || (a.DepthFixed() && depth != a.DepthLimit())
                {
                    iterator.Next();
                    continue;
                }
                sub.element = element.clone();
                let matches = Rc::new(RefCell::new(Vec::new()));
                let mut result = SubResult::new(r);
                result.result.has_argument_leftmost_compound_matches = Some(matches.clone());
                self.MatchSelector(&sub, &mut result.result);
                last = Some(element);
                last_depth = depth;
                matched = self.CacheMatchedElementsAndReturnMatchedResult(
                    relation,
                    e,
                    &matches.borrow(),
                    &cache,
                );
                if matched {
                    break;
                }
                iterator.Next();
            }
            if cache.CacheAllowed() {
                if let Some(last) = last.as_ref() {
                    cache.SetAllTraversedElementsAsChecked(last, last_depth);
                }
            }
            if !matched {
                continue;
            }
            if update {
                self.SetAffectedByHasForArgumentMatchedElement(
                    &a,
                    e,
                    last.expect("has matched candidate"),
                    last_depth,
                );
            }
            return true;
        }
        false
    }
    fn EnsureActivations(
        &self,
        c: &SelectorCheckingContext<'_>,
        scope: &StyleScope,
    ) -> Rc<StyleScopeActivations> {
        let outer = if let Some(parent) = scope.Parent() {
            self.EnsureActivations(c, parent)
        } else {
            Rc::new(StyleScopeActivations {
                vector: vec![StyleScopeActivation {
                    root: c.scope,
                    proximity: u32::MAX,
                }],
                match_flags: 0,
            })
        };
        let visited = c.match_visited || c.had_match_visited;
        let frame = c.style_scope_frame.as_ref().expect("scope frame");
        self.CalculateActivations(
            c.tree_scope,
            frame.Element(),
            scope,
            &outer,
            if visited { None } else { Some(frame.clone()) },
            visited,
        )
    }
    fn CalculateActivations(
        &self,
        tree: Option<usize>,
        element: usize,
        scope: &StyleScope,
        outer: &StyleScopeActivations,
        frame: Option<Rc<StyleScopeFrame>>,
        visited: bool,
    ) -> Rc<StyleScopeActivations> {
        let b = &self.document;
        if let Some(frame) = frame.as_ref() {
            if let Some(cached) = frame.CachedActivations(scope) {
                return cached;
            }
        }
        let mut vector = Vec::new();
        let mut flags = 0;
        if let Some(first) = outer.vector.first() {
            let ceiling = first
                .root
                .and_then(|root| b.AsElement(root).or_else(|| b.TreeScopeShadowHost(&root)));
            if ceiling != Some(element) {
                if let Some(parent) = b.document().ParentOrShadowHostElement(element) {
                    let parent_frame = frame
                        .as_ref()
                        .and_then(|f| f.GetParentFrameOrNull(parent));
                    let parent_activations = self.CalculateActivations(
                        tree,
                        parent,
                        scope,
                        outer,
                        parent_frame,
                        visited && !b.IsLink(&element),
                    );
                    flags = parent_activations.match_flags;
                    for activation in &parent_activations.vector {
                        if !self.ElementIsScopingLimit(
                            tree,
                            scope,
                            activation,
                            element,
                            visited,
                            &mut flags,
                        ) {
                            vector.push(StyleScopeActivation {
                                root: activation.root,
                                proximity: activation.proximity.wrapping_add(1),
                            });
                        }
                    }
                }
            }
            for outer_activation in &outer.vector {
                let root_matches = if let Some(from) = scope.From() {
                    self.MatchesWithScope(
                        element,
                        from,
                        tree,
                        outer_activation.root,
                        visited,
                        &mut flags,
                    )
                } else {
                    scope.ElementTriggersScope(element)
                };
                if root_matches {
                    let activation = StyleScopeActivation {
                        root: Some(element),
                        proximity: 0,
                    };
                    if !self.ElementIsScopingLimit(
                        tree,
                        scope,
                        &activation,
                        element,
                        visited,
                        &mut flags,
                    ) {
                        vector.push(activation);
                    }
                    break;
                }
            }
        }
        let activations = Rc::new(StyleScopeActivations {
            vector,
            match_flags: flags,
        });
        if let Some(frame) = frame {
            frame.SetCachedActivations(scope, activations.clone());
        }
        activations
    }
    fn MatchesWithScope(
        &self,
        e: usize,
        list: &CSSSelectorList,
        tree: Option<usize>,
        scope: Option<usize>,
        visited: bool,
        flags: &mut MatchFlags,
    ) -> bool {
        let mut c = SelectorCheckingContext::new(e);
        c.tree_scope = tree;
        c.scope = scope;
        c.match_visited = visited;
        c.impact = Impact::kBoth;
        c.selector = list.First();
        while let Some(selector) = c.selector {
            let mut r = MatchResult::default();
            let matched = self.MatchSelector(&c, &mut r) == MatchStatus::kSelectorMatches;
            *flags |= r.flags;
            if matched {
                return true;
            }
            c.selector = selector.NextComplexSelector();
        }
        false
    }
    fn ElementIsScopingLimit(
        &self,
        tree: Option<usize>,
        scope: &StyleScope,
        activation: &StyleScopeActivation,
        e: usize,
        visited: bool,
        flags: &mut MatchFlags,
    ) -> bool {
        scope.To().is_some_and(|to| {
            self.MatchesWithScope(e, to, tree, activation.root, visited, flags)
        })
    }
}

// cpp: selector_checker.cc:2288-3238. Canonical DOM predicates below read state;
// pseudo dispatch, forced-state precedence and invalidation remain Rust.
impl<'d> SelectorChecker<'d> {
    fn ForcedStatePair(&self, e: &usize, p: PseudoType, opposite: PseudoType) -> Option<bool> {
        if self.document.ProbeForcePseudoState(e, p) {
            Some(true)
        } else if self.document.ProbeForcePseudoState(e, opposite) {
            Some(false)
        } else {
            None
        }
    }
    fn MarkPositionalParent(&self, e: &usize, flag: ContainerInvalidationFlag) {
        if self.mode_ == Mode::kResolvingStyle {
            if let Some(parent) = self.document.ParentElementOrDocumentFragment(e) {
                self.document.SetContainerFlag(&parent, flag);
            }
        }
    }
    fn PositionalChildrenReady(&self, parent: Option<&usize>) -> bool {
        self.mode_ == Mode::kQueryingRules
            || parent.is_none_or(|p| self.document.IsFinishedParsingChildren(p))
    }
    fn MarkInteractiveImpact(
        &self,
        c: &SelectorCheckingContext<'_>,
        e: &usize,
        has: ElementInvalidationFlag,
        related: ElementInvalidationFlag,
    ) {
        if self.mode_ == Mode::kResolvingStyle {
            if c.is_inside_has_pseudo_class {
                self.document.SetElementFlag(e, has);
            } else if Self::ImpactsNonSubject(c) {
                self.document.SetElementFlag(e, related);
            }
        }
    }
    fn CheckPseudoClass(&self, c: &SelectorCheckingContext<'_>, r: &mut MatchResult) -> bool {
        use ContainerInvalidationFlag as N;
        use ElementClass as C;
        use ElementInvalidationFlag as E;
        use PseudoType::*;
        let b = &self.document;
        let selector = self.Selector(c);
        let p = selector.GetPseudoType();
        let element = self.GetCandidateElement(c, r);
        let e = &element;
        if c.has_scrollbar_pseudo {
            return self.CheckScrollbarPseudoClass(c, r);
        }
        match p {
            kPseudoNot => self.CheckPseudoNot(c, r),
            kPseudoEmpty => {
                let mut empty = true;
                let mut whitespace = false;
                let mut node = b.FirstChildNode(e);
                while let Some(n) = node {
                    if b.NodeIsElement(&n) {
                        empty = false;
                        break;
                    }
                    if let Some(data) = b.TextNodeData(&n) {
                        if !data.empty() {
                            if data
                                .utf16_units()
                                .unwrap()
                                .iter()
                                .all(|u| matches!(*u, 9 | 10 | 12 | 13 | 32))
                            {
                                whitespace = true;
                            } else {
                                empty = false;
                                break;
                            }
                        }
                    }
                    node = b.NextSiblingNode(&n);
                }
                if empty && whitespace {
                    empty = false;
                }
                if self.mode_ == Mode::kResolvingStyle {
                    b.SetElementFlag(e, E::StyleAffectedByEmpty);
                }
                empty
            }
            kPseudoAnimatedImage => {
                assert!(b.FeatureEnabled(e, SelectorRuntimeFeature::CSSImageAnimation));
                b.ElementIs(e, C::Image) && b.CachedImageIsAnimated(e)
            }
            kPseudoFirstChild => {
                self.MarkPositionalParent(e, N::ChildrenAffectedByFirstChildRules);
                if self.mode_ == Mode::kResolvingStyle {
                    b.SetElementFlag(e, E::AffectedByFirstChildRules);
                }
                self.IsFirstChild(e)
            }
            kPseudoFirstOfType => {
                self.MarkPositionalParent(e, N::ChildrenAffectedByForwardPositionalRules);
                self.IsFirstOfType(e, &b.ElementTagQName(e))
            }
            kPseudoLastChild => {
                let parent = b.ParentElementOrDocumentFragment(e);
                self.MarkPositionalParent(e, N::ChildrenAffectedByLastChildRules);
                if self.mode_ == Mode::kResolvingStyle {
                    b.SetElementFlag(e, E::AffectedByLastChildRules);
                }
                self.PositionalChildrenReady(parent.as_ref()) && self.IsLastChild(e)
            }
            kPseudoLastOfType => {
                let parent = b.ParentElementOrDocumentFragment(e);
                self.MarkPositionalParent(e, N::ChildrenAffectedByBackwardPositionalRules);
                self.PositionalChildrenReady(parent.as_ref())
                    && self.IsLastOfType(e, &b.ElementTagQName(e))
            }
            kPseudoOnlyChild => {
                let id = if b.IsPseudoElement(e) {
                    b.ElementPseudoIdForStyling(e)
                } else {
                    c.pseudo_id
                };
                if layout_style::style::computed_style_constants::IsTransitionPseudoElement(id) {
                    let Some(t) = self.TransitionForElement(e) else {
                        return false;
                    };
                    let argument = if b.IsPseudoElement(e) {
                        b.ElementPseudoArgument(e)
                    } else {
                        c.pseudo_argument
                            .clone()
                            .expect("transition pseudo argument")
                    };
                    // cpp: ViewTransition::MatchForOnlyChild(id, argument).
                    let _ = argument;
                    match *t {}
                }
                self.MarkPositionalParent(e, N::ChildrenAffectedByFirstChildRules);
                self.MarkPositionalParent(e, N::ChildrenAffectedByLastChildRules);
                if self.mode_ == Mode::kResolvingStyle {
                    b.SetElementFlag(e, E::AffectedByFirstChildRules);
                    b.SetElementFlag(e, E::AffectedByLastChildRules);
                }
                self.PositionalChildrenReady(b.ParentElementOrDocumentFragment(e).as_ref())
                    && self.IsFirstChild(e)
                    && self.IsLastChild(e)
            }
            kPseudoOnlyOfType => {
                self.MarkPositionalParent(e, N::ChildrenAffectedByForwardPositionalRules);
                self.MarkPositionalParent(e, N::ChildrenAffectedByBackwardPositionalRules);
                self.PositionalChildrenReady(b.ParentElementOrDocumentFragment(e).as_ref())
                    && self.IsFirstOfType(e, &b.ElementTagQName(e))
                    && self.IsLastOfType(e, &b.ElementTagQName(e))
            }
            kPseudoNthChild | kPseudoNthOfType | kPseudoNthLastChild | kPseudoNthLastOfType => {
                let backward = matches!(p, kPseudoNthLastChild | kPseudoNthLastOfType);
                self.MarkPositionalParent(
                    e,
                    if backward {
                        N::ChildrenAffectedByBackwardPositionalRules
                    } else {
                        N::ChildrenAffectedByForwardPositionalRules
                    },
                );
                if backward
                    && !self
                        .PositionalChildrenReady(b.ParentElementOrDocumentFragment(e).as_ref())
                {
                    return false;
                }
                let list = selector.SelectorList();
                if matches!(p, kPseudoNthChild | kPseudoNthLastChild) {
                    if let Some(list) = list.as_ref() {
                        if !self.MatchesAnyInList(c, list, r) {
                            return false;
                        }
                    }
                }
                selector.MatchNth(self.NthIndex(e, p, list.as_deref(), c))
            }
            kPseudoSelectContainsInput => b.ElementIs(e, C::Select) && b.document().Query(*e).Has(StyleNodeState::ContainsInput),
            kPseudoSelectHasSlottedButton => {
                b.ElementIs(e, C::Select) && b.document().Traverse(*e, StyleRelation::SelectSlottedButton).First().is_some()
            }
            kPseudoTarget => {
                b.ProbeForcePseudoState(e, p)
                    || b.document().Query(element).Has(StyleNodeState::Target)
                    || self.MatchesExternalSVGUseTarget(e)
            }
            kPseudoIs | kPseudoWhere | kPseudoAny => selector
                .SelectorListOrParent()
                .is_some_and(|list| self.MatchesAnyInList(c, &list, r)),
            kPseudoParent => {
                if let Some(list) = selector.SelectorListOrParent() {
                    self.MatchesAnyInList(c, &list, r)
                } else {
                    self.CheckPseudoScope(c, r)
                }
            }
            kPseudoAutofill
            | kPseudoWebKitAutofill
            | kPseudoAutofillPreviewed
            | kPseudoAutofillSelected => self.CheckPseudoAutofill(p, e),
            kPseudoAnyLink | kPseudoWebkitAnyLink => b.IsLink(e),
            kPseudoLink => b.IsLink(e) && !c.match_visited,
            kPseudoVisited => b.IsLink(e) && c.match_visited,
            kPseudoDrag => {
                if self.mode_ == Mode::kResolvingStyle && Self::ImpactsNonSubject(c) {
                    b.SetElementFlag(e, E::ChildrenOrSiblingsAffectedByDrag);
                }
                if Self::ImpactsSubject(c) {
                    r.SetFlag(MatchFlag::kAffectedByDrag);
                }
                b.document().Query(*e).Has(StyleNodeState::Dragged)
            }
            kPseudoFocus => {
                self.MarkInteractiveImpact(
                    c,
                    e,
                    E::AncestorsOrSiblingsAffectedByFocusInHas,
                    E::ChildrenOrSiblingsAffectedByFocus,
                );
                self.MatchesFocusPseudoClass(e, c.previously_matched_pseudo_element)
            }
            kPseudoFocusVisible => {
                self.MarkInteractiveImpact(
                    c,
                    e,
                    E::AncestorsOrSiblingsAffectedByFocusVisibleInHas,
                    E::ChildrenOrSiblingsAffectedByFocusVisible,
                );
                self.MatchesFocusVisiblePseudoClass(e)
            }
            kPseudoFocusWithin => {
                self.MarkInteractiveImpact(
                    c,
                    e,
                    E::AncestorsOrSiblingsAffectedByFocusInHas,
                    E::ChildrenOrSiblingsAffectedByFocusWithin,
                );
                if Self::ImpactsSubject(c) {
                    r.SetFlag(MatchFlag::kAffectedByFocusWithin);
                }
                b.ProbeForcePseudoState(e, p) || b.document().Query(*e).Has(StyleNodeState::FocusWithin)
            }
            kPseudoActiveOption => {
                if !b.ElementIs(e, C::Option) {
                    return false;
                }
                if b.FeatureEnabled(e, SelectorRuntimeFeature::CustomizableCombobox) {
                    if let Some(owner) = b.document().Traverse(*e, StyleRelation::OptionOwnerDataList).First() {
                        return b
                            .document()
                            .Traverse(owner, StyleRelation::ActiveOption).First()
                            .is_some_and(|option| option == element);
                    }
                }
                if b.FeatureEnabled(e, SelectorRuntimeFeature::FilterableSelect) {
                    if let Some(owner) = b.document().Traverse(*e, StyleRelation::OptionOwnerSelect).First() {
                        return b
                            .document()
                            .Traverse(owner, StyleRelation::ActiveOption).First()
                            .is_some_and(|option| option == element);
                    }
                }
                false
            }
            kPseudoFiltered => {
                assert!(
                    b.FeatureEnabled(e, SelectorRuntimeFeature::CustomizableCombobox)
                        || b.FeatureEnabled(e, SelectorRuntimeFeature::FilterableSelect)
                );
                b.ElementIs(e, C::Option) && b.document().Query(*e).Has(StyleNodeState::Filtered)
            }
            kPseudoInterestSource => b.HasInterest(e),
            kPseudoInterestTarget => b.InterestInvoker(e).is_some(),
            kPseudoHasSlotted => b.ElementIs(e, C::Slot) && b.HasFlattenedAssignedNodes(e),
            kPseudoHover | kPseudoActive => {
                self.MarkInteractiveImpact(
                    c,
                    e,
                    if p == kPseudoHover {
                        E::AncestorsOrSiblingsAffectedByHoverInHas
                    } else {
                        E::AncestorsOrSiblingsAffectedByActiveInHas
                    },
                    if p == kPseudoHover {
                        E::ChildrenOrSiblingsAffectedByHover
                    } else {
                        E::ChildrenOrSiblingsAffectedByActive
                    },
                );
                if Self::ImpactsSubject(c) {
                    r.SetFlag(if p == kPseudoHover {
                        MatchFlag::kAffectedByHover
                    } else {
                        MatchFlag::kAffectedByActive
                    });
                }
                if !self.ShouldMatchHoverOrActive(c) {
                    return false;
                }
                b.ProbeForcePseudoState(e, p)
                    || if p == kPseudoHover {
                        b.document().Query(*e).Has(StyleNodeState::Hover)
                    } else {
                        b.document().Query(*e).Has(StyleNodeState::Active)
                    }
            }
            kPseudoEnabled => self
                .ForcedStatePair(e, p, kPseudoDisabled)
                .unwrap_or_else(|| b.document().Query(*e).Has(StyleNodeState::Enabled)),
            kPseudoDisabled => self
                .ForcedStatePair(e, p, kPseudoEnabled)
                .unwrap_or_else(|| b.document().Query(*e).Has(StyleNodeState::Disabled)),
            kPseudoReadOnly => self
                .ForcedStatePair(e, p, kPseudoReadWrite)
                .unwrap_or_else(|| b.MatchesReadOnly(e)),
            kPseudoReadWrite => self
                .ForcedStatePair(e, p, kPseudoReadOnly)
                .unwrap_or_else(|| b.MatchesReadWrite(e)),
            kPseudoOptional => self
                .ForcedStatePair(e, p, kPseudoRequired)
                .unwrap_or_else(|| b.document().Query(*e).Has(StyleNodeState::Optional)),
            kPseudoRequired => self
                .ForcedStatePair(e, p, kPseudoOptional)
                .unwrap_or_else(|| b.document().Query(*e).Has(StyleNodeState::Required)),
            kPseudoUserInvalid => {
                self.ForcedStatePair(e, p, kPseudoUserValid)
                    .unwrap_or_else(|| {
                        b.ElementIs(e, C::FormControlWithState) && b.document().Query(*e).Has(StyleNodeState::UserInvalid)
                    })
            }
            kPseudoUserValid => self
                .ForcedStatePair(e, p, kPseudoUserInvalid)
                .unwrap_or_else(|| {
                    b.ElementIs(e, C::FormControlWithState) && b.document().Query(*e).Has(StyleNodeState::UserValid)
                }),
            kPseudoValid => self
                .ForcedStatePair(e, p, kPseudoInvalid)
                .unwrap_or_else(|| {
                    let view = b.document().Query(*e);
                    view.Has(StyleNodeState::SupportsValidity) && view.Has(StyleNodeState::Valid)
                }),
            kPseudoInvalid => self
                .ForcedStatePair(e, p, kPseudoValid)
                .unwrap_or_else(|| {
                    let view = b.document().Query(*e);
                    view.Has(StyleNodeState::SupportsValidity) && !view.Has(StyleNodeState::Valid)
                }),
            kPseudoInRange => self
                .ForcedStatePair(e, p, kPseudoOutOfRange)
                .unwrap_or_else(|| b.IsInRange(e)),
            kPseudoOutOfRange => self
                .ForcedStatePair(e, p, kPseudoInRange)
                .unwrap_or_else(|| b.IsOutOfRange(e)),

            kPseudoChecked => {
                if b.ProbeForcePseudoState(e, p) {
                    return true;
                }
                if b.ElementIs(e, C::Input) {
                    let view = b.document().Query(*e);
                    view.Has(StyleNodeState::Checked) && !view.Has(StyleNodeState::Indeterminate)
                } else if b.ElementIs(e, C::Option) {
                    b.document().Query(*e).Has(StyleNodeState::Selected)
                } else {
                    b.ElementIs(e, C::MenuItem) && b.document().Query(*e).Has(StyleNodeState::Checked)
                }
            }
            kPseudoTargetCurrent => {
                if b.ProbeForcePseudoState(e, p) {
                    return true;
                }
                // CSSNestedPseudoElements (stable) resolves a PseudoElement's
                // style with the PseudoElement as the matched element
                // (PseudoElement::CustomStyleForLayoutObject,
                // pseudo_element.cc:380-397), so a pseudo-class to the right
                // of ::scroll-marker tests the ScrollMarkerPseudoElement.
                // Rechrom requests ::scroll-marker on its originating element;
                // that pseudo-class names the element's ::scroll-marker.
                let marker = self.ScrollMarkerForPseudoRequest(c, e);
                let e = &marker;
                let element = marker;
                if b.ElementIs(e, C::ScrollMarker) {
                    b.ScrollMarkerIsSelected(e)
                } else {
                    b.ElementIs(e, C::Anchor)
                        && b.HasScrollMarkerGroupData(e)
                        && b.ScrollMarkerSelected(e)
                            .is_some_and(|selected| selected == element)
                }
            }
            kPseudoTargetBefore | kPseudoTargetAfter => {
                // As for :target-current above.
                let subject = self.ScrollMarkerForPseudoRequest(c, e);
                let e = &subject;
                let element = subject;
                let mut marker = None;
                let mut selected = None;
                if b.ElementIs(e, C::ScrollMarker) && b.HasScrollMarkerGroupData(e) {
                    marker = Some(element.clone());
                    selected = b.ScrollMarkerSelected(e);
                }
                if b.ElementIs(e, C::Anchor) && b.HasScrollMarkerGroupData(e) {
                    marker = Some(element.clone());
                    selected = b.ScrollMarkerSelected(e);
                }
                if let (Some(marker), Some(selected)) = (marker, selected) {
                    let order = b.CompareLayoutPreorder(&marker, &selected);
                    order == if p == kPseudoTargetBefore { -1 } else { 1 }
                } else {
                    false
                }
            }
            kPseudoIndeterminate => b.ProbeForcePseudoState(e, p) || b.document().Query(*e).Has(StyleNodeState::Indeterminate),
            kPseudoRoot => b
                .DocumentElement(e)
                .is_some_and(|root| root == element),
            kPseudoLinkTo => self.CheckPseudoLinkTo(c, r),
            kPseudoNavigationSource => b
                .NavigationSourceElement(e)
                .is_some_and(|source| source == element),
            kPseudoLang => {
                let language = if b.ElementIs(e, C::VTT) {
                    b.document().Query(*e).node.VTTLanguage()
                } else {
                    b.ComputeInheritedLanguage(e)
                };
                if !language.empty() && !IsValidBCP47Value(&language, false) {
                    return false;
                }
                let arguments = selector.ArgumentList().expect("lang arguments");
                if !b.FeatureEnabled(e, SelectorRuntimeFeature::CSSLangExtendedRanges) {
                    return !language.empty()
                        && AttributeValueMatches(
                            &language,
                            MatchType::kAttributeHyphen,
                            &arguments[0],
                            true,
                        );
                }
                MatchesLangPseudoClass(&language, &arguments)
            }
            kPseudoDir => {
                let argument = selector.Argument();
                let rtl = if ascii_equal(&argument, &AtomicString::from_str("ltr")) {
                    false
                } else if ascii_equal(&argument, &AtomicString::from_str("rtl")) {
                    true
                } else {
                    return false;
                };
                if self.mode_ == Mode::kQueryingRules && b.SlotAssignmentDirty(e) {
                    b.RecalcSlotAssignments(e);
                }
                b.CachedDirectionIsRtl(e) == rtl
            }
            kPseudoPopoverOpen => {
                b.ElementIs(e, C::HTMLElement) && {
                    let view = b.document().Query(*e);
                    view.Has(StyleNodeState::Popover) && view.Has(StyleNodeState::PopoverOpen)
                }
            }
            kPseudoOpen => {
                if b.ProbeForcePseudoState(e, p) {
                    return true;
                }
                if b.ElementIs(e, C::Dialog) || b.ElementIs(e, C::Details) {
                    b.HasOpenAttribute(e)
                } else if b.ElementIs(e, C::Select) {
                    b.document().Query(*e).Has(StyleNodeState::SelectPopupVisible)
                } else if b.ElementIs(e, C::Input) {
                    b.IsPickerVisible(e)
                } else {
                    b.ElementIs(e, C::MenuItem) && b.IsSubmenuOpen(e)
                }
            }
            kPseudoMenulistPopoverWithMenubarAnchor | kPseudoMenulistPopoverWithMenulistAnchor => {
                if !b.ElementIs(e, C::MenuList) {
                    return false;
                }
                let Some(invoker) = b.PopoverInvoker(e) else {
                    return false;
                };
                if !b.ElementIs(&invoker, C::MenuItem) {
                    return false;
                }
                b.OwningMenuElement(&invoker).is_some_and(|owner| {
                    b.ElementIs(
                        &owner,
                        if p == kPseudoMenulistPopoverWithMenubarAnchor {
                            C::MenuBar
                        } else {
                            C::MenuList
                        },
                    )
                })
            }
            kPseudoFullscreen | kPseudoFullScreen => b.document().Query(*e).Has(StyleNodeState::Fullscreen),
            kPseudoPermissionGranted => {
                assert!(
                    b.FeatureEnabled(e, SelectorRuntimeFeature::GeolocationElement)
                        || b.FeatureEnabled(e, SelectorRuntimeFeature::UserMediaElement)
                        || b.FeatureEnabled(e, SelectorRuntimeFeature::InstallElement)
                );
                b.ElementIs(e, C::Capability) && b.Granted(e)
            }
            kPseudoPlaying => b.ElementIs(e, C::Media) && !b.document().Query(*e).Has(StyleNodeState::Paused),
            kPseudoPaused => b.ElementIs(e, C::Media) && b.document().Query(*e).Has(StyleNodeState::Paused),
            kPseudoVolumeLocked => false,
            kPseudoXrOverlay => b.IsXrOverlay(e) && b.IsFullscreenElement(e),
            kPseudoFutureCue => b.ElementIs(e, C::VTT) && !b.document().Query(*e).Has(StyleNodeState::PastCue),
            kPseudoPastCue => b.ElementIs(e, C::VTT) && b.document().Query(*e).Has(StyleNodeState::PastCue),
            kPseudoScope => self.CheckPseudoScope(c, r),
            kPseudoHostContext | kPseudoHost => false,
            kPseudoSpatialNavigationFocus => {
                b.ElementIs(e, C::Option) && b.SpatialNavigationFocused(e) && self.IsFrameFocused(e)
            }
            kPseudoHasDatalist => b.ElementIs(e, C::Input) && b.document().Query(*e).Has(StyleNodeState::HasDataList),
            kPseudoHasOpenMenuitem => {
                b.ElementIs(e, C::MenuOwner)
                    && b.MenuOwnerItems(e).AsSlice().iter().any(|item| b.IsSubmenuOpen(item))
            }
            kPseudoIsHtml => b.IsInHTMLDocument(e),
            kPseudoListBox => b.ElementIs(e, C::Select) && !b.document().Query(*e).Has(StyleNodeState::MenuList),
            kPseudoMultiSelectFocus => {
                b.ElementIs(e, C::Option) && b.document().Query(*e).Has(StyleNodeState::MultiSelectFocused) && self.IsFrameFocused(e)
            }
            kPseudoHostHasNonAutoAppearance => {
                if b.ContainingShadowRootIsUserAgent(e) != Some(true) {
                    return false;
                }
                let host = b.document().OwnerShadowHost(*e).expect("containing shadow root host");
                b.GetComputedStyle(&host)
                    .is_some_and(|style| b.HasEffectiveAppearance(unsafe { &*style.Get() }))
            }
            kPseudoWindowInactive => {
                c.previously_matched_pseudo_element == PseudoId::kPseudoIdSelection
                    && !b.PageIsActive(e)
            }
            kPseudoState => b.document().Query(*e).Has(StyleNodeState::HasInternals) && b.InternalsHasState(e, &selector.Argument()),
            kPseudoHorizontal | kPseudoVertical | kPseudoDecrement | kPseudoIncrement
            | kPseudoStart | kPseudoEnd | kPseudoDoubleButton | kPseudoSingleButton
            | kPseudoNoButton | kPseudoCornerPresent => false,
            kPseudoModal => {
                b.IsFullscreenElement(e) || (b.ElementIs(e, C::Dialog) && b.document().Query(*e).Has(StyleNodeState::Modal))
            }
            kPseudoHas => self.CheckPseudoHas(c, r),
            kPseudoRelativeAnchor => c
                .relative_anchor_element
                .as_ref()
                .and_then(|anchor| b.AsElement(*anchor))
                .is_some_and(|anchor| anchor == element),
            kPseudoActiveViewTransition => self
                .GetTransitionForScope(e)
                .is_some_and(|transition| match *transition {}),
            kPseudoActiveViewTransitionType => {
                self.GetTransitionForScope(e)
                    .is_some_and(|transition| match *transition {})
            }
            kPseudoUnparsed => false,
            kPseudoCurrent => {
                c.previously_matched_pseudo_element == PseudoId::kPseudoIdSearchText
                    && c.search_text_request_is_current
            }
            kPseudoPlaceholderShown => {
                b.ProbeForcePseudoState(e, p)
                    || (b.ElementIs(e, C::TextControl) && b.document().Query(*e).Has(StyleNodeState::PlaceholderVisible))
            }
            kPseudoToolFormActive => b.ElementIs(e, C::Form) && b.MatchesToolFormActive(e),
            kPseudoUnbounded => b.ElementIs(e, C::HTMLElement) && b.IsUnboundedElementActive(e),
            kPseudoToolSubmitActive => {
                b.ElementIs(e, C::FormControl) && b.MatchesToolSubmitActive(e)
            }
            kPseudoFullPageMedia => b.IsMediaDocument(e),
            kPseudoDefault => b.document().Query(*e).Has(StyleNodeState::DefaultControl),
            kPseudoTextField => b.ElementIs(e, C::Input) && b.IsTextField(e),
            kPseudoDialogInTopLayer => b.document().Query(*e).Has(StyleNodeState::DialogInTopLayer),
            kPseudoPopoverInTopLayer => b.document().Query(*e).Has(StyleNodeState::PopoverInTopLayer),
            kPseudoOverscrollOpen => b.MatchesOverscrollOpen(e),
            kPseudoFullScreenAncestor => b.document().Query(*e).Has(StyleNodeState::ContainsFullscreen),
            kPseudoPictureInPicture => b.IsPictureInPicture(e),
            kPseudoSeeking => b.ElementIs(e, C::Media) && b.document().Query(*e).Has(StyleNodeState::Seeking),
            kPseudoBuffering => b.ElementIs(e, C::Media) && b.document().Query(*e).Has(StyleNodeState::Buffering),
            kPseudoStalled => b.ElementIs(e, C::Media) && b.document().Query(*e).Has(StyleNodeState::Stalled),
            kPseudoMuted => b.ElementIs(e, C::Media) && b.document().Query(*e).Has(StyleNodeState::Muted),
            kPseudoVideoPersistent => b.ElementIs(e, C::Video) && b.VideoPersistent(e),
            kPseudoVideoPersistentAncestor => b.ContainsPersistentVideo(e),
            kPseudoDefined => b.IsDefined(e),
            _ => unreachable!("invalid pseudo-class selector"),
        }
    }
}
