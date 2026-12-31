//! Geometry services follow the selected LayoutEngine through document replacement.
use super::*;
use foundation::shape_path::ShapePath;
use layout::registry::{
    CoverageError, CoverageTarget, IPathMeasure, IPathMeasureEngine, IShapeCoverageEngine,
    PathMeasureEngine,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[derive(Default)]
struct GeometryProbe {
    coverage: AtomicUsize,
    measure: AtomicUsize,
}

impl IShapeCoverageEngine for GeometryProbe {
    fn Rasterize(&self, path: &ShapePath, target: CoverageTarget<'_>) -> Result<(), CoverageError> {
        self.coverage.fetch_add(1, Ordering::Relaxed);
        assert!(target.alpha.iter().all(|&value| value == 0));
        paint_skia::shape_coverage::ShapeCoverageEngine.Rasterize(path, target)
    }
}

impl IPathMeasureEngine for GeometryProbe {
    fn Measure<'a>(&'a self, path: &'a ShapePath) -> Box<dyn IPathMeasure + 'a> {
        self.measure.fetch_add(1, Ordering::Relaxed);
        PathMeasureEngine.Measure(path)
    }
}

#[test]
fn layout_geometry_instances_follow_their_own_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let create = |probe: &Arc<GeometryProbe>| {
            let mut registry = crate::CreateLayoutRegistry();
            registry.geometry.shape_coverage = Some(probe.clone());
            registry.geometry.path_measure = Some(probe.clone());
            let layout = layout::LayoutEngine::new(&registry);
            let rendering = PageRendering {
                layout: Some(Rc::new(RefCell::new(layout))),
                ..styled_engines()
            };
            Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap()
        };
        let first = Arc::new(GeometryProbe::default());
        let second = Arc::new(GeometryProbe::default());
        let (mut a, mut b) = (create(&first), create(&second));
        let run = |page: &mut Page, probe: &GeometryProbe| {
            let before = (
                probe.coverage.load(Ordering::Relaxed),
                probe.measure.load(Ordering::Relaxed),
            );
            page.ParseDocumentSource(r#"<!doctype html><body style="margin:0">
                <div style="width:120px;height:60px">
                    <div style="float:left;width:48px;height:30px;shape-outside:shape(from 0px 0px,line to 32px 0px,line to 32px 28px,line to 0px 28px,close)"></div>
                    <span style="display:inline-block;width:20px;height:10px"></span>
                </div>
                <div id="target" style="width:10px;height:10px;offset-path:path('M0 0 L80 0');offset-distance:50%"></div>"#).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let _rects = geometry(&page.state, id(&page.state, "target"));
            assert!(
                probe.coverage.load(Ordering::Relaxed) > before.0,
                "coverage was not called"
            );
            assert!(
                probe.measure.load(Ordering::Relaxed) > before.1,
                "measurement was not called"
            );
        };
        run(&mut a, &first);
        assert_eq!(second.measure.load(Ordering::Relaxed), 0);
        run(&mut b, &second);
        let b_counts = (
            second.coverage.load(Ordering::Relaxed),
            second.measure.load(Ordering::Relaxed),
        );
        run(&mut a, &first);
        assert_eq!(
            b_counts,
            (
                second.coverage.load(Ordering::Relaxed),
                second.measure.load(Ordering::Relaxed)
            )
        );
    });
}
