//! A host can supply one stateful package for construction, sizing and layout.
use super::*;
use layout::registry::{
    ComputedStyle, ILayoutAlgorithmEngine, ILayoutObjectFactory, LayoutObject,
    LayoutObjectCreation, LayoutResult, MinMaxSizesResult,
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
    mappings: AtomicUsize,
}

impl<A: ?Sized, F: ?Sized> PackageProbe<A, F> {
    fn new(algorithm: Arc<A>, factory: Arc<F>) -> Self {
        Self {
            algorithm,
            factory,
            creates: AtomicUsize::new(0),
            measures: AtomicUsize::new(0),
            layouts: AtomicUsize::new(0),
            mappings: AtomicUsize::new(0),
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

type FlexProbe =
    PackageProbe<layout::registry::BlockAlgorithm, dyn layout::registry::IFlexLayoutObjectEngine>;
impl layout::registry::IAnonymousLayoutBlockFactory for FlexProbe {
    fn CreateAnonymous(&self) -> *mut layout::registry::LayoutBlock {
        self.factory.CreateAnonymous()
    }
}
impl layout::registry::IFlexLayoutObjectEngine for FlexProbe {
    fn StitchedRowGapIndex(
        &self,
        object: *const LayoutObject,
        fragment: &layout::registry::PhysicalBoxFragment,
        gap: usize,
        line: Option<usize>,
    ) -> usize {
        self.factory
            .StitchedRowGapIndex(object, fragment, gap, line)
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
        self.mappings.fetch_add(1, Ordering::Relaxed);
        self.algorithm.GetOffsetMapping(block)
    }
}

#[test]
fn injected_flex_package_is_shared_across_document_replacement() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut registry = crate::CreateLayoutRegistry();
        let probe = Arc::new(PackageProbe::new(
            registry.algorithms.flex.take().unwrap(),
            registry.objects.flex.take().unwrap(),
        ));
        registry.algorithms.flex = Some(probe.clone());
        registry.objects.flex = Some(probe.clone());
        let layout = layout::LayoutEngine::new(&registry);
        drop(registry);
        let rendering = PageRendering {
            layout: Some(Rc::new(RefCell::new(layout))),
            ..styled_engines()
        };
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for width in [40, 75] {
            let created = probe.creates.load(Ordering::Relaxed);
            let measured = probe.measures.load(Ordering::Relaxed);
            let laid_out = probe.layouts.load(Ordering::Relaxed);
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><div style="display:flex;width:max-content">
                    <div style="width:{width}px;height:10px"></div>
                </div>"#
            ))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(probe.creates.load(Ordering::Relaxed) > created);
            assert!(probe.measures.load(Ordering::Relaxed) > measured);
            assert!(probe.layouts.load(Ordering::Relaxed) > laid_out);
            // Only the two frozen slots and this test own the package.
            assert_eq!(Arc::strong_count(&probe), 3);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&probe), 1);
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
        let rendering = PageRendering {
            layout: Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry)))),
            ..styled_engines()
        };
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
fn specialized_layout_engines_receive_their_own_inputs() {
    use layout::registry::{
        BoxFragmentBuilder, ExclusionSpace, FloatShapeUpdate, IFloatLayoutEngine,
        IOutOfFlowLayoutEngine, LayoutBox, LayoutUnit, LogicalSize, PositionedFloat, Shape,
        UnpositionedFloat,
    };

    struct Specialized {
        float: Arc<dyn IFloatLayoutEngine>,
        positioned: Arc<dyn IOutOfFlowLayoutEngine>,
        float_calls: AtomicUsize,
        positioned_calls: AtomicUsize,
    }

    impl IFloatLayoutEngine for Specialized {
        fn PerformanceOwner(&self) -> &'static str {
            self.float.PerformanceOwner()
        }
        fn MarginBoxInlineSize(&self, float: *mut UnpositionedFloat) -> LayoutUnit {
            self.float.MarginBoxInlineSize(float)
        }
        fn Position(
            &self,
            float: *mut UnpositionedFloat,
            space: *mut ExclusionSpace,
        ) -> PositionedFloat {
            self.float_calls.fetch_add(1, Ordering::Relaxed);
            self.float.Position(float, space)
        }
        fn CreateShape(
            &self,
            layout_box: &LayoutBox,
            size: LogicalSize,
            basis: LayoutUnit,
        ) -> Option<Box<dyn Shape>> {
            self.float.CreateShape(layout_box, size, basis)
        }
        fn UpdateShapeOutside(&self, update: FloatShapeUpdate<'_>) {
            self.float.UpdateShapeOutside(update)
        }
    }

    impl IOutOfFlowLayoutEngine for Specialized {
        fn PerformanceOwner(&self) -> &'static str {
            self.positioned.PerformanceOwner()
        }
        fn Run(&self, builder: &mut BoxFragmentBuilder) {
            if builder.HasOutOfFlowPositionedCandidates() {
                self.positioned_calls.fetch_add(1, Ordering::Relaxed);
            }
            self.positioned.Run(builder)
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut registry = crate::CreateLayoutRegistry();
        let algorithms = &mut registry.algorithms;
        let probe = Arc::new(Specialized {
            float: algorithms.float.take().unwrap(),
            positioned: algorithms.out_of_flow.take().unwrap(),
            float_calls: AtomicUsize::new(0),
            positioned_calls: AtomicUsize::new(0),
        });
        algorithms.float = Some(probe.clone());
        algorithms.out_of_flow = Some(probe.clone());
        let rendering = PageRendering {
            layout: Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry)))),
            ..styled_engines()
        };
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.ParseDocumentSource(
            r#"<!doctype html><div style="position:relative;width:160px">
            <div style="float:left;width:24px;height:12px"></div>
            <span style="display:inline-block;width:20px;height:10px"></span>
            <div style="position:absolute;top:0;left:0;width:10px;height:8px"></div>
        </div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(probe.float_calls.load(Ordering::Relaxed) > 0);
        assert!(probe.positioned_calls.load(Ordering::Relaxed) > 0);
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
            let rendering = PageRendering {
                layout: Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry)))),
                ..styled_engines()
            };
            let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
            page.ParseDocumentSource("<!doctype html><p>hello</p>")
                .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            (page, probe)
        };
        let (first, a) = create();
        let (_second, b) = create();
        let before = a.mappings.load(Ordering::Relaxed);
        let other = b.mappings.load(Ordering::Relaxed);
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
        assert!(a.mappings.load(Ordering::Relaxed) > before);
        assert_eq!(b.mappings.load(Ordering::Relaxed), other);
    });
}

use layout::queries::selection::{SelectionMutation, SelectionStyleAndPaintInvalidation};
use layout::registry::{ILayoutSelectionEngine, LayoutRead, LayoutSelectionEngine, LayoutWrite};

#[derive(Default)]
struct SelectionProbe {
    invalidations: std::sync::Mutex<Vec<u64>>,
}
impl ILayoutSelectionEngine for SelectionProbe {
    fn Apply(&self, pass: LayoutWrite<'_>, mutation: SelectionMutation<'_>) -> bool {
        if let SelectionMutation::InvalidateTextOverflowLayoutForNode { node_id } = &mutation {
            self.invalidations.lock().unwrap().push(*node_id);
        }
        LayoutSelectionEngine.Apply(pass, mutation)
    }
    fn SelectionTextOverflowOwnerIdentity(&self, pass: LayoutRead<'_>, id: u64) -> Option<usize> {
        LayoutSelectionEngine.SelectionTextOverflowOwnerIdentity(pass, id)
    }
    fn InvalidateStyleAndPaintForSelection(
        &self,
        pass: LayoutWrite<'_>,
    ) -> SelectionStyleAndPaintInvalidation {
        LayoutSelectionEngine.InvalidateStyleAndPaintForSelection(pass)
    }
    fn SetContainsSelectionFocusByIdentity(
        &self,
        pass: LayoutWrite<'_>,
        owner: usize,
        focus: bool,
    ) -> Option<u64> {
        LayoutSelectionEngine.SetContainsSelectionFocusByIdentity(pass, owner, focus)
    }
    fn AbsoluteLayoutSelectionBounds(&self, pass: LayoutRead<'_>) -> gfx::Rect {
        LayoutSelectionEngine.AbsoluteLayoutSelectionBounds(pass)
    }
    fn TextControlValueWithHardLineBreaks(
        &self,
        pass: LayoutRead<'_>,
        id: u64,
    ) -> Option<Rc<[u16]>> {
        assert!(pass.Geometry().is_some());
        Some(Rc::from([id as u16]))
    }
}

#[test]
fn selection_defers_text_overflow_layout_until_the_document_task() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Arc::new(SelectionProbe::default());
        let mut registry = crate::CreateLayoutRegistry();
        registry.selection = Some(probe.clone());
        let rendering = PageRendering {
            layout: Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry)))),
            ..PageRendering::new(&context.memory_allocator)
        };
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.interaction = Some(crate::InteractionComponents::default().into());
        let mut page = Page::new(config).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource(
            "<!doctype html><div contenteditable id='edit' style='width:30px;overflow:hidden;\
             text-overflow:ellipsis;white-space:nowrap'>long editable text</div>",
        )
        .unwrap();
        page.RunTask().unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();

        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let frame = page.state.RootInteraction().unwrap();
        let block = id(&page.state, "edit");
        let node_id = {
            let doc = page.MainDocument();
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(block).unwrap();
            document.Node(document.Node(index).Children()[0]).Id()
        };
        let point = dom::DOMBoundaryPoint { node_id, offset: 1 };
        let caret = dom::DOMStaticRange {
            start: point,
            end: point,
        };
        for range in [Some(caret), None] {
            assert!(frame.SetDOMSelectionFromRange(range));
            assert!(probe.invalidations.lock().unwrap().is_empty());
            page.RunTask().unwrap();
            let mut invalidations = probe.invalidations.lock().unwrap();
            assert_eq!(invalidations.as_slice(), &[block]);
            invalidations.clear();
        }
    });
}

#[test]
fn resident_queries_and_published_geometry_use_the_same_optional_engines() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut registry = crate::CreateLayoutRegistry();
        registry.scroll = None;
        registry.pointer = None;
        registry.intersection = None;
        registry.selection = Some(Arc::new(SelectionProbe::default()));
        let rendering = PageRendering {
            layout: Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry)))),
            ..styled_engines()
        };
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.ParseDocumentSource("<!doctype html><div style='height:500px'></div>").unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let _lease = page.LeaseLayoutDocument().unwrap();
        let layout = page.TryGetLayoutEngine().unwrap();
        assert!(layout.Pointer().HasLayoutView());
        assert!(layout.Pointer().MouseLayoutViewportScrollOffset().is_none());
        assert!(layout.Scroll().LayoutViewportVisibleContentSize().is_some());
        let query = layout.Query();
        let output = query.Output().unwrap();
        assert!(query.PageScaleGeometry().is_none());
        assert!(output.PageScaleGeometry().is_none());
        assert!(output.WheelScrollableAreaTraversal(1).next().is_none());
        assert_eq!(&*query.TextControlValueWithHardLineBreaks(7).unwrap(), &[7]);
        assert_eq!(&*output.TextControlValueWithHardLineBreaks(9).unwrap(), &[9]);
    });
}

#[test]
fn published_grid_tracks_and_table_geometry_survive_layout_heap_collection() {
    use layout::result::{LayoutMetric, PhysicalBoxFragment};

    crate::test_thread::run(|| {
        let mut page = page_for(
            "<!doctype html><style>td{border:1px solid}table{border-collapse:collapse}</style>
             <div id='grid' style='display:grid;grid-template-columns:40px 80px'><b></b><b></b></div>
             <table><tr><td>a<td>b<tr><td>c<td>d</table>",
            None,
        );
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
    });
}
