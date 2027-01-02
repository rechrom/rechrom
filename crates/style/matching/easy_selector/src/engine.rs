// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use selector_core::selector_checker::{MatchResult, SelectorChecker, SelectorCheckingContext};
use style_model::css_selector::CSSSelectorComplex;

pub trait IEasySelectorEngine {
    fn Match(&self, context: EasySelectorContext<'_, '_>) -> bool;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

/// One eligible rule. Keep the checker, document and result with the collector.
pub struct EasySelectorContext<'a, 'd> {
    checker: &'a SelectorChecker<'d>,
    checking: &'a SelectorCheckingContext<'a>,
    result: &'a mut MatchResult,
}
impl<'a, 'd> EasySelectorContext<'a, 'd> {
    pub fn new(
        checker: &'a SelectorChecker<'d>,
        checking: &'a SelectorCheckingContext<'a>,
        result: &'a mut MatchResult,
    ) -> Self {
        Self {
            checker,
            checking,
            result,
        }
    }
    pub fn Selector(&self) -> CSSSelectorComplex<'a> {
        self.checking.selector.expect("bound rule selector")
    }
    pub fn GetDocument(&self) -> &style_contracts::style_document::StyleDocument {
        self.checker.SelectorDocument().document()
    }
    pub fn GetElement(&self) -> style_contracts::Element {
        self.GetDocument()
            .ElementHandle(self.checking.element)
            .expect("selector subject")
    }
}

#[derive(Default)]
pub struct EasySelectorEngine;
impl IEasySelectorEngine for EasySelectorEngine {
    #[inline]
    fn Match(&self, context: EasySelectorContext<'_, '_>) -> bool {
        // cpp: selector_checker-inl.h:15-343. Only the nonrecursive subset
        // admitted by the collector reaches this engine.
        crate::easy_selector_checker::EasySelectorChecker::Match(
            context.checker.SelectorDocument(),
            context.Selector(),
            context.checking.element,
            context.checking.pseudo_element.as_ref(),
            context.checking.pseudo_id,
            &mut context.result.dynamic_pseudo,
        )
    }
}
