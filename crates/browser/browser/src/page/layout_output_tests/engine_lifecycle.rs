//! Exercise each public interface from outside its implementation crate.
//! Record calls in the backend, including the replacement created at commit.
use layout::lifecycle::PaintInputScope as _;
use super::*;
use crate::{ILayoutEngine, IPaintEngine, IStyleEngine, IStyleInvalidationEngine};
use foundation::{LifecycleInvalidation, Persistent};
use layout::lifecycle::{LayoutDocument, LayoutUpdateResult};
use layout::mutation::{FrameUpdate, LayoutTreeUpdate};
use layout::queries::{event_registry::{EventRegistryQueries, NativeEventRegistryLayout}, LayoutQuery};
use layout::result::FragmentTree;
use paint::artifact::{drag_image::DragImageRecording, PaintArtifact};
use paint::{
    EditingPaintState, PaintLifecycleObserver, PaintUpdateInput, PaintUpdateResult,
    ScrollCullRectAdmission,
};
use style::{mutation::StyleChangeSet, embedder::IStyleDocumentObserver, DocumentStyleError};
use document::engine::IDocumentEngine as _;

/// ImageTimeline starts at (0, 0), while PageAnimator uses the host's
/// source and sequence. Observe both without sharing either clock.
pub(super) fn with_frame_log(frames: Rc<RefCell<Vec<(u64, u64)>>>) -> Box<dyn crate::IAnimationEngine> {
    use crate::{AnimationTimelineEngine, IAnimationTimelineEngine};
    use animation::{AnimationError, DocumentTime};
    use std::time::Instant;

    struct Clock(AnimationTimelineEngine, Rc<RefCell<Vec<(u64, u64)>>>);
    impl IAnimationTimelineEngine for Clock {
        fn for_document(&self) -> Box<dyn IAnimationTimelineEngine> {
            Box::new(Self(Default::default(), self.1.clone()))
        }
        fn BeginFrame(&mut self, source: u64, seq: u64, frame: Instant) -> Result<(), AnimationError> {
            self.0.BeginFrame(source, seq, frame)?;
            self.1.borrow_mut().push((source, seq));
            Ok(())
        }
        fn Tick(&mut self, source: u64, seq: u64, time: f64) -> Result<(), AnimationError> {
            self.0.Tick(source, seq, time)
        }
        fn Time(&self) -> &DocumentTime { self.0.Time() }
        fn LastTime(&self) -> f64 { self.0.LastTime() }
        fn SetTimelineTime(&mut self, ms: f64) -> f64 { self.0.SetTimelineTime(ms) }
        fn CurrentTime(&mut self, now: &dyn Fn() -> f64) -> f64 { self.0.CurrentTime(now) }
        fn PostAnimate(&mut self, pending_raf: bool) { self.0.PostAnimate(pending_raf) }
        fn RenderingUpdateFinished(&mut self) { self.0.RenderingUpdateFinished() }
        fn ScheduleNextService(&mut self, delay: Option<f64>) -> bool {
            self.0.ScheduleNextService(delay)
        }
        fn NextServiceDeadline(&self) -> Option<Instant> { self.0.NextServiceDeadline() }
        fn TakeDueService(&mut self, now: Instant) -> bool { self.0.TakeDueService(now) }
    }
    Box::new(crate::AnimationEngine::new(
        Box::new(Clock(Default::default(), frames)),
        Some(Box::new(crate::CSSAnimationEngine::default())),
        None,
    ))
}

/// Keep the public names usable together without importing implementation crates.
#[test]
fn exported_engine_pairs_satisfy_their_contracts() {
    macro_rules! check {
        ($interface:ident, $implementation:ident) => {{
            fn accepts<T: crate::$interface>() {}
            accepts::<crate::$implementation>();
        }};
    }
    check!(IDocumentParserEngine, DocumentParserEngine);
    check!(IFrameLoaderEngine, FrameLoaderEngine);
    check!(IDocumentEngine, DocumentEngine);
    check!(IDocumentMutationEngine, DocumentMutationEngine);
    check!(IMarkupParserEngine, MarkupParserEngine);
    check!(IHTMLFragmentParserEngine, HTMLFragmentParserEngine);
    check!(IDOMParserEngine, DOMParserEngine);
    check!(IHTMLDocumentParserEngine, HTMLDocumentParserEngine);
    check!(IXMLParserEngine, XMLParserEngine);
    check!(IDocumentAnimationEngine, DocumentAnimationEngine);
    check!(ICSSAnimationEventEngine, CSSAnimationEventEngine);
    check!(IDocumentScrollEngine, DocumentScrollEngine);
    check!(IScrollEventEngine, ScrollEventEngine);
    check!(IAnimationEngine, AnimationEngine);
    check!(IAnimationTimelineEngine, AnimationTimelineEngine);
    check!(ICSSAnimationEngine, CSSAnimationEngine);
    check!(ICSSTransitionEngine, CSSTransitionEngine);
    check!(ICompositorAnimationPlanningEngine, CompositorAnimationPlanningEngine);
    check!(IWebAnimationEngine, WebAnimationEngine);
    check!(IStyleEngine, StyleEngine);
    check!(IStyleSheetEngine, StyleSheetEngine);
    check!(IActiveStyleSheetsEngine, ActiveStyleSheetsEngine);
    check!(IRuleSetSynchronizationEngine, RuleSetSynchronizationEngine);
    check!(IStyleInvalidationEngine, StyleInvalidationEngine);
    check!(IStyleRecalcEngine, StyleRecalcEngine);
    check!(IStyleResolverEngine, StyleResolverEngine);
    check!(IStyleCascadeEngine, StyleCascadeEngine);
    check!(IStyleAdjusterEngine, StyleAdjusterEngine);
    check!(IControlAppearanceEngine, ControlAppearanceEngine);
    check!(IStyleRuleMatchingEngine, StyleRuleMatchingEngine);
    check!(IEasySelectorEngine, EasySelectorEngine);
    check!(ISelectorCheckingEngine, SelectorCheckingEngine);
    check!(IContainerQueryEngine, ContainerQueryEngine);
    check!(IContainerSelectionEngine, ContainerSelectionEngine);
    check!(IContainerEvaluationEngine, ContainerEvaluationEngine);
    check!(IVariableSubstitutionEngine, VariableSubstitutionEngine);
    check!(IInterpolationApplicationEngine, InterpolationApplicationEngine);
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

    fn renderer<T: crate::IRendererEngine<software_renderer::RenderTarget>>() {}
    renderer::<crate::RendererEngine<software_renderer::RenderTarget>>();
}

#[derive(Default)]
struct Calls {
    applied: Cell<u32>,
    scrolled: Cell<u32>,
    layout_size: Cell<Option<layout::values::Size>>,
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
    fn UpdateScroll(&mut self, update: layout::mutation::ScrollUpdate<'_>) -> layout::mutation::ScrollResult {
        self.1.scrolled.set(self.1.scrolled.get() + 1);
        self.0.UpdateScroll(update)
    }
    fn UpdateFrame(&mut self, update: FrameUpdate<'_, '_>) -> LifecycleInvalidation {
        self.1.applied.set(self.1.applied.get() + 1);
        if let FrameUpdate::SetLayoutSize { available_size, .. } = &update {
            self.1.layout_size.set(Some(*available_size));
        }
        self.0.UpdateFrame(update)
    }
    fn UpdateTree(&mut self, document: &LayoutDocument, update: LayoutTreeUpdate<'_>) -> LifecycleInvalidation {
        self.1.applied.set(self.1.applied.get() + 1);
        self.0.UpdateTree(document, update)
    }
    fn Layout(&mut self) -> LayoutUpdateResult {
        self.1.updated.set(self.1.updated.get() + 1);
        self.0.Layout()
    }
    fn Fragments(&self) -> Option<FragmentTree<'_>> {
        self.0.Fragments()
    }
    fn Query(&self) -> LayoutQuery<'_> {
        self.1.queried.set(self.1.queried.get() + 1);
        let mut query = self.0.Query();
        query.events = self.1.as_ref();
        query
    }
}

fn traced_style(
    owner: &Rc<RefCell<DOM>>,
    components: crate::StyleComponents,
    calls: Rc<Calls>,
    fonts: impl Fn(&crate::StyleBindings) -> (
        Option<Rc<dyn crate::IFontMetricsEngine>>,
        Option<Rc<dyn crate::ITextMeasurementEngine>>,
    ) + 'static,
) -> crate::StyleInstances {
    let first = Cell::new(true);
    crate::assemble_style(owner, Rc::new(move |owner, bindings| {
        if !first.replace(false) {
            calls.documents.set(calls.documents.get() + 1);
        }
        let (metrics, measurement) = fonts(bindings);
        let source = Rc::downgrade(owner);
        let style = crate::StyleEngine::new(
            source, bindings.environment.clone(), components.clone(),
            metrics, measurement, None,
            Rc::new(icu_text::UnicodeProvider),
        );
        Rc::new(RefCell::new(Traced(style, calls.clone())))
    }))
}

impl AsMut<dyn style::queries::StyleQueries> for Traced<style::StyleEngine> {
    fn as_mut(&mut self) -> &mut (dyn style::queries::StyleQueries + 'static) {
        self.1.queried.set(self.1.queried.get() + 1);
        &mut self.0
    }
}

impl IStyleDocumentObserver for Traced<style::StyleEngine> {
    fn DidDetach(&mut self) { self.0.DidDetach(); }
}

impl IStyleEngine for Traced<style::StyleEngine> {
    fn RecalcStyle(&mut self) -> Result<StyleChangeSet, DocumentStyleError> {
        self.1.updated.set(self.1.updated.get() + 1);
        self.0.RecalcStyle()
    }
    fn Query(&self) -> style::queries::StyleQuery<'_> {
        self.1.queried.set(self.1.queried.get() + 1);
        self.0.Query()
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
        _client: &dyn crate::LayerTreeViewDelegate,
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

/// Exclude a competing !important sheet without delegating to the default.
/// Both the painted background and the target's width depend on this choice.
#[derive(Default)]
struct FixtureSheets {
    filtered: RefCell<Vec<dom::Node>>,
    detached: RefCell<Vec<dom::Node>>,
}

impl crate::IActiveStyleSheetsEngine for FixtureSheets {
    fn CollectActiveStyleSheets(
        &self,
        context: &mut crate::ActiveStyleSheetsContext<'_>,
    ) -> Result<(), crate::StyleSheetError> {
        let document = context.GetDocument();
        let root = document.NodeHandle(document.Root());
        assert!(!self.detached.borrow().contains(&root));
        for candidate in context.Candidates() {
            let sheet = candidate.Sheet();
            if document.FindNodeById(sheet.owner_node_id).is_some_and(|index| {
                document.Query(index).node.FindAttribute("id").is_some_and(|id| id.value == "excluded")
            }) {
                assert_eq!(candidate.Scope(), root);
                self.filtered.borrow_mut().push(root);
                continue;
            }
            context.Append(candidate)?;
        }
        Ok(())
    }

    fn DidDetach(&self, document: dom::Node) {
        self.detached.borrow_mut().push(document);
    }
}

/// Rebuild even the unchanged UA rules after author edits. The built-in
/// synchronizer would build only the changed author, then nothing on removal.
#[derive(Default)]
struct FreshRuleSets {
    builds: RefCell<Vec<(dom::Node, usize)>>,
    detached: RefCell<Vec<dom::Node>>,
}

impl crate::IRuleSetSynchronizationEngine for FreshRuleSets {
    fn SynchronizeRuleSets<'a>(
        &self,
        context: crate::RuleSetSynchronizationContext<'a>,
    ) -> crate::RuleSetUpdateResult<'a> {
        let root = context.GetDocument().NodeHandle(context.GetDocument().Root());
        assert!(!self.detached.borrow().contains(&root));
        let result = context.RebuildAll();
        self.builds.borrow_mut().push((root, result.RuleSetsBuilt()));
        result
    }

    fn DidDetach(&self, document: dom::Node) {
        self.detached.borrow_mut().push(document);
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
        assert_eq!(context.RootElement().unwrap().StyleIndex(document), document.DocumentElement());
        assert!(!self.0.detached.borrow().contains(&document.NodeHandle(document.Root())));
        for source in context.PendingNodes() {
            self.0.sources.borrow_mut().push(source);
            assert!(!context.HasSiblingInvalidations(source));
            if self.0.subtrees.get() {
                context.SetNeedsSubtreeStyleRecalc(source.StyleIndex(document).and_then(|i| document.ElementHandle(i)).unwrap());
                continue;
            }
            for &index in document.Traverse(source.StyleIndex(document).unwrap(), style::embedder::StyleRelation::Children).AsSlice() {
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
        let root = document.NodeHandle(document.Root());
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
            let index = document
                .Traverse(document.Root(), style::embedder::StyleRelation::FirstWithId(id))
                .First()
                .unwrap();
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
        let document = context.GetDocument().NodeHandle(context.GetDocument().Root());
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

/// Drop one higher-specificity author selector and run the full checker on
/// all other author candidates. The host should then get the section rule.
#[derive(Default)]
pub(super) struct FixtureMatching {
    inner: crate::StyleRuleMatchingEngine,
    pub(super) filtered: RefCell<Vec<dom::Node>>,
    detached: RefCell<Vec<dom::Node>>,
}

impl crate::IStyleRuleMatchingEngine for FixtureMatching {
    fn Match(&self, context: crate::RuleMatchingContext<'_, '_>) -> bool {
        let root = context.GetDocument().NodeHandle(context.GetDocument().Root());
        assert!(!self.detached.borrow().contains(&root));
        if context.IsUserAgent() {
            return crate::IStyleRuleMatchingEngine::Match(&self.inner, context);
        }
        if context.Selector().SelectorText().Utf8() == "#host" {
            assert_eq!(context.Purpose(), crate::RuleMatchPurpose::ResolveStyle);
            self.filtered.borrow_mut().push(root);
            return false;
        }
        context.CheckSelector(&crate::SelectorCheckingEngine)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.detached.borrow_mut().push(document);
    }
}

/// The sibling has only one author declaration. Resolve that property
/// independently so delegating all requests to the built-in engine fails.
#[derive(Default)]
struct CascadeLog {
    independent: RefCell<Vec<dom::Node>>,
    detached: RefCell<Vec<dom::Node>>,
}

struct FixtureCascade(Rc<CascadeLog>, crate::StyleCascadeEngine);

impl crate::IStyleCascadeEngine for FixtureCascade {
    fn ResolveSubstitutions(
        &self,
        request: &crate::StyleValueRequest<'_, '_>,
    ) -> Option<crate::CSSValueRef> {
        crate::IStyleCascadeEngine::ResolveSubstitutions(&self.1, request)
    }

    fn Apply(
        &self,
        context: &mut crate::StyleCascadeContext<'_, '_>,
    ) -> Result<crate::CascadeEffects, crate::CascadeFallback> {
        let (document, element) = context.target.Element().unwrap();
        let root = document.NodeHandle(document.Root());
        assert!(!self.0.detached.borrow().contains(&root));
        let node = document.Query(element.StyleIndex(document).unwrap()).node;
        if node.FindAttribute("id").is_some_and(|id| id.value == "cascade") {
            let mut opacity = false;
            context.ForEachDeclaration(|_, name, _| {
                if name.Id() == style_values::CSSPropertyID::kOpacity && context.Accepts(name.Id()) {
                    opacity = true;
                }
            });
            assert!(opacity);
            self.0.independent.borrow_mut().push(root);
            context.target.StyleBuilder().SetOpacity(0.375);
            return Ok(crate::CascadeEffects::default());
        }
        crate::IStyleCascadeEngine::Apply(&self.1, context)
    }

    fn ApplyInline(&self, context: &crate::InlineStyleContext<'_, '_>) -> Result<(), crate::CascadeFallback> {
        crate::IStyleCascadeEngine::ApplyInline(&self.1, context)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.0.detached.borrow_mut().push(document);
    }
}

#[derive(Default)]
struct AppearanceLog {
    controls: RefCell<Vec<dom::Element>>,
    detached: RefCell<Vec<dom::Node>>,
}

struct FixtureAppearance(Rc<AppearanceLog>);

impl crate::IControlAppearanceEngine for FixtureAppearance {
    fn AdjustStyle(
        &self,
        context: &mut crate::ControlAppearanceContext<'_>,
    ) -> Result<(), &'static str> {
        use layout_style::style::appearance::AppearanceValue;
        let document = context.document;
        assert!(!self.0.detached.borrow().contains(&document.NodeHandle(document.Root())));
        assert_ne!(context.builder.Appearance(), AppearanceValue::kNone);
        let element = context.GetElement();
        let node = document.Query(element.StyleIndex(document).unwrap()).node;
        if node.FindAttribute("id").is_some_and(|id| id.value == "control") {
            self.0.controls.borrow_mut().push(element);
            context.builder.SetEffectiveAppearance(AppearanceValue::kNone);
            context.builder.SetWidth(&foundation::Length::Fixed(23.0));
            return Ok(());
        }
        crate::IControlAppearanceEngine::AdjustStyle(&crate::ControlAppearanceEngine, context)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.0.detached.borrow_mut().push(document);
    }
}

/// Inspect the previous child's output, then make a visible change to the
/// builder that the per-element adjustment must see before publication.
struct FixtureAdjuster {
    inner: crate::StyleAdjusterEngine,
    detached: Rc<RefCell<Vec<dom::Node>>>,
}

impl crate::IStyleAdjusterEngine for FixtureAdjuster {
    fn AdjustComputedStyle(
        &self,
        context: &mut crate::StyleAdjustmentContext<'_>,
    ) -> Result<(), &'static str> {
        assert!(!self.detached.borrow().contains(&context.document.Query(context.document.Root()).DocumentInfo().handle));
        if let Some(element) = context.GetElement() {
            let node = context.document.Query(element.StyleIndex(context.document).unwrap()).node;
            if node.FindAttribute("id").is_some_and(|id| id.value == "cascade") {
                assert_eq!(context.builder.Opacity(), 0.375);
                context.builder.SetPosition(style_values::EPosition::kRelative);
                return Ok(());
            }
        }
        self.inner.AdjustComputedStyle(context)
    }

    fn RunUncacheableStyleAdjustment(
        &self,
        context: &mut crate::UncacheableStyleContext<'_>,
    ) -> Result<(), &'static str> {
        if let Some(element) = context.ElementOrPseudoElement() {
            let node = context.document.Query(element.StyleIndex(context.document).unwrap()).node;
            if node.FindAttribute("id").is_some_and(|id| id.value == "cascade") {
                assert_eq!(context.builder.GetPosition(), style_values::EPosition::kRelative);
                context.builder.SetPosition(style_values::EPosition::kSticky);
                return Ok(());
            }
        }
        self.inner.RunUncacheableStyleAdjustment(context)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.detached.borrow_mut().push(document);
        self.inner.DidDetach(document);
    }
}

/// Resolve the unrelated leaf without invoking the CSS resolver. Delegate
/// the target, then adjust the returned builder before the document takes it.
#[derive(Default)]
pub(super) struct FixtureResolver {
    pub(super) pages: RefCell<Vec<(usize, std::string::String)>>,
    inner: crate::StyleResolverEngine,
    viewports: RefCell<Vec<dom::Node>>,
    independent: RefCell<Vec<dom::Node>>,
    targets: Cell<usize>,
    detached: RefCell<Vec<dom::Node>>,
}

impl crate::IStyleResolverEngine for FixtureResolver {
    fn ResolveSVGLengths(&self, request: crate::SVGLengthRequest<'_>) -> crate::SVGLengthResult {
        self.inner.ResolveSVGLengths(request)
    }

    fn ParseInterpolations(&self, request: crate::SampledStyle<'_>) -> crate::InterpolationResult {
        self.inner.ParseInterpolations(request)
    }

    fn ParseLegacyHTMLColor(&self, value: &str) -> Option<foundation::Color> {
        self.inner.ParseLegacyHTMLColor(value)
    }

    fn ResolvePageStyle(
        &self,
        request: crate::PageStyleRequest<'_>,
    ) -> Result<crate::ComputedStyleHandle, Vec<crate::CascadeFallback>> {
        let name = request.name.Utf8();
        let override_margin = name == "Inset";
        let slot = request.margin;
        self.pages.borrow_mut().push((request.index, name));
        let resolved = self.inner.ResolvePageStyle(request)?;
        if !override_margin {
            return Ok(resolved);
        }
        let mut builder = layout_style::style::computed_style::ComputedStyleBuilder::from_style(
            unsafe { &*resolved.Get() },
        );
        if slot == Some(crate::PageMarginSlot::TopCenter) {
            builder.SetWidth(&foundation::Length::Fixed(31));
        } else {
            builder.SetMarginLeft(&foundation::Length::Fixed(13));
        }
        Ok(Persistent::from_ptr(builder.TakeStyle().cast_mut()))
    }

    fn ResolveViewportStyle(
        &self,
        request: crate::ViewportStyleRequest<'_>,
    ) -> crate::ComputedStyleHandle {
        let root = request.GetDocument().NodeHandle(request.GetDocument().Root());
        assert!(!self.detached.borrow().contains(&root));
        self.viewports.borrow_mut().push(root);
        self.inner.ResolveViewportStyle(request)
    }

    fn ResolveStyle(&self, request: crate::StyleResolveRequest<'_>) -> crate::StyleResolutionResult {
        use layout_style::style::computed_style_constants::PseudoId;
        let document = request.GetDocument();
        let root = document.NodeHandle(document.Root());
        assert!(!self.detached.borrow().contains(&root));
        let index = request.GetElement().StyleIndex(document).unwrap();
        let id = document.Query(index).node.FindAttribute("id");
        let ordinary = request.PseudoId() == PseudoId::kPseudoIdNone;
        if ordinary && id.is_some_and(|id| id.value == "unrelated") {
            assert!(request.ParentStyle().is_some());
            self.independent.borrow_mut().push(root);
            let mut result = request.InheritedStyle();
            result.style.SetOpacity(0.625);
            return Ok(result);
        }
        let target = ordinary && id.is_some_and(|id| id.value == "target");
        let mut result = self.inner.ResolveStyle(request)?;
        if target {
            self.targets.set(self.targets.get() + 1);
            result.style.SetOpacity(0.75);
        }
        Ok(result)
    }

    fn ComputeValue(&self, request: crate::StyleValueRequest<'_, '_>) -> Result<(), crate::CascadeFallback> {
        self.inner.ComputeValue(request)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.detached.borrow_mut().push(document);
        self.inner.DidDetach(document);
    }
}

/// Follow marked paths and inherited changes. The fixture can also select
/// one extra ancestor or expand a single host's entire subtree.
#[derive(Default)]
struct FixtureRecalc {
    extra: Cell<Option<dom::Element>>,
    expand: Cell<Option<dom::Element>>,
    resolved: RefCell<Vec<dom::Element>>,
    detached: RefCell<Vec<dom::Node>>,
}

impl crate::IStyleRecalcEngine for FixtureRecalc {
    fn ShouldRecalcStyleFor(&self, context: &crate::StyleRecalcContext<'_>) -> bool {
        assert!(!self.detached.borrow().contains(&context.document.Query(context.document.Root()).DocumentInfo().handle));
        if context.dirty
            || context.missing_style
            || context.ensured_style
            || context.subtree
            || context.inherited
            || context.inherited_custom
            || context.explicit_inheritance
            || self.extra.get() == Some(context.element)
        {
            self.resolved.borrow_mut().push(context.element);
            return true;
        }
        false
    }

    fn TraverseChildren(&self, context: &crate::RecalcChildrenContext<'_>) -> crate::RecalcTraversal {
        if self.expand.get().is_some() && self.expand.get() == context.style_parent {
            crate::RecalcTraversal::RecalcSubtree
        } else if context.subtree
            || context.inherited
            || context.inherited_custom
            || context.explicit_inheritance
        {
            crate::RecalcTraversal::AllChildren
        } else {
            crate::RecalcTraversal::Marked
        }
    }

    fn DidDetach(&self, document: dom::Node) {
        self.detached.borrow_mut().push(document);
    }
}

fn check_class_invalidation(
    page: &mut Page,
    invalidation: &ObservedInvalidation,
    traversal: &TraversalLog,
    recalc: &FixtureRecalc,
) {
    let host = id(&page.state, "host");
    let target = id(&page.state, "target");
    let unrelated = id(&page.state, "unrelated");
    let (subject, host_element, sibling, retained) = {
        let owner = page.Document();
        let tree = owner.GetDocument();
        assert_eq!(invalidation.last.get(), Some(tree.RootHandle()));
        let host_index = tree.FindNodeById(host).unwrap();
        (
            tree.ElementHandle(tree.FindNodeById(target).unwrap()).unwrap(),
            tree.ElementHandle(host_index).unwrap(),
            tree.ElementHandle(*tree.Node(host_index).Children().last().unwrap()).unwrap(),
            tree.ResolvedStyleHandle(tree.FindNodeById(unrelated).unwrap())
                .unwrap(),
        )
    };
    use DOMMutationType::{kRemoveAttribute, kSetAttribute};
    for (mutation_type, only, subtree, expand, extra) in [
        (kSetAttribute, None, false, None, None),
        (kRemoveAttribute, Some(subject), false, None, None),
        (kSetAttribute, None, true, None, None),
        // Keep the invalidation result fixed to the same single subject.
        // The selected recalc engine alone adds the sibling or host.
        (kRemoveAttribute, Some(subject), false, Some(host_element), None),
        (kSetAttribute, Some(subject), false, None, Some(host_element)),
    ] {
        recalc.resolved.borrow_mut().clear();
        recalc.expand.set(expand);
        recalc.extra.set(extra);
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
        let count = recalc.resolved.borrow().len();
        page.UpdateStyle().unwrap();
        // A direct engine call must also leave a clean document alone,
        // even while another reader holds the current computed styles.
        {
            let frame = main_document(&page.state);
            let owner = page.Document();
            let mut style = frame.Style().borrow_mut();
            assert!(!style.Query().NeedsStyleUpdate(owner.GetDocument()));
            let changes = style.RecalcStyle().unwrap();
            assert!(changes.impact.IsEmpty() && changes.animation.IsEmpty());
            assert!(!changes.font_pending && !changes.font_metrics_pending);
        }
        assert_eq!(recalc.resolved.borrow().len(), count, "clean frame ran recalc");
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
        assert_eq!(style.Opacity(), 0.75);
        assert!(!tree.NeedsStyleRecalc(source));
        assert!(!tree.NeedsStyleRecalc(subject.Index(tree).unwrap()));
        if only.is_some() {
            assert!(traversal.sources.borrow().is_empty());
            let resolved = recalc.resolved.borrow();
            if expand.is_some() {
                assert_eq!(*resolved, [subject, sibling]);
            } else if extra.is_some() {
                assert_eq!(*resolved, [host_element, subject]);
            } else {
                assert_eq!(*resolved, [subject]);
            }
            assert_eq!(main_document(&page.state).Style().borrow().Query().StyleStats().resolved_nodes, resolved.len());
            if mutation_type == kSetAttribute {
                assert_eq!(style.Width().Pixels(), 31.);
            } else {
                assert!(style.Width().IsAuto());
            }
        } else {
            assert_eq!(*traversal.sources.borrow(), [tree.NodeHandle(source)]);
            assert_eq!(style.Width().Pixels(), 31.);
            assert_eq!(main_document(&page.state).Style().borrow().Query().StyleStats().resolved_nodes, if subtree { 3 } else { 2 });
        }
        assert!(Arc::ptr_eq(
            &retained,
            &tree
                .ResolvedStyleHandle(tree.FindNodeById(unrelated).unwrap())
                .unwrap(),
        ));
    }
    recalc.extra.set(None);
    recalc.expand.set(None);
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
            assert_eq!(main_document(&page.state).Style().borrow().Query().StyleStats().resolved_nodes, 2);
        } else {
            assert!(style.Width().IsAuto());
            assert_eq!(main_document(&page.state).Style().borrow().Query().StyleStats().resolved_nodes, 1);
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
        let document = Rc::new(DocumentEngine::default());
        let sheets = Rc::new(FixtureSheets::default());
        let sync = Rc::new(FreshRuleSets::default());
        let recalc = Rc::new(FixtureRecalc::default());
        let cascade = Rc::new(CascadeLog::default());
        let adjuster_detached = Rc::new(RefCell::new(Vec::new()));
        let appearance = Rc::new(AppearanceLog::default());
        let resolver = Rc::new(FixtureResolver {
            inner: crate::StyleResolverEngine::new(
                Box::new(FixtureCascade(cascade.clone(), Default::default())),
                Box::new(FixtureAdjuster {
                    inner: crate::StyleAdjusterEngine::new(Box::new(FixtureAppearance(appearance.clone()))),
                    detached: adjuster_detached.clone(),
                }),
            ),
            ..Default::default()
        });
        let matching = Rc::new(FixtureMatching::default());
        let traversal = Rc::new(TraversalLog::default());
        let rules = Rc::new(RuleSetLog::default());
        let invalidation = Rc::new(ObservedInvalidation {
            inner: crate::StyleInvalidationEngine::new(
                Box::new(ChildTraversal(traversal.clone())),
                Box::new(FixtureRules(rules.clone())),
            ),
            ..Default::default()
        });
        let css = Rc::new(Calls::default());
        let style = traced_style(
            document.arena(),
            crate::StyleComponents {
                style_sheets: Rc::new(crate::StyleSheetEngine::new(
                    Some(Rc::new(crate::UserAgentStyleSheetEngine::default())),
                    Some(Rc::new(crate::StyleSheetSourceEngine)),
                    sheets.clone(),
                    sync.clone(),
                )),
                invalidation: invalidation.clone(),
                recalc: recalc.clone(),
                resolver: resolver.clone(),
                container_query: Rc::new(crate::ContainerQueryEngine::default()),
                matching: matching.clone(),
            },
            css.clone(),
            |bindings| (
                Some(Rc::new(crate::FontMetricsEngine::new(bindings.fonts.clone()))),
                Some(Rc::new(crate::TextMeasurementEngine::new(bindings.fonts.clone()))),
            ),
        );
        let registry = std::sync::Arc::new(crate::CreateLayoutRegistry());
        let layout = layout::LayoutEngine::new_in(registry.clone(), Default::default());
        let paint = paint::PaintEngine::default();
        let geometry = Rc::new(Calls::default());
        let recording = Rc::new(Calls::default());
        let paint = Rc::new(RefCell::new(Traced(paint, recording.clone())));
        let draws = Rc::new(Cell::new(0));
        let parser = Rc::new(loader_assembly::Calls::default());
        let rendering = PageRendering::new(
            DocumentEngines::new(
                document,
                Some(style),
                Some((Rc::new(RefCell::new(Traced(layout, geometry.clone()))), {
                    let calls = geometry.clone();
                    Rc::new(move |allocator| {
                        calls.documents.set(calls.documents.get() + 1);
                        let layout = layout::LayoutEngine::new_in(registry.clone(), allocator);
                        Rc::new(RefCell::new(Traced(layout, calls.clone())))
                    })
                })),
                Box::new(crate::AnimationEngine::WithoutScript()),
            ),
            loader_assembly::with_parser(parser.clone()),
            crate::page_resource_fetch_engine(),
            crate::page_decode_engine(Default::default()),
            None,
            None,
            Some(paint.clone()),
            Some(Box::new(TestOutput(draws.clone()))),
            None,
            None,
        );
        let mut page = Page::new(PageConfig::new(&context, 96., 64., rendering)).unwrap();
        // Document::Initialize creates the view before the first frame.
        assert!(page.TryGetLayoutEngine().unwrap().Query().HasLayoutView());
        for (color, expected) in [("red", 0xff0000ff), ("blue", 0xffff0000)] {
            let selections = parser.selections.borrow().len();
            let frames_before = draws.get();
            let rules_before = rules.calls.get();
            let before = [
                css.updated.get(),
                geometry.updated.get(),
                recording.updated.get(),
            ];
            let documents = css.documents.get();
            let previous = page.Document().GetDocument().RootHandle();
            geometry.layout_size.set(None);
            page.ParseDocumentSource(&format!(
                "<!doctype html><style id=sheet>section{{opacity:.875}}#host{{opacity:.5}}\
                 .active > .item {{ width:31px }}</style>\
                 <style id=excluded>body{{background:green!important}}#target{{width:99px!important}}</style>\
                 <body style='margin:0;background:{color}'>\
                 <section id=host><div class=item id=target></div><span id=cascade style='opacity:.5'></span></section><div id=unrelated></div>\
                 <input id=control type=checkbox style='position:absolute;left:32px;top:24px;appearance:auto'>"
            ))
            .unwrap();
            {
                let _lease = page.LeaseLayoutDocument().unwrap();
                let engine = page.TryGetLayoutEngine().unwrap();
                let view = super::ResidentLayoutTree(engine.Query()).unwrap().Root();
                assert!(view.IsLayoutView());
                assert_eq!(view.DOMNodeHandle(), Some(page.Document().GetDocument().RootHandle()));
            }
            assert_eq!(parser.selections.borrow().len(), selections + 1);
            assert_eq!(
                parser.parsers.borrow().last(),
                Some(&page.Document().GetDocument().RootHandle())
            );
            assert_eq!(geometry.layout_size.get(), Some(layout::values::Size {
                width: 96., height: 64.,
            }));
            assert!(invalidation.detached.borrow().contains(&previous));
            assert_eq!(*invalidation.detached.borrow(), *traversal.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *rules.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *sheets.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *sync.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *recalc.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *resolver.detached.borrow());
            assert_eq!(*resolver.detached.borrow(), *cascade.detached.borrow());
            assert_eq!(*resolver.detached.borrow(), *adjuster_detached.borrow());
            assert_eq!(*adjuster_detached.borrow(), *appearance.detached.borrow());
            assert_eq!(*invalidation.detached.borrow(), *matching.detached.borrow());
            let mut pixels = vec![0; 96 * 64];
            page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96)
                .unwrap();
            assert_eq!(pixels[0], expected);
            assert!(draws.get() > frames_before);
            // Every synchronous geometry read enters the injected Layout.
            // A clean read neither resends tree inputs nor performs layout.
            let target = id(&page.state, "target");
            // One scroll input goes to the injected scroll method synchronously,
            // even for a missing area. It cannot force a geometry pass.
            let before_scroll = geometry.scrolled.get();
            let before_layout = geometry.updated.get();
            let changes = page.MainDocument().UpdateScroll(
                document::ScrollInput::Offset(document::ScrollMutation {
                    target_node_id: u64::MAX, offset: Offset { x: 0., y: 10. },
                    ..Default::default()
                }), true,
            );
            assert_eq!(changes, document::LayoutChanges::default());
            assert_eq!(geometry.scrolled.get(), before_scroll + 1);
            assert_eq!(geometry.updated.get(), before_layout);
            let reads = geometry.updated.get();
            let inputs = geometry.applied.get();
            let passes = super::main_document(&page.state).full_layout_lifecycles.get();
            for n in 1..=3 {
                super::geometry(&page.state, target);
                assert_eq!(geometry.updated.get(), reads + n);
                assert_eq!(geometry.applied.get(), inputs);
                assert_eq!(super::main_document(&page.state).full_layout_lifecycles.get(), passes);
            }
            {
                let _lease = page.LeaseLayoutDocument().unwrap();
                let engine = page.TryGetLayoutEngine().unwrap();
                let before = geometry.event_reads.get();
                assert!(engine.Query().events.EventRegistryLayout(None).is_none());
                assert_eq!(geometry.event_reads.get(), before + 1);
                // Paint saw the very handle Layout lends to other readers.
                engine.WithPaintInput(|result| {
                    assert_eq!(
                        recording.paint_layout_handle.get(),
                        Some(std::ptr::from_ref(result.Handle()).addr())
                    );
                    let artifact = page.CurrentPaintArtifact().unwrap();
                    assert!(Arc::ptr_eq(&artifact, paint.borrow().0.Artifact().unwrap()));
                }).unwrap();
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
            assert!(css.queried.get() > 0);
            assert_eq!(css.applied.get(), 0, "style pulls its inputs");
            assert!(geometry.applied.get() > 0 && geometry.queried.get() > 0);
            let root = page.Document().GetDocument().RootHandle();
            assert!(sheets.filtered.borrow().contains(&root));
            let collections = sheets.filtered.borrow().len();
            let builds = sync.builds.borrow().len();
            assert_eq!(sync.builds.borrow().last().unwrap().0, root);
            assert!(resolver.independent.borrow().contains(&root));
            assert!(resolver.viewports.borrow().contains(&root));
            assert!(cascade.independent.borrow().contains(&root));
            assert!(matching.filtered.borrow().contains(&root));
            let host = id(&page.state, "host");
            let unrelated = id(&page.state, "unrelated");
            let sibling = id(&page.state, "cascade");
            let control = id(&page.state, "control");
            {
                let document = page.Document();
                let tree = document.GetDocument();
                let control = tree.FindNodeById(control).unwrap();
                assert!(appearance.controls.borrow().contains(&tree.ElementHandle(control).unwrap()));
                let control = tree.ResolvedStyleFor(control).unwrap().ComputedStyle().unwrap();
                assert_eq!(control.Width().Pixels(), 23.);
                assert_eq!(
                    control.EffectiveAppearance(),
                    layout_style::style::appearance::AppearanceValue::kNone,
                );
                let section = tree.ResolvedStyleFor(tree.FindNodeById(host).unwrap()).unwrap();
                assert_eq!(section.ComputedStyle().unwrap().Opacity(), 0.875);
                let sibling = tree.ResolvedStyleFor(tree.FindNodeById(sibling).unwrap()).unwrap();
                assert_eq!(sibling.ComputedStyle().unwrap().Opacity(), 0.375);
                assert_eq!(
                    sibling.ComputedStyle().unwrap().GetPosition(),
                    style_values::EPosition::kSticky,
                );
                let leaf = tree.ResolvedStyleFor(tree.FindNodeById(unrelated).unwrap()).unwrap();
                assert_eq!(leaf.ComputedStyle().unwrap().Opacity(), 0.625);
            }
            let resolved = resolver.targets.get();
            check_class_invalidation(&mut page, &invalidation, &traversal, &recalc);
            assert_eq!(resolver.targets.get(), resolved + 5, "one resolution per class mutation");
            assert_eq!(sheets.filtered.borrow().len(), collections, "class changes recollected sheets");
            assert_eq!(rules.calls.get(), rules_before, "class changes ran rule matching");
            assert_eq!(sync.builds.borrow().len(), builds, "class changes rebuilt rules");
            check_sheet_invalidation(&mut page, &rules, &traversal);
            let builds = &sync.builds.borrow()[builds..];
            assert_eq!(builds.len(), 2, "only replacement and removal need synchronization");
            assert_eq!((builds[0].0, builds[1].0), (root, root));
            assert!(builds[1].1 > 0, "did not rebuild retained UA rules");
            assert_eq!(builds[0].1, builds[1].1 + 1, "expected one author sheet");
            assert_eq!(&sheets.filtered.borrow()[collections..], &[root, root]);
        }
        // The view supplies new constraints without a document mutation.
        geometry.layout_size.set(None);
        let size = layout::values::Size { width: 128., height: 80. };
        let frame = page.state.MainFrame();
        let invalidation = frame.ResizeLayoutViewport(size);
        assert!(invalidation.style && invalidation.layout && invalidation.image_sources);
        assert_eq!(frame.View().LayoutSize(), size);
        assert_eq!(geometry.layout_size.take(), Some(size));
        assert!(page.MainDocument().document.borrow().GetDocument().Query().StyleImpact().layout);
        assert_eq!(
            frame.ResizeLayoutViewport(size),
            LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT,
        );
        assert_eq!(geometry.layout_size.get(), None);
    });
}

/// The document factory must keep the selected font services across commits.
/// Otherwise the first navigation silently restores native text measurement.
#[test]
fn style_font_components_survive_document_replacement() {
    use font_engine::description::{FontDescription, FontMetrics};
    use crate::StyleFontResult;

    struct Metrics(Rc<Cell<usize>>, crate::FontMetricsEngine);
    impl crate::IFontMetricsEngine for Metrics {
        fn GetMetrics(&self, description: &FontDescription) -> StyleFontResult<FontMetrics> {
            if description.ComputedSize() == 37.0 {
                self.0.set(self.0.get() + 1);
                let mut metrics = FontMetrics::default();
                metrics.SetZeroWidth(13.0);
                metrics.SetXHeight(11.0);
                return StyleFontResult::Ready(metrics);
            }
            self.1.GetMetrics(description)
        }
    }

    struct Width(Rc<Cell<usize>>, crate::TextMeasurementEngine);
    impl crate::ITextMeasurementEngine for Width {
        fn TextWidth(
            &self,
            description: &FontDescription,
            text: &[u16],
            directional_override: bool,
        ) -> StyleFontResult<f32> {
            assert!(!text.is_empty());
            self.0.set(self.0.get() + 1);
            self.1.TextWidth(description, text, directional_override)
        }
    }

    crate::test_thread::run(|| {
        for (metrics, enabled) in [(false, false), (true, false), (false, true), (true, true)] {
            let services = crate::FontServices::new(
                crate::FontComponents {
                    typefaces: if enabled {
                        Some(std::sync::Arc::new(crate::TypefaceEngine))
                    } else if metrics {
                        Some(std::sync::Arc::new(crate::TypefaceMetricsEngine))
                    } else {
                        None
                    },
                    matching: (metrics || enabled).then(|| std::sync::Arc::new(crate::FontMatchingEngine) as _),
                    shaping: enabled.then(|| std::sync::Arc::new(crate::FontShapingEngine) as _),
                    raster: None,
                    outlines: None,
                },
                None,
            );
            let context = crate::BrowserContext::new(None, crate::ContextOptions::new(services.into()));
            let widths = Rc::new(Cell::new(0));
            let glyphs = Rc::new(Cell::new(0));
            let mut rendering = navigation_engines();
            let invalidation = Rc::new(ObservedInvalidation::default());
            let calls = Rc::new(Calls::default());
            let mut components = crate::StyleComponents::default();
            if enabled {
                components.invalidation = invalidation.clone();
            }
            let style = traced_style(rendering.initial.document.arena(), components, calls.clone(), {
                let glyphs = glyphs.clone();
                let widths = widths.clone();
                move |bindings| (
                    metrics.then(|| Rc::new(Metrics(glyphs.clone(),
                        crate::FontMetricsEngine::new(bindings.fonts.clone()))) as _),
                    enabled.then(|| Rc::new(Width(widths.clone(),
                        crate::TextMeasurementEngine::new(bindings.fonts.clone()))) as _),
                )
            });
            rendering.initial.SetTestStyle(style);
            let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
            for kind in ["date", "time"] {
                widths.set(0);
                glyphs.set(0);
                page.ParseDocumentSource(&format!(
                    "<!doctype html><input type={kind}>\
                     <div id=units style='font-size:37px;width:2ch;height:3ex'></div>"
                ))
                .unwrap();
                page.UpdateStyle().unwrap();
                let units = id(&page.state, "units");
                let owner = page.Document();
                let tree = owner.GetDocument();
                let unit_style = tree.ResolvedStyleFor(tree.FindNodeById(units).unwrap())
                    .unwrap().ComputedStyle().unwrap();
                assert_eq!(glyphs.get() > 0, metrics);
                if metrics {
                    assert_eq!(unit_style.Width().Pixels(), 26.0);
                    assert_eq!(unit_style.Height().Pixels(), 33.0);
                }
                if !foundation::RuntimeEnabledFeatures::InputMultipleFieldsUIEnabled() {
                    continue;
                }
                let edit = (0..tree.NodeCount())
                    .find(|&n| tree.HasDateTimeEditCustomStyle(n))
                    .unwrap();
                let style = tree
                    .ResolvedStyleFor(edit)
                    .unwrap()
                    .ComputedStyle()
                    .unwrap();
                assert_eq!(widths.get() > 0, enabled);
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

#[test]
fn style_change_set_keeps_disjoint_animation_changes_on_font_retry() {
    fn changes(ids: &[u64]) -> StyleChangeSet {
        let mut result = StyleChangeSet::default();
        for &node_id in ids {
            result.animation.elements.push(animation::ElementCSSAnimationUpdate {
                node_id, animations: Vec::new(),
            });
        }
        result
    }

    let mut first = changes(&[1, 2]);
    first.impact.paint = true;
    first.font_metrics_pending = true;
    let mut retry = changes(&[2, 3]);
    retry.impact.layout = true;
    first.Merge(retry);
    assert!(first.impact.layout && first.impact.paint);
    assert!(!first.font_pending && !first.font_metrics_pending);
    assert_eq!(first.animation.elements.iter().map(|item| item.node_id).collect::<Vec<_>>(), [1, 2, 3]);
}

#[test]
fn style_constructor_does_not_keep_the_arena_alive() {
    crate::test_thread::run(|| {
        let owner = Rc::new(RefCell::new(DOM::new_in(Default::default())));
        let (engine, _, _) = crate::style_instances(&owner, Default::default());
        let weak = Rc::downgrade(&owner);
        let mut engine = engine.borrow_mut();
        drop(owner);
        assert!(weak.upgrade().is_none());
        assert!(matches!(engine.RecalcStyle(), Err(DocumentStyleError::DetachedDocument)));
    });
}

#[test]
fn style_pulls_media_changes_without_a_document_edit() {
    use style::embedder::IStyleEnvironment;
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., styled_engines())).unwrap();
        page.ParseDocumentSource(
            "<!doctype html><style>body{width:7px}@media(min-width:500px){body{width:41px}}</style><body></body>",
        ).unwrap();
        page.UpdateStyle().unwrap();
        let frame = main_document(&page.state);
        let inputs = frame.StyleInputs();
        for (width, expected) in [(600., 41.), (320., 7.), (600., 41.)] {
            let mut media = (*inputs.Media()).clone();
            media.viewport_width = width;
            assert!(!frame.Style().borrow().Query().NeedsStyleUpdate(page.Document().GetDocument()));
            assert!(inputs.SetMedia(media.clone()));
            assert!(inputs.GetDirty().media);
            assert!(frame.Style().borrow().Query().NeedsStyleUpdate(page.Document().GetDocument()));
            page.UpdateStyle().unwrap();
            assert!(inputs.GetDirty().IsEmpty());
            assert!(!inputs.SetMedia(media));
            let mut engine = frame.Style().borrow_mut();
            let reader = page.Document();
            let tree = reader.GetDocument();
            let body = tree.BodyElement().unwrap();
            let style = tree.ResolvedStyleFor(body).unwrap().ComputedStyle().unwrap();
            assert_eq!(style.Width().Pixels(), expected);
            assert!(!engine.Query().NeedsStyleUpdate(tree));
            assert!(engine.RecalcStyle().unwrap().impact.IsEmpty());
        }
    });
}

#[test]
fn style_document_access_is_per_pass_and_rejects_a_replaced_document() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for count in [1, 256] {
            let mut page = Page::new(PageConfig::new(&context, 320., 200., styled_engines())).unwrap();
            let children = "<div><span></span></div>".repeat(count);
            page.ParseDocumentSource(&format!(
                "<!doctype html><style>body > div span {{ width: 7px }}</style>{children}"
            )).unwrap();
            page.UpdateStyle().unwrap();
            let frame = main_document(&page.state);
            let mut engine = frame.Style().borrow_mut();
            let reader = page.Document();
            assert!(engine.RecalcStyle().unwrap().impact.IsEmpty());
            drop(reader);

            let _heap = foundation::LayoutHeapScope::new();
            let source = frame.document.arena();
            source.borrow_mut().GetDocumentMut().InvalidateAllStyles();
            let replacement = RefCell::new(DOM::new_in(Default::default()));
            use style::embedder::IStyleEnvironment;
            frame.StyleInputs().FontsChanged();
            source.swap(&replacement);
            assert!(matches!(engine.RecalcStyle(), Err(DocumentStyleError::WrongDocument)));
            assert!(frame.StyleInputs().GetDirty().fonts);
            source.swap(&replacement);
            assert!(engine.Query().NeedsStyleUpdate(page.Document().GetDocument()));
            engine.RecalcStyle().unwrap();
            assert!(!engine.Query().NeedsStyleUpdate(page.Document().GetDocument()));
        }
    });
}

#[test]
fn style_container_inputs_recalc_only_when_observations_change() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., styled_engines())).unwrap();
        page.ParseDocumentSource(
            "<!doctype html><style>#box{container-type:inline-size}#target{width:7px}
             @container (width > 100px){#target{width:41px}}</style>
             <div id=box><div id=target></div></div>",
        ).unwrap();
        page.UpdateStyle().unwrap();
        let frame = main_document(&page.state);
        let container = id(&page.state, "box");
        let target = id(&page.state, "target");
        assert!(frame.Style().borrow().Query().HasContainerQueries());
        for (size, changed, expected) in [
            (Some(200.), true, 41.),
            (Some(200.), false, 41.),
            (None, true, 7.),
            (None, false, 7.),
        ] {
            let sizes = size.into_iter().map(|width| (container, width, 50.));
            assert_eq!(frame.StyleInputs().SetContainers(sizes), changed);
            assert_eq!(
                frame.Style().borrow().Query().NeedsStyleUpdate(page.Document().GetDocument()),
                changed,
            );
            page.UpdateStyle().unwrap();
            let owner = page.Document();
            let tree = owner.GetDocument();
            assert!(!frame.Style().borrow().Query().NeedsStyleUpdate(tree));
            let computed = tree.ResolvedStyleFor(tree.FindNodeById(target).unwrap()).unwrap();
            assert_eq!(computed.ComputedStyle().unwrap().Width().Pixels(), expected);
        }
    });
}

#[test]
fn cssom_sheet_edits_reach_style_through_the_document() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., styled_engines())).unwrap();
        page.ParseDocumentSource("<!doctype html><style>body{width:7px}</style><body></body>").unwrap();
        page.UpdateStyle().unwrap();
        let frame = main_document(&page.state);
        let sheet_id = page.Document().GetDocument().StyleSheets(None)[0].Identity();
        assert!(frame.document.EditStyleSheetRule(sheet_id, &mut |_| Err("rejected")).is_err());
        assert!(!page.Document().GetDocument().HasPendingCSSOMEdits());
        let edited = frame.document.EditStyleSheetRule(sheet_id, &mut |sheet| {
            let edit = style::cssom_rules::SetDeclarations(sheet, &[0], "width: 41px")
                .map_err(|_| "declaration edit failed")?;
            Ok((0, edit.changed))
        }).unwrap();
        assert_eq!(edited, (0, 0));
        assert!(page.Document().GetDocument().HasPendingCSSOMEdits());
        page.UpdateStyle().unwrap();
        let reader = page.Document();
        let tree = reader.GetDocument();
        assert!(!tree.HasPendingCSSOMEdits());
        let body = tree.BodyElement().unwrap();
        assert_eq!(tree.ResolvedStyleFor(body).unwrap().ComputedStyle().unwrap().Width().Pixels(), 41.);
    });
}
