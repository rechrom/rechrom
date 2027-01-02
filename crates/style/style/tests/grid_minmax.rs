//! Source-aligned minmax grammar and computed style track values through production Style.
use style_values::CSSPropertyID as P;
use style::css_value::CSSValuePayload;
use style::parser::{
    css_parser_mode::CSSParserMode,
    property_parser::{ParseProperty, PropertyParseErrorKind},
};
use style::{media_queries::MediaValuesCachedData, StyleEngine};

#[test]
fn minmax_parser_accepts_breadths_and_retains_typed_function_arguments() {
    for property in [
        P::kGridTemplateColumns,
        P::kGridTemplateRows,
        P::kGridAutoColumns,
        P::kGridAutoRows,
    ] {
        for value in [
            "minmax(0,48rem)",
            "minmax(10%,1fr)",
            "minmax(auto,max-content)",
            "minmax(min-content,auto)",
            "minmax(max-content,min-content)",
            "minmax(calc(1px - 2px),max(20px,30%))",
            "minmax(100px,20px)",
            "minmax(0,0fr)",
        ] {
            let parsed = ParseProperty(
                property,
                &foundation::String::from(value),
                false,
                CSSParserMode::kHTMLStandardMode,
            )
            .unwrap_or_else(|e| panic!("{property:?} {value}: {e:?}"));
            let CSSValuePayload::kValueListClass(list) = parsed[0].Value().Payload() else {
                panic!("not a typed track list")
            };
            let CSSValuePayload::kFunctionClass(function) = list.values[0].Payload() else {
                panic!("not a typed function")
            };
            assert_eq!(function.function_id, style_values::CSSValueID::kMinmax);
            assert_eq!(function.arguments.values.len(), 2);
        }
    }
}

#[test]
fn minmax_parser_rejects_flex_minimum_and_nested_or_malformed_functions() {
    for value in [
        "minmax(1fr,20px)",
        "minmax(0fr,1fr)",
        "minmax(-1px,20px)",
        "minmax(0,-1fr)",
        "minmax(0,-5%)",
        "minmax(1,20px)",
        "minmax(0 20px)",
        "minmax(0,)",
        "minmax(,20px)",
        "minmax(0,20px,30px)",
        "minmax(0,minmax(10px,20px))",
        "minmax(fit-content(10px),20px)",
        "minmax(auto,none)",
    ] {
        let error = ParseProperty(
            P::kGridTemplateColumns,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .err()
        .unwrap_or_else(|| panic!("accepted {value}"));
        assert_eq!(error.kind, PropertyParseErrorKind::Invalid, "{value}");
    }
}

#[test]
fn minmax_shorthands_share_the_track_consumer() {
    for (property, value) in [
        (P::kGridTemplate, "minmax(10px,1fr) / minmax(0,40px)"),
        (P::kGridTemplate, "subgrid / 1fr"),
        (P::kGrid, "auto-flow minmax(10px,auto) / minmax(0,1fr)"),
        (P::kGrid, "minmax(0,1fr) / auto-flow minmax(0,20px)"),
    ] {
        ParseProperty(
            property,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap_or_else(|e| panic!("{value}: {e:?}"));
    }
}

#[test]
fn subgrid_parser_and_computed_style_style_retain_the_subgridded_axis() {
    for value in [
        "subgrid",
        "subgrid [content-start] [content-end]",
        "subgrid repeat(2, [a] [b])",
        "subgrid repeat(auto-fill, [a] [b])",
    ] {
        let parsed = ParseProperty(
            P::kGridTemplateColumns,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap_or_else(|e| panic!("{value}: {e:?}"));
        assert_eq!(parsed[0].Value().CssText().Utf8(), value);
    }
    for value in [
        "subgrid 1fr",
        "subgrid none",
        "subgrid repeat(auto-fit, [a])",
        "subgrid repeat(2, 1fr)",
    ] {
        let error = ParseProperty(
            P::kGridTemplateColumns,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .err()
        .unwrap_or_else(|| panic!("accepted {value}"));
        assert_eq!(error.kind, PropertyParseErrorKind::Invalid, "{value}");
    }

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=g style='display:grid;grid-template-columns:subgrid'></div>",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let doc = owner.GetDocument();
    let index = (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|attribute| attribute.value == "g")
        })
        .unwrap();
    let computed_style = unsafe {
        &*doc
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let columns = unsafe { &*computed_style.SpecifiedGridTemplateColumns().Get() };
    assert!(columns.IsSubgriddedAxis());
    assert!(columns.GetTrackList().IsSubgriddedAxis());
}

#[test]
fn minmax_computed_style_values_preserve_math_flex_intrinsic_and_minimum_greater_than_maximum() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner=html_parser::html_parser::ParseHTML("<div id=g style='font-size:16px;grid-template-columns:minmax(calc(1px - 2px),1fr) minmax(min-content,auto) minmax(100px,20px);grid-auto-rows:minmax(10%,2fr);grid-template-rows:minmax(10px,30px)'></div>");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let doc = owner.GetDocument();
    let index = (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == "g")
        })
        .unwrap();
    let computed_style = unsafe {
        &*doc
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let columns = unsafe { &*computed_style.SpecifiedGridTemplateColumns().Get() }.GetTrackList();
    let first = columns.RepeatTrackSize(0, 0);
    assert_eq!(first.MinTrackBreadth().Pixels(), 0.0);
    assert_eq!(first.MaxTrackBreadth().FlexValue(), 1.0);
    let second = columns.RepeatTrackSize(1, 0);
    assert!(second.MinTrackBreadth().IsMinContent());
    assert!(second.MaxTrackBreadth().IsAuto());
    let third = columns.RepeatTrackSize(2, 0);
    assert_eq!(third.MinTrackBreadth().Pixels(), 100.0);
    assert_eq!(third.MaxTrackBreadth().Pixels(), 20.0);
    let auto = computed_style.GridAutoRows().RepeatTrackSize(0, 0);
    assert_eq!(auto.MinTrackBreadth().PercentValue(), 10.0);
    assert_eq!(auto.MaxTrackBreadth().FlexValue(), 2.0);
    assert_eq!(
        unsafe { &*computed_style.SpecifiedGridTemplateRows().Get() }
            .GetTrackList()
            .RepeatTrackSize(0, 0)
            .MaxTrackBreadth()
            .Pixels(),
        30.0
    );
}

#[test]
fn physical_min_height_preserves_min_content_in_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=target style='height:100%;min-height:min-content'></div>",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let doc = owner.GetDocument();
    let index = (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|attribute| attribute.value == "target")
        })
        .unwrap();
    let computed_style = unsafe {
        &*doc
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert!(computed_style.Height().IsPercent());
    assert!(computed_style.MinHeight().IsMinContent());
}

use style::testing::StyleEngineTesting as _;
