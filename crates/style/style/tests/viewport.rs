use style_parser::css_value::ValueRef;
use foundation::{String as CSSString};
use style_values::{CSSPropertyID as P};
use foundation::{Length};
use layout_style::style::{
    computed_style::{ComputedStyle, ComputedStyleBuilder},
    page_size_type::PageSizeType,
};
use style::{
    css_value::CSSValuePayload,
    media_queries::MediaValuesCachedData,
    parser::{
        css_parser_mode::CSSParserMode,
        property_parser::{ParseProperty, PropertyParseErrorKind},
    },
    resolver::style_builder::Apply,
    StyleEngine,
};
fn parse(id: P, text: &str) -> ValueRef {
    ParseProperty(
        id,
        &CSSString::from(text),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap()
    .remove(0)
    .ValueRef()
}
fn media() -> MediaValuesCachedData {
    MediaValuesCachedData {
        em_size: 16.,
        media_type: CSSString::from("screen"),
        viewport_width: 800.,
        viewport_height: 600.,
        large_viewport_width: 800.,
        large_viewport_height: 600.,
        ..Default::default()
    }
}
fn computed_style<'a>(owner: &'a dom::DOM, id: &str) -> &'a ComputedStyle {
    let doc = owner.GetDocument();
    let node = (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == id)
        })
        .unwrap();
    unsafe {
        &*doc
            .ResolvedStyleFor(node)
            .unwrap()
            .computed_style_owner
            .Get()
    }
}

#[test]
fn media_query_diff_invalidates_repeated_selector_buckets_in_both_directions() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>.a,.b,.c{width:40px}@media(max-width:800px){
         .a{width:80px}.a{height:10px}
         .b{width:80px}.b{height:10px}
         .c{width:80px}.c{height:10px}}
         </style><div id=a class=a></div><div id=b class=b></div><div id=c class=c></div>",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    for (viewport, expected) in [(1280., 40.), (600., 80.), (1280., 40.)] {
        let mut environment = media();
        environment.viewport_width = viewport;
        environment.large_viewport_width = viewport;
        engine.UpdateWith(&mut owner, &environment, &[]).unwrap();
        for id in ["a", "b", "c"] {
            assert_eq!(
                computed_style(&owner, id).Width().Pixels(),
                expected,
                "selector .{id} at viewport {viewport}"
            );
        }
    }
}

#[test]
fn html_language_hints_set_inherit_and_reset_the_font_locale() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<!doctype html><html lang="de"><body>
        <div id="inherited"></div>
        <span lang="fr-CH" id="local"><i id="child"></i></span>
        <div lang="" id="reset"></div>
        <div lang="fr" style="-webkit-locale:'ja'" id="override"></div></body></html>"#,
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    for (id, locale) in [
        ("inherited", "de"),
        ("local", "fr-ch"),
        ("child", "fr-ch"),
        ("override", "ja"),
    ] {
        let style = computed_style(&owner, id);
        assert_eq!(style.Locale().Utf8().to_ascii_lowercase(), locale, "{id}");
        assert!(!style.GetFontDescription().Locale().is_null());
    }
    assert!(computed_style(&owner, "reset").GetFontDescription().Locale().is_null());
}

#[test]
fn clip_rect_and_page_locale_reach_computed_style_cascade_with_css_wide() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=p><i id=c></i><i id=r></i><i id=u></i><i id=bad></i></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#p{clip:rect(-1px, auto, 3em, calc(2px + 4px));page:ChapterCase;-webkit-locale:'fr-CA';object-view-box:none;zoom:0%} #c{clip:inherit;page:inherit;-webkit-locale:inherit;object-view-box:inherit;zoom:inherit} #r{clip:initial;page:initial;-webkit-locale:initial;object-view-box:initial;zoom:initial} #u{clip:unset;page:unset;-webkit-locale:unset;object-view-box:unset;zoom:unset} #bad{clip:rect(1px 2px 3px 4px);clip:rect(1px,2px 3px,4px);page:SavedName;page:default;-webkit-locale:'ja-JP';-webkit-locale:ja;zoom:100%;zoom:-1}"));
    let sheet = style::parsed_style_sheet::ParseStyleSheet(
        &CSSString::from(
            "@page ChapterCase { size: a4 landscape; @top-left { content: open-quote } }",
        ),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(sheet.diagnostics.is_empty(), "{:?}", sheet.diagnostics);
    assert!(sheet.rules.is_empty());
    assert_eq!(sheet.contents.RuleCount(), 1);
    assert!(sheet.contents.RuleAt(0).IsPageRule());
    owner.GetDocumentMut().AppendStyleSheet(
        style::style_sheet_projection::ProjectStyleSheet(&sheet),
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let p = computed_style(&owner, "p");
    assert!(!p.HasAutoClip());
    assert_eq!(p.Clip().Top(), &Length::Fixed(-1));
    assert!(p.Clip().Right().IsAuto());
    assert_eq!(p.Clip().Bottom(), &Length::Fixed(48));
    assert_eq!(p.Clip().Left(), &Length::Fixed(6));
    assert_eq!(p.Page().Utf8(), "ChapterCase");
    assert_eq!(p.Locale().Utf8().to_ascii_lowercase(), "fr-ca");
    assert!(!p.GetFontDescription().Locale().is_null());
    let c = computed_style(&owner, "c");
    assert_eq!(c.Clip(), p.Clip());
    assert_eq!(c.Page(), p.Page());
    assert_eq!(
        c.GetFontDescription().Locale(),
        p.GetFontDescription().Locale()
    );
    for id in ["r", "u"] {
        let style = computed_style(&owner, id);
        assert!(style.HasAutoClip());
        assert!(style.Page().IsNull());
        if id == "r" {
            assert!(style.GetFontDescription().Locale().is_null());
        } else {
            assert_eq!(
                style.GetFontDescription().Locale(),
                p.GetFontDescription().Locale()
            );
        }
    }
    assert_eq!(computed_style(&owner, "p").Zoom(), 1.);
    assert_eq!(computed_style(&owner, "p").EffectiveZoom(), 1.);
    assert_eq!(computed_style(&owner, "c").Zoom(), 1.);
    assert_eq!(computed_style(&owner, "c").EffectiveZoom(), 1.);
    for id in ["r", "u", "bad"] {
        let style = computed_style(&owner, id);
        assert_eq!(style.Zoom(), 1.);
        assert_eq!(style.EffectiveZoom(), 1.);
        assert!(style.ObjectViewBox().is_none());
    }
    let bad = computed_style(&owner, "bad");
    assert_eq!(bad.Clip().Top(), &Length::Fixed(1));
    assert_eq!(bad.Clip().Right(), &Length::Fixed(2));
    assert_eq!(bad.Page().Utf8(), "SavedName");
    assert_eq!(bad.Locale().Utf8().to_ascii_lowercase(), "ja-jp");
}

#[test]
fn page_size_typed_values_convert_to_computed_style_unzoomed_dimensions() {
    let _heap = foundation::LayoutHeapScope::new();
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    let mut b = ComputedStyleBuilder::from_style(initial);
    let mut font = b.GetFontDescription().clone();
    font.SetSpecifiedSize(16.);
    font.SetComputedSize(32.);
    b.StageFontDescription(font);
    b.SetEffectiveZoom(2.);
    for (text, kind, width, height) in [
        ("letter landscape", PageSizeType::kFixed, 1056., 816.),
        ("portrait legal", PageSizeType::kFixed, 816., 1344.),
        ("ledger", PageSizeType::kFixed, 1056., 1632.),
        ("2em 1in", PageSizeType::kFixed, 32., 96.),
        ("calc(1in + 1in)", PageSizeType::kFixed, 192., 192.),
        ("auto", PageSizeType::kAuto, 0., 0.),
        ("landscape", PageSizeType::kLandscape, 0., 0.),
        ("portrait", PageSizeType::kPortrait, 0., 0.),
    ] {
        Apply(
            P::kSize,
            &mut b,
            None,
            &parse(P::kSize, text),
            16.,
            &media(),
        )
        .unwrap();
        assert_eq!(b.GetPageSizeType(), kind, "{text}");
        assert_eq!(b.PageSize().width(), width, "{text}");
        assert_eq!(b.PageSize().height(), height, "{text}");
    }
    for (text, mm_width, mm_height) in [
        ("a3", 297., 420.),
        ("a4", 210., 297.),
        ("a5", 148., 210.),
        ("b4", 250., 353.),
        ("b5", 176., 250.),
        ("jis-b4", 257., 364.),
        ("jis-b5", 182., 257.),
    ] {
        Apply(
            P::kSize,
            &mut b,
            None,
            &parse(P::kSize, text),
            16.,
            &media(),
        )
        .unwrap();
        assert_eq!(
            b.PageSize().width(),
            (mm_width * ((96.0f64 / 2.54) / 10.0)) as f32
        );
        assert_eq!(
            b.PageSize().height(),
            (mm_height * ((96.0f64 / 2.54) / 10.0)) as f32
        );
    }
    assert_eq!(parse(P::kSize, "portrait A4").CssText().Utf8(), "a4");
    assert_eq!(
        parse(P::kSize, "landscape A4").CssText().Utf8(),
        "a4 landscape"
    );
    let saved = b.PageSize().clone();
    let kind = b.GetPageSizeType();
    let mut parent_builder = ComputedStyleBuilder::from_style(initial);
    let parent = unsafe { &*parent_builder.TakeStyle() };
    for wide in ["initial", "inherit", "unset"] {
        Apply(
            P::kSize,
            &mut b,
            Some(parent),
            &parse(P::kSize, wide),
            16.,
            &media(),
        )
        .unwrap();
        assert_eq!(b.GetPageSizeType(), kind);
        assert_eq!(b.PageSize(), &saved);
    }
    // Size's Chromium ApplyInitial/ApplyInherit are genuinely empty methods.
}

#[test]
fn zoom_updates_effective_zoom_and_font_metrics_and_clip_keeps_typed_quad() {
    let _heap = foundation::LayoutHeapScope::new();
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    let mut b = ComputedStyleBuilder::from_style(initial);
    for text in [
        "normal",
        "1",
        "100%",
        "0",
        "0%",
        "calc(100%)",
        "calc(1 + 0)",
        "calc(-1)",
    ] {
        Apply(
            P::kZoom,
            &mut b,
            None,
            &parse(P::kZoom, text),
            16.,
            &media(),
        )
        .unwrap();
        assert_eq!(b.Zoom(), 1.);
        assert_eq!(b.EffectiveZoom(), 1.);
    }
    for (text, expected) in [
        ("2", 2.),
        ("50%", 0.5),
        ("calc(2)", 2.),
        ("calc(200%)", 2.),
        ("min(calc(100vw / 1000px), calc(300px / 1000px))", 0.3),
    ] {
        Apply(
            P::kZoom,
            &mut b,
            None,
            &parse(P::kZoom, text),
            16.,
            &media(),
        )
        .unwrap();
        assert_eq!(b.Zoom(), expected, "{text}");
        assert_eq!(b.EffectiveZoom(), expected, "{text}");
        assert_eq!(
            b.GetFontDescription().ComputedSize(),
            b.GetFontDescription().SpecifiedSize() * expected,
            "{text}"
        );
    }
    let value = parse(P::kClip, "rect(1px auto -3px 4px)");
    let CSSValuePayload::kQuadClass(rect) = value.Payload() else {
        panic!("typed quad required")
    };
    assert_eq!(rect.sides.len(), 4);
    assert_eq!(value.CssText().Utf8(), "rect(1px, auto, -3px, 4px)");
    b.SetEffectiveZoom(2.);
    Apply(P::kClip, &mut b, None, &value, 16., &media()).unwrap();
    assert_eq!(b.Clip().Top(), &Length::Fixed(2));
    assert_eq!(b.Clip().Bottom(), &Length::Fixed(-6));
    for (text, class) in [
        ("inset(1px 2px)", "inset"),
        ("rect(1px auto 20px 3px)", "rect"),
        ("xywh(1px 2px 30px 40px)", "xywh"),
    ] {
        let value = parse(P::kObjectViewBox, text);
        match (class, value.Payload()) {
            ("inset", CSSValuePayload::kBasicShapeInsetClass(_))
            | ("rect", CSSValuePayload::kBasicShapeRectClass(_))
            | ("xywh", CSSValuePayload::kBasicShapeXYWHClass(_)) => {}
            _ => panic!("typed object-view-box shape required for {text}"),
        }
        Apply(P::kObjectViewBox, &mut b, None, &value, 16., &media()).unwrap();
        assert!(b.ObjectViewBox().is_some(), "{text}");
    }
    let parent = unsafe { &*b.TakeStyle() };
    let mut child = ComputedStyleBuilder::from_style(initial);
    child.SetEffectiveZoom(1.0);
    Apply(
        P::kObjectViewBox,
        &mut child,
        Some(parent),
        &parse(P::kObjectViewBox, "inherit"),
        16.,
        &media(),
    )
    .unwrap();
    assert!(child.ObjectViewBox().is_some());
}

#[test]
fn viewport_grammar_invalid_values_and_quirks_are_precise() {
    for (id, text) in [
        (P::kZoom, "reset"),
        (P::kZoom, "auto"),
        (P::kZoom, "-1"),
        (P::kZoom, "-10%"),
        (P::kZoom, "1px"),
        (P::kClip, "rect(1px 2px 3px)"),
        (P::kClip, "rect(1px,2px 3px,4px)"),
        (P::kClip, "rect(1%,2px,3px,4px)"),
        (P::kClip, "rect(1,2,3,4)"),
        (P::kSize, "-1px"),
        (P::kSize, "100%"),
        (P::kSize, "letter legal"),
        (P::kSize, "auto landscape"),
        (P::kSize, "a4 portrait landscape"),
        (P::kPageOrientation, "landscape"),
        (P::kPageOrientation, "rotate(90deg)"),
        (P::kPageOrientation, "rotate-left rotate-right"),
        (P::kPage, "default"),
        (P::kPage, "ident(Chapter)"),
        (P::kPage, "'Chapter'"),
        (P::kPage, "two names"),
        (P::kWebkitLocale, "en-US"),
        (P::kWebkitLocale, "'en' 'fr'"),
        (P::kObjectViewBox, "polygon(0 0,1px 1px,0 1px)"),
        (P::kObjectViewBox, "circle(2px)"),
        (P::kObjectViewBox, "xywh(0 0 -1px 2px)"),
    ] {
        assert_eq!(
            ParseProperty(
                id,
                &CSSString::from(text),
                false,
                CSSParserMode::kHTMLStandardMode
            )
            .err()
            .unwrap()
            .kind,
            PropertyParseErrorKind::Invalid,
            "{id:?}: {text}"
        );
    }
    let quirky = ParseProperty(
        P::kClip,
        &CSSString::from("rect(1 2 3 4)"),
        false,
        CSSParserMode::kHTMLQuirksMode,
    )
    .unwrap();
    assert_eq!(
        quirky[0].ValueRef().CssText().Utf8(),
        "rect(1px, 2px, 3px, 4px)"
    );
}

use style::testing::StyleEngineTesting as _;
