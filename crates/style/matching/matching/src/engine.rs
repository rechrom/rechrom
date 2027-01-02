// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink ElementRuleCollector::CollectMatchingRulesForListInternal
//! (element_rule_collector.cc:619-668). Scope, candidate order and transfer
//! stay with the collector. The same service checks rule-set invalidation.
use crate::css_selector::CSSSelectorComplex;
use crate::selector_checker::{MatchResult, SelectorChecker, SelectorCheckingContext};
use crate::{
    EasySelectorContext, EasySelectorEngine, IEasySelectorEngine, ISelectorCheckingEngine,
    SelectorCheckContext, SelectorCheckingEngine,
};
use style_contracts::style_document::StyleDocument;
use layout_style::style::computed_style_constants::PseudoId;
use style_sheets::rule_set::RuleData;

/// The parent supplies an eligible selector and its live checking context.
/// A rejected selector can still contribute dynamic dependency flags.
// Kept: ElementRuleCollector selector matching embedder service, default impl in matching.
pub trait IStyleRuleMatchingEngine {
    fn Match(&self, context: RuleMatchingContext<'_, '_>) -> bool;

    fn DidDetach(&self, _document: style_contracts::Node) {}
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

    pub fn GetDocument(&self) -> &StyleDocument {
        self.checker.SelectorDocument().document()
    }

    pub fn GetElement(&self) -> style_contracts::Element {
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

    /// Allow a replacement matcher to delegate to its chosen full checker.
    pub fn CheckSelector(self, engine: &dyn ISelectorCheckingEngine) -> bool {
        engine.Match(SelectorCheckContext::new(
            self.checker,
            self.checking,
            self.result,
        ))
    }
}

pub struct StyleRuleMatchingEngine {
    easy: Box<dyn IEasySelectorEngine>,
    checking: Box<dyn ISelectorCheckingEngine>,
}
impl StyleRuleMatchingEngine {
    pub fn new(
        easy: Box<dyn IEasySelectorEngine>,
        checking: Box<dyn ISelectorCheckingEngine>,
    ) -> Self {
        Self { easy, checking }
    }
}
impl Default for StyleRuleMatchingEngine {
    fn default() -> Self {
        Self::new(
            Box::new(EasySelectorEngine),
            Box::new(SelectorCheckingEngine),
        )
    }
}

impl IStyleRuleMatchingEngine for StyleRuleMatchingEngine {
    #[inline]
    fn Match(&self, context: RuleMatchingContext<'_, '_>) -> bool {
        if context.easy {
            if context.data.IsEntirelyCoveredByBucketing() {
                return true;
            }
            if context.data.SelectorIsEasy() {
                return self.easy.Match(EasySelectorContext::new(
                    context.checker,
                    context.checking,
                    context.result,
                ));
            }
        }
        context.CheckSelector(self.checking.as_ref())
    }

    fn DidDetach(&self, document: style_contracts::Node) {
        self.checking.DidDetach(document);
        self.easy.DidDetach(document);
    }
}
