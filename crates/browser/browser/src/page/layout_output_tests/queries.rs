//! A published result and the live frame must consult the same services.
use layout::lifecycle::PaintInputScope as _;
use super::*;
use foundation::{CompositorElementId, PhysicalOffset};
use intersection_observer::{
    geometry_flags as flags, CachedRects, IntersectionGeometry, IntersectionObserverParams,
    OcclusionState, RequiredIntersectionMechanism, RootGeometry,
};
use layout::mutation::{PointerMutation, ScrollMutation};
use layout::object::Scrollbar;
use layout::queries::{
    pointer::*,
    scroll::{ScrollOffsetUpdate, NativeScrollFrameGeometry, NativeScrollSource},
    NativeAutoscrollLayout, NativeAutoscrollSource, NativeCompositorScrollArea,
    NativeLogicalScrollArea, NativePageScaleGeometry, NativeUserScrollSource,
    NativeWheelScrollableAreaTraversal,
};
use layout::registry::{
    ILayoutIntersectionEngine, ILayoutPointerEngine, ILayoutScrollEngine, IScrollMarkerEngine,
    LayoutBox, LayoutIntersectionEngine, LayoutObject, LayoutPointerEngine, LayoutRead,
    LayoutScrollEngine, LayoutWrite, ScrollMarkerEngine, ScrollTimelineEngine,
};
use layout::result::NativeIntersectionRoot;
use layout::values::{
    NativeScrollMarkerScroller, NativeScrollResult, NativeScrollTimelineOffsets,
    NativeScrollbarActivity, ResizerHitTestType, ScrollAlignment, ScrollIntoViewParams,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc,
};

fn params() -> IntersectionObserverParams {
    IntersectionObserverParams {
        thresholds: vec![0.],
        ..Default::default()
    }
}

use layout::queries::selection::{SelectionMutation, SelectionStyleAndPaintInvalidation};
use layout::registry::{ILayoutSelectionEngine, LayoutSelectionEngine};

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
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            selection: Some(probe.clone()),
            ..Default::default()
        });
        let mut rendering = PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(crate::InteractionComponents::default().into()),
        );
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        let config = PageConfig::new(&context, 320., 200., rendering);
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
fn client_rects_apply_fractional_frame_zoom_before_widening() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut config = PageConfig::new(&context, 320., 200., layout_engines());
        config.scale = 1.25;
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(
            "<!doctype html><div id='thin' style='width:13px;height:0.015625px'></div>",
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let target = id(&page.state, "thin");
        let _lease = page.LeaseLayoutDocument().unwrap();
        let layout = page.TryGetLayoutEngine().unwrap();
        let query = layout.Query();
        let output = query.Output().unwrap();
        let node = output.Node(target).unwrap();

        let client = node.HTMLClientRectsForDocument(1.25, true);
        let bounds = node.HTMLBoundingClientRectForDocument(1.25, true);
        assert_eq!(client.len(), 1);
        assert_eq!(client[0].height, f64::from(0.0125_f32));
        assert_eq!(client[0].height, f64::from(bounds.height()));
        assert_eq!(node.ClientRects()[0].height, 1.0 / 64.0);
    });
}

#[test]
fn script_reads_the_union_of_fragment_bounds_before_zoom_adjustment() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::new(
            &context,
            320.,
            200.,
            PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
        );
        config.scripts = crate::ScriptConfig::Enabled;
        config.scale = 1.25;
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(concat!(
            "<!doctype html><body style='margin:0'>",
            "<div style='margin:8.25px;column-count:3;column-fill:auto;",
            "width:272.5px;column-gap:7.5px;height:33.75px'>",
            "<div id=box style='height:81.15625px;width:42.8125px'></div></div>",
        ))
        .unwrap();
        page.RunTask().unwrap();
        let result = page
            .Evaluate(
                r#"(() => {
                    const box = document.getElementById('box');
                    const prior = box.getClientRects();
                    box.style.height = '43.125px';
                    const bounds = box.getBoundingClientRect();
                    const current = box.getClientRects();
                    if (prior.length !== 3 || current.length !== 2 ||
                        current[1].x !== 101.5875015258789 ||
                        bounds.width !== 136.15000915527344)
                        throw Error('fragmented rectangle was scaled before union');
                })()"#,
                "fragment-bounds",
            )
            .unwrap();
        assert!(result.Succeeded(), "{:?}", result.exception);
    });
}

#[test]
fn resident_queries_and_published_geometry_use_the_same_optional_engines() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            scroll: None,
            pointer: None,
            intersection: None,
            selection: Some(Arc::new(SelectionProbe::default())),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.ParseDocumentSource(
            "<!doctype html><div id='box' style='height:500px;overflow:hidden'></div>",
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let target = id(&page.state, "box");
        let _lease = page.LeaseLayoutDocument().unwrap();
        let layout = page.TryGetLayoutEngine().unwrap();
        assert!(layout.Query().HasLayoutView());
        assert!(layout.Query().MouseLayoutViewportScrollOffset().is_none());
        assert!(layout.Query().LayoutViewportVisibleContentSize().is_some());
        assert!(!layout.Query().IsScrollContainer(target));
        let query = layout.Query();
        let output = query.Output().unwrap();
        assert!(output.Node(target).is_some());

        // A borrowed view preserves occurrence order, including nested walks.
        use layout::result::{PaintFragmentCursor, PaintFragmentView};
        fn check_walk(view: PaintFragmentView<'_>, cursor: PaintFragmentCursor<'_>) {
            let data = cursor.PaintData();
            assert_eq!(view.Identity(), (
                data.ViewNodeId(),
                data.ViewFragmentInstanceId(),
                data.paint.DisplayItemClientId(),
                data.ViewDisplayItemFragment(),
            ));
            let mut children = view.GetChildren();
            for expected in cursor.Children() {
                check_walk(children.next().unwrap(), expected);
            }
            assert!(children.next().is_none());
        }
        let tree = layout.Fragments().unwrap();
        let root = tree.Root().unwrap();
        let first = root.ChildIds().next().unwrap();
        assert!(root.GetChildren().next().unwrap().Id() == first);
        assert!(root.Id() != first);
        assert!(tree.Ids().unwrap().zip(tree.Iter().unwrap()).all(|(id, view)| {
            let facts = tree.Query(id).unwrap();
            facts.Identity() == view.Identity()
                && facts.NodeId() == view.NodeId()
                && facts.Kind() == view.Kind()
                && facts.Size().width == view.Size().width.ToDouble()
        }));
        let mut observed = None;
        query.Query(layout::queries::LayoutQueryRequest::Fragment {
            id: first,
            read: &mut |facts| observed = Some(facts.Identity()),
        });
        assert_eq!(observed, Some(tree.Query(first).unwrap().Identity()));
        // No iterator is live. The writer resolves this one occurrence.
        let identity = unsafe {
            layout.WriteFragmentPaintData(first, |data| data.PaintIdentity())
        };
        assert_eq!(identity, Some(root.GetChildren().next().unwrap().Identity()));
        layout.WithPaintInput(|input| check_walk(root, input.PaintCursor())).unwrap();
        let mut walk = tree.Iter().unwrap();
        assert_eq!(walk.next().unwrap().Identity(), root.Identity());
        assert_eq!(walk.Depth(), 0);
        assert!(walk.map(|v| v.Identity()).eq(root.Descendants().map(|v| v.Identity())));
        let mut pruned = root.Iter();
        pruned.next().unwrap();
        pruned.SkipChildren();
        assert!(pruned.next().is_none());
        let mut siblings = root.GetChildren();
        let mut walk = root.Descendants();
        while let Some(child) = walk.next() {
            assert_eq!(walk.Depth(), 1);
            assert_eq!(child.Identity(), siblings.next().unwrap().Identity());
            walk.SkipChildren();
        }
        assert!(siblings.next().is_none());

        assert!(layout.Query().MouseCoordinateLayout(target).is_none());
        assert!(output.MouseCoordinateLayout(target).is_none());
        assert_eq!(
            query
                .ComputeIntersectionGeometryForNode(
                    target,
                    None,
                    true,
                    OcclusionState::Unknown,
                    &params(),
                    0,
                    &mut None,
                    &mut CachedRects::default(),
                )
                .unwrap_err(),
            RequiredIntersectionMechanism::LayoutGeometry,
        );
        assert!(query.PageScaleGeometry().is_none());
        assert!(output.PageScaleGeometry().is_none());
        assert!(output.WheelScrollableAreaTraversal(1).next().is_none());
        assert_eq!(&*query.TextControlValueWithHardLineBreaks(7).unwrap(), &[7]);
        assert_eq!(
            &*output.TextControlValueWithHardLineBreaks(9).unwrap(),
            &[9]
        );
    });
}

// Keep unrelated operations on the real implementations, including the
// mutable sources that must retain their original document lifetime.
macro_rules! delegate {
    ($this:ident, $engine:expr, $($name:ident $(<$lt:lifetime>)? ($($arg:ident: $ty:ty),*) -> $result:ty;)*) => {
        $(
            fn $name $(<$lt>)? (&$this, $($arg: $ty),*) -> $result {
                $engine.$name($($arg),*)
            }
        )*
    };
}

struct MarkerProbe(Arc<AtomicUsize>);
impl IScrollMarkerEngine for MarkerProbe {
    fn IsScrollContainer(&self, object: &LayoutObject) -> bool {
        !ScrollMarkerEngine.IsScrollContainer(object)
    }
    fn TargetAlignment(&self, target: &LayoutObject) -> (ScrollAlignment, ScrollAlignment) {
        self.0.fetch_add(1, Relaxed);
        ScrollMarkerEngine.TargetAlignment(target)
    }
    delegate! {
        self, ScrollMarkerEngine,
        Scroller(owner: &LayoutBox) -> Option<NativeScrollMarkerScroller>;
        SelectedMarkerParams(group: &LayoutBox, marker: &LayoutObject, snap: bool) -> ScrollIntoViewParams;
    }
}

#[derive(Default)]
struct Probe {
    scroll: LayoutScrollEngine,
    lookups: AtomicUsize,
    sources: AtomicUsize,
    cached: AtomicUsize,
}

impl ILayoutPointerEngine for Probe {
    fn MouseCoordinateLayout(
        &self,
        pass: LayoutRead<'_>,
        id: u64,
    ) -> Option<NativeMouseCoordinateLayout> {
        self.lookups.fetch_add(1, Relaxed);
        LayoutPointerEngine.MouseCoordinateLayout(pass, id)
    }
    fn MouseLocalPoint(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
        point: gfx::PointF,
    ) -> gfx::PointF {
        let local = LayoutPointerEngine.MouseLocalPoint(pass, target, point);
        gfx::PointF::new(local.x() + 11., local.y() + 13.)
    }
    fn MouseLayerOrigin(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
    ) -> (f32, f32) {
        let (x, y) = LayoutPointerEngine.MouseLayerOrigin(pass, target);
        (x + 17., y + 19.)
    }
    fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        pass: LayoutRead<'_>,
        object: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect {
        let bounds = LayoutPointerEngine.AbsoluteBoundingBoxIncludingDescendants(pass, object);
        gfx::Rect::new(
            bounds.origin(),
            gfx::Size::new(bounds.width() + 7, bounds.height()),
        )
    }
    delegate! {
        self, LayoutPointerEngine,
        Apply(pass: LayoutRead<'_>, mutation: PointerMutation<'_>) -> bool;
        MouseLayoutViewportScrollOffset(pass: LayoutRead<'_>) -> Option<(f32, f32)>;
        MouseLayoutViewportScrollOffsetInt(pass: LayoutRead<'_>) -> Option<(i32, i32)>;
        RegisteredScrollableAreas(pass: LayoutRead<'_>) -> Vec<NativeRegisteredScrollableArea>;
        SimulatedClickRootFrameCenter(pass: LayoutRead<'_>, object: &NativeMouseCoordinateLayout) -> Option<(PhysicalOffset, f32)>;
        DragNodeImageGeometry(pass: LayoutRead<'_>, object: &NativeMouseCoordinateLayout) -> Option<NativeDragNodeImageGeometry>;
        PointerScrollbarInteraction(pass: LayoutRead<'_>, bar: &Scrollbar, action: NativeScrollbarInteraction, popup: bool) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)>;
        PublishPointerMacScrollbarAnimation(pass: LayoutRead<'_>, bar: &Scrollbar, thumb: f32, track: f32, width: i32, thumb_dirty: bool, track_dirty: bool, hidden: Option<bool>) -> Option<NativeMacScrollbarAnimationUpdate>;
        PointerScrollbarTargetThumbGeometry(pass: LayoutRead<'_>, bar: &Scrollbar, target: gfx::Vector2dF) -> (i32, i32);
        PointerScrollbarPointFromRootFrame(pass: LayoutRead<'_>, bar: &Scrollbar, point: gfx::Point) -> gfx::Point;
        PointerResizeAreaForNode(pass: LayoutRead<'_>, node: u64) -> Option<NativePointerResizeArea>;
        PointerResizeAreaInResizeMode(pass: LayoutRead<'_>, area: &NativePointerResizeArea) -> bool;
        PointerResizeAreaHasLayerAndLayoutBox(pass: LayoutRead<'_>, area: &NativePointerResizeArea) -> bool;
        PointerResizeAreaContainsPoint(pass: LayoutRead<'_>, area: &NativePointerResizeArea, point: gfx::Point, hit: ResizerHitTestType) -> bool;
        InitializePointerResizeTransform(pass: LayoutRead<'_>, area: &NativePointerResizeArea, point: gfx::Point) -> gfx::Transform;
        PlanPointerResize(pass: LayoutRead<'_>, area: &NativePointerResizeArea, point: gfx::Point, transform: &gfx::Transform) -> Option<NativeResizePlan>;
    }
}

impl ILayoutScrollEngine for Probe {
    fn PageScaleGeometry(&self, pass: LayoutRead<'_>) -> Option<NativePageScaleGeometry> {
        let mut geometry = self.scroll.PageScaleGeometry(pass)?;
        geometry.document_size.set_width(731);
        Some(geometry)
    }
    fn NativeScrollSource<'b>(
        &self,
        pass: LayoutWrite<'b>,
        id: u64,
    ) -> Option<NativeScrollSource<'b>> {
        self.sources.fetch_add(1, Relaxed);
        self.scroll.NativeScrollSource(pass, id)
    }
    delegate! {
        self, self.scroll,
        IsScrollContainer(pass: LayoutRead<'_>, node_id: u64) -> bool;
        ScrollMarkerTargetAlignment(target: &LayoutObject) -> (ScrollAlignment, ScrollAlignment);
        Apply(pass: LayoutWrite<'_>, mutation: ScrollMutation) -> bool;
        AutoscrollLayoutFor(pass: LayoutRead<'_>, id: u64) -> Option<NativeAutoscrollLayout>;
        LogicalScrollLayoutFor(pass: LayoutRead<'_>, id: u64) -> Option<NativeAutoscrollLayout>;
        LogicalScrollLayoutView(pass: LayoutRead<'_>) -> Option<NativeAutoscrollLayout>;
        ScrollTimelineOffsets(pass: LayoutRead<'_>, id: u64, scroller: style_values::TimelineScroller, axis: style_values::TimelineAxis, inset: Option<&style_values::TimelineInset>) -> Option<NativeScrollTimelineOffsets>;
        ScrollMarkerScroller(pass: LayoutRead<'_>, id: u64) -> Option<NativeScrollMarkerScroller>;
        ScrollMarkerTargetOffset(pass: LayoutRead<'_>, scroller: u64, target: u64) -> Option<Offset>;
        NativeUserScrollSource<'b>(pass: LayoutWrite<'b>, area: &'b NativeLogicalScrollArea) -> Option<NativeUserScrollSource<'b>>;
        NativeAutoscrollSource<'b>(pass: LayoutWrite<'b>, object: &'b NativeAutoscrollLayout, frame: NativeScrollFrameGeometry) -> Option<NativeAutoscrollSource<'b>>;
        DidCompositorScroll(pass: LayoutWrite<'_>, id: CompositorElementId, position: Offset, source: compositor_values::scroll_source_type::ScrollSourceType) -> Option<ScrollOffsetUpdate>;
        ScrollSelectedScrollMarkerIntoView(pass: LayoutWrite<'_>, group: u64, marker: u64, snap: bool) -> Option<NativeScrollResult>;
        TakeNativeScrollbarActivities(pass: LayoutWrite<'_>) -> Vec<NativeScrollbarActivity>;
        LayoutViewportLogicalScrollArea(pass: LayoutRead<'_>) -> Option<NativeLogicalScrollArea>;
        WheelScrollableAreaTraversal(pass: LayoutRead<'_>, id: u64) -> NativeWheelScrollableAreaTraversal;
        CompositorScrollArea(pass: LayoutRead<'_>, id: CompositorElementId) -> Option<NativeCompositorScrollArea>;
        CompositorScrollbarOwner(pass: LayoutRead<'_>, id: CompositorElementId) -> Option<u64>;
        BlockZoomBoundsForNode(pass: LayoutRead<'_>, node: u64) -> Option<(bool, gfx::Rect)>;
    }
}

impl ILayoutIntersectionEngine for Probe {
    fn ComputeIntersectionGeometryForNode(
        &self,
        pass: LayoutRead<'_>,
        target_id: u64,
        root: Option<NativeIntersectionRoot>,
        zoom: bool,
        occlusion: OcclusionState,
        params: &IntersectionObserverParams,
        flags: u32,
        geometry: &mut Option<RootGeometry>,
        cache: &mut CachedRects,
    ) -> Result<IntersectionGeometry, RequiredIntersectionMechanism> {
        if flags & flags::COMPUTE_VISIBILITY != 0 {
            return Err(RequiredIntersectionMechanism::VisibilityHitTest);
        }
        if flags & flags::SCROLL_AND_VISIBILITY_ONLY != 0 && cache.valid {
            self.cached.fetch_add(1, Relaxed);
        }
        let mut result = LayoutIntersectionEngine.ComputeIntersectionGeometryForNode(
            pass, target_id, root, zoom, occlusion, params, flags, geometry, cache,
        )?;
        result.intersection_ratio *= 0.5;
        Ok(result)
    }
}

#[test]
fn page_and_output_share_selected_queries_across_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let marker_alignments = Arc::new(AtomicUsize::new(0));
        let probe = Arc::new(Probe {
            scroll: LayoutScrollEngine::new(
                Box::new(ScrollTimelineEngine),
                Box::new(MarkerProbe(marker_alignments.clone())),
            ),
            ..Default::default()
        });
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            pointer: Some(probe.clone()),
            scroll: Some(probe.clone()),
            intersection: Some(probe.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry, Default::default()));
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for width in [37, 58] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><body style='margin:0'><div id='box' style='width:{width}px;height:30px;overflow:hidden'><div id='inner' style='height:20px'></div><div style='height:80px'></div></div>
                 <select id='list' size='2'><option>one<option>two<option id='last'>three</select>"
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let frame = main_document(&page.state);
            let node = id(&page.state, "box");
            let inner = id(&page.state, "inner");
            let list = id(&page.state, "list");
            let option = id(&page.state, "last");
            let container = {
                let owner = frame.document.borrow();
                let doc = owner.GetDocument();
                let index = doc.FindNodeById(list).unwrap();
                doc.Node(doc.SelectListboxElement(index).unwrap_or(index))
                    .Id()
            };
            {
                let _lease = page.LeaseLayoutDocument().unwrap();
                let mut layout = frame.Layout().borrow_mut();
                let before = probe.lookups.load(Relaxed);
                let query = layout.Query();
                let output = query.Output().unwrap();
                let live = layout.Query().MouseCoordinateLayout(node).unwrap();
                let published = output.MouseCoordinateLayout(node).unwrap();
                assert_eq!(probe.lookups.load(Relaxed), before + 2);
                // MouseEvent computes both coordinates lazily through the
                // published view. A direct object transform skips this probe.
                let point = gfx::PointF::new(12., 14.);
                assert_eq!(
                    output.MouseLocalPoint(&published, point),
                    Some(gfx::PointF::new(23., 27.))
                );
                assert_eq!(output.MouseLayerOrigin(&published), Some((17., 19.)));
                assert_eq!(
                    layout
                        .Query()
                        .AbsoluteBoundingBoxIncludingDescendants(&live)
                        .width(),
                    width + 7
                );
                assert_eq!(
                    output
                        .AbsoluteBoundingBoxIncludingDescendants(&published)
                        .width(),
                    width + 7
                );
                assert_eq!(
                    query.PageScaleGeometry().unwrap().document_size.width(),
                    731
                );
                assert_eq!(
                    output.PageScaleGeometry().unwrap().document_size.width(),
                    731
                );
                assert!(!layout.Query().IsScrollContainer(node));
                let before = probe.sources.load(Relaxed);
                use layout::mutation::{ScrollUpdate, ScrollIntoView};
                let mut container_box = None;
                layout.UpdateScroll(ScrollUpdate::ReadContainer(node, &mut container_box));
                assert_eq!(container_box, Some(true));
                assert_eq!(probe.sources.load(Relaxed), before + 1);
                layout.UpdateScroll(ScrollUpdate::OptionIntoView(container, option, &mut None));
                assert_eq!(probe.sources.load(Relaxed), before + 2);

                // Choosing a marker and activating it must consult the same policy.
                let alignments = marker_alignments.load(Relaxed);
                assert_eq!(
                    layout
                        .Query()
                        .ScrollMarkerTargetOffset(node, inner)
                        .unwrap()
                        .y,
                    0.
                );
                assert_eq!(marker_alignments.load(Relaxed), alignments + 1);
                layout.UpdateScroll(ScrollUpdate::IntoView(
                    inner, ScrollIntoView::Marker { group: node, include_self: false }, &mut None,
                ));
                assert_eq!(marker_alignments.load(Relaxed), alignments + 2);
            }

            let tree = page.state.MainFrame();
            let observer_target = |node| {
                let owner = frame.document.borrow();
                let doc = owner.GetDocument();
                let handle = doc.NodeHandle(doc.FindNodeById(node).unwrap());
                tree.EnsureIntersectionTarget(tree.state.Identity(), &frame.document, doc, handle)
                    .unwrap()
            };
            let scroller = observer_target(node);
            let target = observer_target(inner);
            let mut cache = CachedRects::default();
            let mut root = None;
            let before = probe.cached.load(Relaxed);
            for (flags, visible_height) in [(0, 20.), (flags::SCROLL_AND_VISIBILITY_ONLY, 10.)] {
                if flags != 0 {
                    let mut heap = foundation::LayoutHeapScope::new();
                    heap.DeferCollection();
                    frame.Layout().borrow_mut().UpdateScroll(layout::mutation::ScrollUpdate::Offset(
                        node, Offset { x: 0., y: 10. },
                        layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
                    ));
                }
                let result = target
                    .ComputeGeometry(
                        Some(&*scroller),
                        &params(),
                        flags | flags::REPORT_ROOT_BOUNDS,
                        &mut root,
                        &mut cache,
                    )
                    .unwrap();
                assert!(result.did_compute_geometry && cache.valid && root.is_some());
                assert_eq!(result.target_rect.width(), width as f32);
                assert_eq!(result.intersection_rect.height(), visible_height);
                assert_eq!(result.intersection_ratio, f64::from(visible_height) / 40.);
            }
            assert_eq!(probe.cached.load(Relaxed), before + 1);
            // The frame turns an unsupported mechanism into an uncomputed
            // observation and must invalidate the observation's own cache.
            let failed = target
                .ComputeGeometry(
                    Some(&*scroller),
                    &params(),
                    flags::COMPUTE_VISIBILITY,
                    &mut root,
                    &mut cache,
                )
                .unwrap();
            assert!(!failed.did_compute_geometry && !cache.valid);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&probe), 1);
    });
}
