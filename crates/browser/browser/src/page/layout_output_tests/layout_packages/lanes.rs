//! Blink core/layout/grid_lanes/grid_lanes_layout_algorithm_test.cc.
//! The author CSS gate stays off, even with a concrete engine installed.
use super::optional::{enable_grid_lanes, host_page};
use super::*;
use layout::registry::{
    GridItems, GridLanesLayoutEngine, GridLanesSizingSubtreeRequest,
    GridLanesSubgriddedItemsRequest, IGridLanesLayoutEngine,
};
use layout_style::style::{
    flow_tolerance::FlowTolerance,
    grid_lanes_direction::{GridLanesDirection, GridLanesOrientation},
};

impl IGridLanesLayoutEngine for PackageProbe<GridLanesLayoutEngine, GridLanesLayoutEngine> {
    fn BuildSizingSubtree(&self, request: *const GridLanesSizingSubtreeRequest) {
        self.algorithm.BuildSizingSubtree(request)
    }
    fn ConstructSubgriddedItems(
        &self,
        request: *const GridLanesSubgriddedItemsRequest,
    ) -> *mut GridItems {
        self.algorithm.ConstructSubgriddedItems(request)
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
