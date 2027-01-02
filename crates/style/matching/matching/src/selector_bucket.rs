// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Shared preconditions for ordinary collection and changed-rule probes.
use dom::{persistent_document::DOMNamespace, style_document::StyleDocument};
use style_model::css_selector::{CSSSelector, MatchType, PseudoType, RelationType};

/// RuleSet's strongest subject-compound key. Both normal collection and
/// changed-RuleSet invalidation use this as a lossless precondition before
/// invoking SelectorChecker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SelectorBucket {
    Id(String),
    Class(String),
    Attribute(String),
    Tag(String),
    CustomPseudo(String),
    Universal,
}

pub fn SelectorBucketForComplexSubject(
    subject: style_model::css_selector::CSSSelectorComplex<'_>,
) -> SelectorBucket {
    let mut class_name = None;
    let mut attribute = None;
    let mut tag = None;
    for selector in subject.SimpleSelectors() {
        match selector.Match() {
            MatchType::kId => {
                return SelectorBucket::Id(selector.Value().Utf8());
            }
            MatchType::kClass if class_name.is_none() => {
                class_name = Some(selector.Value().Utf8());
            }
            MatchType::kAttributeExact
            | MatchType::kAttributeSet
            | MatchType::kAttributeHyphen
            | MatchType::kAttributeList
            | MatchType::kAttributeContain
            | MatchType::kAttributeBegin
            | MatchType::kAttributeEnd
                if attribute.is_none() =>
            {
                attribute = Some(selector.Attribute().LocalName().Utf8());
            }
            MatchType::kTag if tag.is_none() => {
                tag = Some(selector.TagQName().LocalName().Utf8());
            }
            _ => {}
        }
        if !matches!(
            selector.Relation(),
            RelationType::kSubSelector | RelationType::kPseudoChild
        ) {
            break;
        }
    }
    class_name
        .map(SelectorBucket::Class)
        .or_else(|| attribute.map(SelectorBucket::Attribute))
        .or_else(|| tag.map(SelectorBucket::Tag))
        .unwrap_or(SelectorBucket::Universal)
}

impl SelectorBucket {
    pub fn Matches(&self, document: &StyleDocument, index: usize, quirks: bool) -> bool {
        let view = document.Query(index);
        let node = view.node;
        match self {
            Self::CustomPseudo(expected) => view
                .ShadowPseudoId()
                .is_some_and(|name| name == expected),
            Self::Id(expected) => node.FindAttribute("id").is_some_and(|attribute| {
                if quirks {
                    attribute.value.eq_ignore_ascii_case(expected)
                } else {
                    attribute.value == *expected
                }
            }),
            Self::Class(expected) => node.FindAttribute("class").is_some_and(|attribute| {
                attribute.value.split_ascii_whitespace().any(|class_name| {
                    if quirks {
                        class_name.eq_ignore_ascii_case(expected)
                    } else {
                        class_name == expected
                    }
                })
            }),
            Self::Attribute(expected) => node
                .AttributesWithoutUpdate()
                .iter()
                .any(|attribute| attribute.local_name == *expected),
            Self::Tag(expected) => {
                if node.Namespace() == DOMNamespace::kHTML {
                    node.Name().eq_ignore_ascii_case(expected)
                } else {
                    node.Name() == expected
                }
            }
            Self::Universal => true,
        }
    }
}

/// Production SelectorChecker capability boundary.
///
/// The generic persistent-query boundary deliberately stays narrower than the
/// style resolver. Autofill has a retained DOM owner; scrollbar requests carry
/// their actual part and live scrollbar facts into SelectorChecker. The
/// production resolver accepts these source-backed pseudos while delegating
/// every other simple selector to
/// the shared capability gate. Selector-list arguments are checked
/// recursively; this keeps `:is(input:autofill)` behind the same typed gate as
/// a direct `input:autofill` selector.
pub fn UnsupportedParsedFeature(selectors: &[CSSSelector]) -> Option<std::string::String> {
    use PseudoType::*;

    for selector in selectors {
        if matches!(
            selector.GetPseudoType(),
            kPseudoAutofill
                | kPseudoOverscrollAreaParent
                | kPseudoWebKitAutofill
                | kPseudoAutofillPreviewed
                | kPseudoAutofillSelected
                | kPseudoScrollbar
                | kPseudoScrollbarButton
                | kPseudoScrollbarCorner
                | kPseudoScrollbarThumb
                | kPseudoScrollbarTrack
                | kPseudoScrollbarTrackPiece
                | kPseudoResizer
                | kPseudoWindowInactive
                | kPseudoHorizontal
                | kPseudoVertical
                | kPseudoDecrement
                | kPseudoIncrement
                | kPseudoStart
                | kPseudoEnd
                | kPseudoDoubleButton
                | kPseudoSingleButton
                | kPseudoNoButton
                | kPseudoCornerPresent
        ) {
            continue;
        }
        if let Some(list) = selector.SelectorList() {
            // These are the selector-list-bearing pseudo classes accepted by
            // CSSSelectorParser's persistent capability boundary. Validate
            // the outer typed pseudo here so an autofill pseudo nested in an
            // otherwise unsupported functional pseudo cannot open the gate.
            if !matches!(
                selector.GetPseudoType(),
                kPseudoIs
                    | kPseudoAny
                    | kPseudoWhere
                    | kPseudoNot
                    | kPseudoHas
                    | kPseudoNthChild
                    | kPseudoNthLastChild
                    | kPseudoNthOfType
                    | kPseudoNthLastOfType
                    | kPseudoHost
                    | kPseudoHostContext
                    | kPseudoSlotted
                    | kPseudoParent
            ) {
                return Some(selector.Value().Utf8());
            }
            if let Some(feature) = UnsupportedParsedFeature(&list.CopySelectors()) {
                return Some(feature);
            }
            continue;
        }
        if let Some(feature) =
            style_parser::css_selector_parser::CSSSelectorParser::UnsupportedParsedFeature(
                std::slice::from_ref(selector),
            )
        {
            return Some(feature);
        }
    }
    None
}
