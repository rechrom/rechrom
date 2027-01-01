//! Exercise the host choice and its ordinary flow algorithm independently.
use super::*;
use layout::registry::{
    BlockFlowEngine, BlockLayoutEngine, BlockLayoutParams, BlockMeasureParams, IBlockLayoutEngine,
};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
struct WiderFlow {
    measures: AtomicUsize,
    layouts: AtomicUsize,
    math_measures: AtomicUsize,
    math_layouts: AtomicUsize,
}

struct SuppliedFlow(Arc<WiderFlow>);

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for SuppliedFlow {
    fn PerformanceOwner(&self) -> &'static str {
        BlockFlowEngine.PerformanceOwner()
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        self.0.measures.fetch_add(1, Relaxed);
        if input.params.node.IsMathML() {
            self.0.math_measures.fetch_add(1, Relaxed);
        }
        let mut result = BlockFlowEngine.Measure(input);
        result.sizes.max_size += LayoutUnit::from_signed(7);
        result
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        self.0.layouts.fetch_add(1, Relaxed);
        if params.node.IsMathML() {
            assert!(params.node.IsBlockFlow());
            assert!(params.node.CreatesNewFormattingContext());
            self.0.math_layouts.fetch_add(1, Relaxed);
        }
        BlockFlowEngine.Layout(params)
    }
}

fn block_page(context: &crate::BrowserContext, block: Arc<dyn IBlockLayoutEngine>) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        block: block.clone(),
        ..Default::default()
    });
    assert!(Arc::ptr_eq(
        registry.algorithms.block.as_ref().unwrap(),
        &block
    ));
    let mut rendering = styled_engines();
    rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

#[test]
fn supplied_flow_controls_intrinsic_width_and_survives_document_replacement() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let flow = Arc::new(WiderFlow::default());
        let block = BlockLayoutEngine::new(Box::new(SuppliedFlow(flow.clone())));
        let mut page = block_page(&context, Arc::new(block));
        let calls = || [flow.measures.load(Relaxed), flow.layouts.load(Relaxed)];
        for width in [48, 70] {
            let before = calls();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>body{{margin:0}}#box{{width:max-content}}
                #child{{width:{width}px;height:12px}}</style>
                <div id="box"><div id="child"></div></div>"#
            ))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let clean = calls();
            assert!(clean[0] > before[0] && clean[1] > before[1]);
            let box_id = id(&page.state, "box");
            let child_id = id(&page.state, "child");
            assert_eq!(geometry(&page.state, box_id)[0].width, f64::from(width + 7));
            assert_eq!(geometry(&page.state, child_id)[0].width, f64::from(width));
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(calls(), clean);

            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: child_id,
                name: "style".into(),
                value: format!("width:{}px", width + 10),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                geometry(&page.state, box_id)[0].width,
                f64::from(width + 17)
            );
            assert!(calls()[0] > clean[0] && calls()[1] > clean[1]);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&flow), 1);
    });
}

impl IBlockLayoutEngine for PackageProbe<BlockLayoutEngine, BlockLayoutEngine> {
    fn LayoutSimplified(
        &self,
        params: BlockLayoutParams<'_>,
        previous: &LayoutResult,
    ) -> *const LayoutResult {
        // Accept the first reuse attempt. Decline the second to force the
        // original BlockNode to select and run the full algorithm again.
        if self.updates.fetch_add(1, Relaxed) != 0 {
            return std::ptr::null();
        }
        let result = self.algorithm.LayoutSimplified(params, previous);
        assert!(!result.is_null());
        result
    }
}

#[test]
fn supplied_block_controls_simplified_layout_and_full_retry() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let block = PackageProbe::observe(BlockLayoutEngine::default());
        let mut page = block_page(&context, block.clone());
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}#box{width:max-content}
            #fixed{position:fixed;right:10px;bottom:5px;width:30px;height:10px}</style>
            <body id="body"><div id="box"><div style="width:48px;height:12px"></div></div><div id="fixed"></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let calls = block.counts();
        assert!(calls[1] > 0 && calls[2] > 0);
        let body = id(&page.state, "body");
        let fixed = id(&page.state, "fixed");
        let geometry_before = geometry(&page.state, fixed)[0];
        assert_eq!((geometry_before.x, geometry_before.y), (280., 185.));

        // Change the frame viewport with the CSS containing block held
        // constant. Fixed descendants make the root eligible for reuse.
        for (attempt, width) in [(1, 310), (2, 320)] {
            let doc = main_document(&page.state);
            assert!(page.state.MainFrame().SetLayoutSize(
                Size {
                    width: 320.,
                    height: 200.
                },
                Some(crate::CreateViewportGeometry(width, 200)),
            ));
            doc.document.borrow_mut().InvalidateLayoutGeometry();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(block.updates.load(Relaxed), attempt);
            assert_eq!(block.layouts.load(Relaxed) > calls[2], attempt == 2);
            let rect = geometry(&page.state, fixed)[0];
            // The fixed box tracks the viewport. Ordinary flow keeps
            // using the CSS layout width even on a full retry.
            assert_eq!((rect.x, rect.y), (f64::from(width) - 40., 185.));
            assert_eq!(geometry(&page.state, body)[0].width, 320.);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&block), 1);
    });
}

#[test]
fn math_tokens_delegate_empty_and_mixed_content_to_the_selected_block() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let flow = Arc::new(WiderFlow::default());
        let mut page = optional::host_page(
            &context,
            layout::LayoutOptions {
                block: Arc::new(BlockLayoutEngine::new(Box::new(SuppliedFlow(flow.clone())))),
                mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                ..Default::default()
            },
        );
        let sample = || {
            [
                flow.math_measures.load(Relaxed),
                flow.math_layouts.load(Relaxed),
            ]
        };
        for (content, block) in [
            ("12", false),
            ("", true),
            ("x<!-- comment -->y", false),
            ("<span>xy</span>z", true),
            ("xy", false),
        ] {
            let before = sample();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><math display="block" style="width:max-content"><mtext>{content}</mtext></math>"#
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let after = sample();
            assert!(
                after.into_iter().zip(before).all(|(a, b)| (a > b) == block),
                "{content}: {before:?} -> {after:?}"
            );
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(sample(), after);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&flow), 1);
    });
}
