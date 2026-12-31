//! The host supplies both optional block families. Exercise their real
//! selection through the style and layout passes with distinct intrinsic sizes.
use super::*;
use layout::object::LayoutObjectClass;
use layout::registry::{
    BlockFlowEngine, BlockLayoutParams, BlockMeasureParams, GridItems,
    GridLanesSizingSubtreeRequest, GridLanesSubgriddedItemsRequest, IGridLanesLayoutEngine,
    IMathMLLayoutEngine, LayoutBlock,
};
use layout::result::FragmentCursor;
use layout_style::style::computed_style::ComputedStyleBuilder;
use std::sync::atomic::Ordering::Relaxed;
use style_values::EDisplay;

struct HostBlock {
    class: LayoutObjectClass,
    width: i32,
    creates: AtomicUsize,
    measures: AtomicUsize,
    layouts: AtomicUsize,
}

impl HostBlock {
    fn new(class: LayoutObjectClass, width: i32) -> Arc<Self> {
        Arc::new(Self {
            class,
            width,
            creates: AtomicUsize::new(0),
            measures: AtomicUsize::new(0),
            layouts: AtomicUsize::new(0),
        })
    }

    fn allocate(&self, block: LayoutBlock) -> *mut LayoutBlock {
        self.creates.fetch_add(1, Relaxed);
        block.SetRuntimeClass(self.class);
        foundation::MakeGarbageCollected(block)
    }

    fn calls(&self) -> [usize; 3] {
        [
            self.creates.load(Relaxed),
            self.measures.load(Relaxed),
            self.layouts.load(Relaxed),
        ]
    }
}

impl ILayoutObjectFactory for HostBlock {
    fn Create(&self, creation: &LayoutObjectCreation<'_>, _: &ComputedStyle) -> *mut LayoutObject {
        self.allocate(LayoutBlock::new(creation.node)).cast()
    }
}

impl IAnonymousLayoutBlockFactory for HostBlock {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        self.allocate(LayoutBlock::new(None))
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for HostBlock {
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_host_block"
    }

    fn Measure(&self, _: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        self.measures.fetch_add(1, Relaxed);
        let mut sizes = MinMaxSizesResult::default();
        sizes.sizes.min_size = LayoutUnit::from_signed(self.width);
        sizes.sizes.max_size = sizes.sizes.min_size;
        sizes
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        self.layouts.fetch_add(1, Relaxed);
        assert_eq!(
            params.node.IsMathML(),
            self.class == LayoutObjectClass::MathMLBlock
        );
        assert_eq!(
            params.node.IsGridLanes(),
            self.class == LayoutObjectClass::GridLanes
        );
        assert!(!params.node.IsGrid());
        assert_eq!(params.node.IsMathRoot(), params.node.IsMathML());
        BlockFlowEngine.Layout(params)
    }
}

impl IGridLanesLayoutEngine for HostBlock {
    fn BuildSizingSubtree(&self, _: *const GridLanesSizingSubtreeRequest) {
        unreachable!()
    }

    fn ConstructSubgriddedItems(
        &self,
        _: *const GridLanesSubgriddedItemsRequest,
    ) -> *mut GridItems {
        unreachable!()
    }
}

impl IMathMLLayoutEngine for HostBlock {
    fn AxisHeight(&self, _: &ComputedStyle) -> LayoutUnit {
        LayoutUnit::from_signed(self.width / 3)
    }

    fn FractionRuleThickness(&self, _: &ComputedStyle) -> LayoutUnit {
        unreachable!()
    }

    fn RadicalMetrics(&self, _: &ComputedStyle, _: bool) -> (LayoutUnit, LayoutUnit) {
        unreachable!()
    }

    fn TableBaseline(&self, _: &ComputedStyle, _: LayoutUnit) -> LayoutUnit {
        unreachable!()
    }
}

fn host_page(context: &crate::BrowserContext, options: layout::LayoutOptions) -> Page {
    let registry = layout::CreateLayoutRegistry(options);
    let mut rendering = styled_engines();
    rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

fn axis_height(cursor: FragmentCursor<'_>) -> Option<LayoutUnit> {
    if unsafe { cursor.GetLayoutObject().as_ref() }.is_some_and(|o| o.IsMathMLRoot()) {
        let fragment = cursor.PhysicalFragment()?;
        let math = foundation::DynamicTo::<PhysicalBoxFragment>(fragment as *const _);
        return unsafe { math.as_ref() }.map(PhysicalBoxFragment::MathMLAxisHeight);
    }
    cursor.Children().find_map(axis_height)
}

fn with_root(page: &Page, check: impl FnOnce(FragmentCursor<'_>)) {
    let mut heap = foundation::LayoutHeapScope::new();
    heap.DeferCollection();
    let _lease = page.LeaseLayoutDocument().unwrap();
    let engine = page.TryGetLayoutEngine().unwrap();
    let query = engine.Query();
    check(query.Output().unwrap().FragmentRoot().unwrap());
}

#[test]
fn host_blocks_select_their_own_factory_measure_and_layout() {
    crate::test_thread::run(|| {
        let lanes = HostBlock::new(LayoutObjectClass::GridLanes, 43);
        let math = HostBlock::new(LayoutObjectClass::MathMLBlock, 61);
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid_lanes: Some(lanes.clone()),
                mathml: Some(math.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0} #lanes,#math{width:max-content;height:10px}
            #math{display:math}</style>
            <div id="lanes"></div><math id="math"></math>"#,
        )
        .unwrap();
        // CSSGridLanesLayout is experimental. Supply the computed display at
        // the style boundary without changing author CSS exposure.
        page.UpdateStyle().unwrap();
        {
            let _heap = foundation::LayoutHeapScope::new();
            let node = id(&page.state, "lanes");
            let main = page.MainDocument();
            let mut owner = main.engines.document.borrow_mut();
            let document = owner.GetDocumentMut();
            let index = document.FindNodeById(node).unwrap();
            let mut style = document.ResolvedStyleFor(index).unwrap().clone();
            let mut builder =
                ComputedStyleBuilder::from_style(unsafe { &*style.computed_style_owner.Get() });
            builder.SetDisplay(EDisplay::kGridLanes);
            style.SetComputedStyleOwner(foundation::Persistent::from_ptr(
                builder.TakeStyle().cast_mut(),
            ));
            document.SetResolvedStyle(index, style);
        }
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        for (name, engine) in [("lanes", &lanes), ("math", &math)] {
            assert!(
                engine.calls().into_iter().all(|n| n > 0),
                "{name}: {:?}",
                engine.calls()
            );
            assert_eq!(
                geometry(&page.state, id(&page.state, name))[0].width,
                f64::from(engine.width)
            );
        }
        let before = [lanes.calls(), math.calls()];
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!([lanes.calls(), math.calls()], before);
        // The parent's frozen registry also serves anonymous wrappers after
        // the attachment pass (and the temporary registry) have gone away.
        with_root(&page, |root| {
            assert_eq!(axis_height(root), Some(LayoutUnit::from_signed(20)));
            for (display, host) in [
                (EDisplay::kInlineGridLanes, &lanes),
                (EDisplay::kBlockMath, &math),
            ] {
                let calls = host.calls();
                let ptr = LayoutBlock::CreateAnonymousWithParentAndDisplay(
                    root.GetLayoutObject(),
                    display,
                );
                let block = unsafe { &mut *ptr };
                let identity = (
                    block.RuntimeClass(),
                    block.IsMathMLRoot(),
                    block.IsMonolithic(),
                );
                // This fixture does not attach the anonymous child to the tree.
                block.Destroy();
                assert_eq!(
                    identity,
                    (
                        host.class,
                        false,
                        host.class == LayoutObjectClass::MathMLBlock
                    )
                );
                assert_eq!(host.calls(), [calls[0] + 1, calls[1], calls[2]]);
            }
        });
        drop(page);
        assert_eq!(Arc::strong_count(&lanes), 1);
        assert_eq!(Arc::strong_count(&math), 1);
    });
}

#[test]
#[should_panic(expected = "grid-lanes algorithms and objects must share the same engine")]
fn grid_lanes_rejects_a_factory_without_its_algorithm() {
    let mut registry = layout::CreateLayoutRegistry(Default::default());
    registry.objects.grid_lanes = Some(HostBlock::new(LayoutObjectClass::GridLanes, 43));
    let _ = layout::LayoutEngine::new(&registry);
}

#[test]
#[should_panic(expected = "mathml algorithms and objects must share the same engine")]
fn mathml_rejects_a_factory_from_another_instance() {
    let mut registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        mathml: Some(HostBlock::new(LayoutObjectClass::MathMLBlock, 61)),
        ..Default::default()
    });
    registry.objects.mathml = Some(HostBlock::new(LayoutObjectClass::MathMLBlock, 61));
    let _ = layout::LayoutEngine::new(&registry);
}

#[test]
fn omitted_block_families_fail_only_on_demand() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(&context, Default::default());
        page.ParseDocumentSource("<!doctype html><div style='display:grid'></div>")
            .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        with_root(&page, |root| {
            for (display, family) in [
                (EDisplay::kGridLanes, "grid-lanes"),
                (EDisplay::kBlockMath, "mathml"),
            ] {
                let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    LayoutBlock::CreateAnonymousWithParentAndDisplay(
                        root.GetLayoutObject(),
                        display,
                    );
                }))
                .unwrap_err();
                let error = failure
                    .downcast_ref::<foundation::UnsupportedLayout>()
                    .unwrap();
                assert!(error.to_string().contains(family), "{error}");
            }
        });
    });
}
