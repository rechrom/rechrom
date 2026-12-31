//! A host can supply one stateful package for construction, sizing and layout.
#[cfg(feature = "inline_layout")]
mod block;
#[cfg(feature = "inline_layout")]
mod floats;
#[cfg(feature = "inline_layout")]
mod forms;
#[cfg(feature = "inline_layout")]
mod list;
#[cfg(feature = "inline_layout")]
mod multicol;
use super::*;
use layout::object::LayoutReplaced;
use layout::registry::{
    ComputedStyle, FlexLayoutEngine, GridLayoutEngine, IAnonymousLayoutBlockFactory,
    IFlexLayoutEngine, IGridLayoutEngine, ILayoutAlgorithmEngine, ILayoutObjectFactory,
    IReplacedLayoutEngine, IReplacedLayoutObjectFactory, LayoutInputNode, PhysicalNaturalSizingInfo,
    ReplacedImageResourceFacts, ReplacedLayoutEngine,
    LayoutAlgorithmData, LayoutBox, LayoutObject, LayoutObjectCreation, LayoutResult, LayoutUnit,
    LogicalRect, MinMaxSizesResult, PhysicalBoxFragment, StyleChangeContext, StyleDifference,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

/// The same decorator accepts either slot without knowing the node type.
struct PackageProbe<A: ?Sized, F: ?Sized> {
    algorithm: Arc<A>,
    factory: Arc<F>,
    creates: AtomicUsize,
    measures: AtomicUsize,
    layouts: AtomicUsize,
    reads: AtomicUsize,
    updates: AtomicUsize,
}

impl<A: ?Sized, F: ?Sized> PackageProbe<A, F> {
    fn new(algorithm: Arc<A>, factory: Arc<F>) -> Self {
        Self {
            algorithm,
            factory,
            creates: AtomicUsize::new(0),
            measures: AtomicUsize::new(0),
            layouts: AtomicUsize::new(0),
            reads: AtomicUsize::new(0),
            updates: AtomicUsize::new(0),
        }
    }
}

impl<A: ?Sized + Send + Sync, F: ?Sized + ILayoutObjectFactory> ILayoutObjectFactory
    for PackageProbe<A, F>
{
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        self.creates.fetch_add(1, Ordering::Relaxed);
        self.factory.Create(creation, style)
    }
}

impl<L, M, A: ?Sized + ILayoutAlgorithmEngine<L, M>, F: ?Sized + Send + Sync>
    ILayoutAlgorithmEngine<L, M> for PackageProbe<A, F>
{
    fn PerformanceOwner(&self) -> &'static str {
        self.algorithm.PerformanceOwner()
    }
    fn RootTraceName(&self) -> Option<&'static str> {
        self.algorithm.RootTraceName()
    }
    fn Layout(&self, params: L) -> *const LayoutResult {
        self.layouts.fetch_add(1, Ordering::Relaxed);
        self.algorithm.Layout(params)
    }
    fn Measure(&self, params: M) -> MinMaxSizesResult {
        self.measures.fetch_add(1, Ordering::Relaxed);
        self.algorithm.Measure(params)
    }
}

impl<E> PackageProbe<E, E> {
    fn observe(engine: E) -> Arc<Self> {
        let engine = Arc::new(engine);
        Arc::new(Self::new(engine.clone(), engine))
    }

    fn counts(&self) -> [usize; 3] {
        [&self.creates, &self.measures, &self.layouts].map(|count| count.load(Ordering::Relaxed))
    }
}

impl<E: IAnonymousLayoutBlockFactory> IAnonymousLayoutBlockFactory for PackageProbe<E, E> {
    fn CreateAnonymous(&self) -> *mut layout::registry::LayoutBlock {
        self.factory.CreateAnonymous()
    }
}

impl IReplacedLayoutEngine for PackageProbe<ReplacedLayoutEngine, ReplacedLayoutEngine> {
    fn NaturalSizingInfo(&self, node: &LayoutInputNode) -> PhysicalNaturalSizingInfo {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.algorithm.NaturalSizingInfo(node)
    }
}

impl IReplacedLayoutObjectFactory for PackageProbe<ReplacedLayoutEngine, ReplacedLayoutEngine> {
    fn RespectsCSSOverflow(&self, object: &LayoutReplaced) -> bool {
        self.factory.RespectsCSSOverflow(object)
    }
    fn ImageResourceFacts(&self, object: &LayoutReplaced) -> ReplacedImageResourceFacts {
        self.factory.ImageResourceFacts(object)
    }
    fn UpdateImageState(&self, object: &mut LayoutReplaced) -> ReplacedImageResourceFacts {
        self.factory.UpdateImageState(object)
    }
    fn UpdateImageResource(
        &self,
        object: &mut LayoutReplaced,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool {
        self.updates.fetch_add(1, Ordering::Relaxed);
        self.factory.UpdateImageResource(object, update)
    }
    fn UpdateVideoPosterResource(
        &self,
        object: &mut LayoutReplaced,
        update: image_resource::ImageResourceContentUpdate,
    ) -> bool {
        self.factory.UpdateVideoPosterResource(object, update)
    }
    fn UseBrokenImageResource(
        &self,
        object: &mut LayoutReplaced,
        variants: image_resource::platform_resources::BrokenImageResourceVariants,
        scale: f64,
    ) -> bool {
        self.factory.UseBrokenImageResource(object, variants, scale)
    }
    fn UpdateVideoState(&self, object: &mut LayoutReplaced) {
        self.factory.UpdateVideoState(object);
    }
}

impl IFlexLayoutEngine for PackageProbe<FlexLayoutEngine, FlexLayoutEngine> {
    fn StitchedRowGapIndex(
        &self,
        object: *const LayoutObject,
        fragment: &PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize {
        self.factory.StitchedRowGapIndex(object, fragment, gap, line)
    }
}

impl IGridLayoutEngine for PackageProbe<GridLayoutEngine, GridLayoutEngine> {
    fn AddChild(&self, object: *mut LayoutObject, child: *mut LayoutObject, before: *mut LayoutObject) {
        self.factory.AddChild(object, child, before);
    }
    fn RemoveChild(&self, object: *mut LayoutObject, child: *mut LayoutObject) {
        self.factory.RemoveChild(object, child);
    }
    fn StyleDidChange(
        &self,
        object: *mut LayoutObject,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        self.factory.StyleDidChange(object, difference, old_style, new_style, context);
    }
    fn StitchedRowGapIndex(
        &self,
        object: *const LayoutObject,
        fragment: &PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize {
        self.factory.StitchedRowGapIndex(object, fragment, gap, line)
    }
    fn AdjustAnchorContainingBlock(
        &self,
        object: &LayoutBox,
        data: LayoutAlgorithmData,
        style: &ComputedStyle,
        padding: &LogicalRect,
        query: &LayoutBox,
    ) -> LogicalRect {
        self.factory.AdjustAnchorContainingBlock(object, data, style, padding, query)
    }
    fn TrackSizesForComputedStyle(
        &self,
        object: *const LayoutObject,
        columns: bool,
    ) -> Option<Vec<LayoutUnit>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.factory.TrackSizesForComputedStyle(object, columns)
    }
}
#[cfg(feature = "inline_layout")]
type InlineProbe = PackageProbe<
    layout::registry::InlineAlgorithm,
    dyn layout::registry::IInlineLayoutObjectEngine,
>;
#[cfg(feature = "inline_layout")]
impl layout::registry::IInlineLayoutObjectEngine for InlineProbe {
    fn InsertInlineTextChild(
        &self,
        parent: &mut LayoutObject,
        child: &mut LayoutObject,
        before: *mut LayoutObject,
    ) -> bool {
        self.factory.InsertInlineTextChild(parent, child, before)
    }
    fn UpdateInlineStyle(
        &self,
        block: &mut layout::registry::LayoutBlockFlow,
        old_style: *const layout::registry::ComputedStyle,
        new_style: &layout::registry::ComputedStyle,
    ) {
        self.factory.UpdateInlineStyle(block, old_style, new_style)
    }
    fn UpdateAnonymousTextCombineStyle(
        &self,
        child: &mut LayoutObject,
        builder: &mut layout::registry::ComputedStyleBuilder,
    ) {
        self.factory.UpdateAnonymousTextCombineStyle(child, builder)
    }
    fn AdjustCombinedTextStyle(&self, builder: &mut layout::registry::ComputedStyleBuilder) {
        self.factory.AdjustCombinedTextStyle(builder)
    }
    fn IsTextFragmentSelected(&self, text: &layout::registry::LayoutText) -> bool {
        self.factory.IsTextFragmentSelected(text)
    }
    fn TextFragmentSelectionFacts(
        &self,
        text: &layout::registry::LayoutText,
    ) -> layout::registry::TextFragmentSelectionFacts {
        self.factory.TextFragmentSelectionFacts(text)
    }
    fn AdjustTextCombineBoundingBox(
        &self,
        object: &LayoutObject,
        rect: &foundation::PhysicalRect,
    ) -> foundation::PhysicalRect {
        self.factory.AdjustTextCombineBoundingBox(object, rect)
    }
    fn RecalcTextCombineContentsInkOverflow(
        &self,
        object: &LayoutObject,
        cursor: &layout::registry::InlineCursor,
    ) -> foundation::PhysicalRect {
        self.factory
            .RecalcTextCombineContentsInkOverflow(object, cursor)
    }
}

#[cfg(feature = "inline_layout")]
impl layout::registry::IInlineFormattingEngine for InlineProbe {
    fn PrepareLayoutIfNeeded(&self, node: &layout::registry::InlineNode) {
        self.algorithm.PrepareLayoutIfNeeded(node)
    }
    fn ReuseLines(
        &self,
        node: &layout::registry::InlineNode,
        previous: &layout::registry::PhysicalBoxFragment,
        builder: &mut layout::registry::BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<layout::registry::AddPreviousItemsResult> {
        self.algorithm
            .ReuseLines(node, previous, builder, lines_until_clamp)
    }
    fn LayoutParagraph(
        &self,
        container: &mut dyn layout::registry::IInlineContainer,
        node: &layout::registry::InlineNode,
        scale: Option<&layout::registry::ParagraphScale>,
    ) -> *const LayoutResult {
        self.algorithm.LayoutParagraph(container, node, scale)
    }
    fn MeasureParagraphScale(
        &self,
        node: &layout::registry::InlineNode,
        fragment: &layout::registry::PhysicalFragment,
        width: layout::registry::LayoutUnit,
    ) -> layout::registry::ParagraphScale {
        self.algorithm.MeasureParagraphScale(node, fragment, width)
    }
    fn GetOffsetMapping(
        &self,
        block: *mut layout::registry::LayoutBlockFlow,
    ) -> *const layout::registry::OffsetMapping {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.algorithm.GetOffsetMapping(block)
    }
}

#[cfg(feature = "inline_layout")]
#[test]
fn replaced_measurement_and_image_updates_use_the_same_engine() {
    use std::sync::atomic::Ordering::Relaxed;

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let image = PackageProbe::observe(ReplacedLayoutEngine);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            replaced: Some(image.clone()),
            ..Default::default()
        });
        // The page paint service supplies the SVG document image decoder.
        let mut rendering = PageRendering::default_in(&context.memory_allocator, None);
        rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let src = |w: usize| format!(
            "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='{w}' height='12'/%3E"
        );
        for width in [36, 52] {
            let before = image.counts();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><div style="display:flex;align-items:start">
                    <img id="hero" style="flex:0 0 min-content" src="{}">
                </div>"#, src(width)
            )).unwrap();
            let hero = id(&page.state, "hero");
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(geometry(&page.state, hero)[0].width, width as f64);
            let first = image.counts();
            assert!(before.into_iter().zip(first).all(|(a, b)| b > a), "{before:?} -> {first:?}");
            let updates = image.updates.load(Relaxed);
            let reads = image.reads.load(Relaxed);
            assert!(updates > 0 && reads > 0);
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: hero,
                name: "src".into(),
                value: src(width + 16),
                ..Default::default()
            }).unwrap();
            page.FinishSuppliedDocumentResources().unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(geometry(&page.state, hero)[0].width, (width + 16) as f64);
            assert!(image.updates.load(Relaxed) > updates);
            assert!(image.reads.load(Relaxed) > reads);
            let next = image.counts();
            assert_eq!(first[0], next[0], "src change must reuse the image box");
            assert!(next[1] > first[1] && next[2] > first[2]);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(image.counts(), next);
            assert_eq!(Arc::strong_count(&image), 3);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&image), 1);
    });
}

#[test]
fn injected_grid_and_flex_engines_follow_the_page_across_documents() {
    use layout::result::LayoutMetric;

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let flex = PackageProbe::observe(FlexLayoutEngine);
        let grid = PackageProbe::observe(GridLayoutEngine);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            flex: Some(flex.clone()),
            grid: Some(grid.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for width in [40., 75.] {
            let before = [flex.counts(), grid.counts()];
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><div id="flex" style="display:flex;width:max-content">
                    <div id="grid" style="display:grid;width:max-content;grid-template-columns:auto 13px;gap:4px">
                        <div style="width:{width}px;height:10px"></div><div></div>
                    </div>
                </div>"#
            ))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let after = [flex.counts(), grid.counts()];
            for (old, new) in before.into_iter().zip(after) {
                assert!(old.into_iter().zip(new).all(|(a, b)| b > a), "{old:?} -> {new:?}");
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!([flex.counts(), grid.counts()], after);

            // Used track sizes come from this document's grid object after the pass has ended.
            let _lease = page.LeaseLayoutDocument().unwrap();
            let engine = page.TryGetLayoutEngine().unwrap();
            let query = engine.Query();
            let output = query.Output().unwrap();
            let container = output.Node(id(&page.state, "flex")).unwrap();
            assert_eq!(container.Metric(LayoutMetric::OffsetWidth), Some(width + 17.));
            let child = output.Node(id(&page.state, "grid")).unwrap();
            let reads = grid.reads.load(Ordering::Relaxed);
            for (index, size) in [width, 13.].into_iter().enumerate() {
                let metric = LayoutMetric::GridTrackSize { columns: true, index };
                assert_eq!(child.Metric(metric), Some(size));
            }
            assert_eq!(grid.reads.load(Ordering::Relaxed), reads + 2);
            // Only the two frozen slots and this test own each engine.
            assert_eq!(Arc::strong_count(&flex), 3);
            assert_eq!(Arc::strong_count(&grid), 3);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&flex), 1);
        assert_eq!(Arc::strong_count(&grid), 1);
    });
}

#[cfg(feature = "inline_layout")]
#[test]
fn inline_uses_the_same_package_contract_for_measurement_and_layout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut registry = crate::CreateLayoutRegistry();
        let probe = Arc::new(PackageProbe::new(
            registry.algorithms.inline.take().unwrap(),
            registry.objects.inline.take().unwrap(),
        ));
        registry.algorithms.inline = Some(probe.clone());
        registry.objects.inline = Some(probe.clone());
        let mut rendering = styled_engines();
        rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.ParseDocumentSource(
            r#"<!doctype html><div id="parent" style="width:max-content"><span><span
                style="display:inline-block;width:41px;height:12px"></span></span></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(probe.creates.load(Ordering::Relaxed) > 0);
        assert!(probe.measures.load(Ordering::Relaxed) > 0);
        assert!(probe.layouts.load(Ordering::Relaxed) > 0);
        assert_eq!(
            geometry(&page.state, id(&page.state, "parent"))[0].width,
            41.
        );
        assert_eq!(Arc::strong_count(&probe), 3);
    });
}

#[cfg(feature = "inline_layout")]
#[test]
fn out_of_flow_engine_receives_positioned_candidates() {
    use layout::registry::{BoxFragmentBuilder, IOutOfFlowLayoutEngine, OutOfFlowLayoutEngine};
    use std::sync::atomic::Ordering::Relaxed;

    #[derive(Default)]
    struct ShiftPositioned {
        calls: AtomicUsize,
        shifted: AtomicUsize,
    }

    impl IOutOfFlowLayoutEngine for ShiftPositioned {
        fn PerformanceOwner(&self) -> &'static str {
            OutOfFlowLayoutEngine.PerformanceOwner()
        }
        fn Run(&self, builder: &mut BoxFragmentBuilder) {
            self.calls.fetch_add(1, Relaxed);
            let first = builder.Children().len();
            OutOfFlowLayoutEngine.Run(builder);
            // Only the positioned fragments appended by this container move.
            for index in first..builder.Children().len() {
                let mut offset = builder.Children()[index].offset;
                offset.inline_offset += LayoutUnit::from_signed(3);
                builder.SetChildOffset(index, offset);
                self.shifted.fetch_add(1, Relaxed);
            }
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Arc::new(ShiftPositioned::default());
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            out_of_flow: Some(probe.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let x = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].x;
        for left in [10, 24] {
            let before = probe.shifted.load(Relaxed);
            page.ParseDocumentSource(&format!(r#"<!doctype html><style>
                body{{margin:0}}
                #box{{position:relative;width:160px;height:80px}}
                #abs,#nested,#fixed{{position:absolute;top:0;width:16px;height:12px}}
                #abs{{left:{left}px}}
                #nested{{left:4px}}
                #fixed{{position:fixed;left:60px}}
                </style><div id="box"><div id="abs"><div id="nested"></div></div><div id="fixed"></div></div>"#)).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(probe.shifted.load(Relaxed) >= before + 3);
            assert_eq!(x(&page, "box"), 0.);
            assert_eq!(x(&page, "abs"), f64::from(left + 3));
            // The nested child inherits the parent's shift and adds its own.
            assert_eq!(x(&page, "nested"), f64::from(left + 3 + 4 + 3));
            assert_eq!(x(&page, "fixed"), 63.);
            let clean = probe.calls.load(Relaxed);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(probe.calls.load(Relaxed), clean);

            for (name, inset) in [("nested", 8), ("fixed", 90), ("abs", 36)] {
                let before = probe.shifted.load(Relaxed);
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, name),
                    name: "style".into(),
                    value: format!("left:{inset}px").into(),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert!(probe.shifted.load(Relaxed) > before, "{name}");
                let parent = if name == "abs" { 36 } else { left };
                assert_eq!(x(&page, "abs"), f64::from(parent + 3));
                assert_eq!(x(&page, "nested"), f64::from(parent + 3 + 8 + 3));
                assert_eq!(x(&page, "fixed"), if name == "nested" { 63. } else { 93. });
            }
            assert_eq!(Arc::strong_count(&probe), 2);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&probe), 1);
    });
}

#[cfg(feature = "inline_layout")]
#[test]
fn editing_uses_the_document_inline_engine_after_another_page_ran_layout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let create = || {
            let mut registry = crate::CreateLayoutRegistry();
            let probe = Arc::new(PackageProbe::new(
                registry.algorithms.inline.take().unwrap(),
                registry.objects.inline.take().unwrap(),
            ));
            registry.algorithms.inline = Some(probe.clone());
            registry.objects.inline = Some(probe.clone());
            let mut rendering = styled_engines();
            rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
            let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
            page.ParseDocumentSource("<!doctype html><p>hello</p>")
                .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            (page, probe)
        };
        let (first, a) = create();
        let (_second, b) = create();
        let before = a.reads.load(Ordering::Relaxed);
        let other = b.reads.load(Ordering::Relaxed);
        let main = main_document(&first.state);
        let text = {
            let owner = main.document.borrow();
            let doc = owner.GetDocument();
            (0..doc.NodeCount())
                .map(|i| doc.Node(i))
                .find(|node| node.Data() == "hello")
                .unwrap()
                .Id()
        };
        // As in Page::Dispatch, a lazy editing query may allocate a mapping.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let _lease = first.LeaseLayoutDocument().unwrap();
        let layout = first.TryGetLayoutEngine().unwrap();
        let query = layout.Query();
        let node = query.Output().unwrap().Node(text).unwrap();
        assert!(node.EditingFindMapping().is_some());
        assert!(a.reads.load(Ordering::Relaxed) > before);
        assert_eq!(b.reads.load(Ordering::Relaxed), other);
    });
}

/// Observe nested BlockNode calls without holding a lock across child layout.
struct TablePart {
    inner: Box<layout::registry::BlockAlgorithm>,
    calls: Arc<std::sync::Mutex<Vec<(&'static str, Option<i32>)>>>,
}

impl<'a> ILayoutAlgorithmEngine<layout::registry::BlockLayoutParams<'a>, layout::registry::BlockMeasureParams<'a>>
    for TablePart
{
    fn PerformanceOwner(&self) -> &'static str {
        self.inner.PerformanceOwner()
    }

    fn Layout(&self, params: layout::registry::BlockLayoutParams<'a>) -> *const LayoutResult {
        self.calls.lock().unwrap().push((self.PerformanceOwner(), None));
        let result = self.inner.Layout(params);
        let width = unsafe { &*result }.GetPhysicalFragment().Size().width.ToInt();
        self.calls.lock().unwrap().push((self.PerformanceOwner(), Some(width)));
        result
    }

    fn Measure(&self, _: layout::registry::BlockMeasureParams<'a>) -> MinMaxSizesResult {
        panic!("Table measures cells directly, never rows or sections");
    }
}

#[test]
fn published_grid_tracks_and_table_geometry_survive_layout_heap_collection() {
    use layout::registry::{BlockAlgorithm, TableLayoutEngine, TableRowEngine, TableSectionEngine};
    use layout::result::{LayoutMetric, PhysicalBoxFragment};

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let observe = |inner: Box<BlockAlgorithm>| -> Box<BlockAlgorithm> {
            Box::new(TablePart { inner, calls: calls.clone() })
        };
        let table = Arc::new(TableLayoutEngine::new(
            observe(Box::new(TableRowEngine)),
            observe(Box::new(TableSectionEngine)),
        ));
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            table: Some(table.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();

        for width in [60, 90] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><style>table{{border-spacing:0;width:max-content}}td{{padding:0}}</style>
                 <table><tbody><tr><td colspan=2><div style='width:{width}px;height:10px'></div>
                 <tr><td><td></tbody></table>"
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(*calls.lock().unwrap(), [
                ("table_section", None),
                ("table_row", None), ("table_row", Some(width)),
                ("table_row", None), ("table_row", Some(width)),
                ("table_section", Some(width)),
            ]);
            calls.lock().unwrap().clear();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(calls.lock().unwrap().is_empty());
            assert_eq!(Arc::strong_count(&table), 3);
        }

        page.ParseDocumentSource(
            "<!doctype html><style>td{border:1px solid}table{border-collapse:collapse}</style>
             <div id='grid' style='display:grid;grid-template-columns:40px 80px'><b></b><b></b></div>
             <table><tr><td>a<td>b<tr><td>c<td>d</table>"
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let grid = id(&page.state, "grid");
        foundation::CollectLayoutHeapForTesting();
        let _lease = page.LeaseLayoutDocument().unwrap();
        let engine = page.TryGetLayoutEngine().unwrap();
        let query = engine.Query();
        let output = query.Output().unwrap();
        let node = output.Node(grid).unwrap();
        for (index, width) in [40., 80.].into_iter().enumerate() {
            let metric = LayoutMetric::GridTrackSize { columns: true, index };
            assert_eq!(node.Metric(metric), Some(width));
        }

        let result = engine.GetLayoutResult().unwrap();
        let mut walk = vec![result.FragmentCursor()];
        let mut cells = [0; 2];
        let mut tables = 0;
        while let Some(cursor) = walk.pop() {
            walk.extend(cursor.Children());
            let Some(fragment) = cursor.PhysicalFragment() else { continue };
            if !fragment.IsBox() || !(fragment.IsTable() || fragment.IsTableCell()) {
                continue;
            }
            let table_box = unsafe {
                &*foundation::DynamicTo::<PhysicalBoxFragment>(fragment as *const _)
            };
            if fragment.IsTableCell() {
                cells[table_box.TableCellColumnIndex() as usize] += 1;
            } else {
                tables += 1;
                // No explicit col elements. The count still includes both columns.
                assert_eq!(table_box.TableColumnCount(), 2);
                assert!(!table_box.TableCollapsedBordersGeometry().is_null());
            }
        }
        assert_eq!(tables, 1);
        assert_eq!(cells, [2, 2]);
        drop(engine);
        drop(_lease);
        drop(page);
        assert_eq!(Arc::strong_count(&table), 1);
    });
}
