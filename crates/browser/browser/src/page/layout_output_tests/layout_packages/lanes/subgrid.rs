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

fn set_style(page: &mut Page, name: &str, style: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: id(&page.state, name),
        name: "style".into(),
        value: style.into(),
        ..Default::default()
    })
    .unwrap();
}

fn restyle(page: &mut Page, name: &str, style: &str) {
    set_style(page, name, style);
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

// Blink grid_lanes_layout_algorithm.cc:898-901,939-945. The initial
// placement sizes a subgrid on the inherited tracks. A fragment receives
// the area only, so the ordinary Grid algorithm lays out implicit tracks.
#[test]
fn grid_lanes_subgrid_switches_between_placement_and_fragment_layout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let lanes = PackageProbe::observe(GridLanesLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: Some(grid.clone()),
                grid_lanes: Some(lanes.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            #wrap{width:264px;column-gap:12px;column-fill:auto;height:60px}
            #lanes{grid-template-columns:36px 40px;gap:4px}</style>
            <section id="wrap"><div id="lanes">
            <div id="a" style="display:grid;grid-template-columns:subgrid;grid-column:span 2">
            <div id="b" style="height:91px"></div><div id="c" style="height:80px"></div>
            </div></div></section>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(pieces(&page, "b"), [[0., 0., 36., 91.]]);
        assert_eq!(pieces(&page, "c"), [[40., 0., 40., 80.]]);
        let grid_layouts = grid.layouts.load(Ordering::Relaxed);
        let lanes_layouts = lanes.layouts.load(Ordering::Relaxed);
        restyle(&mut page, "wrap", "columns:3");
        assert!(grid.layouts.load(Ordering::Relaxed) > grid_layouts);
        assert!(lanes.layouts.load(Ordering::Relaxed) > lanes_layouts);
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(
            pieces(&page, "lanes"),
            [[0., 0., 80., 60.], [92., 0., 80., 31.], [184., 0., 80., 0.]]
        );
        assert_eq!(
            pieces(&page, "b"),
            [[0., 0., 80., 60.], [92., 0., 80., 31.]]
        );
        assert_eq!(
            pieces(&page, "c"),
            [[92., 31., 80., 29.], [184., 0., 80., 51.]]
        );
        restyle(&mut page, "lanes", "grid-template-columns:48px 28px");
        assert_eq!(
            pieces(&page, "c"),
            [[92., 31., 80., 29.], [184., 0., 80., 51.]]
        );
        restyle(&mut page, "wrap", "");
        assert_eq!(pieces(&page, "b"), [[0., 0., 48., 91.]]);
        assert_eq!(pieces(&page, "c"), [[52., 0., 28., 80.]]);
        drop(page);
        assert_eq!(Arc::strong_count(&grid), 1);
        assert_eq!(Arc::strong_count(&lanes), 1);
    });
}

#[test]
fn grid_lanes_subgrid_measures_intrinsic_tracks_before_the_first_fragment() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let page = multicol_lanes_with_grid(
            &context,
            "grid-template-columns:max-content max-content",
            r#"<div id="a" style="display:grid;grid-template-columns:subgrid;grid-column:span 2">
            <div id="b" style="height:97px;width:36px"></div>
            <div id="c" style="height:70px;width:40px"></div></div>"#,
            Some(grid.clone()),
        );
        assert!(grid.reads.load(Ordering::Relaxed) > 0);
        assert_eq!(
            pieces(&page, "a"),
            [
                [0., 0., 84., 60.],
                [92., 0., 84., 60.],
                [184., 0., 84., 47.]
            ]
        );
        assert_eq!(
            pieces(&page, "c"),
            [[92., 37., 40., 23.], [184., 0., 40., 47.]]
        );
    });
}

#[test]
fn grid_lanes_subgrid_resumes_in_the_assigned_row_area() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = multicol_lanes_with_grid(
            &context,
            "grid-template-rows:82px 34px",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;grid-row:span 2">
            <div id="b" style="width:23px"></div><div id="c" style="width:32px"></div></div>"#,
            Some(Arc::new(GridLayoutEngine)),
        );
        assert_eq!(
            pieces(&page, "a"),
            [[0., 0., 32., 60.], [92., 0., 32., 60.]]
        );
        assert_eq!(pieces(&page, "b"), [[0., 0., 23., 60.]]);
        assert_eq!(pieces(&page, "c"), [[92., 0., 32., 60.]]);
    });
}

// Blink grid_lanes_layout_algorithm.cc:1662-1701,2917-2977.
#[test]
fn grid_lanes_subgrid_shares_baselines_when_only_a_peer_changes_size() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let mut page = subgrid_page(
            &context,
            grid.clone(),
            "grid-template-rows:60px;align-items:baseline",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;grid-row:1;align-items:baseline">
            <div id="b" style="width:17px;height:14px"></div><div id="c" style="width:17px;height:27px"></div>
            </div><div id="e" style="width:17px;height:34px"></div>"#,
        );
        assert!(grid.reads.load(Ordering::Relaxed) > 0);
        assert_eq!(rect(&page, "a"), [0., 0., 17., 60.]);
        assert_eq!(rect(&page, "b"), [0., 20., 17., 14.]);
        assert_eq!(rect(&page, "c"), [0., 7., 17., 27.]);
        foundation::CollectLayoutHeapForTesting();
        restyle(&mut page, "e", "width:17px;height:41px");
        assert_eq!(rect(&page, "a"), [0., 0., 17., 60.]);
        assert_eq!(rect(&page, "b"), [0., 27., 17., 14.]);
        restyle(&mut page, "e", "width:17px;height:9px");
        assert_eq!(rect(&page, "c"), [0., 0., 17., 27.]);
        assert_eq!(rect(&page, "e"), [21., 18., 17., 9.]);
        drop(page);
        assert_eq!(Arc::strong_count(&grid), 1);
    });
}

#[test]
fn grid_lanes_subgrid_baselines_follow_each_inherited_set_and_gutter() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-rows:46px 60px;align-items:baseline",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;grid-row:1/3;align-items:baseline;row-gap:12px">
            <div id="b" style="width:17px;height:14px"></div><div id="c" style="width:17px;height:27px"></div></div>
            <div id="e" style="grid-row:1;width:17px;height:29px"></div>
            <div id="f" style="grid-row:2;width:17px;height:38px"></div>"#,
        );
        assert_eq!(rect(&page, "b"), [0., 15., 17., 14.]);
        assert_eq!(rect(&page, "c"), [0., 61., 17., 27.]);
        assert_eq!(rect(&page, "f"), [21., 50., 17., 38.]);
    });
}

// Blink grid_layout_utils.cc:144-163. The inherited rows are local to
// the vertical grid. The parent still asks for column alignment.
#[test]
fn grid_lanes_orthogonal_subgrid_keeps_the_parent_baseline_axis() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let owner = "display:grid;grid-column:1;grid-template-rows:subgrid;height:63px;\
                     writing-mode:vertical-rl;align-items:baseline;justify-items:baseline;\
                     margin:4px 7px 8px 2px;padding:9px 8px 4px 3px";
        let mut page = subgrid_page(
            &context,
            grid.clone(),
            "width:226px;height:126px;gap:5px;grid-template-columns:74px;justify-items:baseline",
            &format!(
                r#"<div id="a" style="{owner}"><div id="b" style="width:14px;height:16px"></div>
                <div id="c" style="width:24px;height:16px"></div></div>
                <div id="e" style="grid-column:1;width:31px;height:16px"></div>"#
            ),
        );
        assert_eq!(rect(&page, "b"), [40., 13., 14., 16.]);
        // Reversing the inline direction exchanges the 5px and 15px edges.
        let rtl = format!("{owner};direction:rtl");
        restyle(&mut page, "a", &rtl);
        assert_eq!(rect(&page, "b"), [50., 13., 14., 16.]);
        assert_eq!(rect(&page, "c"), [45., 13., 24., 16.]);

        // The projected item still aligns on its first baseline. Its
        // local column alignment now selects the opposite margin edge.
        set_style(
            &mut page,
            "b",
            "width:14px;height:16px;margin:1px 3px 6px 9px",
        );
        set_style(
            &mut page,
            "c",
            "width:24px;height:16px;margin:1px 3px 6px 9px",
        );
        restyle(
            &mut page,
            "a",
            &format!("{rtl};justify-items:last baseline"),
        );
        assert_eq!(rect(&page, "b"), [31., 54., 14., 16.]);
        assert_eq!(rect(&page, "c"), [26., 54., 24., 16.]);
        drop(page);
        assert_eq!(Arc::strong_count(&grid), 1);
    });
}

// Blink grid_lanes_layout_algorithm.cc:2818-2835,3319-3344.
#[test]
fn grid_lanes_resolves_projected_margins_against_the_child_track() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let owner = "display:grid;grid-template-rows:subgrid;grid-row:1;align-items:baseline";
        let mut page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "width:226px;grid-template-rows:74px;align-items:baseline",
            &format!(
                r#"<div id="a" style="{owner};width:80px;grid-template-columns:1fr 1fr">
                <div style="width:16px;height:14px;margin:10% 0"></div>
                <div style="width:16px;height:24px;margin:10% 0"></div></div>
                <div id="e" style="width:16px;height:10px;grid-row:1"></div>"#
            ),
        );
        // The taller child's track is 40px wide, so the baseline is 24 + 4.
        assert_eq!(rect(&page, "e"), [84., 18., 16., 10.]);
        restyle(&mut page, "lanes", "width:190px");
        assert_eq!(rect(&page, "e"), [84., 18., 16., 10.]);
        for (tracks, y) in [("1fr 1fr", 20.), ("30px 90px", 23.), ("90px 30px", 17.)] {
            let style = format!("{owner};width:120px;grid-template-columns:{tracks}");
            restyle(&mut page, "a", &style);
            assert_eq!(rect(&page, "e"), [124., y, 16., 10.]);
        }
    });
}

#[test]
fn grid_lanes_subgrid_inherits_last_column_baseline() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-columns:60px;justify-items:last baseline",
            r#"<div class="sub" id="a" style="grid-column:1;justify-items:last baseline">
            <div id="b" style="width:14px;height:17px"></div><div id="c" style="width:27px;height:17px"></div>
            </div><div id="e" style="width:34px;height:17px"></div>"#,
        );
        assert_eq!(rect(&page, "b"), [26., 0., 14., 17.]);
        assert_eq!(rect(&page, "c"), [26., 17., 27., 17.]);
        assert_eq!(rect(&page, "e"), [26., 38., 34., 17.]);
    });
}

#[test]
fn grid_lanes_subgrid_keeps_the_initial_baseline_when_auto_placement_moves_it() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-rows:46px 60px;align-items:baseline",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;align-items:baseline">
            <div id="b" style="width:17px;height:14px"></div><div id="c" style="width:17px;height:27px"></div>
            </div><div id="e" style="order:-1;grid-row:1;width:17px;height:31px"></div>"#,
        );
        // Blink keeps the first row's baseline 31px into the second row.
        assert_eq!(rect(&page, "a"), [0., 50., 17., 60.]);
        assert_eq!(rect(&page, "b"), [0., 67., 17., 14.]);
        assert_eq!(rect(&page, "c"), [0., 54., 17., 27.]);
        restyle(&mut page, "e", "order:-1;grid-row:2;width:17px;height:31px");
        assert_eq!(rect(&page, "a"), [0., 0., 17., 46.]);
        assert_eq!(rect(&page, "b"), [0., 13., 17., 14.]);
    });
}

#[test]
fn grid_lanes_subgrid_measures_the_alignment_edge_for_intrinsic_tracks() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-rows:max-content;align-items:baseline",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;grid-row:1;align-items:baseline;margin:5px 0 2px;padding:3px 0">
            <div id="b" style="width:17px;height:14px"></div><div id="c" style="width:17px;height:27px"></div>
            </div><div id="e" style="width:17px;height:9px"></div>"#,
        );
        assert_eq!(rect(&page, "a"), [0., 5., 17., 33.]);
        assert_eq!(rect(&page, "c"), [0., 8., 17., 27.]);
        assert_eq!(rect(&page, "e"), [21., 26., 17., 9.]);
    });
}

#[test]
fn grid_lanes_subgrid_uses_the_line_baseline_inside_a_fixed_height_item() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = subgrid_page(
            &context,
            PackageProbe::observe(GridLayoutEngine),
            "grid-template-rows:60px;align-items:baseline;font-size:0;line-height:0",
            r#"<div id="a" style="display:grid;grid-template-rows:subgrid;grid-row:1;align-items:baseline">
            <div id="b" style="width:17px;height:23px"><i id="x" style="display:inline-block;width:9px;height:7px"></i></div>
            <div id="c" style="width:17px;height:35px"><i style="display:inline-block;width:9px;height:24px"></i></div>
            </div><div id="e" style="width:17px;height:25px"><i style="display:inline-block;width:9px;height:14px"></i></div>"#,
        );
        // The three inline boxes end 7, 24 and 14 pixels into their lines.
        assert_eq!(rect(&page, "b"), [0., 17., 17., 23.]);
        assert_eq!(rect(&page, "c"), [0., 0., 17., 35.]);
        assert_eq!(rect(&page, "e"), [21., 10., 17., 25.]);
        restyle(&mut page, "x", "display:inline-block;width:9px;height:18px");
        assert_eq!(rect(&page, "b"), [0., 6., 17., 23.]);
        assert_eq!(rect(&page, "x"), [0., 6., 9., 18.]);
    });
}

// Blink grid/grid_item.cc:189-209. A Grid Lanes box is an ordinary
// item in its Grid parent, even if its own track list says subgrid.
#[test]
fn grid_lanes_inside_grid_sizes_its_own_implicit_column() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let lanes = PackageProbe::observe(GridLanesLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid: Some(grid.clone()),
                grid_lanes: Some(lanes.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            #outer{display:grid;width:180px;grid-template-columns:36px 52px;gap:4px}
            #lanes{grid-column:1/3;grid-template-columns:subgrid;gap:4px}</style>
            <div id="outer"><div id="lanes"><div id="b" style="height:15px"></div>
            <div id="c" style="height:22px"></div></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "lanes"), [0., 0., 92., 41.]);
        assert_eq!(rect(&page, "b"), [0., 0., 92., 15.]);
        assert_eq!(rect(&page, "c"), [0., 19., 92., 22.]);
        let clean = (grid.counts(), lanes.counts());
        assert!(clean.0[2] > 0 && clean.1[2] > 0);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!((grid.counts(), lanes.counts()), clean);

        restyle(&mut page, "lanes", "grid-template-columns:30px 40px");
        assert_eq!(rect(&page, "c"), [34., 0., 40., 22.]);
        foundation::CollectLayoutHeapForTesting();
        restyle(&mut page, "lanes", "");
        assert_eq!(rect(&page, "c"), [0., 19., 92., 22.]);
        restyle(&mut page, "outer", "grid-template-columns:52px 67px");
        assert_eq!(rect(&page, "c"), [0., 19., 123., 22.]);
        assert!(lanes.counts()[2] > clean.1[2]);
        assert_eq!(grid.reads.load(Ordering::Relaxed), 0);
        drop(page);
        assert_eq!(Arc::strong_count(&grid), 1);
        assert_eq!(Arc::strong_count(&lanes), 1);
    });
}

#[test]
fn grid_lanes_inside_grid_sizes_its_own_implicit_row() {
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
            #outer{display:grid;width:180px;grid-template-rows:36px 52px;gap:4px}
            #lanes{grid-row:1/3;grid-template-rows:subgrid;gap:4px}</style>
            <div id="outer"><div id="lanes"><div id="b" style="width:21px;height:15px"></div>
            <div id="c" style="width:35px;height:22px"></div></div></div>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "c"), [25., 0., 35., 22.]);
        restyle(&mut page, "lanes", "grid-template-rows:30px 40px");
        assert_eq!(rect(&page, "c"), [0., 34., 35., 22.]);
        restyle(&mut page, "lanes", "grid-template-rows:subgrid");
        assert_eq!(rect(&page, "c"), [25., 0., 35., 22.]);
    });
}

#[test]
fn nested_subgrid_keeps_its_standalone_size_across_column_resizes() {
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
            r#"<!doctype html><style>
            body { margin:0 }
            #wrap { width:306px; column-gap:12px; column-fill:auto }
            #lanes { width:92px; grid-template-columns:36px 43px; gap:4px }
            .sub { display:grid; grid-template-columns:subgrid; grid-column:1/-1 }
            </style>
            <main id="wrap" style="column-count:3;height:49px"><div id="lanes">
              <div class="sub"><div class="sub">
                <div id="first" style="grid-column:1;height:17px"></div>
                <div id="second" style="grid-column:2;height:29px"></div>
              </div></div>
              <div id="next" style="grid-column:1;height:31px"></div>
            </div></main>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        // Initial placement inherits two tracks. The fragment has no
        // layout subtree, so the nested grid stacks its two children.
        assert_eq!(rect(&page, "second")[1], 17.);
        assert_eq!(rect(&page, "next")[1], 33.);
        restyle(&mut page, "wrap", "column-count:3;height:67px");
        assert_eq!(rect(&page, "next")[1], 50.);
        restyle(&mut page, "wrap", "");
        assert_eq!(rect(&page, "second")[1], 0.);
        assert_eq!(rect(&page, "next")[1], 50.);
        // A content change invalidates the standalone size.
        restyle(&mut page, "first", "grid-column:1;height:23px");
        assert_eq!(rect(&page, "next")[1], 33.);
    });
}

// Keep the experimental display throughout style resolution. Overriding
// display after an update can reattach the grid and discard its cache.
#[derive(Default)]
struct LanesStyle(crate::StyleAdjusterEngine);

impl crate::IStyleAdjusterEngine for LanesStyle {
    fn AdjustComputedStyle(
        &self,
        context: &mut crate::StyleAdjustmentContext<'_>,
    ) -> Result<(), &'static str> {
        if let Some(element) = context.GetElement() {
            let node = context
                .document
                .Query(element.StyleIndex(context.document).unwrap())
                .node;
            if node
                .FindAttribute("id")
                .is_some_and(|id| id.value == "lanes")
            {
                context
                    .builder
                    .SetDisplay(style_values::EDisplay::kGridLanes);
            }
        }
        self.0.AdjustComputedStyle(context)
    }

    fn RunUncacheableStyleAdjustment(
        &self,
        context: &mut crate::UncacheableStyleContext<'_>,
    ) -> Result<(), &'static str> {
        self.0.RunUncacheableStyleAdjustment(context)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.0.DidDetach(document);
    }
}

#[test]
fn subgrid_reuses_equal_track_geometry_after_a_lane_line_rename() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            grid: Some(grid.clone()),
            grid_lanes: Some(Arc::new(GridLanesLayoutEngine)),
            ..Default::default()
        });
        let mut rendering = navigation_engines();
        let components = crate::StyleComponents {
            resolver: std::rc::Rc::new(crate::StyleResolverEngine::new(
                Box::new(crate::StyleCascadeEngine::default()),
                Box::new(LanesStyle::default()),
            )),
            ..Default::default()
        };
        let styles = crate::style_instances(rendering.initial.document.arena(), components);
        rendering.initial.SetTestStyle(styles);
        rendering
            .initial
            .SetTestLayout(crate::layout_instances(registry, Default::default()));
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            #lanes{width:180px;gap:4px;grid-template-rows:[red] 31px [blue] 47px;align-items:baseline}
            </style><div id="lanes">
            <div style="display:grid;grid-template-rows:subgrid;grid-row:1/3;align-items:baseline">
              <div id="a" style="grid-row:red;width:11px;height:17px"></div>
              <div id="b" style="grid-row:blue;width:15px;height:29px"></div>
            </div>
            <div style="grid-row:1;width:13px;height:31px"></div>
            <div style="grid-row:2;width:15px;height:38px"></div></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let calls = grid.updates.load(Ordering::Relaxed);
        assert!(calls > 0);
        assert_eq!(rect(&page, "a")[1], 14.);
        set_style(
            &mut page,
            "lanes",
            "grid-template-rows:[blue] 31px [red] 47px;align-items:baseline",
        );
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(grid.updates.load(Ordering::Relaxed) > calls);
        assert_eq!(rect(&page, "a")[1], 14.);
        // Reuse leaves the new line resolver available to a dirty child.
        set_style(&mut page, "a", "grid-row:red;width:11px;height:18px");
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "a")[1], 55.);
        assert_eq!(rect(&page, "b")[1], 2.);
    });
}
