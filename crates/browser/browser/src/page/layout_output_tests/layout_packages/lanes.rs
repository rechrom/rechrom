//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm_test.cc.
//! The author CSS gate stays off, even with a concrete engine installed.
mod subgrid;

use super::optional::{enable_grid_lanes, host_page};
use super::*;
use layout::registry::{GridLanesLayoutEngine, IGridLanesLayoutEngine};
use layout_style::style::{
    computed_style::ComputedStyleBuilder,
    flow_tolerance::FlowTolerance,
    grid_lanes_direction::{GridLanesDirection, GridLanesOrientation},
};

impl IGridLanesLayoutEngine for PackageProbe<GridLanesLayoutEngine, GridLanesLayoutEngine> {
    fn OverflowSides(&self, style: &ComputedStyle) -> layout::registry::LogicalBoxSides {
        self.factory.OverflowSides(style)
    }

    fn TrackMetricsForComputedStyle(
        &self,
        result: &LayoutResult,
        direction: GridTrackSizingDirection,
    ) -> Option<GridTrackMetrics> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.factory.TrackMetricsForComputedStyle(result, direction)
    }

    fn AdjustAnchorContainingBlock(
        &self,
        object: &LayoutBox,
        data: LayoutAlgorithmData,
        padding: &LogicalRect,
        query: &LayoutBox,
    ) -> LogicalRect {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.algorithm
            .AdjustAnchorContainingBlock(object, data, padding, query)
    }
}

fn rect(page: &Page, name: &str) -> [f64; 4] {
    let r = geometry(&page.state, id(&page.state, name))[0];
    [r.x, r.y, r.width, r.height]
}

#[test]
fn grid_lanes_measure_place_and_reflow_without_grid() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let lanes = PackageProbe::observe(GridLanesLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(lanes.clone()),
                ..Default::default()
            },
        );
        let html = r#"<!doctype html><style>body{margin:0}#lanes{display:grid-lanes;
            width:max-content;grid-template-columns:40px 20px;gap:4px}</style>
            <div id="lanes"><div style="height:30px"></div><div id="b" style="height:12px"></div>
            <div id="c" style="height:15px"></div><div id="d" style="height:9px"></div></div>"#;
        page.ParseDocumentSource(html).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(lanes.counts(), [0; 3]);

        page.ParseDocumentSource(html).unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let check_tracks = |page: &Page| {
            let _lease = page.LeaseLayoutDocument().unwrap();
            let engine = page.TryGetLayoutEngine().unwrap();
            let query = engine.Query();
            let output = query.Output().unwrap();
            let node = output.Node(id(&page.state, "lanes")).unwrap();
            let reads = lanes.reads.load(Ordering::Relaxed);
            let columns = node
                .GridTracksForComputedStyle(GridTrackSizingDirection::kForColumns)
                .unwrap();
            let rows = node
                .GridTracksForComputedStyle(GridTrackSizingDirection::kForRows)
                .unwrap();
            assert_eq!(columns.sizes, [40., 20.]);
            assert!(rows.sizes.is_empty());
            assert_eq!(lanes.reads.load(Ordering::Relaxed), reads + 2);
        };
        check_tracks(&page);
        assert_eq!(rect(&page, "lanes"), [0., 0., 64., 43.]);
        assert_eq!(rect(&page, "c"), [44., 16., 20., 15.]);
        let clean = lanes.counts();
        assert!(clean.into_iter().all(|n| n > 0));
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(lanes.counts(), clean);

        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "b"),
            name: "style".into(),
            value: "height:64px".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        check_tracks(&page);
        assert_eq!(rect(&page, "lanes"), [0., 0., 64., 77.]);
        assert_eq!(rect(&page, "c"), [0., 34., 40., 15.]);
        assert_eq!(rect(&page, "d"), [44., 68., 20., 9.]);
        assert!(lanes.counts()[2] > clean[2]);
        drop(page);
        assert_eq!(Arc::strong_count(&lanes), 1);
    });
}

#[test]
fn grid_lanes_spans_use_the_highest_occupied_track_and_stable_order() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(r#"<!doctype html><style>body{margin:0}#lanes{
            grid-template-columns:repeat(3,32px);width:max-content;
            gap:5px 3px;padding:6px;border:2px solid}</style><div id="lanes">
            <div id="last" style="height:9px;order:1"></div>
            <div style="height:60px"></div><div style="height:12px"></div>
            <div style="height:23px"></div><div id="span" style="height:14px;grid-column:span 2"></div>
            <div id="fixed" style="height:17px;grid-column:1 / 3"></div></div>"#).unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "lanes"), [0., 0., 118., 98.]);
        assert_eq!(rect(&page, "span"), [43., 36., 67., 14.]);
        assert_eq!(rect(&page, "fixed"), [8., 73., 67., 17.]);
        assert_eq!(rect(&page, "last"), [78., 55., 32., 9.]);
    });
}

#[test]
fn grid_lanes_rows_and_reverse_directions_across_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        for width in ["min-content", "max-content"] {
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>body{{margin:0}}#lanes{{
                grid-template-rows:32px 24px;width:{width};gap:4px;padding:6px 3px}}</style>
                <div id="lanes"><div style="width:18px"></div><div style="width:40px"></div>
                <div style="width:22px"></div><div id="d" style="width:60px"></div></div>"#
            ))
            .unwrap();
            enable_grid_lanes(&mut page, |_| {});
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "lanes"), [0., 0., 110., 72.]);
            assert_eq!(rect(&page, "d"), [47., 42., 60., 24.]);
        }
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{
            grid-template-columns:40px 20px 34px;width:max-content;gap:4px;padding:3px}</style>
            <div id="lanes"><div id="a" style="height:35px"></div><div style="height:18px"></div>
            <div style="height:14px"></div><div style="height:12px"></div>
            <div id="last" style="height:25px"></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |builder| {
            builder.SetGridLanesDirectionOwned(GridLanesDirection::new(
                GridLanesOrientation::kColumn,
                true,
                true,
            ));
            builder
                .SetFlowToleranceOwned(FlowTolerance::from_length(&foundation::Length::Fixed(0)));
        });
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a")[0], 71.);
        assert_eq!(rect(&page, "last")[1], 3.);
    });
}

#[test]
fn grid_lanes_intrinsic_tracks_remeasure_the_whole_automatic_group() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let lanes = PackageProbe::observe(GridLanesLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(lanes.clone()),
                ..Default::default()
            },
        );
        for (axis, property, initial, grown, next) in [
            ("columns", "width", [100., 43.], [156., 43.], [80., 0.]),
            ("rows", "height", [64., 64.], [64., 128.], [0., 66.]),
        ] {
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>body{{margin:0}}#lanes{{
                    width:max-content;grid-template-{axis}:auto auto;gap:4px}}</style>
                <div id="lanes"><div style="width:20px;height:30px"></div>
                <div id="b" style="width:48px;height:12px"></div>
                <div style="width:35px;height:17px"></div>
                <div style="width:12px;height:9px"></div></div>"#
            ))
            .unwrap();
            enable_grid_lanes(&mut page, |_| {});
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "lanes")[2..], initial);
            let clean = lanes.counts();
            let value = if axis == "columns" { 76 } else { 62 };
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "b"),
                name: "style".into(),
                value: format!("width:48px;height:12px;{property}:{value}px").into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "lanes")[2..], grown);
            assert_eq!(rect(&page, "b")[..2], next);
            assert!(lanes.counts()[1] > clean[1]);
            assert!(lanes.counts()[2] > clean[2]);
        }
    });
}

#[test]
fn grid_lanes_intrinsic_auto_fit_changes_count_after_an_item_resize() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{
            grid-template-columns:repeat(auto-fit,auto);width:174px;gap:4px}</style>
            <div id="lanes"><div style="width:31px;height:20px"></div>
            <div id="b" style="width:40px;height:11px"></div>
            <div id="c" style="width:21px;height:18px"></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let initial = rect(&page, "c");
        assert_eq!(initial, [118.65625, 0., 21., 18.]);
        for (width, expected) in [(64, [0., 24., 21., 18.]), (12, initial)] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "b"),
                name: "style".into(),
                value: format!("width:{width}px;height:11px").into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "c"), expected);
        }
    });
}

#[test]
fn grid_lanes_auto_fit_recomputes_flexible_tracks_when_spans_change() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{
            grid-template-columns:repeat(auto-fit,minmax(26px,1fr));width:158px;gap:4px}</style>
            <div id="lanes"><div id="a" style="height:26px"></div>
            <div id="b" style="height:15px"></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a"), [0., 0., 77., 26.]);
        assert_eq!(rect(&page, "b"), [81., 0., 77., 15.]);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "a"),
            name: "style".into(),
            value: "height:26px;grid-column:span 2".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "lanes"), [0., 0., 158., 26.]);
        assert_eq!(rect(&page, "a"), [0., 0., 104., 26.]);
        assert_eq!(rect(&page, "b"), [108., 0., 50., 15.]);
    });
}

fn dense_page(context: &crate::BrowserContext, source: &str) -> Page {
    let mut page = host_page(
        context,
        layout::LayoutOptions {
            grid: None,
            grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
            ..Default::default()
        },
    );
    page.ParseDocumentSource(source).unwrap();
    enable_grid_lanes(&mut page, |builder| {
        builder.SetGridLanesPack(style_values::EGridLanesPack::kDense);
        builder.SetFlowToleranceOwned(FlowTolerance::from_length(&foundation::Length::Fixed(0)));
    });
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
    page
}

fn paint_dense_lanes(context: &crate::BrowserContext, source: &str) -> Vec<u32> {
    paint_lanes(&mut dense_lanes_for_paint(context, source))
}

fn dense_lanes_for_paint(context: &crate::BrowserContext, source: &str) -> Page {
    lanes_for_paint(context, source, None, Default::default(), |builder| {
        builder.SetGridLanesPack(style_values::EGridLanesPack::kDense);
    })
}

fn lanes_for_paint(
    context: &crate::BrowserContext,
    source: &str,
    interaction: Option<crate::InteractionModule>,
    preferences: crate::PagePreferences,
    configure: impl FnOnce(&mut ComputedStyleBuilder),
) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        grid: None,
        grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
        ..Default::default()
    });
    let mut rendering = PageRendering::default_in(
        &context.memory_allocator,
        context.options.fonts.render,
        interaction,
    );
    rendering.initial.SetTestLayout(crate::layout_instances(
        registry.clone(),
        Default::default(),
    ));
    let mut config = PageConfig::new(context, 320., 200., rendering);
    config.preferences = preferences;
    let mut page = Page::new(config).unwrap();
    // Supply the experimental display before the first paint artifact
    // is recorded. ParseDocumentSource would already have painted it.
    page.ParseDocument(source, 16 * 1024, 4096).unwrap();
    enable_grid_lanes(&mut page, configure);
    page
}

fn paint_lanes(page: &mut Page) -> Vec<u32> {
    page.Lifecycle().UpdateFrameIfNeeded().unwrap();
    let mut pixels = vec![0; 320 * 200];
    page.PaintInto(
        320,
        200,
        1.,
        &mut pixels,
        crate::page::PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    pixels
}

fn multicol_lanes(context: &crate::BrowserContext, tracks: &str, children: &str) -> Page {
    multicol_lanes_with_grid(context, tracks, children, None)
}

fn multicol_lanes_with_grid(
    context: &crate::BrowserContext,
    tracks: &str,
    children: &str,
    grid: Option<Arc<dyn IGridLayoutEngine>>,
) -> Page {
    let mut page = host_page(
        context,
        layout::LayoutOptions {
            grid,
            grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
            ..Default::default()
        },
    );
    page.ParseDocumentSource(&format!(
        r#"<!doctype html><style>body{{margin:0}}section{{columns:3;column-gap:12px;
        column-fill:auto;height:60px;width:264px}}
        #lanes{{{tracks};gap:4px}}</style>
        <section id="wrap"><div id="lanes">{children}</div></section>"#,
    ))
    .unwrap();
    enable_grid_lanes(&mut page, |_| {});
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
    foundation::CollectLayoutHeapForTesting();
    page
}

fn pieces(page: &Page, name: &str) -> Vec<[f64; 4]> {
    geometry(&page.state, id(&page.state, name))
        .into_iter()
        .map(|r| [r.x, r.y, r.width, r.height])
        .collect()
}

#[test]
fn grid_lanes_resume_independently_across_columns() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = multicol_lanes(
            &context,
            "grid-template-columns:36px 40px",
            r#"<div id="a" style="height:133px"></div><div id="b" style="height:88px"></div>
            <div id="c" style="height:47px"></div><div id="d" style="height:22px"></div>"#,
        );
        assert_eq!(
            pieces(&page, "a"),
            [
                [0., 0., 36., 60.],
                [92., 0., 36., 60.],
                [184., 0., 36., 13.]
            ]
        );
        assert_eq!(
            pieces(&page, "b"),
            [[40., 0., 40., 60.], [132., 0., 40., 28.]]
        );
        assert_eq!(
            pieces(&page, "c"),
            [[132., 32., 40., 28.], [224., 0., 40., 19.]]
        );
        assert_eq!(pieces(&page, "d"), [[184., 17., 36., 22.]]);
    });
}

#[test]
fn grid_lanes_pass_static_positions_to_the_ancestor_from_their_own_column() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        // The lanes do not establish a containing block. The ancestor
        // needs a static position from each item's fragment, exactly once.
        let mut page = multicol_lanes(
            &context,
            "grid-template-columns:36px 40px",
            r#"<div id="a" style="height:153px"></div>
            <div id="b" style="position:absolute;width:14px;height:10px;align-self:start"></div>
            <div id="c" style="position:absolute;width:14px;height:10px;align-self:center"></div>
            <div id="d" style="position:absolute;width:14px;height:10px;align-self:end"></div>"#,
        );
        let check = |page: &Page, center: [f64; 2], end: [f64; 2]| {
            for (name, [x, y]) in [("b", [0., 0.]), ("c", center), ("d", end)] {
                assert_eq!(pieces(page, name), [[x, y, 14., 10.]], "{name}");
            }
        };
        check(&page, [92., 11.5], [184., 23.]);
        for (height, center, end) in [(35, [0., 12.5], [0., 25.]), (145, [92., 7.5], [184., 15.])] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "a"),
                name: "style".into(),
                value: format!("height:{height}px").into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            check(&page, center, end);
        }
    });
}

#[test]
fn grid_lanes_do_not_restart_a_completed_continuation_before_a_spanner() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = multicol_lanes(
            &context,
            "grid-template-columns:36px 40px",
            r#"<div id="a" style="grid-column:1;height:207px"></div>
            <div id="b" style="grid-column:2;height:79px"></div>
            <div id="c" style="grid-column:1/3;height:18px"></div>
            <div id="d" style="grid-column:2;height:5px"></div>"#,
        );
        // Both items start in the first column. One finishes in the second
        // while the other keeps the spanner waiting until the fourth.
        // The following item makes the second track unfinished too.
        let check = |page: &Page, long: &str| {
            for (name, x, width) in [("a", 0., 36.), ("b", 40., 40.)] {
                let expected = if name == long {
                    vec![
                        [x, 0., width, 60.],
                        [x + 92., 0., width, 60.],
                        [x + 184., 0., width, 60.],
                        [x + 276., 0., width, 27.],
                    ]
                } else {
                    vec![[x, 0., width, 60.], [x + 92., 0., width, 19.]]
                };
                assert_eq!(pieces(page, name), expected, "{name}, long track {long}");
            }
            assert_eq!(pieces(page, "c"), [[276., 31., 80., 18.]]);
            assert_eq!(pieces(page, "d"), [[316., 53., 40., 5.]]);
        };
        check(&page, "a");
        for long in ["b", "a"] {
            for (name, column) in [("a", 1), ("b", 2)] {
                let height = if name == long { 207 } else { 79 };
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, name),
                    name: "style".into(),
                    value: format!("grid-column:{column};height:{height}px").into(),
                    ..Default::default()
                })
                .unwrap();
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            check(&page, long);
        }
    });
}

#[test]
fn grid_lanes_resume_a_spanner_once_before_either_lane_advances() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = multicol_lanes(
            &context,
            "grid-template-columns:36px 40px",
            r#"<div id="a" style="height:93px;grid-column:span 2"></div>
            <div id="b" style="height:19px"></div><div id="c" style="height:31px"></div>"#,
        );
        assert_eq!(
            pieces(&page, "a"),
            [[0., 0., 80., 60.], [92., 0., 80., 33.]]
        );
        assert_eq!(pieces(&page, "b"), [[92., 37., 36., 19.]]);
        assert_eq!(
            pieces(&page, "c"),
            [[132., 37., 40., 23.], [224., 0., 40., 8.]]
        );
    });
}

#[test]
fn grid_lanes_resume_siblings_in_the_same_row_together() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = multicol_lanes(
            &context,
            "grid-template-rows:92px 34px",
            r#"<div id="a" style="width:16px"></div><div id="b" style="width:22px"></div>
            <div id="c" style="width:17px"></div><div id="d" style="width:21px"></div>
            <div id="e" style="width:8px"></div>"#,
        );
        assert_eq!(
            pieces(&page, "a"),
            [[0., 0., 16., 60.], [92., 0., 16., 32.]]
        );
        assert_eq!(
            pieces(&page, "c"),
            [[20., 0., 17., 60.], [112., 0., 17., 32.]]
        );
        assert_eq!(
            pieces(&page, "e"),
            [[41., 0., 8., 60.], [133., 0., 8., 32.]]
        );
        assert_eq!(
            pieces(&page, "b"),
            [[92., 36., 22., 24.], [184., 0., 22., 10.]]
        );
        assert_eq!(
            pieces(&page, "d"),
            [[118., 36., 21., 24.], [210., 0., 21., 10.]]
        );
    });
}

#[test]
fn grid_lanes_resume_the_last_started_row_before_starting_a_later_row() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        // Both items in row one continue through the first two columns.
        // Two empty rows and three gaps put the next occupied row at y=140.
        let mut page = multicol_lanes(
            &context,
            "grid-template-rows:128px repeat(2,0px) 48px",
            r#"<div id="a" style="grid-row:1;width:11px;height:181px"></div>
            <div id="b" style="grid-row:4;width:11px;height:26px"></div>
            <div id="c" style="grid-row:1;width:11px;height:160px"></div>
            <div id="d" style="grid-row:4;width:11px;height:40px"></div>"#,
        );
        let check = |page: &Page| {
            assert_eq!(pieces(page, "b"), [[184., 20., 11., 26.]]);
            assert_eq!(pieces(page, "d"), [[199., 20., 11., 40.]]);
        };
        check(&page);
        for height in [47, 60] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "wrap"),
                name: "style".into(),
                value: format!("height:{height}px"),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            if height == 47 {
                // Only one pixel fits, but both siblings start together.
                assert_eq!(
                    pieces(&page, "b"),
                    [[184., 46., 11., 1.], [276., 0., 11., 25.]]
                );
                assert_eq!(
                    pieces(&page, "d"),
                    [[199., 46., 11., 1.], [291., 0., 11., 39.]]
                );
            } else {
                check(&page);
            }
        }
    });
}

#[test]
fn grid_lanes_empty_rows_do_not_create_extra_fragments() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = multicol_lanes(&context, "grid-template-rows:70px 21px 21px", "");
        assert_eq!(pieces(&page, "lanes"), [[0., 0., 80., 0.]]);
    });
}

#[test]
fn grid_lanes_size_containment_resolves_tracks_before_children() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{width:86px;gap:4px;
            grid-template-rows:20px 16px 12px;contain:size}</style><div id="lanes"></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "lanes"), [0., 0., 86., 56.]);

        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{width:86px;gap:4px;
            grid-template-columns:repeat(3,24px);contain:size}</style>
            <div id="lanes"><div id="a" style="height:50%"></div></div>"#,
        )
        .unwrap();
        for (value, height) in [("72px", 72.), ("40px", 40.), ("none", 0.)] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "lanes"),
                name: "style".into(),
                value: format!("contain-intrinsic-height:{value}"),
                ..Default::default()
            })
            .unwrap();
            enable_grid_lanes(&mut page, |_| {});
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "lanes"), [0., 0., 86., height]);
            assert_eq!(rect(&page, "a"), [0., 0., 24., height / 2.]);
        }
    });
}

#[test]
fn grid_lanes_page_size_changes_rebuild_lane_progress() {
    use super::paged::printed_rects;
    use layout::registry::PagedLayoutEngine;

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                paged: Some(Arc::new(PagedLayoutEngine::default())),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            #lanes{grid-template-columns:36px 40px;gap:4px}</style>
            <div id="lanes"><div id="a" style="height:133px"></div>
            <div id="b" style="height:88px"></div><div id="c" style="height:47px"></div>
            <div id="d" style="height:22px"></div></div>"#,
        )
        .unwrap();
        for height in [60., 80., 180., 60.] {
            page.SetPrintPageArea(Some(Size { width: 80., height }))
                .unwrap();
            enable_grid_lanes(&mut page, |_| {});
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            let (c, d) = match height as i32 {
                60 => (
                    vec![vec![], vec![[40, 32, 40, 28]], vec![[40, 0, 40, 19]]],
                    vec![vec![], vec![], vec![[0, 17, 36, 22]]],
                ),
                80 => (
                    vec![vec![], vec![[40, 12, 40, 47]]],
                    vec![vec![], vec![[0, 57, 36, 22]]],
                ),
                _ => (vec![vec![[40, 92, 40, 47]]], vec![vec![[0, 137, 36, 22]]]),
            };
            assert_eq!(printed_rects(&page, "c"), c, "page height {height}");
            assert_eq!(printed_rects(&page, "d"), d, "page height {height}");
        }
    });
}

#[test]
fn grid_lanes_resolves_author_rule_auto_repeat_against_each_lane() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let pixels = paint_dense_lanes(
            &context,
            r#"<!doctype html><style>body{margin:0}#lanes{background:white;
            grid-template-columns:30px 30px;gap:4px;
            row-rule:repeat(auto,2px solid blue),4px solid black}
            #lanes>div{height:10px}</style><div id="lanes">
            <div></div><div></div><div></div><div></div><div></div></div>"#,
        );
        let pixel = |x: usize, y: usize| pixels[y * 320 + x].to_ne_bytes();
        // The trailing rule owns the only gap on the right. The left
        // lane has one additional gap for the narrower repeated rule.
        assert_eq!(pixel(15, 10), [255; 4]);
        assert_eq!(pixel(15, 11), [0, 0, 255, 255]);
        assert_eq!(pixel(15, 25), [0, 0, 0, 255]);
        assert_eq!(pixel(48, 11), [0, 0, 0, 255]);
        assert_eq!(pixel(48, 25), [255; 4]);
    });
}

#[test]
fn grid_lanes_gap_rules_follow_dense_items_and_stop_at_a_transparent_spanner() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let pixels = paint_dense_lanes(
            &context,
            r#"<!doctype html><style>body{margin:0}#lanes{background:white;
            grid-template-columns:30px 30px;gap:4px;column-rule:4px solid red;
            row-rule:4px solid blue}</style><div id="lanes">
            <div style="height:48px;grid-column:1"></div>
            <div style="height:20px;grid-column:1/3"></div>
            <div style="height:12px"></div><div style="height:18px"></div></div>"#,
        );
        let pixel = |x: usize, y: usize| pixels[y * 320 + x].to_ne_bytes();
        assert_eq!(pixel(31, 6), [255, 0, 0, 255]);
        assert_eq!(pixel(48, 14), [0, 0, 255, 255]);
        assert_eq!(pixel(15, 14), [255; 4]);
        assert_eq!(pixel(15, 50), [0, 0, 255, 255]);
        assert_eq!(pixel(31, 60), [255; 4]);
    });
}

#[test]
fn grid_lanes_redraw_dense_gap_rules_after_leaving_multicol() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = dense_lanes_for_paint(
            &context,
            r#"<!doctype html><style>body{margin:0}
            #wrap{width:264px;column-gap:12px;column-fill:auto}
            #lanes{background:#c8e2db;grid-template-columns:38px 38px;gap:4px;
            column-rule:4px solid red;row-rule:4px solid blue}</style>
            <section id="wrap"><div id="lanes">
            <div style="height:48px;grid-column:1"></div>
            <div style="height:20px;grid-column:1/3"></div>
            <div style="height:12px;background:lime"></div>
            <div style="height:18px"></div></div></section>"#,
        );
        let initial = paint_lanes(&mut page);
        let sample = |pixels: &[u32]| {
            [(39, 6), (48, 14), (48, 7)].map(|(x, y)| pixels[y * 320 + x].to_ne_bytes())
        };
        assert_eq!(
            sample(&initial),
            [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]]
        );
        // Chromium 156 suppresses rules and skips nested packed items
        // even when a single fragment fits. Both return on the same Page.
        for height in [155, 48, 0] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "wrap"),
                name: "style".into(),
                value: if height == 0 {
                    String::new()
                } else {
                    format!("column-count:3;height:{height}px")
                }
                .into(),
                ..Default::default()
            })
            .unwrap();
            let pixels = paint_lanes(&mut page);
            if height == 0 {
                assert_eq!(sample(&pixels), sample(&initial));
            } else {
                assert_eq!(
                    pieces(&page, "lanes").len(),
                    if height == 155 { 1 } else { 2 }
                );
                assert_eq!(sample(&pixels), [[200, 226, 219, 255]; 3]);
            }
        }
    });
}

#[test]
fn grid_lanes_keep_a_zero_contribution_in_the_bounded_opening() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = dense_lanes_for_paint(
            &context,
            r#"<!doctype html><style>body{margin:0}
            #wrap{column-gap:8px;column-fill:auto;width:310px}
            #lanes{width:96px;grid-template-columns:25px 25px 25px;background:white}
            </style><div id="wrap"><div id="lanes">
            <div style="grid-column:2;height:20px"></div>
            <div style="grid-column:1/3;height:0"></div>
            <div style="grid-column:3;height:40px"></div>
            <div style="grid-column:2/4;height:10px"></div>
            <div style="grid-column:1/3;height:7px;margin-bottom:-7px;background:lime"></div>
            </div></div>"#,
        );
        let sample = |page: &mut Page| paint_lanes(page)[22 * 320 + 5].to_ne_bytes();
        assert_eq!(sample(&mut page), [0, 255, 0, 255]);
        // The openings [0,20] and [20,40] meet at the tail of track 1.
        // The last item fits above the first spanner. Fragmentation skips
        // this nested entry even when the container fits in one column.
        for style in ["column-count:3;height:120px", ""] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "wrap"),
                name: "style".into(),
                value: style.into(),
                ..Default::default()
            })
            .unwrap();
            let expected = if style.is_empty() {
                [0, 255, 0, 255]
            } else {
                [255; 4]
            };
            assert_eq!(sample(&mut page), expected);
        }
    });
}

#[test]
fn grid_lanes_wait_for_direct_starts_in_a_partly_nested_span() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = lanes_for_paint(
            &context,
            r#"<!doctype html><style>body{margin:0}
            section{columns:3;column-gap:8px;column-fill:auto;width:310px;height:90px}
            #lanes{width:96px;grid-template-columns:18px 18px 18px}
            </style><section><div id="lanes">
            <div style="grid-column:2;height:20px;background:blue"></div>
            <div style="grid-column:1/3;height:4px;margin-bottom:-4px;background:red"></div>
            <div style="grid-column:3;height:40px"></div>
            <div style="grid-column:2/4;height:10px"></div>
            <div style="grid-column:1/3;height:8px;margin-bottom:-7px;background:lime"></div>
            </div></section>"#,
            None,
            Default::default(),
            |builder| {
                builder.SetGridLanesPack(style_values::EGridLanesPack::kDense);
                builder.SetGridLanesDirectionOwned(GridLanesDirection::new(
                    GridLanesOrientation::kColumn,
                    true,
                    false,
                ));
            },
        );
        // Lime starts in the open end of track 1 and fills a bounded gap
        // in track 2. The iterator reaches blue before returning to lime.
        let pixels = paint_lanes(&mut page);
        let sample = |y: usize| pixels[y * 320 + 22].to_ne_bytes();
        assert_eq!(sample(32), [255, 0, 0, 255]);
        assert_eq!(sample(35), [0, 255, 0, 255]);
        assert_eq!(sample(38), [0, 0, 255, 255]);
    });
}

#[test]
fn grid_lanes_revisit_unfinished_columns_across_spanner_wrappers() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = lanes_for_paint(
            &context,
            r#"<!doctype html><style>body{margin:0}
            #wrap{columns:3;column-gap:8px;column-fill:auto;width:310px;height:72px}
            #lanes{width:96px;grid-template-columns:25px 25px 25px}
            </style><div id="wrap"><div id="lanes">
            <div id="a" style="grid-column:2;height:18px"></div>
            <div id="b" style="grid-column:1/3;height:8px"></div>
            <div style="grid-column:3;height:44px"></div>
            <div style="grid-column:2/4;height:7px"></div>
            </div></div>"#,
            None,
            Default::default(),
            |_| {},
        );
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        // The first column finishes b. The second column still has a
        // start after its wrapper for b, so it revisits a alone.
        for (height, a) in [(35, [131., -35.]), (72, [25., 0.])] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "wrap"),
                name: "style".into(),
                value: format!("height:{height}px").into(),
                ..Default::default()
            })
            .unwrap();
            page.Lifecycle().UpdateFrameIfNeeded().unwrap();
            foundation::CollectLayoutHeapForTesting();
            let owner = main_document(&page.state);
            let layout = owner.Layout().borrow();
            let query = layout.Query();
            let output = query.Output().unwrap();
            for (name, expected) in [("a", a), ("b", [0., 18.])] {
                let rects = output
                    .Node(id(&page.state, name))
                    .unwrap()
                    .HTMLClientRectsForDocument(1., true);
                assert_eq!(rects.len(), 1);
                assert_eq!([rects[0].x, rects[0].y], expected, "{height} {name}");
            }
        }
    });
}

#[test]
fn grid_lanes_keep_the_completed_items_paint_offset_on_column_reentry() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = lanes_for_paint(
            &context,
            r#"<!doctype html><style>body{margin:0}
            #wrap{columns:3;column-gap:12px;column-fill:auto;width:264px;height:60px;overflow:hidden}
            #lanes{background:#c8e2db;grid-template-columns:36px 44px}
            #a{grid-column:1;height:84px;background:#1e4277}
            #b{grid-column:2;height:26px;background:#da603c}
            #c{grid-column:1/3;height:36px;background:#3d854c}
            #d{grid-column:2;height:19px;background:#85346e}</style>
            <section id="wrap"><div id="lanes"><div id="a"></div><div id="b"></div>
            <div id="c"></div><div id="d"></div></div></section>"#,
            Some(crate::InteractionModule::default()),
            Default::default(),
            |_| {},
        );
        let sample = |page: &mut Page| paint_lanes(page)[10 * 320 + 50].to_ne_bytes();
        // The initial full walk visits both links to b. On relayout the
        // first visit consumes its flags. The CSSOM box still belongs to
        // the last layout result, whose offset is above the second column.
        assert_eq!(sample(&mut page), [200, 226, 219, 255]);
        for (node, style, x, y, color) in [
            ("wrap", "height:47px", 128., -47., [218, 96, 60, 255]),
            ("a", "height:103px", 220., -94., [218, 96, 60, 255]),
            ("a", "", 128., -47., [218, 96, 60, 255]),
            ("b", "background:#1122bb", 128., -47., [17, 34, 187, 255]),
            ("b", "visibility:hidden", 128., -47., [200, 226, 219, 255]),
            ("b", "background:#1122bb", 128., -47., [17, 34, 187, 255]),
            ("wrap", "", 128., -60., [17, 34, 187, 255]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, node),
                name: "style".into(),
                value: style.into(),
                ..Default::default()
            })
            .unwrap();
            assert_eq!(sample(&mut page), color, "{node} {style}");
            let b = id(&page.state, "b");
            let target = if style == "visibility:hidden" {
                "lanes"
            } else {
                "b"
            };
            let hits = crate::page::frame_dom_host::HitTestPoint(
                &page.MainDocument(),
                50.,
                10.,
                false,
            )
            .unwrap();
            assert_eq!(hits.first().copied(), Some(id(&page.state, target)));
            let rects = main_document(&page.state)
                .Layout()
                .borrow()
                .Query()
                .Output()
                .unwrap()
                .Node(b)
                .unwrap()
                .HTMLClientRectsForDocument(1., true);
            let [r] = rects.as_slice() else {
                panic!("expected one CSSOM box for b, got {}", rects.len());
            };
            assert_eq!([r.x, r.y, r.width, r.height], [x, y, 44., 26.]);
        }
    });
}

#[test]
fn grid_lanes_clip_follows_the_stitched_box_across_column_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let blue = [30, 66, 119, 255];
        let grid = [200, 226, 219, 255];
        // A fourth column overflows the viewport. Removing its overlay
        // scrollbar effect forces a subtree update. With hidden scrollbars
        // (the headless comparison) the existing 47px clips stay in place.
        for (hide_scrollbars, final_color) in [(true, grid), (false, blue)] {
            let mut page = lanes_for_paint(
                &context,
                r#"<!doctype html><style>body{margin:0}
            #wrap{columns:3;column-gap:12px;column-fill:auto;width:264px;height:60px}
            #lanes{grid-template-columns:36px 44px;overflow:clip;background:#c8e2db}
            #a{grid-column:1;height:84px;background:#1e4277}
            #b{grid-column:2;height:26px;background:#da603c}
            #c{grid-column:1/3;height:36px;background:#3d854c}
            #d{grid-column:2;height:19px}</style>
            <section id="wrap"><div id="lanes"><div id="a"></div><div id="b"></div>
            <div id="c"></div><div id="d"></div></div></section>"#,
                None,
                crate::PagePreferences {
                    hide_scrollbars,
                    overlay_scrollbars: Some(true),
                    ..Default::default()
                },
                |_| {},
            );
            let samples = |page: &mut Page| {
                let pixels = paint_lanes(page);
                [(12, 55), (50, 10), (190, 23)].map(|(x, y)| pixels[y * 320 + x].to_ne_bytes())
            };
            let orange = [218, 96, 60, 255];
            let green = [61, 133, 76, 255];
            let white = [255; 4];
            assert_eq!(samples(&mut page), [blue, grid, white]);
            for (node, style, expected) in [
                // The 139px box still owns the clips at 60, 60 and 19px.
                ("wrap", "height:47px", [blue, orange, grid]),
                // The box grows to 158px. Its third fragment keeps its property
                // nodes when a fourth column takes over the last drawing scope.
                ("a", "height:103px", [white, orange, green]),
                ("wrap", "height:77px", [final_color, orange, white]),
            ] {
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, node),
                    name: "style".into(),
                    value: style.into(),
                    ..Default::default()
                })
                .unwrap();
                assert_eq!(
                    samples(&mut page),
                    expected,
                    "{node} {style} hide_scrollbars={hide_scrollbars}"
                );
            }
        }
    });
}

#[test]
fn grid_lanes_height_only_change_invalidates_fragment_drawings_incrementally() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = lanes_for_paint(
            &context,
            r#"<!doctype html><style>body{margin:0}
            section{columns:3;column-gap:12px;column-fill:auto;width:264px;height:47px}
            #lanes{grid-template-columns:36px 44px}
            #a{grid-column:1;height:115px;background:blue}
            #b{grid-column:2;height:130px;background:red}</style>
            <section><div id="lanes"><div id="a"></div><div id="b"></div></div></section>"#,
            None,
            Default::default(),
            |_| {},
        );
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        let a = id(&page.state, "a");
        assert_eq!(pieces(&page, "a")[2][3], 21.);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: a,
            name: "style".into(),
            value: "height:103px".into(),
            ..Default::default()
        })
        .unwrap();
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        assert_eq!(pieces(&page, "a")[2][3], 9.);
        let artifact = page.CurrentPaintArtifact().unwrap();
        let access = paint::artifact::artifact_access();
        let mut drawings = 0;
        for item in artifact.display_items.get(&access).iter() {
            if item.RecordOps(&artifact).iter().any(|op| op.node_id == a) {
                assert_eq!(
                    item.GetPaintInvalidationReason(),
                    Some(foundation::PaintInvalidationReason::kIncremental)
                );
                drawings += 1;
            }
        }
        assert_eq!(drawings, 3);
    });
}

#[test]
fn grid_lanes_rule_lists_restart_per_lane_and_respect_visibility_and_overflow() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let pixels = paint_dense_lanes(
            &context,
            r#"<!doctype html><style>body{margin:0;background:white}
            #lanes{grid-template-columns:repeat(3,30px);gap:4px;
            column-rule:4px solid red;column-rule-visibility-items:between;
            row-rule:4px solid blue,4px solid black;height:26px;overflow:hidden}
            #lanes>div{height:12px}</style><div id="lanes">
            <div style="grid-column:1"></div><div style="grid-column:2"></div>
            <div style="grid-column:1"></div><div style="grid-column:2"></div></div>"#,
        );
        let pixel = |x: usize, y: usize| pixels[y * 320 + x].to_ne_bytes();
        assert_eq!(pixel(15, 14), [0, 0, 255, 255]);
        assert_eq!(pixel(48, 14), [0, 0, 255, 255]);
        assert_eq!(pixel(31, 6), [255, 0, 0, 255]);
        assert_eq!(pixel(65, 6), [255; 4]);
        assert_eq!(pixel(31, 27), [255; 4]);
    });
}

#[test]
fn grid_lanes_dense_intersects_openings_and_keeps_the_upper_remainder() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = dense_page(
            &context,
            r#"<!doctype html><style>body{margin:0}#lanes{width:max-content;gap:4px;
            grid-template-columns:repeat(3,32px)}</style><div id="lanes">
            <div style="height:50px"></div><div style="height:28px"></div>
            <div style="height:9px"></div><div style="height:9px;grid-column:span 3"></div>
            <div id="span" style="height:9px;grid-column:span 2"></div>
            <div id="small" style="height:5px"></div>
            <div style="height:7px"></div><div style="height:11px"></div></div>"#,
        );
        assert_eq!(rect(&page, "span"), [36., 32., 68., 9.]);
        assert_eq!(rect(&page, "small"), [72., 13., 32., 5.]);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "span"),
            name: "style".into(),
            value: "height:24px;grid-column:span 2".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "span"), [0., 67., 68., 24.]);
        assert_eq!(rect(&page, "lanes"), [0., 0., 104., 91.]);
    });
}

#[test]
fn grid_lanes_dense_rows_measure_the_packed_inline_extent_after_resize() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = dense_page(
            &context,
            r#"<!doctype html><style>body{margin:0}#lanes{width:max-content;gap:4px;
            grid-template-rows:30px 30px}</style><div id="lanes">
            <div style="width:42px"></div><div style="width:9px;grid-row:span 2"></div>
            <div id="c" style="width:22px"></div><div style="width:11px"></div>
            <div style="width:15px"></div></div>"#,
        );
        assert_eq!(rect(&page, "lanes"), [0., 0., 74., 64.]);
        for (width, x, y, expected) in [(47, 59., 0., 106.), (8, 0., 34., 55.)] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "c"),
                name: "style".into(),
                value: format!("width:{width}px").into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "lanes")[2], expected);
            assert_eq!(rect(&page, "c")[..2], [x, y]);
        }
    });
}

#[test]
fn grid_lanes_dense_stretch_uses_only_the_space_above_the_next_item() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = dense_page(
            &context,
            r#"<!doctype html><style>body{margin:0}#lanes{width:max-content;height:113px;
            gap:4px;grid-template-columns:repeat(2,36px)}</style><div id="lanes">
            <div style="height:48px"></div><div id="below" style="grid-column:span 2;height:13px"></div>
            <div id="fill" style="min-height:11px;align-self:stretch"></div></div>"#,
        );
        assert_eq!(rect(&page, "fill"), [40., 0., 36., 48.]);
        assert_eq!(rect(&page, "below"), [0., 52., 76., 13.]);
    });
}

#[test]
fn grid_lanes_aligns_first_and_last_line_baselines_in_the_same_track() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{width:max-content;gap:4px;
            grid-template-rows:74px;align-items:baseline;font-size:0;line-height:0}
            #lanes>div{width:24px}i{display:inline-block}</style><div id="lanes">
            <div id="a" style="height:35px"><i style="width:17px;height:8px"></i><i style="width:15px;height:13px"></i></div>
            <div id="b" style="height:17px"></div><div id="c" style="height:22px"></div></div>"#,
        ).unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        // The first line's 8px baseline meets the 22px synthesized baseline.
        assert_eq!(rect(&page, "a"), [0., 14., 24., 35.]);
        assert_eq!(rect(&page, "b")[1], 5.);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "lanes"),
            name: "style".into(),
            value: "align-items:last baseline".into(),
            ..Default::default()
        })
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        // The second line leaves 14px below its baseline in a 35px box.
        assert_eq!(rect(&page, "a")[1], 39.);
        assert_eq!(rect(&page, "b")[1], 43.);
        assert_eq!(rect(&page, "c")[1], 38.);
    });
}

#[test]
fn grid_lanes_defers_reverse_fill_until_after_baseline_collection() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{display:flex;margin:0;align-items:baseline;font-size:0;line-height:0}
            #lanes{width:100px;grid-template-columns:80px;gap:4px}
            i{display:inline-block;width:7px;height:9px}</style>
            <div id="lanes"><div id="a" style="height:21px"><i></i></div>
            <div style="height:37px"><i style="height:15px"></i></div></div>
            <div id="peer"><i style="height:19px"></i></div>"#,
        ).unwrap();

        // Auto height exports the 9px baseline before reflecting the first
        // child. A definite height reflects it during placement instead.
        for (style, top, first, peer) in [
            ("height:auto", 10., 51., 0.),
            ("height:98px", 0., 77., 67.),
            ("align-content:baseline", 1., 51., 0.),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "lanes"),
                name: "style".into(),
                value: style.into(),
                ..Default::default()
            })
            .unwrap();
            enable_grid_lanes(&mut page, |builder| {
                builder.SetGridLanesDirectionOwned(GridLanesDirection::new(
                    GridLanesOrientation::kColumn,
                    true,
                    false,
                ));
            });
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "lanes")[1], top, "{style}");
            assert_eq!(rect(&page, "a")[1], first, "{style}");
            assert_eq!(rect(&page, "peer")[1], peer, "{style}");
        }
    });
}

#[test]
fn grid_lanes_baselines_follow_the_packed_span_after_resize() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = dense_page(
            &context,
            r#"<!doctype html><style>body{margin:0}#lanes{width:max-content;gap:4px;
            grid-template-rows:50px 50px;align-items:baseline}</style><div id="lanes">
            <div id="a" style="width:46px;height:20px"></div>
            <div style="width:13px;height:35px;grid-row:span 2"></div>
            <div id="c" style="width:12px;height:27px"></div>
            <div id="d" style="width:17px;height:9px"></div>
            <div style="width:23px;height:15px"></div></div>"#,
        );
        assert_eq!(rect(&page, "a")[1], 15.);
        assert_eq!(rect(&page, "d"), [16., 72., 17., 9.]);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "c"),
            name: "style".into(),
            value: "width:52px;height:36px".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a")[1], 16.);
        assert_eq!(rect(&page, "c"), [67., 0., 52., 36.]);
        assert_eq!(rect(&page, "d"), [0., 60., 17., 9.]);
    });
}

#[test]
fn grid_lanes_positioned_item_uses_the_selected_lines_for_insets_after_reflow() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let lanes = PackageProbe::observe(GridLanesLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(lanes.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{position:relative;gap:4px;
            grid-template-columns:32px 48px 22px;width:146px;height:97px;
            border:3px solid;padding:7px 9px}#a{position:absolute;inset:0;grid-column:2/3}
            </style><div id="lanes"><div id="a"></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a"), [48., 3., 48., 111.]);
        assert!(lanes.reads.load(Ordering::Relaxed) > 0);

        for (style, x, width) in [
            ("grid-column:1 / span 2", 12., 84.),
            ("grid-column:auto / 2", 3., 41.),
            ("grid-column:3 / 7", 100., 67.),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "a"),
                name: "style".into(),
                value: style.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "a"), [x, 3., width, 111.]);
        }
    });
}

#[test]
fn grid_lanes_reverse_fill_keeps_the_static_position_in_the_selected_row() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: None,
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#lanes{position:relative;gap:4px;
            grid-template-rows:21px 32px 23px;width:146px;height:97px;
            border:3px solid;padding:7px 9px}</style><div id="lanes">
            <div id="a" style="position:absolute;grid-row:2/3;width:13px;height:18px"></div></div>"#,
        ).unwrap();
        enable_grid_lanes(&mut page, |builder| {
            builder.SetGridLanesDirectionOwned(GridLanesDirection::new(
                GridLanesOrientation::kRow,
                true,
                false,
            ));
        });
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a"), [145., 35., 13., 18.]);
    });
}

#[test]
fn grid_and_lanes_refresh_static_alignment_and_leave_fixed_items_with_the_viewport() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for display in ["grid", "grid-lanes"] {
            let lanes = display == "grid-lanes";
            let mut options = layout::LayoutOptions::default();
            if lanes {
                options.grid = None;
                options.grid_lanes = Some(Arc::new(GridLanesLayoutEngine));
            }
            let mut page = host_page(&context, options);
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>body{{margin:0}}#lanes{{display:{display};position:relative;
                grid-template-columns:32px 48px 22px;gap:4px;width:146px;height:97px;
                border:3px solid;padding:7px 9px}}#a{{position:absolute;grid-column:1/3;
                width:17px;height:20px}}#fixed{{position:fixed;grid-column:2/3;width:11px;height:14px}}
                </style><div id="lanes"><div id="a"></div><div id="fixed"></div></div>"#,
            ))
            .unwrap();
            if lanes {
                enable_grid_lanes(&mut page, |_| {});
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "fixed"), [12., 10., 11., 14.]);
            assert_eq!(rect(&page, "a")[0], 12.);
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "a"),
                name: "style".into(),
                value: "justify-self:end".into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(rect(&page, "a"), [79., 3., 17., 20.]);
        }
    });
}
