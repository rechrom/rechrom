use crate::testing::StyleEngineTesting as _;
use crate::{
    media_queries::MediaValuesCachedData, ParseCSS, ParseUserAgentCSSWithRole, StyleEngine,
};
use cssom::css_style_sheet::CSSUserAgentStyleSheetRole;
use dom::persistent_document::{DOMAttribute, DOMNamespace};
use foundation::Length;
use layout_style::style::computed_style::ComputedStyle;

fn node(owner: &dom::DOM, id: &str) -> usize {
    let doc = owner.GetDocument();
    (0..doc.NodeCount())
        .find(|&i| {
            doc.Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == id)
        })
        .unwrap()
}
fn computed_style<'a>(owner: &'a dom::DOM, id: &str) -> &'a ComputedStyle {
    unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(node(owner, id))
            .unwrap()
            .computed_style_owner
            .Get()
    }
}

#[test]
fn svg_hints_survive_production_inheritance_cascade_and_mutation() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r##"<!doctype html><svg fill="none" color="#123456">
        <g id="group" stroke="currentColor" stroke-width="2">
            <path id="inherited" d="M0 0L10 10"/>
            <path id="author" fill="red" stroke-width="3" style="stroke-width:5"/>
            <path id="invalid" fill="red;stroke:blue"/>
            <path id="namespaced"/>
        </g></svg><div id="html" fill="red"></div>"##,
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#author { fill:blue; stroke-width:4 }"));
    let namespaced = node(&owner, "namespaced");
    owner.GetDocumentMut().SetAttribute(
        namespaced,
        DOMAttribute {
            namespace_uri: "urn:test".into(),
            prefix: "other".into(),
            local_name: "fill".into(),
            value: "red".into(),
        },
    );
    let ua = vec![
        ParseUserAgentCSSWithRole(
            "html,body,div { display:block }",
            CSSUserAgentStyleSheetRole::kHTML,
        ),
        ParseUserAgentCSSWithRole("svg { display:inline }", CSSUserAgentStyleSheetRole::kSVG),
    ];
    let media = MediaValuesCachedData {
        media_type: foundation::String::from("screen"),
        em_size: 16.0,
        viewport_width: 800.0,
        viewport_height: 600.0,
        ..Default::default()
    };
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media, &ua).unwrap();
    assert!(computed_style(&owner, "inherited").FillPaint().IsNone());
    assert!(computed_style(&owner, "inherited")
        .StrokePaint()
        .HasCurrentColor());
    assert_eq!(
        computed_style(&owner, "inherited").StrokeWidth().length(),
        &Length::Fixed(2)
    );
    assert_eq!(
        computed_style(&owner, "inherited")
            .Color()
            .GetColor()
            .Param0(),
        0x12 as f32
    );
    assert_eq!(
        computed_style(&owner, "author")
            .FillPaint()
            .GetColor()
            .GetColor()
            .Param2(),
        255.0
    );
    assert_eq!(
        computed_style(&owner, "author").StrokeWidth().length(),
        &Length::Fixed(5)
    );
    assert!(computed_style(&owner, "invalid").FillPaint().IsNone());
    assert!(computed_style(&owner, "invalid")
        .StrokePaint()
        .HasCurrentColor());
    assert!(computed_style(&owner, "namespaced").FillPaint().IsNone());
    assert_eq!(
        owner.GetDocument().Node(node(&owner, "html")).Namespace(),
        DOMNamespace::kHTML
    );
    assert_eq!(
        computed_style(&owner, "html")
            .FillPaint()
            .GetColor()
            .GetColor()
            .Param0(),
        0.0
    );
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 8, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    let group = node(&owner, "group");
    owner.GetDocumentMut().SetAttribute(
        group,
        DOMAttribute {
            local_name: "stroke-width".into(),
            value: "7".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media, &ua).unwrap();
    assert_eq!(
        computed_style(&owner, "inherited").StrokeWidth().length(),
        &Length::Fixed(7)
    );
    assert_eq!(
        computed_style(&owner, "author").StrokeWidth().length(),
        &Length::Fixed(5)
    );
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(group, "stroke-width");
    engine.UpdateWith(&mut owner, &media, &ua).unwrap();
    assert_eq!(
        computed_style(&owner, "inherited").StrokeWidth().length(),
        &Length::Fixed(1)
    );
}

#[test]
fn svg_geometry_hints_reach_computed_style_cascade_without_overriding_css_auto_or_zero() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<svg id=root width=100 height=80>\
         <rect id=rect x=3 y=4 width=20 height=30 rx=5 ry=6 />\
         <rect id=auto width=20 height=30 rx=5 style='width:auto;height:0;rx:auto'/>\
         <rect id=zero x=3 y=4 width=20 height=30 />\
         <circle id=circle cx=25% cy=7 r=8 />\
         <ellipse id=ellipse cx=9 cy=10 rx=11 ry=12 />\
         <use id=use x=13 y=14 width=99 height=99 />\
         </svg>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#zero { x:0; y:0; width:0; height:auto }"));
    let media = crate::media_queries::MediaValuesCachedData {
        media_type: foundation::String::from("screen"),
        viewport_width: 800.,
        viewport_height: 600.,
        em_size: 16.,
        ..Default::default()
    };
    let mut engine = crate::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media, &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    assert_eq!(computed_style(&owner, "root").Width(), &Length::Fixed(100));
    assert_eq!(computed_style(&owner, "root").Height(), &Length::Fixed(80));
    let rect = computed_style(&owner, "rect");
    assert_eq!(rect.X(), &Length::Fixed(3));
    assert_eq!(rect.Y(), &Length::Fixed(4));
    assert_eq!(rect.Width(), &Length::Fixed(20));
    assert_eq!(rect.Height(), &Length::Fixed(30));
    assert_eq!(rect.Rx(), &Length::Fixed(5));
    assert_eq!(rect.Ry(), &Length::Fixed(6));
    let auto = computed_style(&owner, "auto");
    assert!(auto.Width().IsAuto());
    assert_eq!(auto.Height(), &Length::Fixed(0));
    assert!(auto.Rx().IsAuto());
    let zero = computed_style(&owner, "zero");
    assert_eq!(zero.X(), &Length::Fixed(0));
    assert_eq!(zero.Y(), &Length::Fixed(0));
    assert_eq!(zero.Width(), &Length::Fixed(0));
    assert!(zero.Height().IsAuto());
    assert_eq!(computed_style(&owner, "circle").Cx(), &Length::Percent(25.));
    assert_eq!(computed_style(&owner, "circle").Cy(), &Length::Fixed(7));
    assert_eq!(computed_style(&owner, "circle").R(), &Length::Fixed(8));
    assert_eq!(computed_style(&owner, "ellipse").Cx(), &Length::Fixed(9));
    assert_eq!(computed_style(&owner, "ellipse").Cy(), &Length::Fixed(10));
    assert_eq!(computed_style(&owner, "ellipse").Rx(), &Length::Fixed(11));
    assert_eq!(computed_style(&owner, "ellipse").Ry(), &Length::Fixed(12));
    assert_eq!(computed_style(&owner, "use").X(), &Length::Fixed(13));
    assert_eq!(computed_style(&owner, "use").Y(), &Length::Fixed(14));
    assert!(computed_style(&owner, "use").Width().IsAuto());
}
