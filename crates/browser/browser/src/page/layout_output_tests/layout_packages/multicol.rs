//! A manual registry used to accept an algorithm and spanner invalidator
//! from unrelated packages. The same owner must see the entire update.
use super::*;
use layout::registry::{
    BlockLayoutParams, BlockMeasureParams, BoxFragmentBuilder, ColumnContentEngine,
    IMulticolLayoutEngine, MulticolLayoutEngine,
};
use std::sync::atomic::Ordering::Relaxed;

impl IMulticolLayoutEngine for PackageProbe<MulticolLayoutEngine, MulticolLayoutEngine> {
    fn CreateEmptyColumn(
        &self,
        container: &BoxFragmentBuilder,
        previous: &PhysicalBoxFragment,
        layout: &mut dyn FnMut(BlockLayoutParams<'_>) -> *const PhysicalBoxFragment,
    ) -> *const PhysicalBoxFragment {
        assert!(previous.IsColumnBox());
        self.algorithm
            .CreateEmptyColumn(container, previous, &mut |params| {
                self.reads.fetch_add(1, Relaxed);
                assert_eq!(params.break_token, previous.GetBreakToken());
                let space = params.space;
                assert_eq!(space.AvailableSize(), space.PercentageResolutionSize());
                assert_eq!(
                    space.FragmentainerBlockSize(),
                    space.AvailableSize().block_size
                );
                assert!(!space.IsInitialColumnBalancingPass());
                layout(params)
            })
    }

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

fn multicol_page(context: &crate::BrowserContext, engine: Arc<dyn IMulticolLayoutEngine>) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        multicol: Some(engine),
        paged: None,
        ..Default::default()
    });
    assert!(registry.algorithms.paged.is_none());
    let mut rendering = styled_engines();
    rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

#[test]
fn multicol_uses_one_owner_for_column_content_and_spanner_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let child = Arc::new(ColumnCalls::default());
        let engine = PackageProbe::observe(MulticolLayoutEngine::new(Box::new(WiderColumn(
            child.clone(),
        ))));
        let mut page = multicol_page(&context, engine.clone());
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

#[test]
fn positioned_child_can_start_beyond_the_last_column() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let engine = PackageProbe::observe(MulticolLayoutEngine::default());
        let mut page = multicol_page(&context, engine.clone());
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}
            #cols{width:210px;height:60px;column-count:2;column-gap:10px;column-fill:auto}
            #cb{position:relative;height:20px}
            #abs{position:absolute;top:145px;left:4px;width:12px;height:10px}
            </style><div id=cols><div id=cb><div id=abs></div></div></div>"#,
        )
        .unwrap();
        let target = id(&page.state, "abs");
        let check = |page: &mut Page, x, y| {
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let rect = geometry(&page.state, target)[0];
            assert_eq!((rect.x, rect.y, rect.width, rect.height), (x, y, 12., 10.));
        };
        // One in-flow column. The third column needs two continuations.
        check(&mut page, 224., 25.);
        let calls = engine.reads.load(Relaxed);
        assert!(calls >= 2);
        check(&mut page, 224., 25.);
        assert_eq!(engine.reads.load(Relaxed), calls);

        for (top, x, y) in [(5, 4., 5.), (85, 114., 25.), (205, 334., 25.)] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: target,
                name: "style".into(),
                value: format!("top:{top}px").into(),
                ..Default::default()
            })
            .unwrap();
            check(&mut page, x, y);
        }
        assert!(engine.reads.load(Relaxed) > calls);
        drop(page);
        assert_eq!(Arc::strong_count(&engine), 1);
    });
}

#[test]
fn positioned_content_contributes_to_balancing_before_a_spanner() {
    use layout::registry::{ColumnBalancing, IOutOfFlowLayoutEngine, OutOfFlowLayoutEngine};

    #[derive(Default)]
    struct Positioning {
        trials: AtomicUsize,
        committed: AtomicUsize,
    }

    impl IOutOfFlowLayoutEngine for Positioning {
        fn PerformanceOwner(&self) -> &'static str {
            OutOfFlowLayoutEngine.PerformanceOwner()
        }
        fn Run(&self, builder: &mut BoxFragmentBuilder) {
            OutOfFlowLayoutEngine.Run(builder);
        }
        fn HandleFragmentation(
            &self,
            builder: &mut BoxFragmentBuilder,
            balancing: Option<&mut ColumnBalancing>,
        ) {
            if let Some(trial) = balancing {
                let published = builder.Children().len();
                self.trials.fetch_add(1, Relaxed);
                OutOfFlowLayoutEngine.HandleFragmentation(builder, Some(trial));
                assert_eq!(builder.Children().len(), published);
            } else {
                self.committed.fetch_add(1, Relaxed);
                OutOfFlowLayoutEngine.HandleFragmentation(builder, None);
            }
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let service = Arc::new(Positioning::default());
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            out_of_flow: Some(service.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.layout =
            Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 480., 300., rendering)).unwrap();
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}
            #cols{width:220px;column-count:2;column-gap:20px}
            #a{position:relative;height:20px} #b,#c{height:20px}
            #abs{position:absolute;top:45px;left:5px;width:8px;height:6px}
            #s{column-span:all;height:10px}
            </style><div id=cols><div id=a><div id=abs></div></div><div id=b></div><div id=s></div><div id=c></div></div>"#,
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let rect = |name| geometry(&page.state, id(&page.state, name))[0];
        let target = rect("abs");
        assert_eq!((target.x, target.y), (125., 19.5));
        assert_eq!(rect("s").y, 25.5);
        assert_eq!(rect("c").y, 35.5);
        assert!(service.trials.load(Relaxed) > 0);
        assert!(service.committed.load(Relaxed) > 0);
        drop(page);
        assert_eq!(Arc::strong_count(&service), 1);
    });
}

#[test]
fn wrapped_rows_resume_the_injected_column_algorithm() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(ColumnCalls::default());
        let engine = Arc::new(MulticolLayoutEngine::new(Box::new(WiderColumn(
            calls.clone(),
        ))));
        let mut page = multicol_page(&context, engine);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}
            #cols{column-count:2;column-height:20px;column-gap:12px;row-gap:9px;column-fill:auto;width:max-content}
            #cols>div{width:48px;height:20px}
            </style><div id=cols><div></div><div></div><div></div><div id=d></div></div>"#,
        )
        .unwrap();
        let cols = id(&page.state, "cols");
        let child = id(&page.state, "d");
        let check = |page: &mut Page, height, x, y| {
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let container = geometry(&page.state, cols)[0];
            let last = geometry(&page.state, child)[0];
            assert_eq!((container.width, container.height), (114., height));
            assert_eq!((last.x, last.y), (x, y));
        };
        check(&mut page, 49., 63., 29.);
        assert!(calls.measures.load(Relaxed) > 0);
        assert!(calls.continuations.load(Relaxed) >= 3);
        let layouts = calls.layouts.load(Relaxed);
        check(&mut page, 49., 63., 29.);
        assert_eq!(calls.layouts.load(Relaxed), layouts);
        for (wrap, height, x, y) in [("nowrap", 20., 189., 0.), ("wrap", 49., 63., 29.)] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: cols,
                name: "style".into(),
                value: format!("column-wrap:{wrap}").into(),
                ..Default::default()
            })
            .unwrap();
            check(&mut page, height, x, y);
        }
        assert!(calls.layouts.load(Relaxed) > layouts);
        drop(page);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

#[test]
fn nested_columns_resume_the_same_injected_algorithm_in_the_next_outer_column() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(ColumnCalls::default());
        let engine = Arc::new(MulticolLayoutEngine::new(Box::new(WiderColumn(
            calls.clone(),
        ))));
        let mut page = multicol_page(&context, engine);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}
            #outer,#inner{column-count:2;column-fill:auto}
            #outer{height:40px;width:max-content;column-gap:20px}
            #inner{column-gap:8px}
            #inner>div{height:20px;width:48px}
            </style><div id=outer><div id=inner><div></div><div></div><div></div><div></div><div></div><div id=f></div></div></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let rects = |name| geometry(&page.state, id(&page.state, name));
        // The injected child adds 3 px in both contexts. The inner
        // max-content width is 2 * (48 + 3) + 8 and the outer 2 * (110 + 3) + 20.
        assert_eq!(rects("outer")[0].width, 246.);
        let inner = rects("inner");
        assert_eq!(inner.len(), 2);
        assert_eq!((inner[0].width, inner[1].x), (113., 133.));
        assert_eq!((rects("f")[0].x, rects("f")[0].y), (133., 20.));
        assert!(calls.measures.load(Relaxed) >= 2);
        assert!(calls.continuations.load(Relaxed) >= 3);
        let layouts = calls.layouts.load(Relaxed);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.layouts.load(Relaxed), layouts);
        drop(page);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

#[test]
fn three_column_contexts_keep_separate_row_progress_after_a_height_change() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = multicol_page(&context, Arc::new(MulticolLayoutEngine::default()));
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}
            #outer,#middle,#inner{column-count:2;column-fill:auto;column-gap:8px}
            #outer{width:420px;height:22px;column-gap:20px}
            #inner>div{height:30px}
            </style><div id=outer><div id=middle><div id=inner><div></div><div></div><div></div><div></div><div></div><div id=f></div></div></div></div>"#,
        )
        .unwrap();
        let inner = id(&page.state, "inner");
        let last = id(&page.state, "f");
        let fragments = |page: &mut Page| {
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            geometry(&page.state, last)
                .iter()
                .map(|r| (r.x, r.y, r.height))
                .collect::<Vec<_>>()
        };
        let auto = [(324., 18., 4.), (376., 0., 22.), (440., 0., 4.)];
        let fixed = [
            (324., 18., 4.),
            (376., 0., 22.),
            (440., 0., 2.),
            (492., 0., 2.),
        ];
        assert_eq!(fragments(&mut page), auto);
        // Four 22 px fragments leave 2 px of the 90 px row. The last
        // 4 px of the child now need both columns of the inner fragment.
        for (height, expected) in [("90px", fixed.as_slice()), ("auto", auto.as_slice())] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: inner,
                name: "style".into(),
                value: format!("column-height:{height};row-gap:4px").into(),
                ..Default::default()
            })
            .unwrap();
            assert_eq!(fragments(&mut page), expected);
        }
    });
}

#[test]
fn an_earlier_break_reuses_the_injected_columns_and_keeps_adjacent_spanners_together() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(ColumnCalls::default());
        let engine = Arc::new(MulticolLayoutEngine::new(Box::new(WiderColumn(
            calls.clone(),
        ))));
        let mut page = multicol_page(&context, engine);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}
            #outer,#inner{column-count:2;column-fill:auto}
            #outer{height:60px;width:max-content;column-gap:20px}
            #inner{column-gap:8px}
            .item{width:48px;height:20px}
            #s,#t{column-span:all;height:14px}
            #t{height:45px}
            </style><div id=outer><div id=inner><div class=item></div><div class=item></div><div class=item></div><div id=s></div><div id=t></div><div id=d class=item></div><div class=item></div><div class=item></div></div></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let first = id(&page.state, "s");
        let second = id(&page.state, "t");
        let following = id(&page.state, "d");
        let position = |page: &Page| {
            let rect = geometry(&page.state, first)[0];
            (rect.x, rect.y, rect.width)
        };
        // The injected 3 px at both levels yields 113 px inner fragments.
        assert_eq!(position(&page), (0., 30., 113.));
        assert_eq!(geometry(&page.state, second).len(), 2);
        let before = calls.continuations.load(Relaxed);
        let update = |page: &mut Page, style: &str| {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: second,
                name: "style".into(),
                value: style.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        };
        update(&mut page, "break-before:avoid;break-inside:avoid");
        assert_eq!(position(&page), (133., 0., 113.));
        let rects = geometry(&page.state, second);
        assert_eq!(rects.len(), 1);
        assert_eq!((rects[0].x, rects[0].y, rects[0].height), (133., 14., 45.));
        let resumed = geometry(&page.state, following);
        assert_eq!(resumed.len(), 3);
        assert_eq!((resumed[2].x, resumed[2].height), (266., 18.));
        assert!(calls.continuations.load(Relaxed) > before);
        let layouts = calls.layouts.load(Relaxed);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.layouts.load(Relaxed), layouts);
        update(&mut page, "");
        assert_eq!(position(&page), (0., 30., 113.));
        assert_eq!(geometry(&page.state, second).len(), 2);
        drop(page);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}
