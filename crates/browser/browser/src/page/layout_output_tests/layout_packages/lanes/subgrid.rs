//! Blink core/layout/grid_lanes/grid_lanes_node.cc:247-309 and
//! grid_lanes_layout_algorithm.cc:1265-1321,2836-2875.
use super::*;

fn subgrid_page(
    context: &crate::BrowserContext,
    grid: Arc<PackageProbe<GridLayoutEngine, GridLayoutEngine>>,
    tracks: &str,
    children: &str,
) -> Page {
    let mut page = host_page(
        context,
        layout::LayoutOptions {
            grid: Some(grid),
            grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
            ..Default::default()
        },
    );
    page.ParseDocumentSource(&format!(
        r#"<!doctype html><style>body{{margin:0}}#lanes{{width:180px;gap:4px;{tracks}}}
        .sub{{display:grid;grid-template-columns:subgrid}}</style>
        <div id="lanes">{children}</div>"#
    ))
    .unwrap();
    enable_grid_lanes(&mut page, |_| {});
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
    page
}

fn restyle(page: &mut Page, name: &str, style: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: id(&page.state, name),
        name: "style".into(),
        value: style.into(),
        ..Default::default()
    })
    .unwrap();
    enable_grid_lanes(page, |_| {});
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
}

#[test]
fn grid_lanes_subgrid_rebuilds_both_levels_at_constant_outer_width() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let mut page = subgrid_page(
            &context,
            grid.clone(),
            "grid-template-columns:36px 52px 28px",
            r#"<div class="sub" id="a" style="grid-column:1/4">
            <div class="sub" id="b" style="grid-column:2/4">
            <div id="c" style="height:15px"></div><div id="d" style="height:21px"></div>
            </div></div>"#,
        );
        assert_eq!(rect(&page, "a"), [0., 0., 124., 21.]);
        assert_eq!(rect(&page, "c"), [40., 0., 52., 15.]);
        assert_eq!(rect(&page, "d"), [96., 0., 28., 21.]);
        foundation::CollectLayoutHeapForTesting();
        restyle(&mut page, "lanes", "grid-template-columns:48px 40px 28px");
        assert_eq!(rect(&page, "a"), [0., 0., 124., 21.]);
        assert_eq!(rect(&page, "c"), [52., 0., 40., 15.]);
        restyle(&mut page, "b", "grid-column:1/3");
        assert_eq!(rect(&page, "c"), [0., 0., 48., 15.]);
        assert_eq!(rect(&page, "d"), [52., 0., 40., 21.]);
        restyle(&mut page, "lanes", "");
        assert_eq!(rect(&page, "d"), [40., 0., 52., 21.]);
        drop(page);
        assert_eq!(Arc::strong_count(&grid), 1);
    });
}

#[test]
fn grid_lanes_subgrid_auto_placement_resolves_the_standalone_axis_after_placement() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-columns:36px 52px 28px",
            r#"<div class="sub" id="a" style="grid-column:span 2">
            <div id="b" style="aspect-ratio:2/1"></div><div id="c" style="height:8px"></div></div>
            <div style="height:24px;order:-1"></div>"#,
        );
        assert_eq!(rect(&page, "a"), [40., 0., 84., 26.]);
        assert_eq!(rect(&page, "b"), [40., 0., 52., 26.]);
        assert_eq!(rect(&page, "c"), [96., 0., 28., 8.]);
    });
}

#[test]
fn grid_lanes_subgrid_inherits_rows_and_replaces_the_gutter() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-rows:36px 52px 28px",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;grid-row:2/4">
            <div id="b" style="width:20px"></div><div id="c" style="width:26px"></div></div>"#,
        );
        assert_eq!(rect(&page, "b"), [0., 40., 20., 52.]);
        assert_eq!(rect(&page, "c"), [0., 96., 26., 28.]);
        restyle(
            &mut page,
            "a",
            "display:grid;grid-template-rows:subgrid;grid-row:1/3;row-gap:12px",
        );
        assert_eq!(rect(&page, "b"), [0., 0., 20., 32.]);
        assert_eq!(rect(&page, "c"), [0., 44., 26., 48.]);
    });
}

#[test]
fn grid_lanes_subgrid_intrinsic_sizing_queries_the_installed_grid() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let page = subgrid_page(
            &context,
            grid.clone(),
            "grid-template-columns:max-content max-content",
            r#"<div class="sub" id="a" style="grid-column:span 2">
            <div id="b" style="height:20px;width:48px"></div>
            <div id="c" style="height:16px;width:57px"></div></div>"#,
        );
        // Both leaves can land on either track. Each track takes the
        // largest contribution, with one gutter between them.
        assert!(grid.reads.load(Ordering::Relaxed) > 0);
        assert_eq!(rect(&page, "a"), [0., 0., 118., 20.]);
        assert_eq!(rect(&page, "c"), [61., 0., 57., 16.]);
    });
}

#[test]
fn grid_lanes_subgrid_charges_edges_and_gutters_to_intrinsic_tracks() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-columns:max-content max-content",
            r#"<div class="sub" id="a" style="grid-column:1/3;margin:1px 4px;padding:3px">
            <div id="b" style="height:20px;width:48px"></div>
            <div id="c" style="height:16px;width:57px"></div></div>"#,
        );
        assert_eq!(rect(&page, "a"), [4., 1., 115., 26.]);
        assert_eq!(rect(&page, "c"), [59., 4., 57., 16.]);
        restyle(&mut page, "a", "grid-column:1/3;column-gap:12px");
        assert_eq!(rect(&page, "a"), [0., 0., 117., 20.]);
        assert_eq!(rect(&page, "c"), [60., 0., 57., 16.]);
        restyle(&mut page, "a", "grid-column:span 2;column-gap:12px");
        assert_eq!(rect(&page, "a"), [0., 0., 126., 20.]);
        assert_eq!(rect(&page, "c"), [69., 0., 57., 16.]);
    });
}

#[test]
fn grid_lanes_subgrid_without_an_inherited_axis_uses_implicit_tracks() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            #lanes{width:180px;gap:4px;grid-template-columns:subgrid}</style>
            <div id="lanes"><div id="a" style="height:17px"></div>
            <div id="b" style="height:9px"></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a"), [0., 0., 180., 17.]);
        assert_eq!(rect(&page, "b"), [0., 21., 180., 9.]);
    });
}

#[test]
fn grid_lanes_subgrid_nested_intrinsic_tracks_follow_content_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-columns:max-content max-content",
            r#"<div class="sub" id="a" style="grid-column:1/3;padding:4px">
            <div class="sub" id="b" style="grid-column:1/3;padding:3px;column-gap:12px">
            <div id="c" style="height:15px;width:31px"></div>
            <div id="d" style="height:21px;width:48px"></div></div></div>"#,
        );
        assert_eq!(rect(&page, "a"), [0., 0., 105., 35.]);
        assert_eq!(rect(&page, "d"), [50., 7., 48., 21.]);
        restyle(&mut page, "d", "height:21px;width:69px");
        assert_eq!(rect(&page, "a"), [0., 0., 126., 35.]);
        assert_eq!(rect(&page, "b"), [4., 4., 118., 27.]);
        assert_eq!(rect(&page, "d"), [50., 7., 69., 21.]);
    });
}
