// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//!
//! StyleEngine's RuleSet invalidation (style_engine.cc:2502-2578, 2208-2261
//! ApplyRuleSetInvalidationForTreeScope / ApplyRuleSetInvalidationForElement):
//! changed RuleSets are probed against each candidate element through the
//! translated ElementRuleCollector (`style_resolve::element_rule_collector`).
#![allow(non_snake_case)]

use crate::css_selector::{CSSSelector, MatchType, PseudoType, RelationType};
use crate::rule_set::RuleSet;
use crate::selector_document::SelectorDocumentState;
use dom::persistent_document::{CompatibilityMode, DOMNamespace};
use dom::Document;
use std::{collections::HashSet, rc::Rc};
use style_resolve::element_rule_collector::{
    AddRuleSetToRuleSetGroupList, AnyRuleCausesInvalidation, ScopedStyleResolver,
};

/// RuleSet's strongest subject-compound key. Both normal collection and
/// changed-RuleSet invalidation use this as a lossless precondition before
/// invoking SelectorChecker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum SelectorBucket {
    Id(String),
    Class(String),
    Attribute(String),
    Tag(String),
    CustomPseudo(String),
    Universal,
}

pub(crate) fn SelectorBucketForComplexSubject(
    subject: crate::css_selector::CSSSelectorComplex<'_>,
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
    pub(crate) fn Matches(&self, document: &Document, index: usize, quirks: bool) -> bool {
        let node = document.Node(index);
        match self {
            Self::CustomPseudo(expected) => document
                .ShadowPseudoId(index)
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

/// cpp: StyleEngine::ApplyRuleSetInvalidationForElement / AnyRuleCausesInvalidation.
/// Only changed old/new RuleSets participate. The translated collector stops at
/// its first match and retains dynamic-state flags even for a nonmatching rule.
/// UA implementation elements use the collector's cross-tree bucket. Author
/// scope, :host, ::part and ::slotted retain the owner's separate path.
pub(crate) fn InvalidateRuleSets(
    rule_sets: &[Rc<RuleSet>],
    document: &Document,
    selectors: &mut SelectorDocumentState,
    elements: &[usize],
) -> Option<HashSet<usize>> {
    let mut trace = browser_tracing::span(
        "style_invalidation",
        "StyleEngine.InvalidateProductionRuleSets",
    );
    // cpp: StyleEngine::ApplyRuleSetChanges passes HeapHashSet<Member<RuleSet>>.
    // Several CSSStyleSheet owners can share one immutable contents/RuleSet.
    // This is an existential invalidation check, not ordered cascade matching:
    // probing that same RuleSet again cannot add a match or a dynamic flag.
    let mut seen = HashSet::with_capacity(rule_sets.len());
    let unique_rule_sets = rule_sets
        .iter()
        .filter(|rules| seen.insert(Rc::as_ptr(rules) as usize))
        .collect::<Vec<_>>();
    trace.set("input_rule_sets", rule_sets.len() as f64);
    trace.set("unique_rule_sets", unique_rule_sets.len() as f64);
    trace.set(
        "duplicate_rule_sets",
        (rule_sets.len() - unique_rule_sets.len()) as f64,
    );
    trace.set("elements", elements.len() as f64);
    // cpp: StyleEngine::ApplyRuleSetInvalidationForTreeScope uses
    // kInvalidateAllScopes for ::part, then
    // ApplyRuleSetInvalidationForSubtree conservatively invalidates every
    // element carrying [part]. Resolving the exact exposed part across nested
    // exportparts chains is deliberately left to the normal style pass.
    let invalidates_parts = unique_rule_sets.iter().any(|rules| {
        rules.AllRuleData().iter().any(|data| {
            data.Selector()
                .SimpleSelectors()
                .any(|selector| selector.GetPseudoType() == PseudoType::kPseudoPart)
        })
    });
    trace.set("invalidates_parts", f64::from(invalidates_parts));
    let unsupported = unique_rule_sets.iter().find_map(|rules| {
        rules.AllRuleData().iter().find_map(|data| {
            // CheckIfAnyRuleMatches returns before cascade/pseudo output
            // materialization (ElementRuleCollector's STOP branch). Only the
            // selector checker's capabilities constrain invalidation here;
            // pseudo declarations are routed by the normal collector.
            let reason = if rules.ScopeForRule(data).is_some() {
                Some("scope")
            } else if UnsupportedParsedFeature(&data.Rule().Selectors().CopySelectors())
                .is_some()
            {
                Some("selector")
            } else if data.Selector().SimpleSelectors().any(|selector| {
                matches!(
                    selector.GetPseudoType(),
                    PseudoType::kPseudoHost
                        | PseudoType::kPseudoHostContext
                        | PseudoType::kPseudoSlotted
                )
            }) {
                Some("tree_scope")
            } else {
                None
            };
            reason.map(|reason| {
                (
                    reason,
                    if browser_tracing::enabled() {
                        data.Selector().SelectorText().Utf8()
                    } else {
                        String::new()
                    },
                )
            })
        })
    });
    if let Some((reason, selector)) = unsupported {
        if browser_tracing::enabled() {
            browser_tracing::instant_with_text(
                "style_invalidation",
                "RuleSetInvalidationFallback",
                &format!("reason={reason} selector={selector}"),
                &[],
            );
        }
        return None;
    }
    // RuleSet::AddRuleToRuleSet uses the strongest key in the selector's
    // subject compound. ApplyRuleSetInvalidationForElement reaches
    // SelectorChecker only when that same bucket can match the element. This
    // keeps the required subtree walk while avoiding a full collector for
    // unrelated subjects. Complex selectors without a lossless key stay in
    // the universal bucket; ::part keeps its dedicated complete walk below.
    let subject_buckets = unique_rule_sets
        .iter()
        .flat_map(|rules| rules.AllRuleData())
        .map(|data| SelectorBucketForComplexSubject(data.Selector()))
        .collect::<HashSet<_>>();
    let checks_every_element =
        invalidates_parts || subject_buckets.contains(&SelectorBucket::Universal);
    trace.set("subject_buckets", subject_buckets.len() as f64);
    trace.set("checks_every_element", f64::from(checks_every_element));
    // cpp: StyleEngine::ApplyRuleSetInvalidationForTreeScope descends into
    // shadow trees when changed rules address UA implementation elements.
    // ElementRuleCollector checks the UA bucket before rejecting ordinary
    // selectors outside the request's TreeScope.
    let crosses_ua_shadow = unique_rule_sets
        .iter()
        .any(|rules| rules.HasUAShadowPseudoElementRules());
    let mut groups = Vec::new();
    for rules in unique_rule_sets {
        AddRuleSetToRuleSetGroupList(rules.clone(), &mut groups);
    }
    trace.set("groups", groups.len() as f64);
    let session = selectors.BindDocument(document);
    let scoped_resolver = ScopedStyleResolver::Empty();
    let mut invalidated = HashSet::new();
    if invalidates_parts {
        invalidated.extend(
            elements
                .iter()
                .copied()
                .filter(|&index| document.Node(index).FindAttribute("part").is_some()),
        );
    }
    let quirks = document.GetCompatibilityMode() == CompatibilityMode::kQuirks;
    let mut candidate_elements = 0usize;
    for &index in elements {
        if !crosses_ua_shadow && document.TreeScopeRoot(index) != document.Root() {
            continue;
        }
        if !checks_every_element
            && !subject_buckets
                .iter()
                .any(|bucket| bucket.Matches(document, index, quirks))
        {
            continue;
        }
        candidate_elements += 1;
        if AnyRuleCausesInvalidation(&session, &scoped_resolver, &groups, index) {
            invalidated.insert(index);
            // The retained output stores ::placeholder's computed style
            // on its originating control. Resolve that same owner when
            // Chromium's collector invalidates its real UA element.
            if document.ShadowPseudoId(index) == Some("-webkit-input-placeholder") {
                if let Some(host) = document.OwnerShadowHost(index) {
                    invalidated.insert(host);
                }
            }
        }
    }
    trace.set("candidate_elements", candidate_elements as f64);
    trace.set("invalidated", invalidated.len() as f64);
    Some(invalidated)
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
pub(crate) fn UnsupportedParsedFeature(
    selectors: &[CSSSelector],
) -> Option<std::string::String> {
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
            crate::parser::css_selector_parser::CSSSelectorParser::UnsupportedParsedFeature(
                std::slice::from_ref(selector),
            )
        {
            return Some(feature);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use layout_style::style::computed_style_constants::PseudoId;
    use style_match::{cascade_origin::CascadeOrigin, match_result::MatchResult, part_names::PartNames};
    use style_resolve::element_rule_collector::*;
    use crate::parsed_style_sheet::{ParseStyleSheet, CachedMediaQueryEvaluator};
    use crate::{
        media_queries::{container_query_evaluation::ContainerState, MediaValuesCachedData},
        parser::css_parser_mode::CSSParserMode,
        container_query_evaluator::ContainerQueryEvaluator,
    };
    use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMShadowRootMode};
    use foundation::{AtomicString, Persistent, String as WTFString};
    use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};

    fn parse(css: &str) -> crate::parsed_style_sheet::ParsedStyleSheet {
        ParseStyleSheet(
            &WTFString::from_utf16(&css.encode_utf16().collect::<Vec<_>>()),
            CSSParserMode::kHTMLStandardMode,
        )
    }

    #[test]
    fn production_rule_set_buckets_feed_retained_selector_checker() {
        let sheet = parse(
            ".hit{color:red} #target > span.hit[data-k='v']{display:block} \
             .absent.hit{width:1px} @media (min-width:100px){span.hit{height:3px}}",
        );
        let medium = CachedMediaQueryEvaluator::Screen(800.0, 600.0);
        let rule_set = Rc::new(sheet.BuildRuleSet(&medium));

        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let html = document.CreateElementDefault(DOMNamespace::kHTML, "html".into());
        document.AppendChild(document.Root(), html);
        let parent = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                local_name: "id".into(),
                value: "target".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(html, parent);
        let element = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![
                DOMAttribute {
                    local_name: "class".into(),
                    value: "hit".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "data-k".into(),
                    value: "v".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(parent, element);

        let mut selectors = SelectorDocumentState::default();
        let mut result = MatchResult::default();
        let collection = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set: rule_set.clone(),
                implicit_scope_trigger: None,
            }],
            document,
            element,
            &mut selectors,
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            None,
            &mut result,
        );
        let report = &collection.report;
        assert_eq!(report.collector_invocations, 1, "{report:?}");
        assert_eq!(report.transferred_property_sets, 3, "{report:?}");
        assert_eq!(report.selector_matches, 3, "{report:?}");
        assert!(report.candidates_considered > report.selector_matches);
        assert_eq!(collection.rules.len(), 3);
        assert_eq!(result.GetMatchedProperties().len(), 3);

        for (transferred, matched) in collection.rules.iter().zip(result.GetMatchedProperties()) {
            assert!(Rc::ptr_eq(
                &transferred.matched.properties,
                &matched.properties
            ));
            assert_ne!(matched.properties.GetHash(), 0);
        }
    }

    #[test]
    fn supported_pseudo_request_uses_translated_rule_set_and_collector() {
        let sheet = parse(
            ".hit{color:red}.hit::before{content:'typed';display:block}\
             .hit::first-letter{font-size:21px}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let element = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "hit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(document.Root(), element);

        let mut result = MatchResult::default();
        let collection = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set: rule_set.clone(),
                implicit_scope_trigger: None,
            }],
            document,
            element,
            &mut SelectorDocumentState::default(),
            CascadeOrigin::kAuthor,
            &StyleRequest::Pseudo(PseudoId::kPseudoIdBefore, None),
            None,
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 1,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 1);
        assert_eq!(collection.rules.len(), 1);
        assert_eq!(result.GetMatchedProperties().len(), 1);

        let mut result = MatchResult::default();
        let collection = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set: rule_set.clone(),
                implicit_scope_trigger: None,
            }],
            document,
            element,
            &mut SelectorDocumentState::default(),
            CascadeOrigin::kAuthor,
            &StyleRequest::Pseudo(PseudoId::kPseudoIdFirstLetter, None),
            None,
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 1,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 1);
        assert_eq!(result.GetMatchedProperties().len(), 1);

        // Invalidation asks about originating elements, not whether this
        // request can publish a computed style for the pseudo itself.
        let mut owner = html_parser::html_parser::ParseHTML(
            "<!doctype html><div class=hit></div><div class=miss></div>",
        );
        let document = owner.GetDocumentMut();
        let elements = (0..document.NodeCount())
            .filter(|&index| document.Node(index).IsHTMLElement("div"))
            .collect::<Vec<_>>();
        assert_eq!(elements.len(), 2);
        for pseudo in ["::backdrop", "::marker", "::first-line", "::before::marker"] {
            let sheet = parse(&format!(".hit{pseudo}{{color:red}}"));
            let rules =
                Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
            let invalidated = InvalidateRuleSets(
                &[rules],
                document,
                &mut SelectorDocumentState::default(),
                &elements,
            )
            .expect("translated pseudo selector must remain on the typed route");
            assert_eq!(invalidated, HashSet::from([elements[0]]), "{pseudo}");
        }
    }

    #[test]
    fn placeholder_request_matches_retained_ua_shadow_element() {
        let sheet = parse(
            ".other::placeholder{font-size:44px}\
             .hit::first-letter{font-size:43px}\
             .hit::placeholder{font-size:30px}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let input = document.CreateElement(
            DOMNamespace::kHTML,
            "input".into(),
            vec![
                DOMAttribute {
                    local_name: "class".into(),
                    value: "hit".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "placeholder".into(),
                    value: "fixture".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(document.Root(), input);

        let mut result = MatchResult::default();
        let collection = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set,
                implicit_scope_trigger: None,
            }],
            document,
            input,
            &mut SelectorDocumentState::default(),
            CascadeOrigin::kAuthor,
            &StyleRequest::Pseudo(PseudoId::kPseudoIdPlaceholder, None),
            None,
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 1,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 1);
        assert_eq!(collection.rules.len(), 1);
        assert_eq!(result.GetMatchedProperties().len(), 1);

        document.RemoveAttributeDefault(input, "placeholder");
        assert!(document
            .UAShadowPseudoElement(input, "-webkit-input-placeholder")
            .is_none());
        document.SetAttribute(
            input,
            DOMAttribute {
                local_name: "placeholder".into(),
                value: "again".into(),
                ..Default::default()
            },
        );
        assert!(document
            .UAShadowPseudoElement(input, "-webkit-input-placeholder")
            .is_some());
        document.SetAttribute(
            input,
            DOMAttribute {
                local_name: "type".into(),
                value: "checkbox".into(),
                ..Default::default()
            },
        );
        assert!(document
            .UAShadowPseudoElement(input, "-webkit-input-placeholder")
            .is_none());
    }

    #[test]
    fn starting_style_uses_recalc_old_style_owner() {
        let sheet = parse("@starting-style{.hit{font-size:31px}}.hit{width:7px}");
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let element = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "hit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(document.Root(), element);

        let input = [RuleSetInput {
            sheet_index: 0,
            rule_set,
            implicit_scope_trigger: None,
        }];
        let mut selectors = SelectorDocumentState::default();
        let mut initial = MatchResult::default();
        let report = CollectRuleMatchesInto(
            &input,
            document,
            element,
            &mut selectors,
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            None,
            &mut initial,
        )
        .report;
        assert_eq!(report.selector_matches, 2, "{report:?}");
        assert!(initial.HasFlag(style_match::match_flags::MatchFlag::kAffectedByStartingStyle));

        document.SetResolvedStyle(element, Default::default());
        let mut subsequent = MatchResult::default();
        let report = CollectRuleMatchesInto(
            &input,
            document,
            element,
            &mut selectors,
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            None,
            &mut subsequent,
        )
        .report;
        assert_eq!(report.selector_matches, 1, "{report:?}");
        assert!(
            !subsequent.HasFlag(style_match::match_flags::MatchFlag::kAffectedByStartingStyle)
        );
    }

    #[test]
    fn shadow_host_rules_use_attached_shadow_tree_scope() {
        let sheet = parse(
            ":host{width:11px}:host(.chosen){height:12px}\
             :host-context(.outer){opacity:.5}:is(:host,.never){color:red}\
             :host(.absent){display:none}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let outer = document.CreateElement(
            DOMNamespace::kHTML,
            "section".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "outer".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(document.Root(), outer);
        let host = document.CreateElement(
            DOMNamespace::kHTML,
            "x-host".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "chosen".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(outer, host);
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);

        let mut result = MatchResult::default();
        let collection = CollectShadowRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set,
                implicit_scope_trigger: None,
            }],
            document,
            host,
            &mut SelectorDocumentState::default(),
            shadow,
            &ShadowRulePass::Host,
            None,
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 4,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 4);
        assert_eq!(result.GetMatchedProperties().len(), 4);
    }

    #[test]
    fn slotted_rules_use_named_slot_assignment_in_the_owning_scope() {
        let sheet = parse("::slotted(.chosen){width:21px}::slotted(.absent){display:none}");
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let host = document.CreateElementDefault(DOMNamespace::kHTML, "x-host".into());
        document.AppendChild(document.Root(), host);
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let slot = document.CreateElement(
            DOMNamespace::kHTML,
            "slot".into(),
            vec![DOMAttribute {
                local_name: "name".into(),
                value: "named".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, slot);
        let light = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![
                DOMAttribute {
                    local_name: "slot".into(),
                    value: "named".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "class".into(),
                    value: "chosen".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(host, light);

        let mut result = MatchResult::default();
        let collection = CollectShadowRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set,
                implicit_scope_trigger: None,
            }],
            document,
            light,
            &mut SelectorDocumentState::default(),
            shadow,
            &ShadowRulePass::Slotted,
            None,
            &mut result,
        );
        assert_eq!(document.AssignedSlot(light), Some(slot));
        assert_eq!(
            collection.report.selector_matches, 1,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 1);
    }

    #[test]
    fn part_rule_invalidation_is_bounded_to_part_elements() {
        let sheet = parse(".user::part(label){color:red}");
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let host = document.CreateElement(
            DOMNamespace::kHTML,
            "x-host".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "user".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(document.Root(), host);
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let part = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "part".into(),
                value: "label".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, part);
        let ordinary = document.CreateElementDefault(DOMNamespace::kHTML, "span".into());
        document.AppendChild(shadow, ordinary);

        let invalidated = InvalidateRuleSets(
            &[rule_set],
            document,
            &mut SelectorDocumentState::default(),
            &[host, part, ordinary],
        )
        .expect("::part invalidation stays on the retained path");

        assert_eq!(invalidated, HashSet::from([part]));
    }

    #[test]
    fn part_rules_use_outer_scope_and_exact_part_name_set() {
        let sheet = parse(
            "x-host::part(label){width:31px}\
             x-host::part(label badge){height:32px}\
             x-host::part(other){display:none}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let host = document.CreateElementDefault(DOMNamespace::kHTML, "x-host".into());
        document.AppendChild(document.Root(), host);
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let inner = document.CreateElementDefault(DOMNamespace::kHTML, "span".into());
        document.AppendChild(shadow, inner);

        let mut result = MatchResult::default();
        let collection = CollectShadowRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set,
                implicit_scope_trigger: None,
            }],
            document,
            inner,
            &mut SelectorDocumentState::default(),
            document.Root(),
            &ShadowRulePass::Part(PartNames::FromNames([
                AtomicString::from_str("label"),
            ])),
            None,
            &mut result,
        );
        assert_eq!(document.OwnerShadowHost(inner), Some(host));
        assert_eq!(
            collection.report.selector_matches, 1,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 1);
    }

    #[test]
    fn exportparts_forwards_and_renames_across_every_shadow_host() {
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let outer = document.CreateElementDefault(DOMNamespace::kHTML, "x-outer".into());
        document.AppendChild(document.Root(), outer);
        let outer_shadow = document.AttachShadowRoot(outer, DOMShadowRootMode::kOpen);
        let middle = document.CreateElement(
            DOMNamespace::kHTML,
            "x-middle".into(),
            vec![DOMAttribute {
                local_name: "exportparts".into(),
                value: "middle: outer, badge: outer-badge".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(outer_shadow, middle);
        let middle_shadow = document.AttachShadowRoot(middle, DOMShadowRootMode::kOpen);
        let inner = document.CreateElement(
            DOMNamespace::kHTML,
            "x-inner".into(),
            vec![DOMAttribute {
                local_name: "exportparts".into(),
                value: "leaf: middle, leaf: badge".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(middle_shadow, inner);
        let inner_shadow = document.AttachShadowRoot(inner, DOMShadowRootMode::kOpen);
        let target = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "part".into(),
                value: "leaf".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(inner_shadow, target);

        let scopes = PartRuleScopes(document, target);
        assert_eq!(
            scopes.iter().map(|(scope, _)| *scope).collect::<Vec<_>>(),
            vec![middle_shadow, outer_shadow, document.Root()]
        );
        assert!(scopes[0].1.Contains(&AtomicString::from_str("leaf")));
        assert!(!scopes[0].1.Contains(&AtomicString::from_str("middle")));
        assert!(scopes[1].1.Contains(&AtomicString::from_str("middle")));
        assert!(scopes[1].1.Contains(&AtomicString::from_str("badge")));
        assert!(!scopes[1].1.Contains(&AtomicString::from_str("leaf")));
        assert!(scopes[2].1.Contains(&AtomicString::from_str("outer")));
        assert!(scopes[2].1.Contains(&AtomicString::from_str("outer-badge")));
        assert!(!scopes[2].1.Contains(&AtomicString::from_str("middle")));

        // Each retained name set is consumed by SelectorChecker's ::part
        // branch in its corresponding TreeScope. The other two selectors in
        // the shared RuleSet must be rejected by host/name matching.
        let sheet = parse(
            "x-inner::part(leaf){width:1px}\
             x-middle::part(middle){height:2px}\
             x-outer::part(outer){opacity:.5}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut selectors = SelectorDocumentState::default();
        for (scope, names) in &scopes {
            let mut result = MatchResult::default();
            let collection = CollectShadowRuleMatchesInto(
                &[RuleSetInput {
                    sheet_index: 0,
                    rule_set: rule_set.clone(),
                    implicit_scope_trigger: None,
                }],
                document,
                target,
                &mut selectors,
                *scope,
                &ShadowRulePass::Part(names.clone()),
                None,
                &mut result,
            );
            assert_eq!(
                collection.report.selector_matches, 1,
                "scope={scope} report={:?}",
                collection.report
            );
            assert_eq!(collection.report.transferred_property_sets, 1);
        }

        document.RemoveAttributeDefault(middle, "exportparts");
        let stopped = PartRuleScopes(document, target);
        assert_eq!(
            stopped.iter().map(|(scope, _)| *scope).collect::<Vec<_>>(),
            vec![middle_shadow, outer_shadow]
        );
    }

    #[test]
    fn vertical_tab_does_not_split_part_dom_token_list() {
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let host = document.CreateElementDefault(DOMNamespace::kHTML, "x-host".into());
        document.AppendChild(document.Root(), host);
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let target = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "part".into(),
                value: "one\u{000b}two three".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, target);
        let scopes = PartRuleScopes(document, target);
        assert_eq!(scopes.len(), 1);
        assert!(scopes[0]
            .1
            .Contains(&AtomicString::from_str("one\u{000b}two")));
        assert!(scopes[0].1.Contains(&AtomicString::from_str("three")));
        assert!(!scopes[0].1.Contains(&AtomicString::from_str("one")));
    }

    #[test]
    fn explicit_scope_uses_translated_boundaries_and_proximity_order() {
        // The nearer scope is deliberately earlier in source order. Chromium
        // resolves an equal-layer/equal-specificity tie by scoping proximity
        // before source order, so it must be transferred last.
        let sheet = parse(
            "@scope (.inner){.hit{width:1px}} \
             @scope (.outer) to (.limit){.hit{width:2px}}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));

        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let outer = document.CreateElement(
            DOMNamespace::kHTML,
            "section".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "outer".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(document.Root(), outer);
        let inner = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "inner".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(outer, inner);
        let hit = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "hit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(inner, hit);
        let limit = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "limit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(outer, limit);
        let blocked = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "hit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(limit, blocked);
        let outside = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "hit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(document.Root(), outside);

        let input = [RuleSetInput {
            sheet_index: 0,
            rule_set,
            implicit_scope_trigger: None,
        }];
        let mut selectors = SelectorDocumentState::default();
        let mut result = MatchResult::default();
        let collection = CollectRuleMatchesInto(
            &input,
            document,
            hit,
            &mut selectors,
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            None,
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 2,
            "{:?}",
            collection.report
        );
        assert_eq!(
            collection
                .rules
                .iter()
                .map(|rule| rule.proximity)
                .collect::<Vec<_>>(),
            vec![2, 1],
            "farther scope must transfer before the nearer scope"
        );
        assert_eq!(result.GetMatchedProperties().len(), 2);

        for element in [blocked, outside] {
            let mut result = MatchResult::default();
            let collection = CollectRuleMatchesInto(
                &input,
                document,
                element,
                &mut selectors,
                CascadeOrigin::kAuthor,
                &StyleRequest::Element(),
                None,
                &mut result,
            );
            assert!(collection.rules.is_empty(), "{:?}", collection.report);
            assert!(result.GetMatchedProperties().is_empty());
        }
    }

    #[test]
    fn implicit_scope_owner_and_container_query_run_in_translated_collector() {
        let _heap = foundation::LayoutHeapScope::new();
        let sheet = parse(
            "@scope {.implicit{color:blue}} \
             @container (width > 100px){.hit{display:block}}",
        );
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = dom::DOM::new();
        let document = owner.GetDocumentMut();
        let container = document.CreateElementDefault(DOMNamespace::kHTML, "section".into());
        document.AppendChild(document.Root(), container);
        let element = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "hit implicit".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(container, element);

        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetContainerType(1);
        let container_style = Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle);
        let writing_direction = unsafe { &*container_style.Get() }.GetWritingDirection();
        let current_styles =
            style_resolve::container_query_evaluator::NodeComputedStyleMap::from_iter([(
                container,
                container_style,
            )]);
        let states = HashMap::from([(
            container,
            ContainerState::SizeOnly(200.0, 50.0, writing_direction),
        )]);
        let custom = style_resolve::container_query_evaluator::NodeCustomPropertiesMap::default();
        let media = MediaValuesCachedData {
            media_type: foundation::String::from("screen"),
            viewport_width: 800.0,
            viewport_height: 600.0,
            em_size: 16.0,
            ..Default::default()
        };
        let runtime = ContainerQueryEvaluator {
            document,
            media: &media,
            states: &states,
            snapped_dependencies: None,
            stored_custom: &custom,
            current_styles: Some(&current_styles),
            current_custom: None,
            environment: None,
            registered: None,
        };

        let mut result = MatchResult::default();
        let collection = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set: rule_set.clone(),
                implicit_scope_trigger: Some(container),
            }],
            document,
            element,
            &mut SelectorDocumentState::default(),
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            Some(&runtime),
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 2,
            "{:?}",
            collection.report
        );
        assert_eq!(collection.report.transferred_property_sets, 2);
        assert_eq!(result.GetMatchedProperties().len(), 2);
        assert!(result.DependsOnSizeContainerQueries());

        // The same shared StyleScope without an owner trigger must not become
        // document-wide; the independent true container rule still matches.
        let mut ownerless_result = MatchResult::default();
        let ownerless = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set: rule_set.clone(),
                implicit_scope_trigger: None,
            }],
            document,
            element,
            &mut SelectorDocumentState::default(),
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            Some(&runtime),
            &mut ownerless_result,
        );
        assert_eq!(
            ownerless.report.selector_matches, 1,
            "{:?}",
            ownerless.report
        );
        assert_eq!(ownerless_result.GetMatchedProperties().len(), 1);

        let narrow_states = HashMap::from([(
            container,
            ContainerState::SizeOnly(80.0, 50.0, writing_direction),
        )]);
        let narrow_runtime = ContainerQueryEvaluator {
            states: &narrow_states,
            ..runtime
        };
        let mut narrow_result = MatchResult::default();
        let narrow = CollectRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set: rule_set.clone(),
                implicit_scope_trigger: Some(container),
            }],
            document,
            element,
            &mut SelectorDocumentState::default(),
            CascadeOrigin::kAuthor,
            &StyleRequest::Element(),
            Some(&narrow_runtime),
            &mut narrow_result,
        );
        assert_eq!(narrow.report.selector_matches, 1, "{:?}", narrow.report);
        assert_eq!(narrow_result.GetMatchedProperties().len(), 1);
        assert!(narrow_result.DependsOnSizeContainerQueries());
    }
    #[test]
    fn svg_use_element_scope_keeps_clone_matching_separate_from_rule_owner() {
        let sheet =
            parse(".shape{fill:blue} #source-parent .shape{fill:red} use .shape{fill:green}");
        let rule_set =
            Rc::new(sheet.BuildRuleSet(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
        let mut owner = html_parser::html_parser::ParseHTML(
            r##"<svg><defs id="source-parent"><rect id="box" class="shape" width="10" height="10"/></defs><use href="#box"/></svg>"##,
        );
        let document = owner.GetDocumentMut();
        document.UpdateSVGUseInstances();
        let host = (0..document.NodeCount())
            .find(|&i| document.Node(i).IsElement("use", DOMNamespace::kSVG))
            .unwrap();
        let instance = document.SVGUseInstanceRoot(host).unwrap();
        assert_ne!(document.TreeScopeRoot(instance), document.Root());
        let mut result = MatchResult::default();
        let collection = CollectShadowRuleMatchesInto(
            &[RuleSetInput {
                sheet_index: 0,
                rule_set,
                implicit_scope_trigger: None,
            }],
            document,
            instance,
            &mut SelectorDocumentState::default(),
            document.Root(),
            &ShadowRulePass::ElementScope(None),
            None,
            &mut result,
        );
        assert_eq!(
            collection.report.selector_matches, 1,
            "match clone attributes, never source ancestors or use host"
        );
        assert_eq!(collection.report.transferred_property_sets, 1);
        assert_eq!(result.GetMatchedProperties().len(), 1);
    }
}
