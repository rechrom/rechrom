//! A manual registry used to accept an algorithm and spanner invalidator
//! from unrelated packages. The same owner must see the entire update.
use super::*;
use layout::registry::{
    BlockLayoutParams, BlockMeasureParams, ColumnContentEngine, IMulticolLayoutEngine,
    MulticolLayoutEngine,
};
use std::sync::atomic::Ordering::Relaxed;

impl IMulticolLayoutEngine for PackageProbe<MulticolLayoutEngine, MulticolLayoutEngine> {
    fn InvalidateColumnSpanners(&self, container: &mut LayoutBox) {
        self.updates.fetch_add(1, Relaxed);
        self.algorithm.InvalidateColumnSpanners(container);
    }
}

#[derive(Default)]
struct ColumnCalls {
    measures: AtomicUsize,
    balancing: AtomicUsize,
    layouts: AtomicUsize,
    continuations: AtomicUsize,
}

struct WiderColumn(Arc<ColumnCalls>);

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for WiderColumn {
    fn PerformanceOwner(&self) -> &'static str {
        ColumnContentEngine.PerformanceOwner()
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        self.0.measures.fetch_add(1, Relaxed);
        let mut result = ColumnContentEngine.Measure(input);
        result.sizes.max_size += LayoutUnit::from_signed(3);
        result
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        if params.space.IsInitialColumnBalancingPass() {
            self.0.balancing.fetch_add(1, Relaxed);
        } else {
            self.0.layouts.fetch_add(1, Relaxed);
        }
        if !params.break_token.is_null() {
            self.0.continuations.fetch_add(1, Relaxed);
        }
        ColumnContentEngine.Layout(params)
    }
}

#[test]
fn multicol_uses_one_owner_for_column_content_and_spanner_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let child = Arc::new(ColumnCalls::default());
        let engine = PackageProbe::observe(MulticolLayoutEngine::new(Box::new(WiderColumn(
            child.clone(),
        ))));
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            multicol: Some(engine.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.layout =
            Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let calls = || {
            [
                engine.measures.load(Relaxed),
                engine.layouts.load(Relaxed),
                child.measures.load(Relaxed),
                child.balancing.load(Relaxed),
                child.layouts.load(Relaxed),
                child.continuations.load(Relaxed),
            ]
        };
        for width in [48, 70] {
            let before = calls();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>
                body{{margin:0}}
                #box{{column-count:2;column-gap:12px;width:max-content}}
                #box>div{{height:18px;width:{width}px}}
                #a{{overflow:hidden}}</style>
                <div id="box"><div id="a"></div><div></div><div id="c"></div><div></div></div>"#
            ))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let clean = calls();
            assert!(
                before.into_iter().zip(clean).all(|(a, b)| b > a),
                "{before:?} -> {clean:?}"
            );
            let column = f64::from(width + 3);
            assert_eq!(
                geometry(&page.state, id(&page.state, "box"))[0].width,
                column * 2. + 12.
            );
            assert_eq!(
                geometry(&page.state, id(&page.state, "c"))[0].x,
                column + 12.
            );
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(clean, calls());

            let invalidations = engine.updates.load(Relaxed);
            for (name, style) in [("a", "overflow:visible"), ("box", "column-gap:20px")] {
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, name),
                    name: "style".into(),
                    value: style.into(),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            }
            assert!(engine.updates.load(Relaxed) > invalidations);
            assert!(child.layouts.load(Relaxed) > clean[4]);
            assert_eq!(
                geometry(&page.state, id(&page.state, "c"))[0].x,
                column + 20.
            );
            assert_eq!(Arc::strong_count(&engine), 3);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&engine), 1);
        drop(engine);
        assert_eq!(Arc::strong_count(&child), 1);
    });
}

#[test]
#[should_panic(expected = "multicol layout and spanner invalidation must share the same engine")]
fn multicol_rejects_unrelated_spanner_ownership() {
    let mut registry = layout::CreateLayoutRegistry(Default::default());
    registry.objects.multicol = Some(Arc::new(MulticolLayoutEngine::default()));
    let _ = layout::LayoutEngine::new(&registry);
}
