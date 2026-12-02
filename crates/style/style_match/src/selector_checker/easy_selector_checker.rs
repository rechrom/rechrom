// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: selector_checker-inl.h:15-343. This checker only accepts the source's
// nonrecursive selector subset; every other selector stays with SelectorChecker.
#![allow(non_snake_case)]
use crate::css_selector::{
    AttributeMatchType, CSSSelector, CSSSelectorComplex, GetPseudoId, MatchType, PseudoType,
    QualifiedName, RelationType,
};
use crate::selector_checker::CSSAttributeValueCaseSensitiveNonHTMLEnabled;
use crate::selector_document::{AttributeMatches, SelectorDocument};
use foundation::AtomicString;
use layout_style::style::computed_style_constants::PseudoId;

pub struct EasySelectorChecker;
impl EasySelectorChecker {
    // IsEasy (selector_checker-inl.h:15-102) classifies RuleData when the RuleSet is
    // built; its body lives with the RuleSet in style_sheets.
    pub fn IsEasy(selector: CSSSelectorComplex<'_>) -> bool {
        style_sheets::easy_selector_checker::IsEasy(selector)
    }
    pub fn Match(
        backend: &SelectorDocument<'_>,
        selector: CSSSelectorComplex<'_>,
        mut element: usize,
        pseudo_element: Option<&usize>,
        pseudo_id: PseudoId,
        dynamic: &mut PseudoId,
    ) -> bool {
        debug_assert!(Self::IsEasy(selector));
        let mut current = Some(selector);
        let mut rewind = None;
        while let Some(selector) = current {
            let simple = selector.First();
            if simple.IsCoveredByBucketing()
                || Self::MatchOne(
                    backend,
                    simple,
                    &element,
                    pseudo_element,
                    pseudo_id,
                    dynamic,
                )
            {
                if simple.Relation() == RelationType::kDescendant {
                    rewind = selector.NextSimpleSelector();
                    let Some(parent) = backend.ParentElement(&element) else {
                        return false;
                    };
                    element = parent;
                } else if simple.Relation() == RelationType::kChild {
                    debug_assert!(rewind.is_none());
                    let Some(parent) = backend.ParentElement(&element) else {
                        return false;
                    };
                    element = parent;
                }
                current = selector.NextSimpleSelector();
            } else if rewind.is_some() {
                current = rewind;
                let Some(parent) = backend.ParentElement(&element) else {
                    return false;
                };
                element = parent;
            } else {
                return false;
            }
        }
        true
    }
    fn MatchesTagName(
        b: &SelectorDocument<'_>,
        name: &QualifiedName,
        element: &usize,
    ) -> bool {
        let actual = b.ElementTagQName(element);
        if actual.NamespaceURI() != name.NamespaceURI()
            && *name.NamespaceURI() != AtomicString::from_str("*")
        {
            return false;
        }
        actual.LocalName() == name.LocalName()
            || (!b.IsHTMLElement(element)
                && b.IsInHTMLDocument(element)
                && actual.LocalName().ToAsciiUpper() == name.LocalName().ToAsciiUpper())
    }
    fn MatchOne(
        b: &SelectorDocument<'_>,
        selector: &CSSSelector,
        element: &usize,
        pseudo: Option<&usize>,
        pseudo_id: PseudoId,
        dynamic: &mut PseudoId,
    ) -> bool {
        use MatchType::*;
        match selector.Match() {
            kTag => Self::MatchesTagName(b, &selector.TagQName(), element),
            kPseudoClass => !Self::MatchesTagName(
                b,
                &selector
                    .SelectorList()
                    .unwrap()
                    .First()
                    .unwrap()
                    .First()
                    .TagQName(),
                element,
            ),
            kUniversalTag => {
                b.ElementNamespaceURI(element) == *selector.TagQName().NamespaceURI()
                    || *selector.TagQName().NamespaceURI() == AtomicString::from_str("*")
            }
            kClass => {
                b.CouldHaveClass(element, &selector.Value())
                    && b.HasClass(element)
                    && b.ClassNamesContain(element, &selector.Value())
            }
            kId => b.HasID(element) && b.IdForStyleResolution(element) == *selector.Value(),
            kAttributeSet | kAttributeExact => {
                let name = selector.Attribute();
                b.SynchronizeAttribute(element, name.LocalName());
                if selector.Match() == kAttributeExact && !b.CouldHaveAttribute(element, &name) {
                    return false;
                }
                let insensitive = selector.AttributeMatch() == AttributeMatchType::kCaseInsensitive
                    || (selector.LegacyCaseInsensitiveMatch()
                        && (!CSSAttributeValueCaseSensitiveNonHTMLEnabled()
                            || b.IsHTMLElement(element))
                        && b.IsInHTMLDocument(element));
                for attribute in b.AttributesWithoutUpdate(element).iter() {
                    if AttributeMatches(attribute, &name, false)
                        || (!b.IsHTMLElement(element)
                            && b.IsInHTMLDocument(element)
                            && AttributeMatches(attribute, &name, true))
                    {
                        if selector.Match() == kAttributeSet {
                            return true;
                        }
                        let value = b.AttributeValue(&attribute);
                        return value == *selector.Value()
                            || insensitive
                                && value.ToAsciiLower() == selector.Value().ToAsciiLower();
                    }
                }
                false
            }
            kPseudoElement => {
                let id = GetPseudoId(selector.GetPseudoType());
                if let Some(pseudo) = pseudo {
                    if b.ParentElement(pseudo)
                        .is_some_and(|parent| b.IsPseudoElement(&parent))
                    {
                        return false;
                    }
                    b.ElementPseudoIdForStyling(pseudo) == id
                } else if pseudo_id != PseudoId::kPseudoIdNone {
                    pseudo_id == id
                } else {
                    *dynamic = id;
                    true
                }
            }
            _ => unreachable!("IsEasy excludes this selector"),
        }
    }
}
