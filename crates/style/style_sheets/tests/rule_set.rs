// RuleSet construction from real parsed StyleSheetContents, as Blink's
// rule_set_test.cc builds RuleSets from CSS text. Ported from the mock
// RuleSetBackend tests deleted in 7e96eb0c; assertions go through the public
// RuleSet accessors instead of its private bucket fields.
// cpp: third_party/blink/renderer/core/css/rule_set.cc

use style_sheets::style_rule::StyleRuleRef;
use foundation::{AtomicString, String};
use std::rc::Rc;
use style_sheets::css_selector::LinkMatchMask;
use style_sheets::parser::css_parser_mode::CSSParserMode;
use style_sheets::parsed_style_sheet::{
    ParseStyleSheet, CachedMediaQueryEvaluator, ParsedStyleSheet,
};
use style_sheets::rule_set::{RuleSet, StyleRuleIdentitySet};
use style_sheets::style_rule::StyleRuleBase;
use style_sheets::style_sheet_contents::MixinMap;

fn parse(css: &str) -> ParsedStyleSheet {
    ParseStyleSheet(&String::from(css), CSSParserMode::kHTMLStandardMode)
}

fn medium() -> CachedMediaQueryEvaluator {
    CachedMediaQueryEvaluator::Screen(100.0, 100.0)
}

/// StyleSheetContents::CreateUnconnectedRuleSet: AddRulesFromSheet followed
/// by CompactRulesIfNeeded.
fn rule_set(sheet: &ParsedStyleSheet) -> RuleSet {
    sheet
        .contents
        .CreateUnconnectedRuleSet(&medium(), Some(&MixinMap::new()))
}

fn atom(value: &str) -> AtomicString {
    AtomicString::from_str(value)
}

fn style(rule: &Rc<StyleRuleBase>) -> StyleRuleRef {
    rule.StyleRef().expect("style rule")
}

#[test]
fn child_recursion_tracks_media_order_layers_and_starting_style_without_copying_rules() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse(
        "@layer before;\
         @media (min-width: 500px) { .skipped {} }\
         @supports (not-a-property: x) { .skipped {} }\
         @layer body { #parent { @starting-style { .nested {} } } }",
    );
    // Retained rule allocations in the parsed StyleSheetContents.
    let parent = {
        let children = sheet.contents.ChildRules();
        let block = children
            .iter()
            .find_map(|rule| match rule.as_ref() {
                StyleRuleBase::LayerBlock(block) => Some(block.ChildRules()[0].clone()),
                _ => None,
            })
            .expect("@layer body block");
        style(&block)
    };
    let nested = {
        let children = parent.ChildRules().expect("nested child rules");
        let StyleRuleBase::StartingStyle(starting) = children[0].as_ref() else {
            panic!("@starting-style child")
        };
        style(&starting.ChildRules()[0])
    };
    let set = rule_set(&sheet);
    assert_eq!(set.RuleCount(), 2);
    let parent_data = &set.IdRules(&atom("parent"))[0];
    let nested_data = &set.ClassRules(&atom("nested"))[0];
    assert!(Rc::ptr_eq(parent_data.Rule(), &parent));
    assert!(Rc::ptr_eq(nested_data.Rule(), &nested));
    assert_eq!(parent_data.GetPosition(), 0);
    assert_eq!(nested_data.GetPosition(), 1);
    assert!(!parent_data.IsStartingStyle());
    assert!(nested_data.IsStartingStyle());
    assert!(set.ClassRules(&atom("skipped")).is_empty());
    // The rejected @media result is recorded (rule_set.cc
    // MatchMediaForAddRules) so a wider viewport reports a change.
    assert!(!set.DidMediaQueryResultsChange(&medium()));
    assert!(set.DidMediaQueryResultsChange(&CachedMediaQueryEvaluator::Screen(800.0, 600.0)));
    let body = set.CascadeLayers().GetOrAddSubLayer(&[atom("body")]);
    assert_eq!(set.GetLayerForTest(parent_data), Some(&body));
    assert_eq!(set.GetLayerForTest(nested_data), Some(&body));
}

#[test]
fn diff_filters_by_identity_and_relocates_scope() {
    let _heap = foundation::LayoutHeapScope::new();
    // Two rules with equal content; only the scoped one is in the diff.
    let sheet = parse(".same {} @scope (.start) { .same {} }");
    let source = rule_set(&sheet);
    let same = source.ClassRules(&atom("same"));
    assert_eq!(same.len(), 2);
    let retained = same
        .iter()
        .find(|data| source.ScopeForRule(data).is_some())
        .expect("scoped rule data");
    let scope = source.ScopeForRule(retained).unwrap();
    let retained_rule = retained.Rule().clone();
    let only_include: StyleRuleIdentitySet = [retained_rule.clone()].into_iter().collect();
    let mut diff = RuleSet::new();
    diff.AddFilteredRulesFromOtherSet(&source, &only_include);
    diff.CompactRulesIfNeeded();
    let data = diff.ClassRules(&atom("same"));
    assert_eq!(data.len(), 1);
    assert!(Rc::ptr_eq(data[0].Rule(), &retained_rule));
    assert_eq!(data[0].GetPosition(), 0);
    assert!(Rc::ptr_eq(
        diff.ScopeIntervals()[0].value.as_ref().unwrap(),
        &scope
    ));
    assert_eq!(diff.ScopeIntervals()[0].start_position, 0);
    assert!(diff.LayerIntervals().is_empty());
    assert!(diff.ContainerQueryIntervals().is_empty());
}

#[test]
fn category_projection_keeps_base_identity() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse("@font-face { font-family: x; src: local(x); }");
    let base = sheet.contents.ChildRules()[0].clone();
    assert!(matches!(base.as_ref(), StyleRuleBase::FontFace(_)));
    let set = rule_set(&sheet);
    assert_eq!(set.FontFaceRules().len(), 1);
    assert!(Rc::ptr_eq(set.FontFaceRules()[0].value.Base(), &base));
}

#[test]
fn compaction_builds_substring_matchers_with_scope_and_slow_path_fallbacks() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut css = std::string::String::new();
    // 50 rules in one attribute bucket build a substring matcher (rule_set.cc
    // CreateSubstringMatchers kMinRulesForSubstringMatcher); the rest do not.
    for (name, count) in [
        ("data-text", 50),
        ("data-small", 49),
        ("data-presence", 50),
        ("data-empty-prefix", 50),
        ("data-all-empty", 50),
    ] {
        for index in 0..count {
            let selector = match (name, index) {
                ("data-text", 0) | ("data-all-empty", _) => format!("[{name}=\"\"]"),
                ("data-text", 1) => format!("[{name}=\"TeST\"]"),
                ("data-text", 3) => format!("[{name}*=\"DIFFERENT\"]"),
                ("data-presence", 49) => format!("[{name}]"),
                ("data-empty-prefix", 49) => format!("[{name}^=\"\"]"),
                _ => format!("[{name}=\"test\"]"),
            };
            css.push_str(&selector);
            css.push_str("{}");
        }
    }
    // @scope (<attribute>) { :scope {} } buckets by the scope's start
    // selector (rule_set.cc ExtractBestBucketingValues with a StyleScope).
    for value in ["SCOPE-A", "SCOPE-B"] {
        css.push_str(&format!("@scope ([data-scoped=\"{value}\"]) {{"));
        for _ in 0..25 {
            css.push_str(":scope {}");
        }
        css.push('}');
    }
    let sheet = parse(&css);
    let set = rule_set(&sheet);
    set.AssertCompacted();
    let text = atom("data-text");
    for (value, ignored) in [
        ("unrelated", true),
        ("xxTeSTxx", false),
        ("different", false),
        ("", false),
    ] {
        assert_eq!(
            set.CanIgnoreEntireList(set.AttrRules(&text), &text, &atom(value)),
            ignored,
            "{value}"
        );
    }
    let scoped = atom("data-scoped");
    assert_eq!(set.AttrRules(&scoped).len(), 50);
    assert!(set.CanIgnoreEntireList(set.AttrRules(&scoped), &scoped, &atom("unrelated")));
    assert!(!set.CanIgnoreEntireList(set.AttrRules(&scoped), &scoped, &atom("scope-a")));
    for name in [
        "data-small",
        "data-presence",
        "data-empty-prefix",
        "data-all-empty",
    ] {
        let key = atom(name);
        assert!(!set.AttrRules(&key).is_empty(), "{name}");
        assert!(
            !set.CanIgnoreEntireList(set.AttrRules(&key), &key, &atom("unrelated")),
            "{name}"
        );
    }
}

#[test]
fn bucket_priorities_prefer_focus_then_ids() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse("#id:focus {} #ancestor #id {} #id {}");
    let set = rule_set(&sheet);
    assert_eq!(set.FocusPseudoClassRules().len(), 1);
    assert!(!set.FocusPseudoClassRules()[0].IsEntirelyCoveredByBucketing());
    let ids = set.IdRules(&atom("id"));
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0].GetPosition(), 1);
    assert_eq!(ids[1].GetPosition(), 2);
    // The ancestor compound still needs the checker; a lone #id does not.
    assert!(!ids[0].IsEntirelyCoveredByBucketing());
    assert!(ids[1].IsEntirelyCoveredByBucketing());
    assert!(set.IdRules(&atom("ancestor")).is_empty());
}

#[test]
fn nested_single_selector_scope_and_shadow_slot_keep_source_bucketing() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse(
        ":is(.inside) {}\
         :is(:host, .alternative) {}\
         @scope (#scope-start) { :scope {} }\
         ::slotted(*)::placeholder {}\
         :focus::before {}",
    );
    let set = rule_set(&sheet);
    // A single-argument :is() buckets by its argument but is not covered.
    assert_eq!(set.ClassRules(&atom("inside")).len(), 1);
    assert!(!set.ClassRules(&atom("inside"))[0].IsEntirelyCoveredByBucketing());
    // A multi-argument :is() containing :host stays universal and forces the
    // shadow-host universal check.
    assert!(set.MustCheckUniversalBucketForShadowHost());
    // :scope buckets by the @scope start selector.
    assert_eq!(set.IdRules(&atom("scope-start")).len(), 1);
    // cpp: core/css/rule_set.cc:910-920 AddRuleToIntervals starts a new
    // interval whenever the scope changes, so the @scope rule has a scoped
    // interval and the rules after the block get a null-scope one.
    let intervals = set.ScopeIntervals();
    assert!(intervals.iter().any(|interval| interval.value.is_some()));
    assert!(intervals.last().unwrap().value.is_none());
    // ::slotted(...)::placeholder goes to the slotted bucket, not UA shadow.
    assert_eq!(set.SlottedPseudoElementRules().len(), 1);
    assert!(!set.HasUAShadowPseudoElementRules());
    // :focus::before keeps its compound in source order
    // (cpp: core/css/parser/css_selector_parser.cc:895-897), so bucketing sees
    // :focus first and stops at ::before (cpp: core/css/rule_set.cc:372-378):
    // the rule goes to the :focus bucket (cpp: core/css/rule_set.cc:633-641).
    // Only the :is(:host, .alternative) rule stays universal.
    assert_eq!(set.UniversalRules().len(), 1);
    assert_eq!(set.FocusPseudoClassRules().len(), 1);
}

#[test]
fn input_type_bucket_normalizes_values_and_style_attribute_bucket() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse(
        "@namespace html url(http://www.w3.org/1999/xhtml);\
         input[type=TeXT] {}\
         html|input[type=TeXT] {}",
    );
    let set = rule_set(&sheet);
    assert_eq!(set.InputRules(&atom("text")).len(), 2);
    assert!(set.HasAnyInputRules());
    assert!(!set.HasAnyAttrRules());
    assert!(!set.HasBucketForStyleAttribute());
    let style_sheet = parse("[style] {}");
    assert!(rule_set(&style_sheet).HasBucketForStyleAttribute());
}

#[test]
fn visited_split_preserves_rule_identity_and_clears_selector_coverage() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse("#link:link {}");
    let shared = style(&sheet.contents.ChildRules()[0]);
    let set = rule_set(&sheet);
    assert_eq!(set.RuleCount(), 1);
    let data = set.IdRules(&atom("link"));
    assert_eq!(data.len(), 2);
    assert_eq!(data[0].GetPosition(), data[1].GetPosition());
    assert_eq!(data[0].LinkMatchType(), LinkMatchMask::kMatchLink as u32);
    assert_eq!(data[1].LinkMatchType(), LinkMatchMask::kMatchVisited as u32);
    assert!(data.iter().all(|data| Rc::ptr_eq(data.Rule(), &shared)));
    assert!(!data[0].IsEntirelyCoveredByBucketing());
    assert!(!data[1].IsEntirelyCoveredByBucketing());
}
