// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
use selector_core::selector_checker::{MatchResult, SelectorChecker, SelectorCheckingContext};
use style_model::css_selector::CSSSelectorComplex;

pub trait ISelectorCheckingEngine {
    fn Match(&self, context: SelectorCheckContext<'_, '_>) -> bool;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

/// One eligible rule. Keep the checker, document and result with the collector.
pub struct SelectorCheckContext<'a, 'd> {
    checker: &'a SelectorChecker<'d>,
    checking: &'a SelectorCheckingContext<'a>,
    result: &'a mut MatchResult,
}
impl<'a, 'd> SelectorCheckContext<'a, 'd> {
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
pub struct SelectorCheckingEngine;
impl ISelectorCheckingEngine for SelectorCheckingEngine {
    #[inline]
    fn Match(&self, context: SelectorCheckContext<'_, '_>) -> bool {
        // cpp: selector_checker.cc:515-531. Preserve dynamic pseudo markers on
        // the originating element and remember dependencies even on rejection.
        let backend = context.checker.SelectorDocument();
        let matched = backend.WithLogicalPseudoMode(false, || {
            context.checker.Match(context.checking, context.result)
        });
        backend.RememberSubjectFlags(context.checking.element, context.result.flags);
        matched
    }
}
