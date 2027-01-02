use layout_style::style::computed_style::ComputedStyle;
use style::{
    media_queries::MediaValuesCachedData,
    parser::{
        css_parser_mode::CSSParserMode,
        property_parser::{ParseProperty, PropertyParseErrorKind},
    },
    testing::StyleEngineTesting,
    StyleEngine,
};
use style_values::{CSSPropertyID as P, EDisplay};

// runtime_enabled_features.json5:1641-1643 marks CSSGridLanesLayout experimental.
// Author declarations must stay hidden before CSS-wide or var() expansion.
#[test]
fn style_engine_grid_lanes_exposure_keeps_stable_grid_fields_and_computed_style_defaults() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r#"<style>
        #g { display:block; grid-template-columns:10px 1fr; grid-template-rows:20px;
             grid-template-areas:'a a'; grid-lanes:row 99px 'b';
             grid-lanes-direction:row fill-reverse; grid-lanes-pack:dense }
        </style>
        <div id=g style="--lanes:row 30px; grid-lanes:var(--lanes); grid-lanes:initial;
             grid-lanes-direction:inherit; grid-lanes-pack:unset; flow-tolerance:1px;
             display:grid-lanes">
          <div id=c style="grid-lanes:inherit; display:block; display:inline grid-lanes"></div>
          <div id=legacy style="display:inline-grid; display:inline-grid-lanes"></div>
        </div>"#,
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &MediaValuesCachedData::default(), &[])
        .unwrap();
    // Exposure is checked while parsing, before the declaration reaches
    // the cascade. Check the typed rejection at that boundary.
    for (id, value) in [
        (P::kGridLanes, "var(--lanes)"),
        (P::kGridLanes, "initial"),
        (P::kGridLanesDirection, "inherit"),
        (P::kGridLanesPack, "unset"),
        (P::kFlowTolerance, "1px"),
    ] {
        let error = ParseProperty(
            id,
            &foundation::String::from(value),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .err()
        .expect("experimental grid declaration accepted");
        assert_eq!(error.property, id);
        assert_eq!(error.kind, PropertyParseErrorKind::Unsupported);
    }
    let d = owner.GetDocument();
    let computed_style = |id: &str| {
        let n = (0..d.NodeCount())
            .find(|&n| d.Node(n).FindAttribute("id").is_some_and(|a| a.value == id))
            .unwrap();
        unsafe { &*d.ResolvedStyleFor(n).unwrap().computed_style_owner.Get() }
    };
    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
    let g = computed_style("g");
    assert_eq!(g.Display(), EDisplay::kBlock);
    assert_eq!(computed_style("c").Display(), EDisplay::kBlock);
    assert_eq!(computed_style("legacy").Display(), EDisplay::kInlineGrid);
    let areas = unsafe { &*g.GridTemplateAreas().Get() };
    assert_eq!((areas.row_count, areas.column_count), (1, 2));
    assert!(areas
        .named_areas
        .contains_key(&foundation::String::from("a")));
    let columns = unsafe { &*g.SpecifiedGridTemplateColumns().Get() }.GetTrackList();
    assert_eq!(columns.TrackCountWithoutAutoRepeat(), 2);
    assert_eq!(
        columns.RepeatTrackSize(0, 0).MinTrackBreadth().Pixels(),
        10.
    );
    let rows = unsafe { &*g.SpecifiedGridTemplateRows().Get() }.GetTrackList();
    assert_eq!(rows.RepeatTrackSize(0, 0).MinTrackBreadth().Pixels(), 20.);
    for s in [g, computed_style("c")] {
        assert_eq!(s.GetGridLanesDirection(), initial.GetGridLanesDirection());
        assert_eq!(s.GridLanesPack(), initial.GridLanesPack());
        assert_eq!(s.GetFlowTolerance(), initial.GetFlowTolerance());
    }
    assert!(computed_style("c")
        .SpecifiedGridTemplateColumns()
        .Get()
        .is_null());
}
