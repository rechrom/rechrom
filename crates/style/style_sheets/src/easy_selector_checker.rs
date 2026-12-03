// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: selector_checker-inl.h:15-343 (EasySelectorChecker::IsEasy).
// RuleData classifies its selector when the RuleSet is built
// (rule_set.cc:169-179, RuleData::ComputeEntirelyCoveredByBucketing), so the static
// classification lives with the RuleSet; EasySelectorChecker::Match stays with
// selector matching (style_match).
#![allow(non_snake_case)]
use crate::css_selector::{CSSSelectorComplex, MatchType, PseudoType, RelationType};
use foundation::AtomicString;

pub fn IsEasy(selector: CSSSelectorComplex<'_>) -> bool {
    use MatchType::*;
    use PseudoType::*;
    use RelationType::*;
    let mut descendant = false;
    let mut pseudo = false;
    for current in selector.SimpleSelectors() {
        if !current.IsLastInComplexSelector()
            && !matches!(current.Relation(), kSubSelector | kDescendant | kChild)
        {
            return false;
        }
        if current.Relation() == kDescendant {
            descendant = true;
        } else if current.Relation() == kChild && descendant {
            return false;
        }
        if current.IsCoveredByBucketing() {
            continue;
        }
        match current.Match() {
            kTag | kUniversalTag | kId | kClass => (),
            kAttributeExact | kAttributeSet => {
                if *current.Attribute().Prefix() == AtomicString::from_str("*") {
                    return false;
                }
            }
            kPseudoClass => {
                if current.GetPseudoType() != kPseudoNot {
                    return false;
                }
                let Some(list) = current.SelectorList() else {
                    return false;
                };
                let mut complexes = list.ComplexSelectors();
                let Some(only) = complexes.next() else {
                    return false;
                };
                if complexes.next().is_some()
                    || !only.First().IsLastInComplexSelector()
                    || only.First().Match() != kTag
                {
                    return false;
                }
            }
            kPseudoElement => {
                if !matches!(
                    current.GetPseudoType(),
                    kPseudoBefore | kPseudoAfter | kPseudoMarker | kPseudoScrollbar | kPseudoSelection
                ) || pseudo
                {
                    return false;
                }
                pseudo = true;
            }
            _ => return false,
        }
    }
    true
}
