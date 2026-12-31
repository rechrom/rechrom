//! Exercise each public interface from outside its implementation crate.
//! Record calls in the backend, including the replacement created at commit.
use super::*;
use crate::{ILayoutEngine, IPaintEngine, IStyleEngine, IStyleInvalidationEngine};
use foundation::{LifecycleInvalidation, Persistent};
use layout::lifecycle::{LayoutDocument, LayoutUpdateResult};
use layout::mutation::LayoutMutation;
use layout::queries::{
    event_registry::{EventRegistryQueries, NativeEventRegistryLayout},
    form_control::FormControlQueries,
    pointer::PointerQueries,
    resource::ResourceQueries,
    LayoutQuery, ScrollView, ScrollViewMut, SelectionView, SelectionViewMut,
};
use layout::result::LayoutPaintOutput;
use layout_style::style::computed_style::ComputedStyle;
use paint::artifact::{drag_image::DragImageRecording, PaintArtifact};
use paint::{
    EditingPaintState, PaintLifecycleObserver, PaintUpdateInput, PaintUpdateResult,
    ScrollCullRectAdmission,
};
use style::{mutation::StyleMutation, DocumentStyleError};

/// Keep the public names usable together without importing implementation crates.
#[test]
fn exported_engine_pairs_satisfy_their_contracts() {
    macro_rules! check {
        ($interface:ident, $implementation:ident) => {{
            fn accepts<T: crate::$interface>() {}
            accepts::<crate::$implementation>();
        }};
    }
    check!(PageLoader, BrowserLoader);
    check!(IFrameAttachmentEngine, FrameAttachmentEngine);
    check!(IFrameLoaderEngine, FrameLoaderEngine);
    check!(IDocumentEngine, DocumentEngine);
    check!(IStyleEngine, StyleEngine);
    check!(IStyleInvalidationEngine, StyleInvalidationEngine);
    check!(IInvalidationTraversalEngine, InvalidationTraversalEngine);
    check!(IRuleSetInvalidationEngine, RuleSetInvalidationEngine);
    check!(IFontMatchingEngine, FontMatchingEngine);
    check!(IFontShapingEngine, FontShapingEngine);
    check!(IWebFontEngine, WebFontEngine);
    check!(IFontMetricsEngine, FontMetricsEngine);
    check!(ITextMeasurementEngine, TextMeasurementEngine);
    check!(ILayoutEngine, LayoutEngine);
    check!(IPaintEngine, PaintEngine);
    check!(IInteractionEngine, InteractionEngine);
    check!(ICompositorEngine, CompositorEngine);
    check!(ICompositorEngine, SnapshotCompositor);
    check!(ILayerizeEngine, LayerizeEngine);
    check!(IImplCompositorEngine, ImplCompositorEngine);
    check!(IRasterEngine, RasterEngine);
    check!(IVizEngine, VizEngine);

    fn renderer<T: crate::IRendererEngine<renderer_skia::RenderTarget>>() {}
    renderer::<crate::RendererEngine<renderer_skia::RendererSkiaBackend>>();
}

#[derive(Default)]
struct Calls {
    applied: Cell<u32>,
    updated: Cell<u32>,
    queried: Cell<u32>,
    documents: Cell<u32>,
    hide_artifact: Cell<bool>,
    event_reads: Cell<u32>,
    paint_layout_handle: Cell<Option<usize>>,
}
// This query implementation contains no LayoutEngine. A caller can replace
// one view while delegating the remaining queries to the native instance.
impl EventRegistryQueries for Calls {
    fn EventRegistryLayout(&self, _node: Option<u64>) -> Option<NativeEventRegistryLayout> {
        self.event_reads.set(self.event_reads.get() + 1);
        None
    }
}

struct Traced<T>(T, Rc<Calls>);

impl ILayoutEngine for Traced<layout::LayoutEngine> {
    fn for_document(&self, allocator: crate::MemoryAllocator) -> Self {
        self.1.documents.set(self.1.documents.get() + 1);
        Self(self.0.for_document(allocator), self.1.clone())
    }
    fn Apply(
        &mut self,
        document: &LayoutDocument,
        mutation: LayoutMutation<'_>,
    ) -> LifecycleInvalidation {
        self.1.applied.set(self.1.applied.get() + 1);
        self.0.Apply(document, mutation)
    }
    fn Update(
        &mut self,
        document: &LayoutDocument,
        until: layout::lifecycle::Until,
    ) -> LayoutUpdateResult {
        self.1.updated.set(self.1.updated.get() + 1);
        self.0.Update(document, until)
    }
    fn GetLayoutResult(&self) -> Option<LayoutPaintOutput<'_>> {
        self.0.GetLayoutResult()
    }
    fn EnqueueScrollEvents(&self, document: &LayoutDocument) -> Vec<u64> {
        self.0.EnqueueScrollEvents(document)
    }
    fn TakeDetachedElements(&mut self) -> Vec<u64> {
        self.0.TakeDetachedElements()
    }
    fn Query(&self) -> LayoutQuery<'_> {
        self.1.queried.set(self.1.queried.get() + 1);
        self.0.Query()
    }
    fn Scroll(&self) -> ScrollView<'_> {
        self.0.Scroll()
    }
    fn ScrollMut(&mut self) -> ScrollViewMut<'_> {
        self.0.ScrollMut()
    }
    fn Pointer(&self) -> &dyn PointerQueries {
        self.0.Pointer()
    }
    fn FormControl(&mut self) -> &mut dyn FormControlQueries {
        self.0.FormControl()
    }
    fn Resources(&mut self) -> &mut dyn ResourceQueries {
        self.0.Resources()
    }
    fn Selection(&self) -> SelectionView<'_> {
        self.0.Selection()
    }
    fn SelectionMut(&mut self) -> SelectionViewMut<'_> {
        self.0.SelectionMut()
    }
    fn EventRegistry(&self) -> &dyn EventRegistryQueries {
        self.1.as_ref()
    }
}
impl IStyleEngine for Traced<style::StyleEngine> {
    fn for_document(&self, owner: &DOM) -> Self {
        self.1.documents.set(self.1.documents.get() + 1);
        Self(self.0.for_document(owner), self.1.clone())
    }
    fn SerializationStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        self.0.SerializationStyle(document, operation)
    }
    fn ReplacementStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError>
    {
        self.0.ReplacementStyle(document, operation)
    }
    fn Apply(&mut self, document: &mut DOM, mutation: StyleMutation<'_>) -> LifecycleInvalidation {
        self.1.applied.set(self.1.applied.get() + 1);
        self.0.Apply(document, mutation)
    }
    fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<style::StyleUpdateResult, DocumentStyleError> {
        self.1.updated.set(self.1.updated.get() + 1);
        self.0.Update(document)
    }
    fn UpdateForElement(
        &mut self,
        document: &mut DOM,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError> {
        self.0.UpdateForElement(document, element)
    }
    fn Query(&self) -> style::queries::StyleQuery<'_> {
        self.1.queried.set(self.1.queried.get() + 1);
        self.0.Query()
    }
    fn StyleForScrollbarPart(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        self.0
            .StyleForScrollbarPart(document, source_node_id, part, scrollbar)
    }
    fn StyleForScrollCorner(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        self.0.StyleForScrollCorner(document, source_node_id)
    }
    fn TakeFontMetricsPending(&mut self) -> bool {
        self.0.TakeFontMetricsPending()
    }
    fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate {
        self.0.TakePendingAnimationUpdate()
    }
    #[cfg(feature = "inspector")]
    fn InspectorRulesForElement(
        &mut self,
        document: &dom::Document,
        index: usize,
    ) -> Result<
        Vec<(
            String,
            Vec<cssom::CSSDeclaration>,
            Option<(u64, [u32; 4], String)>,
        )>,
        DocumentStyleError,
    > {
        self.0.InspectorRulesForElement(document, index)
    }
}
impl IPaintEngine for Traced<paint::PaintEngine> {
    fn Apply(
        &mut self,
        mutation: paint::mutation::PaintMutation,
    ) -> foundation::LifecycleInvalidation {
        self.1.applied.set(self.1.applied.get() + 1);
        self.0.Apply(mutation)
    }
    fn Update(
        &mut self,
        input: PaintUpdateInput<'_, '_>,
        until: paint::Until,
    ) -> PaintUpdateResult {
        self.1.updated.set(self.1.updated.get() + 1);
        self.1
            .paint_layout_handle
            .set(Some(std::ptr::from_ref(input.layout.Handle()).addr()));
        self.0.Update(input, until)
    }
    fn Query(&self) -> paint::queries::PaintQuery<'_> {
        self.1.queried.set(self.1.queried.get() + 1);
        self.0.Query()
    }
    fn Artifact(&self) -> Option<&Arc<PaintArtifact>> {
        if self.1.hide_artifact.get() {
            return None;
        }
        self.0.Artifact()
    }
    fn ResetForDocument(&mut self) {
        self.0.ResetForDocument()
    }
    fn ScrollCullRectAdmission(
        &self,
        layout: &dyn layout::lifecycle::ILayoutEngine,
        document: &layout::lifecycle::LayoutDocument,
        scrollers: &[layout::values::PendingScrollUpdate],
    ) -> Option<ScrollCullRectAdmission> {
        self.0.ScrollCullRectAdmission(layout, document, scrollers)
    }
    fn AnimationTargetedNodes(&self) -> &[u64] {
        self.0.AnimationTargetedNodes()
    }
    fn CompositedAnimationPropertyBindings(
        &self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        node_ids: &[u64],
    ) -> Vec<paint::artifact::CompositedAnimationPropertyBinding> {
        self.0.CompositedAnimationPropertyBindings(layout, node_ids)
    }
    fn RecordNodeDragImage(
        &mut self,
        layer_client_id: u64,
        bounding_box: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        self.0
            .RecordNodeDragImage(layer_client_id, bounding_box, editing, lifecycle)
    }
    fn RecordSelectionDragImage(
        &mut self,
        painting_rect: PaintRect,
        editing: EditingPaintState,
        lifecycle: &dyn PaintLifecycleObserver,
    ) -> Option<DragImageRecording> {
        self.0
            .RecordSelectionDragImage(painting_rect, editing, lifecycle)
    }
}

// Exercise the full output contract independently of the SnapshotFrameBuilder
// blanket implementation. The frame goes directly to the borrowed target.
struct TestOutput(Rc<Cell<u32>>);

impl crate::ICompositorEngine for TestOutput {
    fn Composite(
        &self,
        _widget: &crate::WebFrameWidget,
        artifact: &Arc<PaintArtifact>,
        target: crate::FrameTarget<'_>,
    ) -> std::io::Result<renderer::RenderUpdate> {
        use crate::SnapshotFrameBuilder;
        self.0.set(self.0.get() + 1);
        let frame =
            SnapshotCompositor.build_frame(artifact, target.width, target.height, target.scale)?;
        target.submit(frame)
    }
}

/// This fixture only has a child combinator. Walk the scheduled children
/// directly, or mark the entire source subtree, without the built-in walker.
#[derive(Default)]
struct TraversalLog {
    subtrees: Cell<bool>,
    sources: RefCell<Vec<dom::Node>>,
    detached: RefCell<Vec<dom::Node>>,
}

struct ChildTraversal(Rc<TraversalLog>);

impl crate::IInvalidationTraversalEngine for ChildTraversal {
    fn Invalidate(&self, context: &mut crate::InvalidationTraversalContext<'_>) {
        let document = context.GetDocument();
        assert_eq!(context.RootElement().unwrap().Index(document), document.DocumentElement());
        assert!(!self.0.detached.borrow().contains(&document.RootHandle()));
        for source in context.PendingNodes() {
            self.0.sources.borrow_mut().push(source);
            assert!(!context.HasSiblingInvalidations(source));
            if self.0.subtrees.get() {
                context.SetNeedsSubtreeStyleRecalc(source.AsElement(document).unwrap());
                continue;
            }
            for &index in document.Node(source.Index(document).unwrap()).Children() {
                if let Some(element) = document.ElementHandle(index) {
                    if context.MatchesDescendant(source, element) {
                        context.SetNeedsStyleRecalc(element);
                    }
                }
            }
        }
    }

    fn DidDetach(&self, document: dom::Node) {
        self.0.detached.borrow_mut().push(document);
    }
}

/// Both sheets in this fixture address the same target. For a replacement
/// also select its host, so the count distinguishes this implementation from
/// the built-in matcher. Removing the sheet only needs the old target.
#[derive(Default)]
struct RuleSetLog {
    calls: Cell<usize>,
    detached: RefCell<Vec<dom::Node>>,
}

struct FixtureRules(Rc<RuleSetLog>);

impl crate::IRuleSetInvalidationEngine for FixtureRules {
    fn InvalidateForRuleSetChanges(&self, context: &mut crate::RuleSetInvalidationContext<'_>) {
        let document = context.GetDocument();
        let root = document.RootHandle();
        assert!(!self.0.detached.borrow().contains(&root));
        assert!(context.DocumentRulesChanged() && !context.MediaRulesChanged());
        assert_eq!(context.ChangedTreeScopes().collect::<Vec<_>>(), [root]);
        let replacing = {
            let mut slots = context.ChangedSheetSlots();
            let (old, new) = slots.next().unwrap();
            assert!(slots.next().is_none());
            assert!(old.is_some());
            new.is_some()
        };
        let element = |id| {
            let index = document.FindElementByIdInTreeScope(document.Root(), id).unwrap();
            document.ElementHandle(index).unwrap()
        };
        context.SetNeedsStyleRecalc(element("target"));
        if replacing {
            context.SetNeedsStyleRecalc(element("host"));
        }
        self.0.calls.set(self.0.calls.get() + 1);
    }

    fn DidDetach(&self, document: dom::Node) {
        self.0.detached.borrow_mut().push(document);
    }
}

/// The fixture can select just one subject. The built-in class invalidator
/// also marks the parent, so the recalc count distinguishes the two paths.
#[derive(Default)]
struct ObservedInvalidation {
    inner: crate::StyleInvalidationEngine,
    calls: Cell<usize>,
    last: Cell<Option<dom::Node>>,
    only: Cell<Option<dom::Element>>,
    detached: RefCell<Vec<dom::Node>>,
}

impl IStyleInvalidationEngine for ObservedInvalidation {
    fn InvalidateStyle(&self, context: &mut crate::StyleInvalidationContext<'_>) {
        let document = context.GetDocument().RootHandle();
        assert!(!self.detached.borrow().contains(&document));
        self.calls.set(self.calls.get() + 1);
        self.last.set(Some(document));
        if let Some(subject) = self.only.get() {
            context.SetNeedsStyleRecalc(subject);
        } else {
            self.inner.InvalidateStyle(context);
        }
    }

    fn DidDetach(&self, document: dom::Node) {
        let mut detached = self.detached.borrow_mut();
        assert!(!detached.contains(&document));
        detached.push(document);
        drop(detached);
        self.inner.DidDetach(document);
    }
}

fn check_class_invalidation(
    page: &mut Page,
    invalidation: &ObservedInvalidation,
    traversal: &TraversalLog,
) {
    let host = id(&page.state, "host");
    let target = id(&page.state, "target");
    let unrelated = id(&page.state, "unrelated");
    let (subject, retained) = {
        let owner = page.Document();
        let tree = owner.GetDocument();
        assert_eq!(invalidation.last.get(), Some(tree.RootHandle()));
        (
            tree.ElementHandle(tree.FindNodeById(target).unwrap())
                .unwrap(),
            tree.ResolvedStyleHandle(tree.FindNodeById(unrelated).unwrap())
                .unwrap(),
        )
    };
    for (mutation_type, only, subtree) in [
        (DOMMutationType::kSetAttribute, None, false),
        (DOMMutationType::kRemoveAttribute, Some(subject), false),
        (DOMMutationType::kSetAttribute, None, true),
    ] {
        traversal.sources.borrow_mut().clear();
        traversal.subtrees.set(subtree);
        invalidation.only.set(only);
        let before = invalidation.calls.get();
        page.ApplyDOMMutation(DOMMutation {
            mutation_type,
            target_node_id: host,
            name: "class".into(),
            value: "active".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateStyle().unwrap();
        let after = invalidation.calls.get();
        assert!(after > before);
        page.UpdateStyle().unwrap();
        assert_eq!(
            invalidation.calls.get(),
            after,
            "clean frame ran invalidation"
        );
        let owner = page.Document();
        let tree = owner.GetDocument();
        let style = tree
            .ResolvedStyleFor(subject.Index(tree).unwrap())
            .unwrap()
            .ComputedStyle()
            .unwrap();
        let source = tree.FindNodeById(host).unwrap();
        assert!(!tree.NeedsStyleInvalidation(source));
        assert!(!tree.ChildNeedsStyleInvalidation(tree.Root()));
        assert!(!tree.NeedsStyleRecalc(source));
        assert!(!tree.NeedsStyleRecalc(subject.Index(tree).unwrap()));
        if only.is_some() {
            assert!(traversal.sources.borrow().is_empty());
            assert!(style.Width().IsAuto());
            assert_eq!(tree.StyleState().stats.resolved_nodes, 1);
        } else {
            assert_eq!(*traversal.sources.borrow(), [tree.NodeHandle(source)]);
            assert_eq!(style.Width().Pixels(), 31.);
            assert_eq!(tree.StyleState().stats.resolved_nodes, if subtree { 3 } else { 2 });
        }
        assert!(Arc::ptr_eq(
            &retained,
            &tree
                .ResolvedStyleHandle(tree.FindNodeById(unrelated).unwrap())
                .unwrap(),
        ));
    }
    invalidation.only.set(None);
    traversal.subtrees.set(false);
}

fn check_sheet_invalidation(page: &mut Page, rules: &RuleSetLog, traversal: &TraversalLog) {
    let sheet = id(&page.state, "sheet");
    let target = id(&page.state, "target");
    let unrelated = id(&page.state, "unrelated");
    let (parent, retained) = {
        let owner = page.Document();
        let tree = owner.GetDocument();
        let parent = tree.Node(tree.FindNodeById(sheet).unwrap()).Parent().unwrap();
        (
            tree.Node(parent).Id(),
            tree.ResolvedStyleHandle(tree.FindNodeById(unrelated).unwrap()).unwrap(),
        )
    };
    traversal.sources.borrow_mut().clear();
    for mutation in [
        DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: sheet,
            value: "#target{width:43px}".into(),
            ..Default::default()
        },
        DOMMutation {
            mutation_type: DOMMutationType::kRemoveChild,
            target_node_id: parent,
            child_node_id: sheet,
            ..Default::default()
        },
    ] {
        let replacing = mutation.mutation_type == DOMMutationType::kSetTextContent;
        let before = rules.calls.get();
        page.ApplyDOMMutation(mutation).unwrap();
        page.UpdateStyle().unwrap();
        assert_eq!(rules.calls.get(), before + 1);
        page.UpdateStyle().unwrap();
        assert_eq!(rules.calls.get(), before + 1, "clean update reran rule matching");
        assert!(traversal.sources.borrow().is_empty());
        let owner = page.Document();
        let tree = owner.GetDocument();
        let style = tree.ResolvedStyleFor(tree.FindNodeById(target).unwrap())
            .unwrap().ComputedStyle().unwrap();
        if replacing {
            assert_eq!(style.Width().Pixels(), 43.);
            assert_eq!(tree.StyleState().stats.resolved_nodes, 2);
        } else {
            assert!(style.Width().IsAuto());
            assert_eq!(tree.StyleState().stats.resolved_nodes, 1);
        }
        assert!(Arc::ptr_eq(
            &retained,
            &tree.ResolvedStyleHandle(tree.FindNodeById(unrelated).unwrap()).unwrap()
        ));
    }
}

#[test]
fn injected_engines_drive_updates_after_navigation() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let document = Rc::new(DocumentEngine::new());
        let traversal = Rc::new(TraversalLog::default());
        let rules = Rc::new(RuleSetLog::default());
        let invalidation = Rc::new(ObservedInvalidation {
            inner: crate::StyleInvalidationEngine::new(
                Box::new(ChildTraversal(traversal.clone())),
                Box::new(FixtureRules(rules.clone())),
            ),
            ..Default::default()
        });
        let style = crate::StyleEngine::with_components(
            &document.borrow(),
            crate::StyleComponents::new(Default::default(), invalidation.clone()),
        );
        let layout = layout::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let paint = paint::PaintEngine::default();
        let css = Rc::new(Calls::default());
        let geometry = Rc::new(Calls::default());
        let recording = Rc::new(Calls::default());
        let paint = Rc::new(RefCell::new(Traced(paint, recording.clone())));
        let draws = Rc::new(Cell::new(0));
        let parser = Rc::new(loader_assembly::Calls::default());
        let rendering = PageRendering::new(
            DocumentEngines::new(
                document,
                Some(Rc::new(RefCell::new(Traced(style, css.clone())))),
                Some(Rc::new(RefCell::new(Traced(layout, geometry.clone())))),
            ),
            loader_assembly::with_parser(parser.clone()),
            Some(paint.clone()),
            Some(Box::new(TestOutput(draws.clone()))),
            None,
        );
        let mut page = Page::new(PageConfig::new(&context, 96., 64., rendering)).unwrap();
        for (color, expected) in [("red", 0xff0000ff), ("blue", 0xffff0000)] {
            let frames_before = draws.get();
            let rules_before = rules.calls.get();
            let before = [
                css.updated.get(),
                geometry.updated.get(),
                recording.updated.get(),
            ];
            let documents = css.documents.get();
            let previous = page.Document().GetDocument().RootHandle();
            page.ParseDocumentSource(&format!(
                "<!doctype html><style id=sheet>.active > .item {{ width:31px }}</style>\
                 <body style='margin:0;background:{color}'>\
                 <section id=host><div class=item id=target></div><span></span></section><div id=unrelated></div>"
            ))
            .unwrap();
            assert_eq!(
                parser.parsers.borrow().last(),
                Some(&page.Document().GetDocument().RootHandle())
            );
            assert!(invalidation.detached.borrow().contains(&previous));
            assert_eq!(*invalidation.detached.borrow(), *traversal.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *rules.detached.borrow());
            let mut pixels = vec![0; 96 * 64];
            page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96)
                .unwrap();
            assert_eq!(pixels[0], expected);
            assert!(draws.get() > frames_before);
            {
                let _lease = page.LeaseLayoutDocument().unwrap();
                let engine = page.TryGetLayoutEngine().unwrap();
                let before = geometry.event_reads.get();
                assert!(engine.EventRegistry().EventRegistryLayout(None).is_none());
                assert_eq!(geometry.event_reads.get(), before + 1);
                // Paint saw the very handle Layout lends to other readers.
                let result = engine.GetLayoutResult().unwrap();
                assert_eq!(
                    recording.paint_layout_handle.get(),
                    Some(std::ptr::from_ref(result.Handle()).addr())
                );
                let artifact = page.CurrentPaintArtifact().unwrap();
                assert!(Arc::ptr_eq(&artifact, paint.borrow().0.Artifact().unwrap()));
            }
            recording.hide_artifact.set(true);
            assert!(page.CurrentPaintArtifact().is_none());
            recording.hide_artifact.set(false);
            assert!(page.CurrentPaintArtifact().is_some());
            assert!(css.documents.get() > documents);
            assert_eq!(css.documents.get(), geometry.documents.get());
            for (calls, previous) in [&css, &geometry, &recording].into_iter().zip(before) {
                assert!(calls.updated.get() > previous);
            }
            for calls in [&css, &geometry] {
                assert!(calls.applied.get() > 0 && calls.queried.get() > 0);
            }
            check_class_invalidation(&mut page, &invalidation, &traversal);
            assert_eq!(rules.calls.get(), rules_before, "class changes ran rule matching");
            check_sheet_invalidation(&mut page, &rules, &traversal);
        }
    });
}

/// The document factory must keep the selected font services across commits.
/// Otherwise the first navigation silently restores native text measurement.
#[test]
fn style_font_components_survive_document_replacement() {
    use font_engine::{
        description::FontDescription, shaping::StyleTextMeasurement, FontEngine, FontError,
    };

    struct Width(Cell<usize>);
    impl crate::ITextMeasurementEngine for Width {
        fn TextWidth(
            &self,
            cache: &mut FontEngine,
            description: &FontDescription,
            text: &[u16],
            directional_override: bool,
        ) -> Result<StyleTextMeasurement, FontError> {
            assert!(!text.is_empty());
            self.0.set(self.0.get() + 1);
            crate::ITextMeasurementEngine::TextWidth(
                &crate::TextMeasurementEngine, cache, description, text, directional_override,
            )
        }
    }

    if !foundation::RuntimeEnabledFeatures::InputMultipleFieldsUIEnabled() {
        return;
    }
    crate::test_thread::run(|| {
        for (metrics, enabled) in [(false, false), (true, false), (true, true)] {
            let services = crate::FontServices::new(
                crate::FontComponents {
                    typefaces: if enabled {
                        Some(std::sync::Arc::new(crate::TypefaceEngine))
                    } else if metrics {
                        Some(std::sync::Arc::new(crate::TypefaceMetricsEngine))
                    } else {
                        None
                    },
                    matching: metrics.then(|| std::sync::Arc::new(crate::FontMatchingEngine) as _),
                    shaping: enabled.then(|| std::sync::Arc::new(crate::FontShapingEngine) as _),
                    raster: None,
                    outlines: None,
                },
                None,
            );
            let context = crate::BrowserContext::new(None, crate::ContextOptions::new(services.into()));
            let widths = Rc::new(Width(Cell::new(0)));
            let mut rendering = navigation_engines();
            let fonts = crate::StyleFontComponents {
                metrics: if metrics { Some(Rc::new(crate::FontMetricsEngine)) } else { None },
                measurement: if enabled { Some(widths.clone()) } else { None },
            };
            let invalidation = Rc::new(ObservedInvalidation::default());
            let calls = Rc::new(Calls::default());
            let style = if enabled {
                crate::StyleEngine::with_components(
                    &rendering.initial.document.borrow(),
                    crate::StyleComponents::new(fonts, invalidation.clone()),
                )
            } else {
                crate::StyleEngine::assemble(&rendering.initial.document.borrow(), fonts)
            };
            rendering.initial.style = Some(Rc::new(RefCell::new(Traced(style, calls.clone()))));
            let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
            for kind in ["date", "time"] {
                widths.0.set(0);
                page.ParseDocumentSource(&format!("<!doctype html><input type={kind}>"))
                    .unwrap();
                page.UpdateStyle().unwrap();
                let owner = page.Document();
                let tree = owner.GetDocument();
                let edit = (0..tree.NodeCount())
                    .find(|&n| tree.HasDateTimeEditCustomStyle(n))
                    .unwrap();
                let style = tree
                    .ResolvedStyleFor(edit)
                    .unwrap()
                    .ComputedStyle()
                    .unwrap();
                assert_eq!(widths.0.get() > 0, enabled);
                assert_eq!(style.CustomStyleCallbackDependsOnFont(), enabled);
                if enabled {
                    // Every pass, including a retry after a font miss, uses
                    // the same invalidator as the initial date/time update.
                    assert_eq!(invalidation.last.get(), Some(tree.RootHandle()));
                    assert_eq!(invalidation.calls.get(), calls.updated.get() as usize);
                    assert!(style.Width().IsFixed() && style.Width().Pixels() > 0.);
                }
            }
        }
    });
}
