// CSSParserImpl top-level rule ordering, observed on the real parsed
// StyleSheetContents (Blink's css_parser_impl_test.cc ordering cases).
// Ported from the ComputeNewAllowedRules fixture test deleted in 72f922b2.
// cpp: third_party/blink/renderer/core/css/parser/css_parser_impl.cc
// (ComputeNewAllowedRules:693-743, ConsumeRuleList kTopLevelRuleList:746-791)

use foundation::{AtomicString, String};
use style_sheets::parser::css_parser_mode::CSSParserMode;
use style_sheets::parsed_style_sheet::{ParseStyleSheet, ParsedStyleSheet};
use style_sheets::style_rule::StyleRuleBase;

fn parse(css: &str) -> ParsedStyleSheet {
    ParseStyleSheet(&String::from(css), CSSParserMode::kHTMLStandardMode)
}

fn import_hrefs(sheet: &ParsedStyleSheet) -> Vec<std::string::String> {
    sheet
        .contents
        .ImportRules()
        .iter()
        .map(|rule| match rule.as_ref() {
            StyleRuleBase::Import(import) => import.Href().Utf8(),
            _ => panic!("import list holds only @import"),
        })
        .collect()
}

#[test]
fn early_layer_statements_stay_before_imports_and_a_late_layer_closes_the_import_phase() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse(
        "@layer a, b; @layer c;\
         @import url(one.css);\
         @layer d;\
         @import url(late.css);\
         .x {}",
    );
    let contents = &sheet.contents;
    // Any number of @layer statements before the first @import stay in the
    // pre-import list.
    assert_eq!(contents.PreImportLayerStatementRules().len(), 2);
    assert!(contents
        .PreImportLayerStatementRules()
        .iter()
        .all(|rule| matches!(rule.as_ref(), StyleRuleBase::LayerStatement(_))));
    // A @layer statement after an @import ends the import/namespace phase.
    assert_eq!(import_hrefs(&sheet), vec!["one.css".to_string()]);
    let children = contents.ChildRules();
    assert_eq!(children.len(), 2);
    assert!(matches!(children[0].as_ref(), StyleRuleBase::LayerStatement(_)));
    assert!(matches!(children[1].as_ref(), StyleRuleBase::Style(_)));
}

#[test]
fn namespaces_close_imports_and_regular_rules_close_namespaces() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheet = parse(
        "@import url(one.css);\
         @namespace svg url(http://www.w3.org/2000/svg);\
         @import url(after-namespace.css);\
         @namespace math url(http://www.w3.org/1998/Math/MathML);\
         .x {}\
         @namespace late url(http://example.test/late);",
    );
    let contents = &sheet.contents;
    assert_eq!(import_hrefs(&sheet), vec!["one.css".to_string()]);
    // Consecutive @namespace rules are allowed; one after a style rule is not.
    assert_eq!(contents.NamespaceRules().len(), 2);
    assert_eq!(
        contents
            .NamespaceURIFromPrefix(&AtomicString::from_str("svg"))
            .Utf8(),
        "http://www.w3.org/2000/svg"
    );
    assert!(contents
        .NamespaceURIFromPrefix(&AtomicString::from_str("late"))
        .Utf8()
        .is_empty());
    let children = contents.ChildRules();
    assert_eq!(children.len(), 1);
    assert!(matches!(children[0].as_ref(), StyleRuleBase::Style(_)));
}
