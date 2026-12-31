// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink ElementRuleCollector::CollectMatchingRulesForListInternal
//! (element_rule_collector.cc:619-668). Scope, candidate order and transfer
//! stay with the collector. The same service checks rule-set invalidation.
use crate::css_selector::CSSSelectorComplex;
use crate::selector_checker::{
    EasySelectorChecker, MatchResult, SelectorChecker, SelectorCheckingContext,
};
use dom::Document;
use layout_style::style::computed_style_constants::PseudoId;
use style_sheets::rule_set::RuleData;

/// The parent supplies an eligible selector and its live checking context.
/// A rejected selector can still contribute dynamic dependency flags.
// Kept: ElementRuleCollector selector matching embedder service, default impl in matching.
pub trait IStyleRuleMatchingEngine {
    fn Match(&self, context: RuleMatchingContext<'_, '_>) -> bool;

    fn DidDetach(&self, _document: dom::Node) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleMatchPurpose {
    ResolveStyle,
    CollectPseudoRules,
    Serialization,
    Invalidation,
}

/// Borrowed for one candidate. No RuleSet, writable document or selector
/// cache is transferred to the matching service.
pub struct RuleMatchingContext<'a, 'd> {
    checker: &'a SelectorChecker<'d>,
    checking: &'a SelectorCheckingContext<'a>,
    data: &'a RuleData,
    result: &'a mut MatchResult,
    purpose: RuleMatchPurpose,
    easy: bool,
}

impl<'a, 'd> RuleMatchingContext<'a, 'd> {
    /// Bind one candidate to the request's checking context. Scoped rules
    /// always need the full checker to determine proximity.
    // cpp: element_rule_collector.cc:619-668.
    pub fn new<'r: 'a>(
        checker: &'a SelectorChecker<'d>,
        checking: &'a mut SelectorCheckingContext<'r>,
        data: &'r RuleData,
        result: &'a mut MatchResult,
        purpose: RuleMatchPurpose,
        can_use_easy_matching: bool,
        suppress_visited: bool,
    ) -> Self {
        checking.selector = Some(data.Selector());
        checking.match_visited = !suppress_visited && data.LinkMatchType() == 2;
        Self {
            checker,
            checking,
            data,
            result,
            purpose,
            easy: can_use_easy_matching && checking.style_scope.is_none(),
        }
    }

    pub fn GetDocument(&self) -> &Document {
        self.checker.SelectorDocument().document()
    }

    pub fn GetElement(&self) -> dom::Element {
        self.GetDocument()
            .ElementHandle(self.checking.element)
            .expect("selector subject")
    }

    pub fn Selector(&self) -> CSSSelectorComplex<'a> {
        self.checking.selector.expect("bound rule selector")
    }

    pub fn PseudoId(&self) -> PseudoId {
        self.checking.pseudo_id
    }

    pub fn Purpose(&self) -> RuleMatchPurpose {
        self.purpose
    }

    pub fn IsUserAgent(&self) -> bool {
        self.checker.IsUARule()
    }

    /// Run the full SelectorChecker, including dynamic pseudo information,
    /// scope proximity and flags for a failed match. The context is consumed.
    // cpp: selector_checker.cc:515-531.
    pub fn CheckSelector(self) -> bool {
        let backend = self.checker.SelectorDocument();
        // Chromium 6c1d401f disables CSSLogicalCombinationPseudo. Preserve
        // dynamic ::before/::after markers on the originating element.
        let matched =
            backend.WithLogicalPseudoMode(false, || self.checker.Match(self.checking, self.result));
        backend.RememberSubjectFlags(self.checking.element, self.result.flags);
        matched
    }
}

#[derive(Default)]
pub struct StyleRuleMatchingEngine;

impl IStyleRuleMatchingEngine for StyleRuleMatchingEngine {
    #[inline]
    fn Match(&self, context: RuleMatchingContext<'_, '_>) -> bool {
        if context.easy {
            if context.data.IsEntirelyCoveredByBucketing() {
                return true;
            }
            if context.data.SelectorIsEasy() {
                return EasySelectorChecker::Match(
                    context.checker.SelectorDocument(),
                    context.Selector(),
                    context.checking.element,
                    context.checking.pseudo_element.as_ref(),
                    context.PseudoId(),
                    &mut context.result.dynamic_pseudo,
                );
            }
        }
        context.CheckSelector()
    }
}
