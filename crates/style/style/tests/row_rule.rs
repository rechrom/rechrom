use foundation::{Color, String};
use style_values::{CSSPropertyID as P, CSSValueID as V, EBorderStyle as S, EInsideLink};
use layout_style::{
    css::style_color::StyleColor,
    style::computed_style::{ComputedStyle, ComputedStyleBuilder},
};
use style::{
    css_value::CSSValuePayload,
    media_queries::MediaValuesCachedData,
    parser::{
        css_parser_mode::CSSParserMode,
        property_parser::{ParseProperty, PropertyParseErrorKind},
    },
    css_values as values, StyleEngine,
};
fn computed_style<'a>(owner: &'a dom::DOM, id: &str) -> &'a ComputedStyle {
    let d = owner.GetDocument();
    let n = (0..d.NodeCount())
        .find(|&n| d.Node(n).FindAttribute("id").is_some_and(|a| a.value == id))
        .unwrap();
    unsafe { &*d.ResolvedStyleFor(n).unwrap().computed_style_owner.Get() }
}
fn update(owner: &mut dom::DOM) {
    let mut e = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), owner, Default::default(), Default::default());
    e.UpdateWith(owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    assert!(e.Diagnostics().is_empty(), "{:?}", e.Diagnostics());
}
fn parse(id: P, text: &str) -> Vec<values::PropertyValue> {
    ParseProperty(
        id,
        &String::from(text),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap()
}
#[test]
fn row_and_bidirectional_rule_lists_write_only_source_computed_style_fields() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=p style='column-rule:7px double green;row-rule:red solid 0.5px,thin dashed rgb(0,0,255)'><div id=c style='row-rule:inherit'></div><div id=i style='row-rule:initial'></div><div id=u style='row-rule:unset'></div><div id=r style='row-rule:9px double red;row-rule:dotted'></div></div><div id=both style='rule:2px solid red,4px dashed blue'></div><div id=parts style='rule-color:red,blue;rule-width:2px,4px;rule-style:solid,double'></div><div id=reset style='rule:9px double red;rule:none'></div>",
    );
    update(&mut owner);
    for v in [computed_style(&owner, "p"), computed_style(&owner, "c")] {
        assert_eq!(v.RowRuleStyle().GetGapDataList().size(), 2);
        assert_eq!(
            v.RowRuleStyle().GetGapDataList().at(0).GetValue(),
            S::kSolid
        );
        assert_eq!(
            v.RowRuleStyle().GetGapDataList().at(1).GetValue(),
            S::kDashed
        );
        assert_eq!(v.RowRuleWidth().GetGapDataList().at(0).GetValue(), 1);
        assert_eq!(v.RowRuleWidth().GetGapDataList().at(1).GetValue(), 1);
        assert!(
            v.RowRuleColor().GetGapDataList().at(1).GetValue()
                == StyleColor::from_color(Color::FromRGB(0, 0, 255))
        );
        assert!(v.MaybeHasGapDecorations());
    }
    assert_eq!(
        computed_style(&owner, "p")
            .ColumnRuleWidth()
            .GetSingleValue(),
        7
    );
    assert_eq!(
        computed_style(&owner, "p")
            .ColumnRuleStyle()
            .GetSingleValue(),
        S::kDouble
    );
    for v in [computed_style(&owner, "i"), computed_style(&owner, "u")] {
        assert_eq!(v.RowRuleWidth().GetSingleValue(), 3);
        assert_eq!(v.RowRuleStyle().GetSingleValue(), S::kNone);
        assert!(v.RowRuleColor().GetSingleValue().IsCurrentColor());
    }
    let r = computed_style(&owner, "r");
    assert_eq!(r.RowRuleWidth().GetSingleValue(), 3);
    assert_eq!(r.RowRuleStyle().GetSingleValue(), S::kDotted);
    assert!(r.RowRuleColor().GetSingleValue().IsCurrentColor());
    for v in [
        computed_style(&owner, "both"),
        computed_style(&owner, "parts"),
    ] {
        assert_eq!(v.ColumnRuleWidth().GetGapDataList().at(1).GetValue(), 4);
        assert_eq!(v.RowRuleWidth().GetGapDataList().at(1).GetValue(), 4);
        assert!(
            v.RowRuleColor().GetGapDataList().at(0).GetValue()
                == v.ColumnRuleColor().GetGapDataList().at(0).GetValue()
        );
        assert!(
            v.RowRuleColor().GetGapDataList().at(1).GetValue()
                == v.ColumnRuleColor().GetGapDataList().at(1).GetValue()
        );
    }
    assert_eq!(
        computed_style(&owner, "parts")
            .RowRuleStyle()
            .GetGapDataList()
            .at(1)
            .GetValue(),
        S::kDouble
    );
    let reset = computed_style(&owner, "reset");
    assert_eq!(reset.ColumnRuleWidth().GetSingleValue(), 3);
    assert_eq!(reset.RowRuleWidth().GetSingleValue(), 3);
    assert_eq!(reset.ColumnRuleStyle().GetSingleValue(), S::kNone);
    assert_eq!(reset.RowRuleStyle().GetSingleValue(), S::kNone);
    assert!(reset.ColumnRuleColor().GetSingleValue().IsCurrentColor());
    assert!(reset.RowRuleColor().GetSingleValue().IsCurrentColor());
}
#[test]
fn bidirectional_rule_expansion_and_css_wide_preserve_all_six_longhands() {
    let _heap = foundation::LayoutHeapScope::new();
    let expanded = parse(P::kRule, "solid");
    assert_eq!(expanded.len(), 6);
    assert_eq!(
        expanded.iter().map(|v| v.PropertyID()).collect::<Vec<_>>(),
        vec![
            P::kColumnRuleWidth,
            P::kColumnRuleStyle,
            P::kColumnRuleColor,
            P::kRowRuleWidth,
            P::kRowRuleStyle,
            P::kRowRuleColor
        ]
    );
    for (index, value) in expanded.iter().enumerate() {
        assert_eq!(
            value.ShorthandID(),
            if index < 3 {
                P::kColumnRule
            } else {
                P::kRowRule
            }
        );
        assert!(!value.IsImplicit());
    }
    for (id, text) in [
        (P::kRuleColor, "red,blue"),
        (P::kRuleWidth, "thin,4px"),
        (P::kRuleStyle, "solid,double"),
    ] {
        let list = parse(id, text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].Value().CssText(), list[1].Value().CssText());
        assert!(
            matches!(list[0].Value().Payload(),CSSValuePayload::kValueListClass(l) if l.separator==values::ListSeparator::Comma&&l.values.len()==2)
        );
    }
    for id in [
        P::kRowRule,
        P::kRule,
        P::kRuleColor,
        P::kRuleStyle,
        P::kRuleWidth,
    ] {
        for wide in ["initial", "inherit", "unset", "revert", "revert-layer"] {
            assert_eq!(
                parse(id, wide).len(),
                if id == P::kRule {
                    6
                } else if id == P::kRowRule {
                    3
                } else {
                    2
                }
            );
        }
    }
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=p style='rule:5px ridge blue'><div id=c style='rule:inherit'></div><div id=i style='rule:initial'></div><div id=u style='rule:unset'></div><div id=parts style='rule-color:inherit;rule-width:inherit;rule-style:inherit'></div></div>",
    );
    update(&mut owner);
    for v in [computed_style(&owner, "c"), computed_style(&owner, "parts")] {
        assert_eq!(v.RowRuleWidth().GetSingleValue(), 5);
        assert_eq!(v.ColumnRuleWidth().GetSingleValue(), 5);
        assert_eq!(v.RowRuleStyle().GetSingleValue(), S::kRidge);
        assert_eq!(v.ColumnRuleStyle().GetSingleValue(), S::kRidge);
        assert!(
            v.RowRuleColor().GetSingleValue() == StyleColor::from_color(Color::FromRGB(0, 0, 255))
        );
    }
    for v in [computed_style(&owner, "i"), computed_style(&owner, "u")] {
        assert_eq!(v.RowRuleWidth().GetSingleValue(), 3);
        assert_eq!(v.ColumnRuleWidth().GetSingleValue(), 3);
        assert_eq!(v.RowRuleStyle().GetSingleValue(), S::kNone);
        assert_eq!(v.ColumnRuleStyle().GetSingleValue(), S::kNone);
    }
}
#[test]
fn row_rule_invalid_repeat_and_computed_style_context_boundaries_remain_typed() {
    let _heap = foundation::LayoutHeapScope::new();
    for (id, text) in [
        (P::kRowRuleWidth, "-1px"),
        (P::kRuleWidth, "20%"),
        (P::kRuleStyle, "solid dashed"),
        (P::kRowRule, "solid dashed"),
        (P::kRule, "red blue"),
        (P::kRuleColor, "no-such-color"),
    ] {
        assert!(ParseProperty(
            id,
            &String::from(text),
            false,
            CSSParserMode::kHTMLStandardMode
        )
        .is_err());
    }
    for (id, text) in [
        (P::kRule, "repeat(0, solid)"),
        (P::kRowRule, "repeat(1.2, solid)"),
        (P::kRowRule, "repeat(2,)"),
        (P::kRule, "repeat(2, repeat(auto, solid))"),
        (P::kRule, "repeat(auto, solid), repeat(auto, dashed)"),
        (P::kRowRuleWidth, "repeat(2, solid)"),
        (P::kRuleColor, "repeat(2, solid)"),
        (P::kRuleStyle, "repeat(2, solid,)"),
    ] {
        let error = ParseProperty(
            id,
            &String::from(text),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .err()
        .unwrap();
        assert_eq!(error.kind, PropertyParseErrorKind::Invalid, "{id:?} {text}");
    }
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    let mut b = ComputedStyleBuilder::from_style(initial);
    b.SetEffectiveZoom(2.0);
    let media = MediaValuesCachedData::default();
    style::resolver::style_builder::Apply(
        P::kRowRuleWidth,
        &mut b,
        None,
        &values::wide(V::kInitial).unwrap(),
        16.0,
        &media,
    )
    .unwrap();
    assert_eq!(b.RowRuleWidth().GetSingleValue(), 6);
    b.SetInsideLink(EInsideLink::kInsideUnvisitedLink);
    let colors = parse(P::kRowRuleColor, "red,blue");
    style::resolver::style_builder::Apply(
        P::kRowRuleColor,
        &mut b,
        None,
        colors[0].Value(),
        16.0,
        &media,
    )
    .unwrap();
    assert!(b.RowRuleColor().GetSingleValue().IsCurrentColor());
    let repeated = parse(P::kRowRuleColor, "repeat(auto, red)");
    style::resolver::style_builder::Apply(
        P::kRowRuleColor,
        &mut b,
        None,
        repeated[0].Value(),
        16.0,
        &media,
    )
    .unwrap();
    assert!(b.RowRuleColor().GetSingleValue().IsCurrentColor());
    let parent = unsafe { &*b.TakeStyle() };
    let mut child = ComputedStyleBuilder::from_style(initial);
    assert!(style::resolver::style_builder::Apply(
        P::kRowRuleWidth,
        &mut child,
        Some(parent),
        &values::wide(V::kInherit).unwrap(),
        16.0,
        &media
    )
    .is_err());
}

use style::testing::StyleEngineTesting as _;

#[test]
fn bidirectional_gap_rule_readback_uses_the_shared_numeric_cache() {
    use style::css_computed_style_declaration::CSSComputedStyleDeclaration;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=cached style='rule:repeat(255, solid)'></div>
         <div id=uncached style='rule:repeat(256, solid)'></div>",
    );
    update(&mut owner);
    // Blink css_repeat_value.cc:48-50 compares count identity, and
    // css_value_pool.h:61 caches numeric values through 255.
    for (id, count) in [("cached", 255), ("uncached", 256)] {
        let style = computed_style(&owner, id);
        let css = CSSComputedStyleDeclaration::new(Some(style), Default::default());
        let row = css.GetPropertyValue(P::kRowRule, None);
        assert_eq!(row, format!("repeat({count}, 3px solid rgb(0, 0, 0))"));
        assert_eq!(row, css.GetPropertyValue(P::kColumnRule, None));
        assert_eq!(css.GetPropertyValue(P::kRule, None).is_empty(), count > 255);
        assert_eq!(
            css.GetPropertyValue(P::kRuleStyle, None).is_empty(),
            count > 255
        );
    }
}

#[test]
fn repeated_rules_retain_patterns_until_the_gap_count_is_known() {
    use layout_style::style::gap_data_list::{GapDataListIterator, GapDataListValueAccessor};
    use style::css_computed_style_declaration::CSSComputedStyleDeclaration;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=p style='rule:repeat(calc(1.5), 1px solid red), repeat(auto, 2px dashed green, 3px solid blue), 4px solid black'>
           <div id=c style='rule:inherit'></div>
         </div>
         <div id=huge style='row-rule-width:repeat(2147483647, 2px, 3px, 4px), repeat(4, 7px)'></div>
         <div id=auto style='rule-width:repeat(auto, 2px);row-rule-style:repeat(calc(-1), dotted)'></div>",
    );
    update(&mut owner);
    for style in [computed_style(&owner, "p"), computed_style(&owner, "c")] {
        let css = CSSComputedStyleDeclaration::new(Some(style), Default::default());
        assert_eq!(
            css.GetPropertyValue(P::kRuleWidth, None),
            "repeat(2, 1px), repeat(auto, 2px, 3px), 4px"
        );
        let both = css.GetPropertyValue(P::kRule, None);
        assert!(
            both.starts_with("repeat(2, 1px solid rgb(255, 0, 0))"),
            "{both}"
        );
        assert_eq!(both, css.GetPropertyValue(P::kRowRule, None));
        assert_eq!(both, css.GetPropertyValue(P::kColumnRule, None));
        for widths in [style.RowRuleWidth(), style.ColumnRuleWidth()] {
            let list = widths.GetGapDataList();
            assert_eq!(list.size(), 3);
            assert_eq!(list.at(0).GetValueRepeater().RepeatCount(), 2);
            assert!(list.at(1).GetValueRepeater().IsAutoRepeater());
            for expected in [&[1, 1, 2, 3, 2, 4][..], &[1, 1, 4], &[1]] {
                let count = expected.len() as u32;
                let mut cursor = GapDataListIterator::new(list, count);
                let lookup = GapDataListValueAccessor::new(list, count);
                for (i, &value) in expected.iter().enumerate() {
                    assert_eq!(cursor.Next(), value);
                    assert_eq!(lookup.ValueAt(i as u32), value);
                }
                assert!(!cursor.HasNext());
            }
        }
    }
    let huge = computed_style(&owner, "huge")
        .RowRuleWidth()
        .GetGapDataList();
    assert_eq!(huge.size(), 2);
    let lookup = GapDataListValueAccessor::new(huge, 5);
    assert_eq!(lookup.ValueAt(4), 3);
    let auto = computed_style(&owner, "auto");
    assert!(!GapDataListIterator::new(auto.RowRuleWidth().GetGapDataList(), 0).HasNext());
    let css = CSSComputedStyleDeclaration::new(Some(auto), Default::default());
    assert_eq!(
        css.GetPropertyValue(P::kRowRuleStyle, None),
        "repeat(1, dotted)"
    );
    assert!(css.GetPropertyValue(P::kRuleStyle, None).is_empty());
}
